// SPDX-License-Identifier: GPL-3.0-or-later
// Raskladka — keyboard layout switcher for macOS: English, Russian and any language
// the spell checker has.
import AppKit
import Carbon
import Combine
import ServiceManagement
import SwiftUI

func yoDictionaryURL() -> URL? {
    if let u = Bundle.main.url(forResource: "yo-safe", withExtension: "txt") { return u }
    // Running the bare binary from the project (self-test before bundling).
    let local = URL(fileURLWithPath: "vendor/eyo/safe.txt")
    return FileManager.default.fileExists(atPath: local.path) ? local : nil
}

// MARK: Self-test (no permissions needed): ./Raskladka --selftest

enum SelfTest {
    static func run() -> Int32 {
        var layouts = Layouts()
        if layouts.en == nil || layouts.ru == nil {
            // A build machine has one layout enabled: take the installed ones.
            layouts = Layouts(ids: ["com.apple.keylayout.ABC", "com.apple.keylayout.US", "com.apple.keylayout.Russian"])
        }
        guard let en = layouts.en, let ru = layouts.ru else {
            print("FAIL: need both an English and a Russian layout"); return 1
        }
        print("Layouts: \(en.id) / \(ru.id)")
        // The cases below are about English and Russian only.
        let pair = Layouts(list: [en, ru])
        // Separate defaults domain so the test never touches the real learned words.
        let testDefaults = UserDefaults(suiteName: "local.raskladka.selftest")!
        testDefaults.removePersistentDomain(forName: "local.raskladka.selftest")
        let store = Store(defaults: testDefaults)
        let det = Detector(store: store)
        var failed = 0
        func check(_ label: String, _ got: String?, _ expected: String?) {
            let ok = got == expected
            if !ok { failed += 1 }
            print("\(ok ? "PASS" : "FAIL")  \(label) -> \(got ?? "—")  (expected \(expected ?? "—"))")
        }

        // Layout detection: (typed text, layout it was typed in, expected result or nil = leave alone)
        let cases: [(String, Layout, String?)] = [
            ("ghbdtn", en, "привет"), ("Ghbdtn", en, "Привет"), ("yt", en, "не"), ("rfr", en, "как"),
            ("lf", en, "да"), ("ghbdtn,", en, "привет,"), ("'nj", en, "это"), ("cgfcb,j", en, "спасибо"),
            ("руддщ", ru, "hello"), ("руддщю", ru, "hello."), ("Еру", ru, "The"), ("цщкдв", ru, "world"),
            ("hello", en, nil), ("ok", en, nil), ("привет", ru, nil), ("iPhone", en, nil),
            ("google.com", en, nil), ("abc123", en, nil), ("a", en, nil), ("dont", en, nil),
            ("Yt", en, "Не"), ("Kfndbz", en, "Латвия"), ("Hello", en, nil), ("Riga", en, nil),
            ("Привет", ru, nil), ("Ns", en, "Ты"), ("Rjulf", en, "Когда"),
        ]
        // Abbreviations typed in the right layout stay; short words in the wrong layout change.
        let short: [(String, Layout, String?)] = [
            ("ок", ru, nil), ("ОК", ru, nil), ("РК", ru, nil), ("РФ", ru, nil), ("тг", ru, nil), ("зп", ru, nil),
            ("KZ", en, nil), ("RU", en, nil), ("cd", en, nil), ("CEO", en, nil), ("cfg", en, nil), ("afk", en, nil),
            ("jr", en, nil), ("vs", en, nil), ("hr", en, nil),
            ("jy", en, "он"), ("yj", en, "но"), ("ещ", ru, "to"), ("шы", ru, "is"), ("щл", ru, "ok"),
        ]
        for (text, layout, expected) in cases + short {
            guard let strokes = layout.strokes(for: text) else {
                print("SKIP  \(text): not typeable in \(layout.lang)"); continue
            }
            check("\(text) [\(layout.lang)]", det.decide(strokes, from: layout, layouts: pair)?.0, expected)
        }
        // Changes while typing: first letters that give the word away (from the 4th), and
        // what is left for the space (real words, abbreviations, quotes, learned words).
        det.loadPrefixes(wait: true)
        let mid: [(String, Layout, String?)] = [
            ("ghbd", en, "прив"), ("Ghbd", en, "Прив"), ("cgfc", en, "спас"), ("ntrc", en, "текс"), ("ghb", en, nil),
            ("rjnjh", en, "котор"), ("cnjk", en, "стол"), ("цщкдв", ru, "world"), ("сщьз", ru, "comp"),
            ("hello", en, nil), ("world", en, nil), ("unhap", en, nil), ("cats", en, nil),
            ("привет", ru, nil), ("ручна", ru, nil), ("удалос", ru, nil), ("руддщ", ru, nil),
            ("DSVC", en, nil), ("НДСУ", ru, nil), ("'hel", en, nil),
        ]
        for (text, layout, expected) in mid {
            guard let strokes = layout.strokes(for: text) else {
                print("SKIP  \(text): not typeable in \(layout.lang)"); continue
            }
            check("while typing \(text) [\(layout.lang)]", det.midword(strokes, from: layout, layouts: pair)?.0, expected)
        }
        store.learnNever(Detector.midKey("en", "ghbd"))
        check("while typing, learned mid:en:ghbd", det.midword(en.strokes(for: "ghbd")!, from: en, layouts: pair)?.0, nil)
        store.never.remove(Detector.midKey("en", "ghbd"))
        store.learnNever(Detector.key("en", "ghbdtn"))
        check("while typing, learned en:ghbdtn", det.midword(en.strokes(for: "ghbd")!, from: en, layouts: pair)?.0, nil)
        store.never.remove(Detector.key("en", "ghbdtn"))
        for s in Store.sounds {
            let sound = Bundle.main.url(forResource: s.id, withExtension: "wav").flatMap { NSSound(contentsOf: $0, byReference: false) }
            check("sound \(s.id)", sound != nil ? "ok" : nil, "ok")
        }
        check("old sound name", Store.builtin("Tink", "click"), "click")
        check("no sound", Store.builtin("", "drop"), "")

        // Learning: a "never" word is left alone, an "always" word converts.
        store.learnNever(Detector.key("en", "ghbdtn"))
        check("learned never: ghbdtn", det.decide(en.strokes(for: "ghbdtn")!, from: en, layouts: pair)?.0, nil)
        store.learnAlways(Detector.key("en", "zzxx"))
        check("learned always: zzxx", det.decide(en.strokes(for: "zzxx")!, from: en, layouts: pair)?.0, "яячч")
        store.never = []; store.always = []

        // Selection conversion, and the cycle back.
        for (text, expected) in [("ghbdtn vbh", "привет мир"), ("руддщ цщкдв", "hello world")] {
            check("selection \(text)", Detector.cycleText(text, list: [en, ru], current: nil, from: nil)?.0, expected)
        }
        check("selection again", Detector.cycleText("привет мир", list: [en, ru], current: nil, from: 1)?.0, "ghbdtn vbh")

        // A third language: German (installed with macOS, spell checker built in).
        let three = Layouts(ids: [en.id, ru.id, "com.apple.keylayout.German"])
        if let en3 = three.en, let ru3 = three.ru, let de = three.find("de"), det.knows("de") {
            let lang3: [(String, Layout, String?, String?)] = [
                ("jetyt", en3, "jetzt", "de"),  // German typed with the English layout: y and z swap
                ("оуене", ru3, "jetzt", "de"),  // German typed with the Russian layout
                ("ghbdtn", de, "привет", "ru"), // Russian typed with the German layout
                ("ghbdtn", en3, "привет", "ru"), // English -> Russian as before
                ("hallo", en3, nil, nil),        // the same letters in English and German: left alone
            ]
            for (text, layout, expected, lang) in lang3 {
                guard let strokes = layout.strokes(for: text) else { print("SKIP  \(text)"); continue }
                let r = det.decide(strokes, from: layout, layouts: three)
                check("\(text) [\(layout.lang)]", r.map { $0.0 + " [" + $0.1.lang + "]" },
                      expected.map { $0 + " [" + lang! + "]" })
            }
            let list = [en3, ru3, de]
            check("cycle en -> ru", Detector.cycleText("zeit", list: list, current: 0, from: nil)?.0, "яуше")
            check("cycle ru -> de", Detector.cycleText("яуше", list: list, current: nil, from: 1)?.0, "yeit")
            check("cycle de -> en", Detector.cycleText("yeit", list: list, current: nil, from: 2)?.0, "zeit")
            check("learn key en -> ru", Detector.learnAlwaysKey(en3, "zzxx", ru3, three), "en:zzxx")
            check("learn key en -> de", Detector.learnAlwaysKey(en3, "zzxx", de, three), "en>de:zzxx")
            store.learnAlways("en>de:zzxx")
            check("always en>de: zzxx", det.decide(en3.strokes(for: "zzxx")!, from: en3, layouts: three)?.0, "yyxx")
            store.never = []; store.always = []
        } else {
            print("SKIP  German: no German layout or spell checker here")
        }
        // Typos. They come from the macOS autocorrection; a build machine may have none for
        // Russian, so those cases are skipped there rather than failed.
        let ruAutocorrection = NSSpellChecker.shared.correction(
            forWordRange: NSRange(location: 0, length: ("превет" as NSString).length), in: "превет",
            language: "ru", inSpellDocumentWithTag: 0) != nil
        for (text, lang, expected) in [("превет", "ru", "привет"), ("Превет,", "ru", "Привет,"), ("teh", "en", nil),
                                       ("recieve", "en", "receive"), ("привет", "ru", nil), ("Kipsala", "en", nil)] {
            if lang == "ru", expected != nil, !ruAutocorrection {
                print("SKIP  typo \(text): no Russian autocorrection on this machine"); continue
            }
            check("typo \(text)", det.typoFix(text, lang: lang), expected)
        }
        // Ё.
        let yo = Yo(store: store)
        yo.load(from: yoDictionaryURL())
        print("Yo dictionary: \(yo.count) word forms")
        for (text, expected) in [("еще", "ещё"), ("Еще,", "Ещё,"), ("ЕЩЕ", "ЕЩЁ"), ("ее", "её"), ("елка", "ёлка"),
                                 ("темного", "тёмного"), ("все", nil), ("привет", nil), ("ещё", nil)] {
            check("yo \(text)", yo.apply(text), expected)
        }
        // Update check: which release the "latest" page led to, and whether it is newer.
        let tagPage = "https://github.com/ALMAZY/raskladka/releases/tag/"
        check("update: release page", Updates.release(from: tagPage + "v0.2.0")?.version, "0.2.0")
        check("update: trailing slash", Updates.release(from: tagPage + "v1.10.3/\n")?.version, "1.10.3")
        check("update: no release yet", Updates.release(from: "https://github.com/ALMAZY/raskladka/releases")?.version, nil)
        check("update: another repository", Updates.release(from: "https://github.com/other/raskladka/releases/tag/v9.0.0")?.version, nil)
        check("update: not https", Updates.release(from: "http://github.com/ALMAZY/raskladka/releases/tag/v9.0.0")?.version, nil)
        check("update: odd tag", Updates.release(from: tagPage + "v9.0.0%2F..")?.version, nil)
        check("update: not a version", Updates.release(from: tagPage + "nightly")?.version, nil)
        for (latest, current, newer) in [("0.2.0", "0.1.0", true), ("0.1.0", "0.1.0", false), ("0.1.0", "0.2.0", false),
                                         ("0.10.0", "0.9.1", true), ("1.0", "0.9.9", true), ("1.0", "1.0.0", false),
                                         ("x", "0.1.0", false), ("1.2.3.4", "0.1.0", false)] {
            check("update: \(latest) newer than \(current)", String(Updates.isNewer(latest, than: current)), String(newer))
        }

        // A fixed language per program.
        do {
            store.appLangs = ["term": "en", "notes": "ru"]
            func front(_ a: inout AppLang, _ app: String, _ current: Layout?, perDocument: Bool = false) -> String? {
                a.front(store, pair, app: app, current: current, perDocument: perDocument)?.lang
            }
            var a = AppLang()
            check("app language: no setting", front(&a, "chat", ru), nil)
            check("app language: into the terminal", front(&a, "term", ru), "en")
            check("app language: switched by hand inside", front(&a, "term", ru), nil)
            check("app language: hand switch stays outside", front(&a, "chat", ru), nil)
            check("app language: already right", front(&a, "term", en), nil)
            a = AppLang(); _ = front(&a, "term", ru)
            check("app language: to another fixed one", front(&a, "notes", en), "ru")
            check("app language: and back", front(&a, "term", ru), "en")
            check("app language: the one from before", front(&a, "chat", en), "ru")
            check("app language: only once", front(&a, "mail", en), nil)
            a = AppLang(); _ = front(&a, "term", ru, perDocument: true)
            check("app language: macOS keeps it per document", front(&a, "chat", en, perDocument: true), nil)
            a = AppLang(); _ = front(&a, "chat", en)
            store.appLangs["chat"] = "ru"; a.refresh()
            check("app language: set for the program in front", front(&a, "chat", en), "ru")
            store.appLangs["chat"] = nil; a.refresh()
            check("app language: removed for the program in front", front(&a, "chat", ru), nil)
            check("app language: saved", Store(defaults: testDefaults).appLangs["term"], "en")
            store.removeApp("term")
            check("app language: program removed", store.appLangs["term"], nil)
        }
        print(failed == 0 ? "ALL PASSED" : "\(failed) FAILED")
        return failed == 0 ? 0 : 1
    }
}

// MARK: Menu bar app

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let store = Store()
    let layouts = Layouts()
    lazy var detector = Detector(store: store)
    lazy var yo = Yo(store: store)
    lazy var engine = Engine(layouts: layouts, detector: detector, store: store, yo: yo)
    var statusItem: NSStatusItem!
    var retryTimer: Timer?
    var lastApp: NSRunningApplication?
    var appLang = AppLang()
    var langSub: AnyCancellable?
    var settingsWindow: NSWindow?
    /// A newer release, once a check found one.
    var update: Updates.Release?
    var updateTimer: Timer?

    func applicationDidFinishLaunching(_ note: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem.button?.font = NSFont.monospacedSystemFont(ofSize: 12, weight: .semibold)
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu

        yo.load(from: yoDictionaryURL())
        detector.loadPrefixes()

        lastApp = NSWorkspace.shared.frontmostApplication
        engine.frontBundle = lastApp?.bundleIdentifier
        applyAppLang(lastApp?.bundleIdentifier)
        langSub = store.$appLangs.dropFirst().receive(on: RunLoop.main).sink { [weak self] _ in
            self?.appLang.refresh()
            self?.applyAppLang(NSWorkspace.shared.frontmostApplication?.bundleIdentifier)
        }
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] n in
            guard let self, let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
            self.engine.frontBundle = app.bundleIdentifier
            self.engine.resetAll()
            if app.bundleIdentifier != Bundle.main.bundleIdentifier {
                self.lastApp = app
                self.applyAppLang(app.bundleIdentifier)
            }
            self.refreshTitle()
        }
        let dnc = DistributedNotificationCenter.default()
        dnc.addObserver(forName: NSNotification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
                        object: nil, queue: .main) { [weak self] _ in self?.refreshTitle() }
        dnc.addObserver(forName: NSNotification.Name(kTISNotifyEnabledKeyboardInputSourcesChanged as String),
                        object: nil, queue: .main) { [weak self] _ in
            self?.layouts.reload(); self?.engine.resetAll(); self?.refreshTitle()
        }
        engine.onConvert = { [weak self] in
            DispatchQueue.main.async { self?.refreshTitle() }
        }

        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        if !engine.start() {
            retryTimer = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] t in
                guard let self else { return }
                if self.engine.start() { t.invalidate(); self.refreshTitle() }
            }
        }
        refreshTitle()

        // Update checks: a minute after start, then once a day, while the setting is on.
        updateTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: false) { [weak self] _ in
            guard let self else { return }
            self.autoCheckUpdates()
            self.updateTimer = Timer.scheduledTimer(withTimeInterval: Updates.checkEvery, repeats: true) { [weak self] _ in
                self?.autoCheckUpdates()
            }
        }
    }

    func autoCheckUpdates() {
        guard store.checkUpdates else { return }
        Updates.check { [weak self] result in
            if case .success(let r) = result { self?.update = r }
        }
    }

    var currentMode: AppMode { store.mode(lastApp?.bundleIdentifier) }

    /// Sets the fixed language of the program in front, or brings back the layout from before.
    func applyAppLang(_ front: String?) {
        guard let front, front != Bundle.main.bundleIdentifier else { return }
        // With a layout per document macOS sets the document's own one right after the change
        // of program: look at the layout and set ours after that.
        let perDocument = AppLang.perDocument
        let apply = { [weak self] in
            guard let self, NSWorkspace.shared.frontmostApplication?.bundleIdentifier == front || !perDocument,
                  let l = self.appLang.front(self.store, self.layouts, app: front, current: self.layouts.currentAny(),
                                             perDocument: perDocument) else { return }
            if Engine.debug { Engine.log("app language: \(l.lang)") }
            self.layouts.select(l)
            self.engine.resetAll()
            self.refreshTitle()
        }
        if perDocument { DispatchQueue.main.asyncAfter(deadline: .now() + 0.2, execute: apply) } else { apply() }
    }

    func refreshTitle() {
        guard let button = statusItem.button else { return }
        let symbol = engine.running ? "keyboard" : "exclamationmark.triangle"
        let img = NSImage(systemSymbolName: symbol, accessibilityDescription: "Raskladka")
        img?.isTemplate = true
        button.image = img
        button.imagePosition = .imageLeading
        button.title = engine.running ? " " + (layouts.currentAny()?.lang.uppercased() ?? "··") : ""
        button.appearsDisabled = engine.running && (engine.paused || !store.enabled || currentMode != .full)
    }

    var statusText: String {
        var lines: [String] = []
        lines.append(engine.running ? "Доступ: выдан." : "Доступ НЕ выдан: Настройки → Конфиденциальность и безопасность → Универсальный доступ → Raskladka.")
        if layouts.ready {
            let short = { (l: Layout) in l.id.replacingOccurrences(of: "com.apple.keylayout.", with: "") }
            let names = layouts.all.map(short).joined(separator: ", ")
            let noDict = layouts.all.filter { !detector.knows($0.lang) }.map { $0.lang.uppercased() }
            let missing = noDict.isEmpty ? "" : " Без словаря: \(noDict.joined(separator: ", "))."
            lines.append("Раскладки: \(names).\(missing) Словарь ё: \(yo.count) форм.")
        } else {
            lines.append("Раскладки: включите хотя бы две в настройках клавиатуры.")
        }
        lines.append("Версия \(Updates.current)" + (update.map { ", доступна \($0.version)." } ?? "."))
        return lines.joined(separator: "\n")
    }

    // Opening the app again (Finder, Spotlight) opens the settings.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        openSettings()
        return false
    }

    // Build the menu fresh every time it opens.
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()

        if !engine.running {
            menu.addItem(item("Нужен доступ: Универсальный доступ…", #selector(openAccessibility)))
            menu.addItem(.separator())
        }
        if !layouts.ready {
            menu.addItem(disabled("Включите вторую раскладку"))
            menu.addItem(.separator())
        }
        if engine.paused {
            menu.addItem(disabled("На паузе: ничего не меняется"))
            menu.addItem(.separator())
        }
        if detector.spellStuck {
            menu.addItem(disabled("Проверка орфографии macOS зависла"))
            menu.addItem(disabled("Замены ждут, через 5 минут попробую снова"))
            menu.addItem(.separator())
        }

        let toggle = item("Автопереключение", #selector(toggleEnabled))
        toggle.state = store.enabled ? .on : .off
        menu.addItem(toggle)
        let typos = item("Исправлять опечатки", #selector(toggleTypos))
        typos.state = store.typos ? .on : .off
        menu.addItem(typos)
        let mid = item("Менять во время набора", #selector(toggleMidword))
        mid.state = store.midword ? .on : .off
        mid.isEnabled = store.enabled
        mid.indentationLevel = 1
        menu.addItem(mid)
        let yoItem = item("Ставить ё", #selector(toggleYo))
        yoItem.state = store.yo ? .on : .off
        menu.addItem(yoItem)

        if let app = lastApp, let bid = app.bundleIdentifier {
            menu.addItem(.separator())
            let name = app.localizedName ?? bid
            let sub = NSMenu()
            for m in AppMode.allCases {
                let i = item(m.title, #selector(setCurrentAppMode(_:)))
                i.representedObject = m.rawValue
                i.state = store.mode(bid) == m ? .on : .off
                sub.addItem(i)
            }
            let modeItem = NSMenuItem(title: "В «\(name)»: \(store.mode(bid).title)", action: nil, keyEquivalent: "")
            modeItem.submenu = sub
            menu.addItem(modeItem)

            let lang = store.appLangs[bid]
            let langs = NSMenu()
            for l in AppLang.choices(layouts, set: lang) {
                let i = item(AppLang.title(l), #selector(setCurrentAppLang(_:)))
                i.representedObject = l
                i.state = l == lang ? .on : .off
                langs.addItem(i)
            }
            let langItem = NSMenuItem(title: "Язык в «\(name)»: \(AppLang.title(lang).lowercased())", action: nil, keyEquivalent: "")
            langItem.submenu = langs
            menu.addItem(langItem)
        }

        menu.addItem(.separator())
        menu.addItem(disabled("⇧⇧  отменить / перевести последнее слово"))
        menu.addItem(disabled("⌥⇧  перевести выделенное (ещё раз: следующая раскладка)"))
        menu.addItem(.separator())
        if let r = update {
            menu.addItem(item("Доступна версия \(r.version): скачать…", #selector(openUpdatePage)))
        } else {
            menu.addItem(item("Проверить обновления", #selector(checkUpdatesNow)))
        }
        menu.addItem(item("Настройки…", #selector(openSettings), key: ","))
        menu.addItem(item(engine.paused ? "Продолжить" : "Пауза", #selector(togglePause)))
        menu.addItem(item("Выйти", #selector(quit), key: "q"))
    }

    private func item(_ title: String, _ action: Selector, key: String = "") -> NSMenuItem {
        let i = NSMenuItem(title: title, action: action, keyEquivalent: key)
        i.target = self
        return i
    }

    private func disabled(_ title: String) -> NSMenuItem {
        let i = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        i.isEnabled = false
        return i
    }

    @objc func toggleEnabled() { store.enabled.toggle(); engine.resetAll(); refreshTitle() }
    @objc func togglePause() { engine.setPaused(!engine.paused); refreshTitle() }
    @objc func toggleTypos() { store.typos.toggle() }
    @objc func toggleMidword() { store.midword.toggle(); engine.resetAll() }
    @objc func toggleYo() { store.yo.toggle() }

    @objc func setCurrentAppMode(_ sender: NSMenuItem) {
        guard let bid = lastApp?.bundleIdentifier, let raw = sender.representedObject as? String,
              let m = AppMode(rawValue: raw) else { return }
        store.setMode(bid, m == .full ? nil : m)
        engine.resetAll(); refreshTitle()
    }

    @objc func setCurrentAppLang(_ sender: NSMenuItem) {
        guard let bid = lastApp?.bundleIdentifier else { return }
        store.appLangs[bid] = sender.representedObject as? String
    }

    @objc func openSettings() {
        let root = SettingsView(store: store, layouts: layouts, status: statusText)
        if let w = settingsWindow {
            w.contentViewController = NSHostingController(rootView: root)
        } else {
            let w = NSWindow(contentViewController: NSHostingController(rootView: root))
            w.title = "Raskladka"
            w.styleMask = [.titled, .closable]
            w.isReleasedWhenClosed = false
            w.center()
            settingsWindow = w
        }
        NSApp.activate(ignoringOtherApps: true)
        settingsWindow?.makeKeyAndOrderFront(nil)
    }

    @objc func openAccessibility() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")!)
    }

    @objc func openUpdatePage() {
        NSWorkspace.shared.open(update?.page ?? Updates.latestPage)
    }

    /// "Проверить обновления" in the menu: asks now and says what it found.
    @objc func checkUpdatesNow() {
        Updates.check { [weak self] result in
            guard let self else { return }
            let alert = NSAlert()
            var found: Updates.Release?
            switch result {
            case .success(let r?):
                self.update = r
                found = r
                alert.messageText = "Доступна версия \(r.version)"
                alert.informativeText = "У вас \(Updates.current). На странице выпуска есть Raskladka-macos.dmg. После замены программы macOS попросит снова выдать ей Универсальный доступ."
                alert.addButton(withTitle: "Открыть страницу")
                alert.addButton(withTitle: "Позже")
            case .success(nil):
                alert.messageText = "У вас последняя версия: \(Updates.current)"
            case .failure(let e):
                alert.messageText = "Не удалось проверить обновления"
                alert.informativeText = e.localizedDescription
            }
            NSApp.activate(ignoringOtherApps: true)
            if alert.runModal() == .alertFirstButtonReturn, let r = found {
                NSWorkspace.shared.open(r.page)
            }
        }
    }

    @objc func quit() { NSApp.terminate(nil) }
}

if CommandLine.arguments.contains("--selftest") {
    exit(SelfTest.run())
}

// Developer aid: ./Raskladka --snapshot <dir> saves each settings tab as PNG (demo data).
if let i = CommandLine.arguments.firstIndex(of: "--snapshot"), i + 1 < CommandLine.arguments.count {
    let dir = CommandLine.arguments[i + 1]
    _ = NSApplication.shared
    // Separate demo settings, so the pictures never show the user's own words.
    let demo = UserDefaults(suiteName: "local.raskladka.snapshot")!
    demo.removePersistentDomain(forName: "local.raskladka.snapshot")
    let store = Store(defaults: demo), layouts = Layouts()
    store.appLangs = ["com.apple.Terminal": "en"]
    store.learnNever("en:lf"); store.learnAlways("en:pf"); store.learnNever("yo:все")
    // Each tab is drawn on its own: the system tab bar does not render off-screen.
    let status = "Доступ: выдан.\nРаскладки: ABC ↔ Russian."
    let tabs: [(String, AnyView)] = [
        ("general", AnyView(GeneralTab(store: store, status: status))),
        ("sounds", AnyView(SoundsTab(store: store))),
        ("apps", AnyView(AppsTab(store: store, layouts: layouts))),
        ("words", AnyView(WordsTab(store: store, layouts: layouts))),
    ]
    for (name, content) in tabs {
        let view = content.padding(16).frame(width: 580, height: 460)
        let w = NSWindow(contentViewController: NSHostingController(rootView: view))
        w.title = "Raskladka"
        w.setFrameOrigin(NSPoint(x: -5000, y: -5000))
        w.orderFront(nil)
        RunLoop.main.run(until: Date().addingTimeInterval(1.5))
        guard let v = w.contentView?.superview ?? w.contentView, let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { continue }
        v.cacheDisplay(in: v.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/settings-\(name).png"))
        w.close()
    }
    exit(0)
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
