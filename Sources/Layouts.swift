// SPDX-License-Identifier: GPL-3.0-or-later
import AppKit
import Carbon

/// One physical keystroke. Layout-independent: the same stroke gives
/// "g" in ABC and "п" in Russian.
struct Stroke: Hashable {
    let key: UInt16
    let shift: Bool
    let caps: Bool
}

func tisProp<T>(_ src: TISInputSource, _ key: CFString) -> T? {
    guard let p = TISGetInputSourceProperty(src, key) else { return nil }
    return Unmanaged<AnyObject>.fromOpaque(p).takeUnretainedValue() as? T
}

/// A keyboard layout with a precomputed keycode -> character table.
final class Layout {
    let source: TISInputSource
    let id: String
    let lang: String // language code: "en", "ru", "de"...
    private var table: [UInt16: (plain: String, shifted: String)] = [:]
    private(set) var reverse: [Character: Stroke] = [:]

    /// Printable keys on a Mac keyboard (letters, digits, punctuation, § key).
    /// Excludes return (36), tab (48), space (49).
    static let printableKeys: [UInt16] = (0...50).map { UInt16($0) }.filter { ![36, 48, 49].contains($0) }

    init?(source: TISInputSource, lang: String) {
        self.source = source
        self.lang = lang
        guard let id: String = tisProp(source, kTISPropertyInputSourceID),
              let ptr = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else { return nil }
        self.id = id
        let data = Unmanaged<CFData>.fromOpaque(ptr).takeUnretainedValue()
        guard let bytes = CFDataGetBytePtr(data) else { return nil }
        let layout = UnsafeRawPointer(bytes).assumingMemoryBound(to: UCKeyboardLayout.self)

        func translate(_ key: UInt16, shift: Bool) -> String {
            var dead: UInt32 = 0
            var chars = [UniChar](repeating: 0, count: 4)
            var len = 0
            let mods: UInt32 = shift ? UInt32(shiftKey >> 8) : 0
            let status = UCKeyTranslate(layout, key, UInt16(kUCKeyActionDown), mods,
                                        UInt32(LMGetKbdType()), OptionBits(kUCKeyTranslateNoDeadKeysBit),
                                        &dead, 4, &len, &chars)
            guard status == noErr, len > 0 else { return "" }
            let s = String(utf16CodeUnits: chars, count: len)
            // Drop control characters.
            if s.unicodeScalars.contains(where: { $0.value < 0x20 || $0.value == 0x7F }) { return "" }
            return s
        }

        for key in Layout.printableKeys {
            let plain = translate(key, shift: false)
            let shifted = translate(key, shift: true)
            if plain.isEmpty && shifted.isEmpty { continue }
            table[key] = (plain, shifted)
        }
        // Reverse map: prefer unshifted strokes.
        for shift in [false, true] {
            for key in Layout.printableKeys {
                guard let t = table[key] else { continue }
                let s = shift ? t.shifted : t.plain
                if s.count == 1, let c = s.first, reverse[c] == nil {
                    reverse[c] = Stroke(key: key, shift: shift, caps: false)
                }
            }
        }
    }

    func char(_ s: Stroke) -> String {
        guard let t = table[s.key] else { return "" }
        if s.shift { return t.shifted }
        return s.caps ? t.plain.uppercased() : t.plain
    }

    func text<C: Collection>(_ strokes: C) -> String where C.Element == Stroke {
        strokes.map { char($0) }.joined()
    }

    /// Keystrokes that would type `s` in this layout (nil if a character is not on the layout).
    func strokes(for s: String) -> [Stroke]? {
        var out: [Stroke] = []
        for c in s {
            guard let st = reverse[c] else { return nil }
            out.append(st)
        }
        return out
    }
}

/// Finds the enabled English and Russian layouts and switches between them.
final class Layouts {
    /// The first layout of each language: the automatic changes work between these.
    private(set) var all: [Layout] = []
    /// Every enabled layout: the selection hotkey cycles through these.
    private(set) var every: [Layout] = []
    /// Fixed layouts by input source ID (self-test), installed even if not enabled.
    private let ids: [String]?
    private var fixed = false

    init(ids: [String]? = nil) {
        self.ids = ids
        reload()
    }

    /// A fixed set of layouts (self-test).
    init(list: [Layout]) {
        ids = nil
        fixed = true
        for l in list where !all.contains(where: { $0.lang == l.lang }) { all.append(l) }
        every = list
    }

    /// "en" from "en", "en-GB" or "zh-Hans".
    static func langCode(_ language: String) -> String {
        String(language.prefix { $0 != "-" && $0 != "_" }).lowercased()
    }

    func reload() {
        if fixed { return }
        all = []; every = []
        let filter = [kTISPropertyInputSourceCategory as String: kTISCategoryKeyboardInputSource as String] as CFDictionary
        guard let list = TISCreateInputSourceList(filter, ids != nil)?.takeRetainedValue() as? [TISInputSource] else { return }
        var sources = list
        if let ids {
            sources = ids.compactMap { id in list.first { (tisProp($0, kTISPropertyInputSourceID) as String?) == id } }
        }
        for src in sources {
            guard (tisProp(src, kTISPropertyInputSourceType) as String?) == (kTISTypeKeyboardLayout as String),
                  ids != nil || (tisProp(src, kTISPropertyInputSourceIsSelectCapable) as Bool?) == true,
                  let langs: [String] = tisProp(src, kTISPropertyInputSourceLanguages),
                  let first = langs.first,
                  let layout = Layout(source: src, lang: Layouts.langCode(first)) else { continue }
            every.append(layout)
            if !all.contains(where: { $0.lang == layout.lang }) { all.append(layout) }
        }
    }

    func find(_ lang: String) -> Layout? { all.first { $0.lang == lang } }
    var en: Layout? { find("en") }
    var ru: Layout? { find("ru") }

    /// The automatic changes need two languages.
    var ready: Bool { all.count >= 2 }

    private func currentID() -> String? {
        guard let cur = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue() else { return nil }
        return tisProp(cur, kTISPropertyInputSourceID)
    }

    /// The current layout, if it is the one Raskladka uses for its language.
    func current() -> Layout? {
        guard let id = currentID() else { return nil }
        return all.first { $0.id == id }
    }

    /// The current layout among all enabled ones (selection hotkey, menu bar title).
    func currentAny() -> Layout? {
        guard let id = currentID() else { return nil }
        return every.first { $0.id == id }
    }

    /// The other languages' layouts in the system's order, starting after `l`.
    func others(_ l: Layout) -> [Layout] {
        let n = all.count
        let start = all.firstIndex { $0 === l }.map { $0 + 1 } ?? 0
        return (0..<n).map { all[(start + $0) % n] }.filter { $0.lang != l.lang }
    }

    func select(_ l: Layout) { TISSelectInputSource(l.source) }
}
