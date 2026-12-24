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
    /// Change a word while it is typed, from its first letters.
    @Published var midword: Bool { didSet { d.set(midword, forKey: "midword") } }
    @Published var typos: Bool { didSet { d.set(typos, forKey: "typos") } }
    @Published var yo: Bool { didSet { d.set(yo, forKey: "yo") } }
    /// Built-in sound ids (`Store.sounds`); "" = silent.
    @Published var switchSound: String { didSet { d.set(switchSound, forKey: "switchSound") } }
    @Published var fixSound: String { didSet { d.set(fixSound, forKey: "fixSound") } }
    /// bundle id -> AppMode raw value. Apps not listed run in .full.
    @Published var appModes: [String: String] { didSet { d.set(appModes, forKey: "appModes") } }
    /// bundle id -> language code the program always starts in (see AppLang).
    @Published var appLangs: [String: String] { didSet { d.set(appLangs, forKey: "appLangs") } }
    /// Once a day ask GitHub whether a newer version is out.
    @Published var checkUpdates: Bool { didSet { d.set(checkUpdates, forKey: "checkUpdates") } }
    /// Learned keys. "en:ghbdtn" / "ru:руддщ" = layout words, "fix:превет" = typo fixes,
    /// "yo:еще" = ё fixes. never = leave alone, always = always convert (layout words only).
    @Published var never: Set<String> { didSet { d.set(Array(never), forKey: "never") } }
    @Published var always: Set<String> { didSet { d.set(Array(always), forKey: "always") } }

    init(defaults: UserDefaults = .standard) {
        d = defaults
        enabled = d.object(forKey: "enabled") as? Bool ?? true
        midword = d.object(forKey: "midword") as? Bool ?? true
        typos = d.object(forKey: "typos") as? Bool ?? false
        yo = d.object(forKey: "yo") as? Bool ?? true
        // Older versions stored system sound names: those become the built-in defaults.
        switchSound = Store.builtin(d.string(forKey: "switchSound"), "click")
        fixSound = Store.builtin(d.string(forKey: "fixSound"), "drop")
        checkUpdates = d.object(forKey: "checkUpdates") as? Bool ?? true
        never = Set(d.stringArray(forKey: "never") ?? [])
        always = Set(d.stringArray(forKey: "always") ?? [])
        appLangs = d.dictionary(forKey: "appLangs") as? [String: String] ?? [:]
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

    /// Programs with a mode or a language of their own.
    var apps: Set<String> { Set(appModes.keys).union(appLangs.keys) }

    func removeApp(_ bundle: String) {
        appModes[bundle] = nil
        appLangs[bundle] = nil
    }

    func learnNever(_ key: String) { always.remove(key); never.insert(key) }
    func learnAlways(_ key: String) { never.remove(key); always.insert(key) }

    /// The built-in sounds (sounds/*.wav, made by cross/core/examples/make_sounds.rs): (id, title).
    static let sounds: [(id: String, title: String)] = [
        ("click", "Щелчок"), ("tick", "Тик"), ("drop", "Капля"),
        ("pop", "Пузырь"), ("soft", "Мягкий"), ("chime", "Колокольчик"),
    ]

    static func builtin(_ stored: String?, _ fallback: String) -> String {
        guard let stored else { return fallback }
        return stored.isEmpty || sounds.contains { $0.id == stored } ? stored : fallback
    }

    private var loaded: [String: NSSound] = [:]

    func play(_ name: String) {
        guard !name.isEmpty else { return }
        if loaded[name] == nil, let url = Bundle.main.url(forResource: name, withExtension: "wav") {
            loaded[name] = NSSound(contentsOf: url, byReference: false)
        }
        guard let s = loaded[name] else { return }
        s.stop()
        s.play()
    }
}

/// Splits "«слово»," into ("«", "слово", "»,").
func splitCore(_ s: String) -> (String, String, String) {
    let isLetter: (Character) -> Bool = { $0.isLetter }
    guard let first = s.firstIndex(where: isLetter), let last = s.lastIndex(where: isLetter) else { return (s, "", "") }
    return (String(s[..<first]), String(s[first...last]), String(s[s.index(after: last)...]))
}

/// Decides whether a finished word was typed in the wrong layout, or has a typo.
/// Works with every language the macOS spell checker has.
final class Detector {
    private let sc = NSSpellChecker.shared
    let store: Store
    /// Languages of the spell checker: "en", "en_GB", "ru", "de"...
    private let available: Set<String>

    /// Word beginnings of the bundled English and Russian dictionaries, for changes while
    /// typing. Loaded in the background (about a second); empty until then.
    private(set) var prefixes: [String: Prefixes] = [:]

    init(store: Store) {
        self.store = store
        available = Set(NSSpellChecker.shared.availableLanguages.map { Layouts.langCode($0) })
        _ = isWord("warmup", lang: "en")
        _ = isWord("прогрев", lang: "ru")
    }

    /// Loads the word beginnings: `wait` for the self-test, otherwise in the background.
    func loadPrefixes(wait: Bool = false) {
        let load = { () -> [String: Prefixes] in
            var p: [String: Prefixes] = [:]
            for lang in ["en", "ru"] { p[lang] = Prefixes.bundled(lang) }
            return p
        }
        if wait { prefixes = load(); return }
        DispatchQueue.global(qos: .utility).async {
            let p = load()
            DispatchQueue.main.async { self.prefixes = p }
        }
    }

    /// Can a word of `lang` begin with `p` (lower case)? `strict`: only if a form of a word
    /// does; otherwise also a stem followed by any ending. nil if there is no dictionary for
    /// `lang`: then it takes no part in changes while typing.
    func startsWord(_ p: String, _ lang: String, strict: Bool) -> Bool? {
        guard let px = prefixes[lang] else { return nil }
        return strict ? px.begins(p) : px.mayBegin(p)
    }

    /// True if the spell checker has `lang`. Without it a language takes no part in the
    /// automatic changes: its words are never checked, so they are never changed.
    func knows(_ lang: String) -> Bool { available.contains(lang) }

    static func key(_ lang: String, _ typed: String) -> String { lang + ":" + typed.lowercased() }

    private static func isLetter(_ u: Unicode.Scalar) -> Bool { CharacterSet.letters.contains(u) }

    static func inScript(_ u: Unicode.Scalar, _ lang: String) -> Bool {
        let v = u.value
        switch lang {
        case "en":
            return (0x41...0x5A).contains(v) || (0x61...0x7A).contains(v)
        case "ru", "uk", "be", "bg", "sr", "mk", "kk", "ky", "tg", "mn", "tt", "ba", "cv", "ce", "os":
            return (0x0400...0x052F).contains(v)
        case "el":
            return (0x0370...0x03FF).contains(v) || (0x1F00...0x1FFF).contains(v)
        case "hy":
            return (0x0530...0x058F).contains(v)
        case "ka":
            return (0x10A0...0x10FF).contains(v) || (0x1C90...0x1CBF).contains(v)
        case "he", "yi":
            return (0x0590...0x05FF).contains(v)
        case "ar", "fa", "ur", "ps", "ug", "sd":
            return (0x0600...0x06FF).contains(v)
        default: // Latin
            return isLetter(u) && ((0x41...0x5A).contains(v) || (0x61...0x7A).contains(v) || (0xC0...0x24F).contains(v))
        }
    }

    // The spell checker is a separate macOS service (AppleSpell). When it hangs, every
    // check waits for its timeout (0.5-1 s) and then says "no mistakes", and typing stalls,
    // because the checks run while a key is held back. Two slow checks in a row: restart the
    // service (macOS starts it again on the next check) and skip checks for a few seconds.
    // If it hangs again soon after, skip checks for five minutes: everything counts as a
    // word, nothing is changed, keys pass at once.
    private var slowChecks = 0
    private var spellPausedUntil: TimeInterval = 0
    private var lastRestart: TimeInterval = -3600
    /// True while the spell checker is not answering and automatic changes are paused.
    var spellPaused: Bool { ProcessInfo.processInfo.systemUptime < spellPausedUntil }
    /// True during the long pause (the restart did not help): shown in the menu.
    var spellStuck: Bool { spellPausedUntil - ProcessInfo.processInfo.systemUptime > 10 }

    private func spell(_ w: String, _ lang: String) -> Bool {
        if spellPaused { return true }
        let start = ProcessInfo.processInfo.systemUptime
        let ok = sc.checkSpelling(of: w, startingAt: 0, language: lang, wrap: false,
                                  inSpellDocumentWithTag: 0, wordCount: nil).location == NSNotFound
        let now = ProcessInfo.processInfo.systemUptime
        guard now - start > 0.7 else { // a hung check takes about 1 s, a cold start about 0.5 s
            slowChecks = 0
            return ok
        }
        slowChecks += 1
        if slowChecks >= 2 {
            slowChecks = 0
            if now - lastRestart > 600 {
                lastRestart = now
                spellPausedUntil = now + 3
                Detector.restartSpellService()
                if Engine.debug { Engine.log("spell checker not answering: restarted it") }
            } else {
                spellPausedUntil = now + 300
                slowChecks = 1 // after the pause one slow check is enough
                if Engine.debug { Engine.log("spell checker still not answering: changes paused for 5 min") }
            }
        }
        return true
    }

    /// Ends the user's AppleSpell process. It ignores a plain quit when it hangs, so it gets
    /// SIGKILL; macOS starts a new one as soon as any program checks spelling.
    static func restartSpellService() {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/pkill")
        p.arguments = ["-9", "-x", "-U", String(getuid()), "AppleSpell"]
        try? p.run()
    }

    /// Two-letter strings count as words only if they are listed here. Spell checkers
    /// accept many two-letter abbreviations ("кг", "ул", "hr", "cd"), and they collide with
    /// common abbreviations of the other language: "ок" would become "jr", "РК" "HR", "KZ" "ЛЯ".
    static let shortEN: Set<String> = [
        "am", "an", "as", "at", "be", "by", "do", "go", "he", "hi", "id", "if", "in", "is", "it", "jr", "me", "my",
        "no", "of", "oh", "ok", "on", "or", "so", "to", "up", "us", "vs", "we",
    ]
    static let shortRU: Set<String> = [
        "аж", "ай", "ах", "бы", "во", "вы", "да", "до", "ее", "её", "ей", "же", "за", "из", "им", "их", "ко", "ли",
        "мы", "на", "не", "ни", "но", "ну", "об", "ой", "ок", "он", "от", "ох", "по", "со", "та", "те", "то", "ту",
        "ты", "уж", "ух", "эй", "эх",
    ]
    /// Abbreviations whose other-layout reading is a rare word ("ceo" -> "сущ"): they stay.
    static let extraWords: Set<String> = ["afk", "ceo", "cfg"]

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
        if scalars.count == 2 {
            switch lang {
            case "en": return Detector.shortEN.contains(lower)
            case "ru": return Detector.shortRU.contains(lower)
            // No list for this language: a two-letter word stays where it was typed (the
            // spell checker decides), but nothing is ever changed into one.
            default: return !allowNames && spell(lower, lang)
            }
        }
        if Detector.extraWords.contains(lower) { return true }
        if spell(lower, lang) { return true }
        return allowNames && word != lower && word.count >= 5 && spell(word, lang)
    }

    /// The text typed with `strokes` in `to`, if it is a word there and looks different from
    /// what was typed in `from`. Tries the whole word, then peels trailing keys that are
    /// punctuation in `from` ("ghbdtn," -> "привет,").
    private func wordIn(_ strokes: [Stroke], from: Layout, to: Layout) -> String? {
        var cut = strokes.count
        while cut >= 2 {
            let alt = to.text(strokes[0..<cut])
            // Layouts that agree on these keys (English and German without y, z or
            // umlauts) would change nothing but the layout: leave those alone.
            if alt != from.text(strokes[0..<cut]), isWord(alt, lang: to.lang, allowNames: true) {
                return alt + from.text(strokes[cut...])
            }
            let last = from.char(strokes[cut - 1])
            if last.unicodeScalars.allSatisfy(Detector.isLetter) { break }
            cut -= 1
        }
        return nil
    }

    // MARK: Learned words

    /// "Always convert" key with the language to convert to: "en>de:ghbdtn".
    static func alwaysKey(_ from: String, _ typed: String, _ to: String) -> String {
        from + ">" + to + ":" + typed.lowercased()
    }

    /// Where a key without a target ("en:ghbdtn", as all keys were with two languages) goes:
    /// English and Russian to each other, other languages to the next layout.
    static func plainTarget(_ from: Layout, _ layouts: Layouts) -> Layout? {
        let others = layouts.others(from)
        let pair: String? = from.lang == "en" ? "ru" : from.lang == "ru" ? "en" : nil
        return others.first { $0.lang == pair } ?? others.first
    }

    /// The key to learn "always convert `typed` from `from` to `to`": the plain key when that
    /// is where a plain key goes anyway (so English and Russian keep the old format).
    static func learnAlwaysKey(_ from: Layout, _ typed: String, _ to: Layout, _ layouts: Layouts) -> String {
        plainTarget(from, layouts) === to ? key(from.lang, typed) : alwaysKey(from.lang, typed, to.lang)
    }

    /// The layout a learned "always convert" word goes to, if it is learned.
    func alwaysTarget(_ from: Layout, _ typed: String, _ layouts: Layouts) -> Layout? {
        if let to = layouts.others(from).first(where: { store.always.contains(Detector.alwaysKey(from.lang, typed, $0.lang)) }) {
            return to
        }
        return store.always.contains(Detector.key(from.lang, typed)) ? Detector.plainTarget(from, layouts) : nil
    }

    // MARK: Decisions

    /// Returns the replacement text and its layout if the word should be converted, nil to
    /// leave it alone. The other layouts are tried in the system's order; only languages
    /// the spell checker has take part.
    func decide(_ strokes: [Stroke], from: Layout, layouts: Layouts) -> (String, Layout)? {
        let typed = from.text(strokes)
        if store.never.contains(Detector.key(from.lang, typed)) { return nil }
        if let to = alwaysTarget(from, typed, layouts) { return (to.text(strokes), to) }
        guard strokes.count >= 2, knows(from.lang) else { return nil }
        if typed.unicodeScalars.contains(where: { CharacterSet.decimalDigits.contains($0) }) { return nil }
        if isWord(typed, lang: from.lang) { return nil }
        for to in layouts.others(from) where knows(to.lang) {
            if let t = wordIn(strokes, from: from, to: to) { return (t, to) }
        }
        return nil
    }

    /// Changes while typing look at the first `midMin`...`midMax` letters of a word.
    static let midMin = 4
    static let midMax = 6

    /// Learned key "do not change these first letters while typing": "mid:en:ghbd".
    static func midKey(_ lang: String, _ typed: String) -> String { "mid:" + lang + ":" + typed.lowercased() }

    /// While a word is typed: if its first letters cannot begin a word in `from` but begin one
    /// in another layout's language, it is being typed in the wrong layout. Returns those
    /// letters retyped for that layout, and the layout. Only English and Russian take part.
    func midword(_ strokes: [Stroke], from: Layout, layouts: Layouts) -> (String, Layout)? {
        guard (Detector.midMin...Detector.midMax).contains(strokes.count) else { return nil }
        let typed = from.text(strokes)
        let lower = typed.lowercased()
        // A word starts with a letter; a quote or bracket first may just be punctuation.
        guard let first = typed.unicodeScalars.first, Detector.isLetter(first), Detector.inScript(first, from.lang) else { return nil }
        // Capitals only: an abbreviation ("DSV", "НДС"), checked after the space instead.
        if typed.unicodeScalars.filter(Detector.isLetter).allSatisfy({ CharacterSet.uppercaseLetters.contains($0) }) { return nil }
        // Learned: these first letters stay, or a word starting with them stays.
        let chars = Array(lower)
        if chars.count >= Detector.midMin,
           (Detector.midMin...chars.count).contains(where: { store.never.contains(Detector.midKey(from.lang, String(chars[0..<$0]))) }) {
            return nil
        }
        let own = from.lang + ":"
        if store.never.contains(where: { $0.hasPrefix(own) && $0.dropFirst(own.count).hasPrefix(lower) }) { return nil }
        // Letters (and an apostrophe) only: then ask whether a word can begin like this. Another
        // key (a bracket, a comma) inside a word cannot be the current language.
        let wordLike = typed.unicodeScalars.allSatisfy {
            (Detector.isLetter($0) && Detector.inScript($0, from.lang)) || "'’".unicodeScalars.contains($0)
        }
        if wordLike {
            if startsWord(lower, from.lang, strict: false) != false || isWord(typed, lang: from.lang) { return nil }
        } else if prefixes[from.lang] == nil {
            return nil
        }
        for to in layouts.others(from) {
            let alt = to.text(strokes)
            if alt != typed,
               alt.unicodeScalars.allSatisfy({ Detector.isLetter($0) && Detector.inScript($0, to.lang) }),
               startsWord(alt.lowercased(), to.lang, strict: true) == true {
                return (alt, to)
            }
        }
        return nil
    }

    /// Where ⇧⇧ sends a word: the first other layout in which it is a word, else the next layout.
    func pickTarget(_ strokes: [Stroke], from: Layout, layouts: Layouts) -> Layout? {
        let others = layouts.others(from)
        return others.first { knows($0.lang) && wordIn(strokes, from: from, to: $0) != nil } ?? others.first
    }

    /// Typo fix by the macOS autocorrection ("превет" -> "привет"), nil if none.
    func typoFix(_ text: String, lang: String) -> String? {
        let (pre, core, post) = splitCore(text)
        guard core.count >= 4, core.count <= 30, knows(lang),
              core.unicodeScalars.allSatisfy({ Detector.inScript($0, lang) }),
              !store.never.contains("fix:" + core.lowercased()),
              !isWord(core, lang: lang, allowNames: true), !spellPaused else { return nil }
        let ns = core as NSString
        guard let c = sc.correction(forWordRange: NSRange(location: 0, length: ns.length), in: core,
                                    language: lang, inSpellDocumentWithTag: 0),
              c != core, !c.contains(" "), abs(c.count - core.count) <= 2 else { return nil }
        return pre + c + post
    }

    // MARK: Selection hotkey

    /// `s` retyped with the same keys in `dst`. Whitespace, characters `src` lacks and keys
    /// `dst` lacks stay as they are.
    static func retype(_ s: String, from src: Layout, to dst: Layout) -> String {
        var out = ""
        for c in s {
            if !c.isWhitespace, let st = src.reverse[c] {
                let t = dst.char(st)
                out += t.isEmpty ? String(c) : t
            } else {
                out.append(c)
            }
        }
        return out
    }

    /// The selection hotkey with any number of layouts: `s` rewritten for the next layout of
    /// `list` (the enabled layouts, in the system's order), so pressing the hotkey again cycles.
    /// `from` is the layout `s` is in when it is known (our own previous result). Otherwise it is
    /// the layout that types most of the letters of `s`, preferring `current`, then list order.
    /// Layouts that would leave the text unchanged are skipped. Returns the text and its index.
    static func cycleText(_ s: String, list: [Layout], current: Int?, from: Int?) -> (String, Int)? {
        let n = list.count
        guard n >= 2 else { return nil }
        var src: Int
        if let from, from < n {
            src = from
        } else {
            let letters = s.filter { $0.isLetter }
            let score = { (l: Layout) in letters.filter { l.reverse[$0] != nil }.count }
            let scores = list.map(score)
            guard let best = scores.max(), best > 0 else { return nil }
            if let current, current < n, scores[current] == best {
                src = current
            } else {
                src = scores.firstIndex(of: best)!
            }
        }
        for k in 1..<n {
            let i = (src + k) % n
            let out = retype(s, from: list[src], to: list[i])
            if out != s { return (out, i) }
        }
        return nil
    }
}
