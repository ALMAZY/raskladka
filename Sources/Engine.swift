// SPDX-License-Identifier: GPL-3.0-or-later
import AppKit
import Carbon

private let marker: Int64 = 0x5241_534B // "RASK" — tags our own synthetic events

private func tapCallback(proxy: CGEventTapProxy, type: CGEventType, event: CGEvent,
                         refcon: UnsafeMutableRawPointer?) -> Unmanaged<CGEvent>? {
    guard let refcon else { return Unmanaged.passUnretained(event) }
    let engine = Unmanaged<Engine>.fromOpaque(refcon).takeUnretainedValue()
    return engine.handle(type: type, event: event)
}

/// Watches keystrokes, converts wrong-layout words, handles ⇧⇧ and ⌥⇧.
final class Engine {
    let layouts: Layouts
    let detector: Detector
    let store: Store
    let yo: Yo
    var frontBundle: String?
    var onConvert: (() -> Void)?

    private var tap: CFMachPort?
    private let src = CGEventSource(stateID: .privateState)

    // Word being typed now.
    private var buffer: [Stroke] = []
    private var bufferLayoutID: String?
    // Last finished word (ended with space), while nothing else was typed.
    private var lastWord: (strokes: [Stroke], layout: Layout)?
    // Last conversion, for ⇧⇧ undo.
    /// `key` is what ⇧⇧ teaches: never (auto change undone) or drop from always (manual undone).
    private struct Action { let deleteCount: Int; let restoreText: String; let restoreLayout: Layout; let key: String; let manual: Bool }
    private var lastAction: Action?
    // Learning by retyping: the user erased an automatic change completely
    // (pendingReject counts the backspaces left), then typed the same keys again.
    private var pendingReject: (strokes: [Stroke], key: String, layoutID: String, remaining: Int)?
    private var rejected: (strokes: [Stroke], key: String, layoutID: String)?
    // Modifier-tap tracking.
    private var chordPeak: CGEventFlags = []
    private var chordKeyPressed = false
    private var chordStart: TimeInterval = 0
    private var lastShiftTap: TimeInterval = 0

    init(layouts: Layouts, detector: Detector, store: Store, yo: Yo) {
        self.layouts = layouts
        self.detector = detector
        self.store = store
        self.yo = yo
    }

    var running: Bool { tap != nil }
    /// `defaults write local.raskladka debug -bool true` logs key events (no text content beyond key codes).
    static let debug = UserDefaults.standard.bool(forKey: "debug")
    static func log(_ msg: String) {
        let url = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/Raskladka.log")
        let line = "\(ProcessInfo.processInfo.systemUptime) \(msg)\n"
        if let h = try? FileHandle(forWritingTo: url) { h.seekToEndOfFile(); h.write(line.data(using: .utf8)!); try? h.close() }
        else { try? line.write(to: url, atomically: false, encoding: .utf8) }
    }

    @discardableResult
    func start() -> Bool {
        if tap != nil { return true }
        var mask: CGEventMask = 0
        for t in [CGEventType.keyDown, .flagsChanged, .leftMouseDown, .rightMouseDown, .otherMouseDown] {
            mask |= CGEventMask(1) << CGEventMask(t.rawValue)
        }
        guard let t = CGEvent.tapCreate(tap: .cgSessionEventTap, place: .headInsertEventTap,
                                        options: .defaultTap, eventsOfInterest: mask,
                                        callback: tapCallback,
                                        userInfo: Unmanaged.passUnretained(self).toOpaque()) else { return false }
        let rls = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, t, 0)
        CFRunLoopAddSource(CFRunLoopGetMain(), rls, .commonModes)
        CGEvent.tapEnable(tap: t, enable: true)
        tap = t
        return true
    }

    /// ⇧⇧ / ⌥⇧ work here.
    private var active: Bool { layouts.ready && store.mode(frontBundle) != .off }
    /// Automatic changes (layout, typos, ё) are allowed here.
    private var autoAllowed: Bool { layouts.ready && store.mode(frontBundle) == .full }

    func resetAll() {
        buffer = []; bufferLayoutID = nil; lastWord = nil; lastAction = nil
        pendingReject = nil; rejected = nil
    }

    // MARK: Event handling

    func handle(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
        let pass = Unmanaged.passUnretained(event)
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
            return pass
        }
        if event.getIntegerValueField(.eventSourceUserData) == marker { return pass }
        switch type {
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            resetAll(); chordKeyPressed = true; lastShiftTap = 0
            return pass
        case .flagsChanged:
            handleFlags(event)
            return pass
        case .keyDown:
            if Engine.debug {
                Engine.log("keyDown key=\(event.getIntegerValueField(.keyboardEventKeycode)) flags=\(String(event.flags.rawValue, radix: 16))")
            }
            return handleKey(event) ? pass : nil
        default:
            return pass
        }
    }

    /// Returns false to swallow the event.
    private func handleKey(_ event: CGEvent) -> Bool {
        chordKeyPressed = true
        lastShiftTap = 0
        guard active else { resetAll(); return true }
        let code = UInt16(event.getIntegerValueField(.keyboardEventKeycode))
        let flags = event.flags
        if flags.contains(.maskCommand) || flags.contains(.maskControl) || flags.contains(.maskAlternate) {
            // Keep `rejected`: the user may switch the layout with a shortcut before retyping.
            let keep = rejected
            resetAll(); rejected = keep
            return true
        }
        switch code {
        case 51: // backspace
            lastAction = nil; lastWord = nil
            if !buffer.isEmpty {
                buffer.removeLast()
                pendingReject = nil
            } else if let p = pendingReject {
                if p.remaining <= 1 {
                    rejected = (p.strokes, p.key, p.layoutID); pendingReject = nil
                } else {
                    pendingReject = (p.strokes, p.key, p.layoutID, p.remaining - 1)
                }
            }
            return true
        case 49, 36, 76, 48: // space, return, enter, tab
            return boundary(code: code, event: event)
        default:
            break
        }
        let stroke = Stroke(key: code, shift: flags.contains(.maskShift), caps: flags.contains(.maskAlphaShift))
        guard let cur = layouts.current(), !cur.char(stroke).isEmpty else { resetAll(); return true }
        if bufferLayoutID != cur.id { buffer = []; bufferLayoutID = cur.id }
        buffer.append(stroke)
        if buffer.count > 60 { buffer = [] } // not a word
        lastAction = nil; lastWord = nil; pendingReject = nil
        return true
    }

    private func boundary(code: UInt16, event: CGEvent) -> Bool {
        lastAction = nil; lastWord = nil
        let strokes = buffer
        let layoutID = bufferLayoutID
        buffer = []
        guard !strokes.isEmpty, let from = layouts.current(), from.id == layoutID,
              let to = layouts.other(from) else { return true }
        let isSpace = code == 49
        let typed = from.text(strokes)

        // The user erased our change and typed the same keys again: remember, leave alone.
        let retyped = rejected
        rejected = nil
        pendingReject = nil
        if let r = retyped, r.strokes == strokes, r.layoutID == from.id {
            store.learnNever(r.key)
            if isSpace { lastWord = (strokes, from) }
            return true
        }

        // 1. Wrong layout?  2. Otherwise a typo?  3. Then ё on the Russian result.
        var out: String?
        var target = from
        var undoKey = ""
        if autoAllowed {
            if store.enabled, let conv = detector.decide(strokes, from: from, to: to) {
                out = conv; target = to; undoKey = Detector.key(from.lang, typed)
            } else if store.typos, let fixed = detector.typoFix(typed, lang: from.lang) {
                out = fixed; undoKey = "fix:" + splitCore(typed).1.lowercased()
            }
            if store.yo, target.lang == "ru" {
                let base = out ?? typed
                if let y = yo.apply(base) {
                    out = y
                    if undoKey.isEmpty { undoKey = "yo:" + splitCore(base).1.lowercased() }
                }
            }
        }
        guard let out, out != typed else {
            if isSpace { lastWord = (strokes, from) }
            return true
        }
        replace(deleteCount: typed.count, insert: out)
        // Re-send the boundary key (space/return/tab) after the new text. A copy of the
        // hardware event loses our marker, so build a fresh one from our own source.
        // Its key-up is the real one, which follows on its own.
        if let again = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true) {
            again.flags = event.flags
            post(again)
        }
        if target !== from { layouts.select(target) }
        if isSpace {
            lastAction = Action(deleteCount: out.count + 1, restoreText: typed + " ", restoreLayout: from,
                                key: undoKey, manual: false)
        }
        pendingReject = (strokes, undoKey, from.id, out.count + 1) // the word plus its space/return
        store.play(target !== from ? store.switchSound : store.fixSound)
        onConvert?()
        return false
    }

    private func handleFlags(_ event: CGEvent) {
        let relevant: CGEventFlags = [.maskShift, .maskAlternate, .maskCommand, .maskControl]
        let f = event.flags.intersection(relevant)
        let now = ProcessInfo.processInfo.systemUptime
        if Engine.debug {
            Engine.log("flags key=\(event.getIntegerValueField(.keyboardEventKeycode)) flags=\(String(event.flags.rawValue, radix: 16)) peak=\(String(chordPeak.rawValue, radix: 16)) keyPressed=\(chordKeyPressed)")
        }
        if !f.isEmpty {
            if chordPeak.isEmpty { chordStart = now; chordKeyPressed = false }
            chordPeak.formUnion(f)
            return
        }
        guard !chordPeak.isEmpty else { return }
        let peak = chordPeak
        chordPeak = []
        guard !chordKeyPressed, now - chordStart < 0.6, active else { return }
        if peak == .maskShift {
            if now - lastShiftTap < 0.45 {
                lastShiftTap = 0
                DispatchQueue.main.async { self.doubleShift() }
            } else {
                lastShiftTap = now
            }
        } else if peak == [.maskShift, .maskAlternate] {
            lastShiftTap = 0
            DispatchQueue.main.async { self.convertSelection() }
        }
    }

    // MARK: Actions

    /// ⇧⇧: undo the last conversion, or convert the word just typed.
    func doubleShift() {
        if let a = lastAction {
            replace(deleteCount: a.deleteCount, insert: a.restoreText)
            layouts.select(a.restoreLayout)
            if a.manual { store.always.remove(a.key) } else { store.learnNever(a.key) }
            resetAll()
            onConvert?()
            return
        }
        guard let from = layouts.current(), let to = layouts.other(from) else { return }
        if !buffer.isEmpty {
            // Mid-word: convert what is typed so far and keep typing in the new layout.
            let typed = from.text(buffer)
            replace(deleteCount: typed.count, insert: to.text(buffer))
            layouts.select(to)
            bufferLayoutID = to.id
            onConvert?()
            return
        }
        if let w = lastWord {
            let src = w.layout
            guard let dst = layouts.other(src) else { return }
            let typed = src.text(w.strokes)
            let out = dst.text(w.strokes)
            replace(deleteCount: typed.count + 1, insert: out + " ")
            layouts.select(dst)
            store.play(store.switchSound)
            let key = Detector.key(src.lang, typed)
            store.learnAlways(key)
            lastWord = nil
            lastAction = Action(deleteCount: out.count + 1, restoreText: typed + " ", restoreLayout: src,
                                key: key, manual: true)
            onConvert?()
            return
        }
        // Nothing to convert: just switch layout.
        layouts.select(to)
        onConvert?()
    }

    /// ⌥⇧: convert the selected text via the clipboard, then restore the clipboard.
    func convertSelection() {
        let pb = NSPasteboard.general
        let saved = Engine.save(pb)
        let before = pb.changeCount
        postKey(8, flags: .maskCommand) // ⌘C
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            guard pb.changeCount != before, let s = pb.string(forType: .string), !s.isEmpty,
                  let (out, target) = Detector.convertText(s, layouts: self.layouts) else {
                if pb.changeCount != before { Engine.restore(pb, saved) }
                return
            }
            pb.clearContents()
            pb.setString(out, forType: .string)
            self.postKey(9, flags: .maskCommand) // ⌘V
            self.layouts.select(target)
            self.resetAll()
            self.onConvert?()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { Engine.restore(pb, saved) }
        }
    }

    // MARK: Synthetic input

    private func post(_ e: CGEvent) {
        e.setIntegerValueField(.eventSourceUserData, value: marker)
        e.post(tap: .cgSessionEventTap)
    }

    private func postKey(_ key: CGKeyCode, flags: CGEventFlags = []) {
        guard let down = CGEvent(keyboardEventSource: src, virtualKey: key, keyDown: true),
              let up = CGEvent(keyboardEventSource: src, virtualKey: key, keyDown: false) else { return }
        down.flags = flags; up.flags = flags
        post(down); post(up)
    }

    private func typeText(_ s: String) {
        for ch in s {
            let utf16 = Array(String(ch).utf16)
            guard let down = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true),
                  let up = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false) else { continue }
            down.flags = []; up.flags = []
            down.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: utf16)
            up.keyboardSetUnicodeString(stringLength: utf16.count, unicodeString: utf16)
            post(down); post(up)
        }
    }

    private func replace(deleteCount: Int, insert: String) {
        for _ in 0..<deleteCount { postKey(51) }
        typeText(insert)
    }

    // MARK: Clipboard save/restore

    private static func save(_ pb: NSPasteboard) -> [[NSPasteboard.PasteboardType: Data]] {
        (pb.pasteboardItems ?? []).map { item in
            var d: [NSPasteboard.PasteboardType: Data] = [:]
            for t in item.types { if let data = item.data(forType: t) { d[t] = data } }
            return d
        }
    }

    private static func restore(_ pb: NSPasteboard, _ saved: [[NSPasteboard.PasteboardType: Data]]) {
        pb.clearContents()
        let items: [NSPasteboardItem] = saved.map { d in
            let item = NSPasteboardItem()
            for (t, data) in d { item.setData(data, forType: t) }
            return item
        }
        if !items.isEmpty { pb.writeObjects(items) }
    }
}
