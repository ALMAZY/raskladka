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
    let lang: String // "en" or "ru"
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
    private(set) var en: Layout?
    private(set) var ru: Layout?

    init() { reload() }

    func reload() {
        en = nil; ru = nil
        let filter = [kTISPropertyInputSourceCategory as String: kTISCategoryKeyboardInputSource as String] as CFDictionary
        guard let list = TISCreateInputSourceList(filter, false)?.takeRetainedValue() as? [TISInputSource] else { return }
        for src in list {
            guard (tisProp(src, kTISPropertyInputSourceType) as String?) == (kTISTypeKeyboardLayout as String),
                  (tisProp(src, kTISPropertyInputSourceIsSelectCapable) as Bool?) == true,
                  let langs: [String] = tisProp(src, kTISPropertyInputSourceLanguages),
                  let first = langs.first else { continue }
            if ru == nil, first.hasPrefix("ru") {
                ru = Layout(source: src, lang: "ru")
            } else if en == nil, first.hasPrefix("en") {
                en = Layout(source: src, lang: "en")
            }
        }
    }

    var ready: Bool { en != nil && ru != nil }

    func current() -> Layout? {
        guard let cur = TISCopyCurrentKeyboardInputSource()?.takeRetainedValue(),
              let id: String = tisProp(cur, kTISPropertyInputSourceID) else { return nil }
        if en?.id == id { return en }
        if ru?.id == id { return ru }
        return nil
    }

    func other(_ l: Layout) -> Layout? { l === en ? ru : en }

    func select(_ l: Layout) { TISSelectInputSource(l.source) }
}
