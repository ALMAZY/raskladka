// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation

/// A fixed language per program: the Terminal always starts in English, say.
///
/// The layout is set once, when the program comes to the front. Switching by hand inside it
/// still works. Leaving for a program without a fixed language brings back the layout from
/// before, unless the user has switched meanwhile.
struct AppLang {
    /// The program in front, as last reported.
    private var app: String?
    /// While a program with a fixed language is in front: the layout ID before, and the
    /// language we set.
    private var set: (before: String, lang: String)?
    /// The settings have changed since the last `front`.
    private var stale = false

    /// Program `app` is in front and `current` is the active layout: the layout to switch to,
    /// if any. Repeated calls for the same program do nothing. `perDocument`: macOS itself
    /// keeps a layout per document, so nothing is brought back.
    mutating func front(_ store: Store, _ layouts: Layouts, app: String, current: Layout?, perDocument: Bool) -> Layout? {
        let same = self.app == app
        if same && !stale { return nil }
        self.app = app
        stale = false
        if let lang = store.appLangs[app], let want = layouts.find(lang) {
            // From one program with a fixed language to another: keep the first "before".
            set = (set?.before ?? current?.id).map { ($0, lang) }
            return current?.lang == lang ? nil : want
        }
        guard let s = set else { return nil }
        set = nil
        // `same`: the user has just removed the setting, the layout stays.
        guard !same, !perDocument, current?.lang == s.lang, current?.id != s.before else { return nil }
        return layouts.every.first { $0.id == s.before }
    }

    /// The settings have changed: the next `front` applies them to the program in front.
    mutating func refresh() { stale = true }

    /// System Settings → Keyboard → "Automatically switch to a document's input source".
    static var perDocument: Bool {
        let p = UserDefaults(suiteName: "com.apple.HIToolbox")?.dictionary(forKey: "AppleGlobalTextInputProperties")
        return (p?["TextInputGlobalPropertyPerContextInput"] as? NSNumber)?.boolValue ?? false
    }

    /// "Английский" for "en"; "Не менять" for nil.
    static func title(_ lang: String?) -> String {
        guard let lang else { return "Не менять" }
        let name = Locale(identifier: "ru").localizedString(forLanguageCode: lang) ?? lang
        return name.prefix(1).uppercased() + name.dropFirst()
    }

    /// The choices for a program: nil, the enabled languages, and the one already set if
    /// its layout is gone.
    static func choices(_ layouts: Layouts, set: String?) -> [String?] {
        var v: [String?] = [nil] + layouts.all.map { $0.lang }
        if !v.contains(set) { v.append(set) }
        return v
    }
}
