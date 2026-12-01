// SPDX-License-Identifier: GPL-3.0-or-later
// Raskladka — EN ↔ RU keyboard layout switcher for macOS.
import AppKit
import Carbon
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
        let layouts = Layouts()
        guard let en = layouts.en, let ru = layouts.ru else {
            print("FAIL: need both an English and a Russian layout enabled"); return 1
        }
        print("Layouts: \(en.id) / \(ru.id)")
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
        for (text, layout, expected) in cases {
            guard let strokes = layout.strokes(for: text), let other = layouts.other(layout) else {
                print("SKIP  \(text): not typeable in \(layout.lang)"); continue
            }
            check("\(text) [\(layout.lang)]", det.decide(strokes, from: layout, to: other), expected)
        }
        // Learning: a "never" word is left alone, an "always" word converts.
        store.learnNever(Detector.key("en", "ghbdtn"))
        check("learned never: ghbdtn", det.decide(en.strokes(for: "ghbdtn")!, from: en, to: ru), nil)
        store.learnAlways(Detector.key("en", "zzxx"))
        check("learned always: zzxx", det.decide(en.strokes(for: "zzxx")!, from: en, to: ru), "яячч")
        store.never = []; store.always = []

        // Selection conversion.
        for (text, expected) in [("ghbdtn vbh", "привет мир"), ("руддщ цщкдв", "hello world")] {
            check("selection \(text)", Detector.convertText(text, layouts: layouts)?.0, expected)
        }
        // Typos.
        for (text, lang, expected) in [("превет", "ru", "привет"), ("Превет,", "ru", "Привет,"), ("teh", "en", nil),
                                       ("recieve", "en", "receive"), ("привет", "ru", nil), ("Kipsala", "en", nil)] {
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
    var settingsWindow: NSWindow?

    func applicationDidFinishLaunching(_ note: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem.button?.font = NSFont.monospacedSystemFont(ofSize: 12, weight: .semibold)
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu

        yo.load(from: yoDictionaryURL())

        lastApp = NSWorkspace.shared.frontmostApplication
        engine.frontBundle = lastApp?.bundleIdentifier
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] n in
            guard let self, let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
            self.engine.frontBundle = app.bundleIdentifier
            self.engine.resetAll()
            if app.bundleIdentifier != Bundle.main.bundleIdentifier { self.lastApp = app }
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
    }

    var currentMode: AppMode { store.mode(lastApp?.bundleIdentifier) }

    func refreshTitle() {
        guard let button = statusItem.button else { return }
        let symbol = engine.running ? "keyboard" : "exclamationmark.triangle"
        let img = NSImage(systemSymbolName: symbol, accessibilityDescription: "Raskladka")
        img?.isTemplate = true
        button.image = img
        button.imagePosition = .imageLeading
        button.title = engine.running ? " " + (layouts.current()?.lang.uppercased() ?? "··") : ""
        button.appearsDisabled = engine.running && (!store.enabled || currentMode != .full)
    }

    var statusText: String {
        var lines: [String] = []
        lines.append(engine.running ? "Доступ: выдан." : "Доступ НЕ выдан: Настройки → Конфиденциальность и безопасность → Универсальный доступ → Raskladka.")
        if let en = layouts.en, let ru = layouts.ru {
            let short = { (l: Layout) in l.id.replacingOccurrences(of: "com.apple.keylayout.", with: "") }
            lines.append("Раскладки: \(short(en)) ↔ \(short(ru)). Словарь ё: \(yo.count) форм.")
        } else {
            lines.append("Раскладки: включите ABC и Russian в настройках клавиатуры.")
        }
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
            menu.addItem(disabled("Включите раскладки ABC и Russian"))
            menu.addItem(.separator())
        }

        let toggle = item("Автопереключение", #selector(toggleEnabled))
        toggle.state = store.enabled ? .on : .off
        menu.addItem(toggle)
        let typos = item("Исправлять опечатки", #selector(toggleTypos))
        typos.state = store.typos ? .on : .off
        menu.addItem(typos)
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
        }

        menu.addItem(.separator())
        menu.addItem(disabled("⇧⇧  отменить / перевести последнее слово"))
        menu.addItem(disabled("⌥⇧  перевести выделенный текст"))
        menu.addItem(.separator())
        menu.addItem(item("Настройки…", #selector(openSettings), key: ","))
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
    @objc func toggleTypos() { store.typos.toggle() }
    @objc func toggleYo() { store.yo.toggle() }

    @objc func setCurrentAppMode(_ sender: NSMenuItem) {
        guard let bid = lastApp?.bundleIdentifier, let raw = sender.representedObject as? String,
              let m = AppMode(rawValue: raw) else { return }
        store.setMode(bid, m == .full ? nil : m)
        engine.resetAll(); refreshTitle()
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
    store.learnNever("en:lf"); store.learnAlways("en:pf"); store.learnNever("yo:все")
    // Each tab is drawn on its own: the system tab bar does not render off-screen.
    let status = "Доступ: выдан.\nРаскладки: ABC ↔ Russian."
    let tabs: [(String, AnyView)] = [
        ("general", AnyView(GeneralTab(store: store, status: status))),
        ("sounds", AnyView(SoundsTab(store: store))),
        ("apps", AnyView(AppsTab(store: store))),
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
