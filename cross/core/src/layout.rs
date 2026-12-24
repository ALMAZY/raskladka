// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard layouts as tables "physical key -> character".
//!
//! Physical keys use Linux evdev key codes (`KEY_A` = 30, ...). These equal
//! PC scan codes (set 1) for the main block, so the Windows front-end passes
//! the scan code of a key and Linux passes the evdev code as it is.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Physical key codes the core cares about.
pub mod keys {
    pub const BACKSPACE: u16 = 14;
    pub const TAB: u16 = 15;
    pub const ENTER: u16 = 28;
    pub const SPACE: u16 = 57;
    pub const KP_ENTER: u16 = 96;
    pub const C: u16 = 46;
    pub const V: u16 = 47;
    pub const LEFT_SHIFT: u16 = 42;
    pub const RIGHT_SHIFT: u16 = 54;
    pub const LEFT_CTRL: u16 = 29;
    pub const RIGHT_CTRL: u16 = 97;
    pub const LEFT_ALT: u16 = 56;
    pub const RIGHT_ALT: u16 = 100;
    pub const LEFT_META: u16 = 125;
    pub const RIGHT_META: u16 = 126;
    pub const CAPS_LOCK: u16 = 58;

    /// Keys that end a word.
    pub fn is_boundary(k: u16) -> bool {
        matches!(k, SPACE | ENTER | KP_ENTER | TAB)
    }
}

/// One physical keystroke. The same stroke gives "g" in English and "п" in Russian.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stroke {
    pub key: u16,
    pub shift: bool,
    pub caps: bool,
}

impl Stroke {
    pub fn new(key: u16, shift: bool, caps: bool) -> Self {
        Stroke { key, shift, caps }
    }
}

/// A language, by its ISO 639 code ("en", "ru", "de"). English and Russian have built-in
/// dictionaries; any other language takes part when the system has a spell checker for it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Lang([u8; 3]);

/// Writing systems, for telling which letters belong to a language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
    Armenian,
    Georgian,
    Hebrew,
    Arabic,
}

#[allow(non_upper_case_globals)]
impl Lang {
    pub const En: Lang = Lang(*b"en\0");
    pub const Ru: Lang = Lang(*b"ru\0");

    /// From a code of two or three ASCII letters ("de", "kk"), any case; None otherwise.
    pub fn new(code: &str) -> Option<Lang> {
        let b = code.as_bytes();
        if !(2..=3).contains(&b.len()) || !b.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        let mut c = [0u8; 3];
        for (i, x) in b.iter().enumerate() {
            c[i] = x.to_ascii_lowercase();
        }
        Some(Lang(c))
    }

    pub fn code(&self) -> &str {
        let n = if self.0[2] == 0 { 2 } else { 3 };
        std::str::from_utf8(&self.0[..n]).unwrap_or("??")
    }

    /// The Russian name for the settings UI; the code for languages without one here.
    pub fn title(&self) -> String {
        let name = match self.code() {
            "en" => "Английский",
            "ru" => "Русский",
            "de" => "Немецкий",
            "fr" => "Французский",
            "es" => "Испанский",
            "it" => "Итальянский",
            "pt" => "Португальский",
            "pl" => "Польский",
            "uk" => "Украинский",
            "be" => "Белорусский",
            "bg" => "Болгарский",
            "sr" => "Сербский",
            "kk" => "Казахский",
            "lv" => "Латышский",
            "lt" => "Литовский",
            "et" => "Эстонский",
            "fi" => "Финский",
            "sv" => "Шведский",
            "el" => "Греческий",
            "he" => "Иврит",
            "ka" => "Грузинский",
            "hy" => "Армянский",
            "tr" => "Турецкий",
            code => return code.to_uppercase(),
        };
        name.to_string()
    }

    fn script(self) -> Script {
        match self.code() {
            "ru" | "uk" | "be" | "bg" | "sr" | "mk" | "kk" | "ky" | "tg" | "mn" | "tt" | "ba" | "cv" | "ce" | "os" => {
                Script::Cyrillic
            }
            "el" => Script::Greek,
            "hy" => Script::Armenian,
            "ka" => Script::Georgian,
            "he" | "yi" => Script::Hebrew,
            "ar" | "fa" | "ur" | "ps" | "ug" | "sd" => Script::Arabic,
            _ => Script::Latin,
        }
    }

    /// True if `c` is a letter of this language's alphabet.
    pub fn in_script(self, c: char) -> bool {
        if self == Lang::En {
            return c.is_ascii_alphabetic();
        }
        c.is_alphabetic()
            && match self.script() {
                Script::Latin => c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(&c),
                Script::Cyrillic => ('\u{0400}'..='\u{052F}').contains(&c),
                Script::Greek => ('\u{0370}'..='\u{03FF}').contains(&c) || ('\u{1F00}'..='\u{1FFF}').contains(&c),
                Script::Armenian => ('\u{0530}'..='\u{058F}').contains(&c),
                Script::Georgian => ('\u{10A0}'..='\u{10FF}').contains(&c) || ('\u{1C90}'..='\u{1CBF}').contains(&c),
                Script::Hebrew => ('\u{0590}'..='\u{05FF}').contains(&c),
                Script::Arabic => ('\u{0600}'..='\u{06FF}').contains(&c),
            }
    }
}

impl std::fmt::Debug for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl Serialize for Lang {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Lang::new(&s).ok_or_else(|| serde::de::Error::custom(format!("bad language code {s:?}")))
    }
}

/// US English (QWERTY): (key, plain, shifted).
pub const US: &[(u16, &str, &str)] = &[
    (41, "`", "~"), (2, "1", "!"), (3, "2", "@"), (4, "3", "#"), (5, "4", "$"), (6, "5", "%"),
    (7, "6", "^"), (8, "7", "&"), (9, "8", "*"), (10, "9", "("), (11, "0", ")"), (12, "-", "_"),
    (13, "=", "+"),
    (16, "q", "Q"), (17, "w", "W"), (18, "e", "E"), (19, "r", "R"), (20, "t", "T"), (21, "y", "Y"),
    (22, "u", "U"), (23, "i", "I"), (24, "o", "O"), (25, "p", "P"), (26, "[", "{"), (27, "]", "}"),
    (43, "\\", "|"),
    (30, "a", "A"), (31, "s", "S"), (32, "d", "D"), (33, "f", "F"), (34, "g", "G"), (35, "h", "H"),
    (36, "j", "J"), (37, "k", "K"), (38, "l", "L"), (39, ";", ":"), (40, "'", "\""),
    (44, "z", "Z"), (45, "x", "X"), (46, "c", "C"), (47, "v", "V"), (48, "b", "B"), (49, "n", "N"),
    (50, "m", "M"), (51, ",", "<"), (52, ".", ">"), (53, "/", "?"),
    (86, "\\", "|"),
];

/// Russian (ЙЦУКЕН, the standard Windows / XKB "ru" layout).
pub const RU: &[(u16, &str, &str)] = &[
    (41, "ё", "Ё"), (2, "1", "!"), (3, "2", "\""), (4, "3", "№"), (5, "4", ";"), (6, "5", "%"),
    (7, "6", ":"), (8, "7", "?"), (9, "8", "*"), (10, "9", "("), (11, "0", ")"), (12, "-", "_"),
    (13, "=", "+"),
    (16, "й", "Й"), (17, "ц", "Ц"), (18, "у", "У"), (19, "к", "К"), (20, "е", "Е"), (21, "н", "Н"),
    (22, "г", "Г"), (23, "ш", "Ш"), (24, "щ", "Щ"), (25, "з", "З"), (26, "х", "Х"), (27, "ъ", "Ъ"),
    (43, "\\", "/"),
    (30, "ф", "Ф"), (31, "ы", "Ы"), (32, "в", "В"), (33, "а", "А"), (34, "п", "П"), (35, "р", "Р"),
    (36, "о", "О"), (37, "л", "Л"), (38, "д", "Д"), (39, "ж", "Ж"), (40, "э", "Э"),
    (44, "я", "Я"), (45, "ч", "Ч"), (46, "с", "С"), (47, "м", "М"), (48, "и", "И"), (49, "т", "Т"),
    (50, "ь", "Ь"), (51, "б", "Б"), (52, "ю", "Ю"), (53, ".", ","),
    (86, "\\", "/"),
];

/// A keyboard layout with a key -> character table.
#[derive(Clone, Debug)]
pub struct Layout {
    pub lang: Lang,
    /// Platform id (Windows HKL as hex, GNOME source id, ...). Informational.
    pub id: String,
    table: HashMap<u16, (String, String)>,
    reverse: HashMap<char, Stroke>,
}

impl Layout {
    pub fn new(lang: Lang, id: impl Into<String>, entries: impl IntoIterator<Item = (u16, String, String)>) -> Self {
        let mut table = HashMap::new();
        let mut order = Vec::new();
        for (k, plain, shifted) in entries {
            let has_control = |s: &str| s.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7F);
            let plain = if has_control(&plain) { String::new() } else { plain };
            let shifted = if has_control(&shifted) { String::new() } else { shifted };
            if plain.is_empty() && shifted.is_empty() {
                continue;
            }
            if !table.contains_key(&k) {
                order.push(k);
            }
            table.insert(k, (plain, shifted));
        }
        order.sort_unstable();
        // Reverse map: prefer unshifted strokes, then lower key codes.
        let mut reverse = HashMap::new();
        for shift in [false, true] {
            for k in &order {
                let (p, s) = &table[k];
                let t = if shift { s } else { p };
                let mut it = t.chars();
                if let (Some(c), None) = (it.next(), it.next()) {
                    reverse.entry(c).or_insert(Stroke::new(*k, shift, false));
                }
            }
        }
        // Boundary keys are typeable in every layout.
        reverse.insert(' ', Stroke::new(keys::SPACE, false, false));
        reverse.insert('\n', Stroke::new(keys::ENTER, false, false));
        reverse.insert('\t', Stroke::new(keys::TAB, false, false));
        Layout { lang, id: id.into(), table, reverse }
    }

    fn from_static(lang: Lang, id: &str, t: &[(u16, &str, &str)]) -> Self {
        Layout::new(lang, id, t.iter().map(|(k, p, s)| (*k, p.to_string(), s.to_string())))
    }

    /// Built-in US English layout.
    pub fn us() -> Self {
        Layout::from_static(Lang::En, "us", US)
    }

    /// Built-in Russian ЙЦУКЕН layout.
    pub fn ru() -> Self {
        Layout::from_static(Lang::Ru, "ru", RU)
    }

    /// Number of letter keys; a sanity check for tables read from the OS.
    pub fn letter_count(&self) -> usize {
        self.table
            .values()
            .filter(|(p, _)| p.chars().count() == 1 && p.chars().all(|c| self.lang.in_script(c)))
            .count()
    }

    pub fn has_key(&self, key: u16) -> bool {
        self.table.contains_key(&key)
    }

    /// Character a stroke types. Caps Lock flips the case of letters (Windows / XKB behaviour).
    pub fn char(&self, s: Stroke) -> String {
        let Some((plain, shifted)) = self.table.get(&s.key) else { return String::new() };
        let is_letter = plain.chars().all(char::is_alphabetic) && !plain.is_empty();
        match (s.shift, s.caps && is_letter) {
            (true, false) => shifted.clone(),
            (true, true) => shifted.to_lowercase(),
            (false, true) => plain.to_uppercase(),
            (false, false) => plain.clone(),
        }
    }

    pub fn text<'a>(&self, strokes: impl IntoIterator<Item = &'a Stroke>) -> String {
        strokes.into_iter().map(|s| self.char(*s)).collect()
    }

    /// Keystrokes that type `s` in this layout (without Caps Lock), None if a character is missing.
    pub fn strokes_for(&self, s: &str) -> Option<Vec<Stroke>> {
        s.chars().map(|c| self.reverse.get(&c).copied()).collect()
    }

    /// The stroke that types `c`, if any.
    pub fn stroke_for(&self, c: char) -> Option<Stroke> {
        self.reverse.get(&c).copied()
    }
}

/// The layouts the user has enabled, one per language, in the user's order.
#[derive(Clone, Debug)]
pub struct Layouts {
    list: Vec<Layout>,
}

impl Layouts {
    /// Keeps the first layout of each language; None if fewer than two languages remain.
    pub fn new(layouts: impl IntoIterator<Item = Layout>) -> Option<Self> {
        let mut list: Vec<Layout> = Vec::new();
        for l in layouts {
            if !list.iter().any(|x| x.lang == l.lang) {
                list.push(l);
            }
        }
        (list.len() >= 2).then_some(Layouts { list })
    }

    /// Built-in US English and Russian.
    pub fn builtin() -> Self {
        Layouts { list: vec![Layout::us(), Layout::ru()] }
    }

    /// The layout of `l`. Panics if there is none: callers pass languages taken from this set.
    pub fn get(&self, l: Lang) -> &Layout {
        self.find(l).unwrap_or_else(|| panic!("no layout for {l}"))
    }

    pub fn find(&self, l: Lang) -> Option<&Layout> {
        self.list.iter().find(|x| x.lang == l)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Layout> {
        self.list.iter()
    }

    pub fn langs(&self) -> impl Iterator<Item = Lang> + '_ {
        self.list.iter().map(|l| l.lang)
    }

    /// The other languages in the user's order, starting after `from`.
    pub fn others(&self, from: Lang) -> Vec<Lang> {
        let n = self.list.len();
        let start = self.list.iter().position(|l| l.lang == from).map_or(0, |i| i + 1);
        (0..n).map(|k| self.list[(start + k) % n].lang).filter(|l| *l != from).collect()
    }
}
