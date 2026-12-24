// SPDX-License-Identifier: GPL-3.0-or-later
import AppKit
import ServiceManagement
import SwiftUI
import UniformTypeIdentifiers

struct SettingsView: View {
    @ObservedObject var store: Store
    let layouts: Layouts
    let status: String
    @State var tab = 0

    var body: some View {
        TabView(selection: $tab) {
            GeneralTab(store: store, status: status)
                .tabItem { Label("Основные", systemImage: "gearshape") }.tag(0)
            SoundsTab(store: store)
                .tabItem { Label("Звуки", systemImage: "speaker.wave.2") }.tag(1)
            AppsTab(store: store, layouts: layouts)
                .tabItem { Label("Программы", systemImage: "square.grid.2x2") }.tag(2)
            WordsTab(store: store, layouts: layouts)
                .tabItem { Label("Слова", systemImage: "textformat.abc") }.tag(3)
        }
        .padding(16)
        .frame(width: 580, height: 520)
    }
}

// MARK: General

struct GeneralTab: View {
    @ObservedObject var store: Store
    let status: String
    @State private var login = SMAppService.mainApp.status == .enabled

    var body: some View {
        Form {
            Section {
                Text(status).font(.callout).foregroundStyle(.secondary)
            }
            Section("Автоматически") {
                Toggle("Переключать раскладку (ghbdtn → привет)", isOn: $store.enabled)
                Toggle("Менять во время набора (ghbd → прив…)", isOn: $store.midword)
                    .disabled(!store.enabled)
                    .padding(.leading, 20)
                Toggle("Исправлять опечатки (превет → привет)", isOn: $store.typos)
                Toggle("Ставить ё (еще → ещё)", isOn: $store.yo)
            }
            Section("Клавиши") {
                LabeledContent("⇧⇧", value: "отменить замену / перевести последнее слово")
                LabeledContent("⌥⇧", value: "перевести выделенное (ещё раз — следующая раскладка)")
            }
            Section("Обучение") {
                Text("⇧⇧ после замены — слово запоминается и больше не меняется. Стёрли замену и набрали слово заново — тоже запоминается. ⇧⇧ по слову без замены — в следующий раз оно переключится само.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            Section {
                Toggle("Проверять обновления (раз в день спрашивает GitHub номер версии)", isOn: $store.checkUpdates)
                Toggle("Запускать при входе в систему", isOn: Binding(
                    get: { login },
                    set: { on in
                        do {
                            if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
                        } catch {}
                        login = SMAppService.mainApp.status == .enabled
                    }))
            }
        }
        .formStyle(.grouped)
    }
}

// MARK: Sounds

struct SoundsTab: View {
    @ObservedObject var store: Store

    var body: some View {
        Form {
            soundRow("При переключении раскладки", $store.switchSound)
            soundRow("При исправлении опечатки или ё", $store.fixSound)
        }
        .formStyle(.grouped)
    }

    private func soundRow(_ title: String, _ value: Binding<String>) -> some View {
        HStack {
            Picker(title, selection: value) {
                Text("Без звука").tag("")
                ForEach(Store.sounds, id: \.id) { Text($0.title).tag($0.id) }
            }
            Button { store.play(value.wrappedValue) } label: { Image(systemName: "play.fill") }
                .disabled(value.wrappedValue.isEmpty)
                .help("Прослушать")
        }
    }
}

// MARK: Apps

struct AppsTab: View {
    @ObservedObject var store: Store
    let layouts: Layouts

    private var rows: [(id: String, name: String, url: URL?)] {
        store.apps.map { id in
            let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id)
            let name = url.map { FileManager.default.displayName(atPath: $0.path).replacingOccurrences(of: ".app", with: "") } ?? id
            return (id, name, url)
        }.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Программы, где Raskladka работает иначе. Язык включается, когда вы переходите в программу: например, в терминале всегда английский.")
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            List {
                ForEach(rows, id: \.id) { row in
                    HStack {
                        if let url = row.url {
                            Image(nsImage: NSWorkspace.shared.icon(forFile: url.path))
                                .resizable().frame(width: 20, height: 20)
                        }
                        Text(row.name).lineLimit(1)
                        Spacer()
                        Picker("", selection: Binding(
                            get: { store.mode(row.id) },
                            set: { store.setMode(row.id, $0) })) {
                            ForEach(AppMode.allCases, id: \.self) { Text($0.title).tag($0) }
                        }
                        .labelsHidden().frame(width: 160)
                        .help("Что Raskladka делает в этой программе")
                        Picker("", selection: Binding(
                            get: { store.appLangs[row.id] },
                            set: { store.appLangs[row.id] = $0 })) {
                            ForEach(AppLang.choices(layouts, set: store.appLangs[row.id]), id: \.self) {
                                Text($0 == nil ? "Язык: любой" : AppLang.title($0)).tag($0)
                            }
                        }
                        .labelsHidden().frame(width: 130)
                        .help("Язык, который включается при переходе в эту программу")
                        Button { store.removeApp(row.id) } label: { Image(systemName: "minus.circle") }
                            .buttonStyle(.borderless).help("Убрать из списка")
                    }
                }
            }
            HStack {
                Button("Добавить программу…", action: addApp)
                Spacer()
            }
        }
    }

    private func addApp() {
        let panel = NSOpenPanel()
        panel.directoryURL = URL(fileURLWithPath: "/Applications")
        panel.allowedContentTypes = [.application]
        panel.allowsMultipleSelection = true
        guard panel.runModal() == .OK else { return }
        for url in panel.urls {
            if let id = Bundle(url: url)?.bundleIdentifier { store.setMode(id, .off) }
        }
    }
}

// MARK: Words

struct WordsTab: View {
    @ObservedObject var store: Store
    let layouts: Layouts
    @State private var newWord = ""
    @State private var newKind = Kind.never

    enum Kind: String, CaseIterable {
        case never, always, noFix, noYo
        var title: String {
            switch self {
            case .never: return "Не переключать"
            case .always: return "Всегда переключать"
            case .noFix: return "Не исправлять опечатку"
            case .noYo: return "Не ставить ё"
            }
        }
    }

    struct Entry: Identifiable { let id: String; let word: String; let detail: String; let kind: Kind }

    private var entries: [Entry] {
        var out: [Entry] = []
        for k in store.never { out.append(entry(k, always: false)) }
        for k in store.always { out.append(entry(k, always: true)) }
        return out.sorted { $0.word < $1.word }
    }

    private func entry(_ key: String, always: Bool) -> Entry {
        let parts = key.split(separator: ":", maxSplits: 1).map(String.init)
        let prefix = parts.first ?? "", word = parts.count > 1 ? parts[1] : key
        switch prefix {
        case "fix": return Entry(id: "n" + key, word: word, detail: "не исправлять опечатку", kind: .noFix)
        case "yo": return Entry(id: "n" + key, word: word, detail: "не ставить ё", kind: .noYo)
        default:
            // "en", or "en>de" with the language to convert to.
            let codes = prefix.split(separator: ">", maxSplits: 1).map(String.init)
            var conv = ""
            if let from = layouts.find(codes.first ?? "en") {
                let to = codes.count > 1 ? layouts.find(codes[1]) : Detector.plainTarget(from, layouts)
                if let to, let st = from.strokes(for: word) { conv = to.text(st) }
            }
            return Entry(id: (always ? "a" : "n") + key, word: word,
                         detail: always ? "всегда → \(conv)" : "не переключать (\(conv))",
                         kind: always ? .always : .never)
        }
    }

    private func key(for word: String, kind: Kind) -> String {
        let w = word.trimmingCharacters(in: .whitespaces).lowercased()
        switch kind {
        case .noFix: return "fix:" + w
        case .noYo: return "yo:" + w.replacingOccurrences(of: "ё", with: "е")
        default:
            let cyr = w.unicodeScalars.contains { Detector.inScript($0, "ru") }
            return (cyr ? "ru:" : "en:") + w
        }
    }

    private func remove(_ e: Entry) {
        let k = String(e.id.dropFirst())
        if e.kind == .always { store.always.remove(k) } else { store.never.remove(k) }
    }

    private func add() {
        let w = newWord.trimmingCharacters(in: .whitespaces)
        guard !w.isEmpty else { return }
        let k = key(for: w, kind: newKind)
        if newKind == .always { store.learnAlways(k) } else { store.learnNever(k) }
        newWord = ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Слова, которые Raskladka выучила или которые вы добавили. Слово пишется так, как оно набирается (например, ghbdtn).")
                .font(.callout).foregroundStyle(.secondary)
            List {
                ForEach(entries) { e in
                    HStack {
                        Text(e.word).font(.body.monospaced())
                        Text(e.detail).foregroundStyle(.secondary)
                        Spacer()
                        Button("Изменить") { newWord = e.word; newKind = e.kind; remove(e) }
                            .buttonStyle(.borderless)
                        Button { remove(e) } label: { Image(systemName: "minus.circle") }
                            .buttonStyle(.borderless).help("Удалить")
                    }
                }
            }
            HStack {
                TextField("слово", text: $newWord).frame(width: 160).onSubmit(add)
                Picker("", selection: $newKind) {
                    ForEach(Kind.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .labelsHidden().frame(width: 200)
                Button("Добавить", action: add).disabled(newWord.trimmingCharacters(in: .whitespaces).isEmpty)
                Spacer()
                Button("Очистить всё") { store.never = []; store.always = [] }
                    .disabled(entries.isEmpty)
            }
        }
    }
}
