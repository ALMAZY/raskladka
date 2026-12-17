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
    // Changes while typing. `midDone`: this word is decided (changed, undone, or too long).
    // `midChange`: the change made in this word, for ⇧⇧. `midRejected`: a change whose
    // letters were all erased; the same keys typed again in the first layout teach "leave it".
    private struct MidChange { let strokes: [Stroke]; let from: Layout; let to: Layout; let key: String }
    private var midDone = false
    private var midChange: MidChange?
    private var midRejected: MidChange?
    // Modifier-tap tracking.
    private var chordPeak: CGEventFlags = []
    private var chordKeyPressed = false
    private var chordStart: TimeInterval = 0
    private var lastShiftTap: TimeInterval = 0
    /// "Пауза" in the menu: every event passes through untouched until "Продолжить".
    private(set) var paused = false
    /// Key presses and mouse clicks by the user: anything since a selection conversion ends its cycle.
    private var events = 0
    /// The last selection conversion: the hotkey pressed again right away goes on to the next layout.
    private var cycle: (text: String, layoutID: String, events: Int, at: TimeInterval)?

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
        midDone = false; midChange = nil; midRejected = nil
    }

    /// Pauses or resumes without quitting; either way the word state is forgotten.
    func setPaused(_ on: Bool) {
        paused = on
        resetAll()
        chordPeak = []; lastShiftTap = 0; cycle = nil
    }

    // MARK: Event handling

    func handle(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
        let pass = Unmanaged.passUnretained(event)
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
            return pass
        }
        if event.getIntegerValueField(.eventSourceUserData) == marker || paused { return pass }
        switch type {
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            events += 1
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
        events += 1
        guard active else { resetAll(); return true }
        let code = UInt16(event.getIntegerValueField(.keyboardEventKeycode))
        let flags = event.flags
        if flags.contains(.maskCommand) || flags.contains(.maskControl) || flags.contains(.maskAlternate) {
            // Keep `rejected`: the user may switch the layout with a shortcut before retyping.
            let keep = (rejected, midRejected)
            resetAll(); (rejected, midRejected) = keep
            return true
        }
        switch code {
        case 51: // backspace
            lastAction = nil; lastWord = nil
            if !buffer.isEmpty {
                buffer.removeLast()
                pendingReject = nil
                if buffer.isEmpty {
                    if midChange != nil { midRejected = midChange }
                    midChange = nil; midDone = false
                }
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
        if bufferLayoutID != cur.id { buffer = []; bufferLayoutID = cur.id; midDone = false; midChange = nil }
        buffer.append(stroke)
        if buffer.count > 60 { buffer = [] } // not a word
        lastAction = nil; lastWord = nil; pendingReject = nil
        return midword(cur)
    }

    /// While a word is typed: once its first letters show the wrong layout, the key just
    /// pressed is swallowed, the letters are typed again for the right layout, and the layout
    /// switches. Returns false to swallow the key.
    private func midword(_ cur: Layout) -> Bool {
        guard autoAllowed, store.enabled, store.midword, !midDone, !buffer.isEmpty else { return true }
        if buffer.count > Detector.midMax { midDone = true; return true }
        if let r = midRejected {
            if r.from.id == cur.id && r.strokes == buffer {
                store.learnNever(r.key)
                midRejected = nil; midDone = true
                return true
            }
            if !r.strokes.starts(with: buffer) || r.from.id != cur.id { midRejected = nil }
        }
        guard let (text, to) = detector.midword(buffer, from: cur, layouts: layouts) else { return true }
        let before = cur.text(buffer.dropLast())
        replace(deleteCount: before.count, insert: text)
        layouts.select(to)
        bufferLayoutID = to.id
        midChange = MidChange(strokes: buffer, from: cur, to: to, key: Detector.midKey(cur.lang, cur.text(buffer)))
        midDone = true
        store.play(store.switchSound)
        onConvert?()
        return false
    }

    private func boundary(code: UInt16, event: CGEvent) -> Bool {
        lastAction = nil; lastWord = nil
        let strokes = buffer
        let layoutID = bufferLayoutID
        let mid = midChange
        buffer = []
        midChange = nil; midDone = false; midRejected = nil
        guard !strokes.isEmpty, let from = layouts.current(), from.id == layoutID else { return true }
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
            if store.enabled, let r = detector.decide(strokes, from: from, layouts: layouts) {
                out = r.0; target = r.1; undoKey = Detector.key(from.lang, typed)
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
            // Changed while typing: ⇧⇧ right after the space still undoes it, and learns the
            // whole word (which also stops the change while typing).
            if isSpace, let m = mid, m.to === from {
                let original = m.from.text(strokes)
                lastAction = Action(deleteCount: typed.count + 1, restoreText: original + " ", restoreLayout: m.from,
                                    key: Detector.key(m.from.lang, original), manual: false)
            }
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
        guard let from = layouts.current() else { return }
        if !buffer.isEmpty, let m = midChange, m.to === from {
            // Undo a change made while typing: back to the first layout, letters learned.
            let typed = from.text(buffer)
            replace(deleteCount: typed.count, insert: m.from.text(buffer))
            layouts.select(m.from)
            bufferLayoutID = m.from.id
            store.learnNever(m.key)
            midChange = nil; midDone = true
            onConvert?()
            return
        }
        if !buffer.isEmpty {
            // Mid-word: convert what is typed so far and keep typing in the new layout.
            midDone = true
            guard let to = detector.pickTarget(buffer, from: from, layouts: layouts) else { return }
            let typed = from.text(buffer)
            replace(deleteCount: typed.count, insert: to.text(buffer))
            layouts.select(to)
            bufferLayoutID = to.id
            onConvert?()
            return
        }
        if let w = lastWord {
            let src = w.layout
            guard let dst = detector.pickTarget(w.strokes, from: src, layouts: layouts) else { return }
            let typed = src.text(w.strokes)
            let out = dst.text(w.strokes)
            replace(deleteCount: typed.count + 1, insert: out + " ")
            layouts.select(dst)
            store.play(store.switchSound)
            let key = Detector.learnAlwaysKey(src, typed, dst, layouts)
            store.learnAlways(key)
            lastWord = nil
            lastAction = Action(deleteCount: out.count + 1, restoreText: typed + " ", restoreLayout: src,
                                key: key, manual: true)
            onConvert?()
            return
        }
        // Nothing to convert: just switch to the next layout.
        guard let to = layouts.others(from).first else { return }
        layouts.select(to)
        onConvert?()
    }

    /// ⌥⇧: rewrite the selected text for the next enabled layout via the clipboard, then
    /// restore the clipboard. Pressed again right away (nothing typed or clicked since), it
    /// takes its own result on to the next layout, and so on in a circle.
    func convertSelection() {
        let pb = NSPasteboard.general
        let saved = Engine.save(pb)
        let list = layouts.every
        let current = layouts.currentAny().flatMap { cur in list.firstIndex { $0 === cur } }
        let now = ProcessInfo.processInfo.systemUptime
        var again = cycle
        if let c = again, !(c.events == events && now - c.at < 5 && c.text.count <= 2000) { again = nil }
        cycle = nil
        if let c = again {
            // Select our previous result again (the caret is right after it) and replace it
            // only if it is still exactly there.
            for _ in 0..<c.text.count { postKey(123, flags: .maskShift) } // ⇧←
            copySelection(pb) { got in
                guard got == c.text, let from = list.firstIndex(where: { $0.id == c.layoutID }),
                      let r = Detector.cycleText(c.text, list: list, current: current, from: from) else {
                    self.postKey(124) // → drops the selection
                    Engine.restore(pb, saved)
                    return
                }
                self.paste(r.0, layout: list[r.1], pb: pb, saved: saved)
            }
            return
        }
        copySelection(pb) { got in
            guard let s = got, !s.isEmpty,
                  let r = Detector.cycleText(s, list: list, current: current, from: nil) else {
                Engine.restore(pb, saved)
                return
            }
            self.paste(r.0, layout: list[r.1], pb: pb, saved: saved)
        }
    }

    /// ⌘C, then the copied text (nil if nothing was copied). Copying also waits until the
    /// program has handled the keys sent before.
    private func copySelection(_ pb: NSPasteboard, then done: @escaping (String?) -> Void) {
        let before = pb.changeCount
        postKey(8, flags: .maskCommand) // ⌘C
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            done(pb.changeCount != before ? pb.string(forType: .string)?.replacingOccurrences(of: "\r\n", with: "\n") : nil)
        }
    }

    private func paste(_ out: String, layout: Layout, pb: NSPasteboard, saved: [[NSPasteboard.PasteboardType: Data]]) {
        pb.clearContents()
        pb.setString(out, forType: .string)
        postKey(9, flags: .maskCommand) // ⌘V
        layouts.select(layout)
        resetAll()
        cycle = (out, layout.id, events, ProcessInfo.processInfo.systemUptime)
        onConvert?()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { Engine.restore(pb, saved) }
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
