// SPDX-License-Identifier: GPL-3.0-or-later
import AppKit
import Combine

/// What Raskladka does inside one program.
enum AppMode: String, CaseIterable {
    case full     // everything
    case manual   // only ⇧⇧ and ⌥⇧
    case off      // nothing

    var title: String {
        switch self {
        case .full: return "Всё"
        case .manual: return "Только ⇧⇧ и ⌥⇧"
        case .off: return "Выключено"
        }
    }
}

/// Settings and learned words, kept in UserDefaults.
final class Store: ObservableObject {
    private let d: UserDefaults

    static let defaultOff: [String] = [
        "com.apple.Terminal", "com.googlecode.iterm2", "com.mitchellh.ghostty", "dev.warp.Warp-Stable",
        "com.microsoft.VSCode", "com.apple.dt.Xcode", "com.todesktop.230313mzl4w4u92", // Cursor
        "com.jetbrains.intellij", "com.jetbrains.pycharm", "com.jetbrains.CLion",
    ]

    /// Automatic layout switching.
    @Published var enabled: Bool { didSet { d.set(enabled, forKey: "enabled") } }
    @Published var typos: Bool { didSet { d.set(typos, forKey: "typos") } }
    @Published var yo: Bool { didSet { d.set(yo, forKey: "yo") } }
    /// System sound names; "" = silent.
    @Published var switchSound: String { didSet { d.set(switchSound, forKey: "switchSound") } }
    @Published var fixSound: String { didSet { d.set(fixSound, forKey: "fixSound") } }
    /// bundle id -> AppMode raw value. Apps not listed run in .full.
    @Published var appModes: [String: String] { didSet { d.set(appModes, forKey: "appModes") } }
    /// Learned keys. "en:ghbdtn" / "ru:руддщ" = layout words, "fix:превет" = typo fixes,
    /// "yo:еще" = ё fixes. never = leave alone, always = always convert (layout words only).
    @Published var never: Set<String> { didSet { d.set(Array(never), forKey: "never") } }
    @Published var always: Set<String> { didSet { d.set(Array(always), forKey: "always") } }

    init(defaults: UserDefaults = .standard) {
        d = defaults
        enabled = d.object(forKey: "enabled") as? Bool ?? true
        typos = d.object(forKey: "typos") as? Bool ?? false
        yo = d.object(forKey: "yo") as? Bool ?? true
        switchSound = d.string(forKey: "switchSound") ?? "Tink"
        fixSound = d.string(forKey: "fixSound") ?? "Pop"
        never = Set(d.stringArray(forKey: "never") ?? [])
        always = Set(d.stringArray(forKey: "always") ?? [])
        if let m = d.dictionary(forKey: "appModes") as? [String: String] {
            appModes = m
        } else {
            // First run, or migrating from the old "excluded" list.
            let old = d.stringArray(forKey: "excluded") ?? Store.defaultOff
            appModes = Dictionary(uniqueKeysWithValues: old.map { ($0, AppMode.off.rawValue) })
        }
    }

    func mode(_ bundle: String?) -> AppMode {
        guard let bundle else { return .full }
        if bundle == Bundle.main.bundleIdentifier { return .off } // our own settings window
        return appModes[bundle].flatMap(AppMode.init) ?? .full
    }

    func setMode(_ bundle: String, _ mode: AppMode?) {
        appModes[bundle] = mode?.rawValue
    }

    func learnNever(_ key: String) { always.remove(key); never.insert(key) }
    func learnAlways(_ key: String) { never.remove(key); always.insert(key) }

    func play(_ name: String) {
        guard !name.isEmpty else { return }
        NSSound(named: NSSound.Name(name))?.play()
    }

    static var systemSounds: [String] {
        let files = (try? FileManager.default.contentsOfDirectory(atPath: "/System/Library/Sounds")) ?? []
        return files.map { ($0 as NSString).deletingPathExtension }.sorted()
    }
}

/// Splits "«слово»," into ("«", "слово", "»,").
func splitCore(_ s: String) -> (String, String, String) {
    let isLetter: (Character) -> Bool = { $0.isLetter }
    guard let first = s.firstIndex(where: isLetter), let last = s.lastIndex(where: isLetter) else { return (s, "", "") }
    return (String(s[..<first]), String(s[first...last]), String(s[s.index(after: last)...]))
}

/// Decides whether a finished word was typed in the wrong layout, or has a typo.
final class Detector {
    private let sc = NSSpellChecker.shared
    let store: Store

    init(store: Store) {
        self.store = store
        _ = isWord("warmup", lang: "en")
        _ = isWord("прогрев", lang: "ru")
    }

    static func key(_ lang: String, _ typed: String) -> String { lang + ":" + typed.lowercased() }

    private static func isLetter(_ u: Unicode.Scalar) -> Bool { CharacterSet.letters.contains(u) }

    static func inScript(_ u: Unicode.Scalar, _ lang: String) -> Bool {
        switch lang {
        case "ru": return (0x0400...0x04FF).contains(u.value)
        default: return (0x41...0x5A).contains(u.value) || (0x61...0x7A).contains(u.value)
        }
    }

    private func spell(_ w: String, _ lang: String) -> Bool {
        sc.checkSpelling(of: w, startingAt: 0, language: lang, wrap: false,
                         inSpellDocumentWithTag: 0, wordCount: nil).location == NSNotFound
    }

    /// True if `s` (with punctuation trimmed from both ends) is a real word in `lang`.
    /// Checked in lower case, because the spell checker accepts short capitalised
    /// strings ("Еру", "Yt") as possible names. `allowNames` also accepts a
    /// capitalised form of 5+ letters ("Латвия").
    func isWord(_ s: String, lang: String, allowNames: Bool = false) -> Bool {
        var scalars = Array(s.unicodeScalars)
        while let f = scalars.first, !Detector.isLetter(f) { scalars.removeFirst() }
        while let l = scalars.last, !Detector.isLetter(l) { scalars.removeLast() }
        guard scalars.count >= 2 else { return false }
        for u in scalars {
            if Detector.isLetter(u) {
                if !Detector.inScript(u, lang) { return false }
            } else if !"'’-".unicodeScalars.contains(u) {
                return false
            }
        }
        var core = String.UnicodeScalarView()
        core.append(contentsOf: scalars)
        let word = String(core)
        let lower = word.lowercased()
        if spell(lower, lang) { return true }
        return allowNames && word != lower && word.count >= 5 && spell(word, lang)
    }

    /// Returns the replacement text if the word should be converted, nil to leave it alone.
    func decide(_ strokes: [Stroke], from: Layout, to: Layout) -> String? {
        let typed = from.text(strokes)
        let key = Detector.key(from.lang, typed)
        if store.never.contains(key) { return nil }
        if store.always.contains(key) { return to.text(strokes) }
        guard strokes.count >= 2 else { return nil }
        if typed.unicodeScalars.contains(where: { CharacterSet.decimalDigits.contains($0) }) { return nil }
        if isWord(typed, lang: from.lang) { return nil }

        // Try the whole word, then peel trailing keys that are punctuation in the
        // current layout ("ghbdtn," -> "привет,").
        var cut = strokes.count
        while cut >= 2 {
            let alt = to.text(strokes[0..<cut])
            if isWord(alt, lang: to.lang, allowNames: true) {
                return alt + from.text(strokes[cut...])
            }
            let last = from.char(strokes[cut - 1])
            if last.unicodeScalars.allSatisfy(Detector.isLetter) { break }
            cut -= 1
        }
        return nil
    }

    /// Typo fix by the macOS autocorrection ("превет" -> "привет"), nil if none.
    func typoFix(_ text: String, lang: String) -> String? {
        let (pre, core, post) = splitCore(text)
        guard core.count >= 4, core.count <= 30,
              core.unicodeScalars.allSatisfy({ Detector.inScript($0, lang) }),
              !store.never.contains("fix:" + core.lowercased()),
              !isWord(core, lang: lang, allowNames: true) else { return nil }
        let ns = core as NSString
        guard let c = sc.correction(forWordRange: NSRange(location: 0, length: ns.length), in: core,
                                    language: lang, inSpellDocumentWithTag: 0),
              c != core, !c.contains(" "), abs(c.count - core.count) <= 2 else { return nil }
        return pre + c + post
    }

    /// Converts a selected text to the other layout. Direction follows the script
    /// that dominates the text. Returns the new text and the target layout.
    static func convertText(_ s: String, layouts: Layouts) -> (String, Layout)? {
        guard let en = layouts.en, let ru = layouts.ru else { return nil }
        var cyr = 0, lat = 0
        for u in s.unicodeScalars {
            if inScript(u, "ru") { cyr += 1 } else if inScript(u, "en") { lat += 1 }
        }
        guard cyr + lat > 0 else { return nil }
        let (src, dst) = cyr > lat ? (ru, en) : (en, ru)
        var out = ""
        for c in s {
            if let st = src.reverse[c] { out += dst.char(st) } else { out.append(c) }
        }
        return (out, dst)
    }
}
