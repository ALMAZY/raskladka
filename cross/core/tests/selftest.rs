// SPDX-License-Identifier: GPL-3.0-or-later
//! The same cases as the macOS self-test (`SelfTest` in Sources/main.swift),
//! plus engine flows: ⇧⇧ undo, ⇧⇧ convert, learning by retyping, the selection hotkey.

use raskladka_core::detector::{convert_text, cycle_text, decide, learn_always_key, midword, pick_target, typo_fix, word_key, Spellers};
use raskladka_core::engine::{Action, Ctx, Engine, KeyPress, Mods, Sound};
use raskladka_core::layout::{keys, Lang, Layout, Layouts, US};
use raskladka_core::settings::{AppMode, SelectionHotkey, Settings};
use raskladka_core::{Hunspell, Speller, Yo};
use std::sync::{Arc, OnceLock};

#[allow(non_upper_case_globals)]
const En: Lang = Lang::En;
#[allow(non_upper_case_globals)]
const Ru: Lang = Lang::Ru;

fn speller() -> Arc<Hunspell> {
    static S: OnceLock<Arc<Hunspell>> = OnceLock::new();
    S.get_or_init(|| Arc::new(Hunspell::bundled())).clone()
}

fn yo() -> Arc<Yo> {
    static Y: OnceLock<Arc<Yo>> = OnceLock::new();
    Y.get_or_init(|| Arc::new(Yo::bundled())).clone()
}

fn layouts() -> Layouts {
    Layouts::builtin()
}

fn check(failed: &mut Vec<String>, label: &str, got: Option<String>, expected: Option<&str>) {
    let ok = got.as_deref() == expected;
    println!("{}  {label} -> {}  (expected {})", if ok { "PASS" } else { "FAIL" }, got.as_deref().unwrap_or("—"), expected.unwrap_or("—"));
    if !ok {
        failed.push(label.to_string());
    }
}

#[test]
fn layout_detection() {
    let sp = speller();
    let ls = layouts();
    let st = Settings::default();
    let cases: &[(&str, Lang, Option<&str>)] = &[
        ("ghbdtn", En, Some("привет")), ("Ghbdtn", En, Some("Привет")), ("yt", En, Some("не")), ("rfr", En, Some("как")),
        ("lf", En, Some("да")), ("ghbdtn,", En, Some("привет,")), ("'nj", En, Some("это")), ("cgfcb,j", En, Some("спасибо")),
        ("руддщ", Ru, Some("hello")), ("руддщю", Ru, Some("hello.")), ("Еру", Ru, Some("The")), ("цщкдв", Ru, Some("world")),
        ("hello", En, None), ("ok", En, None), ("привет", Ru, None), ("iPhone", En, None),
        ("google.com", En, None), ("abc123", En, None), ("a", En, None), ("dont", En, None),
        ("Yt", En, Some("Не")), ("Kfndbz", En, Some("Латвия")), ("Hello", En, None), ("Riga", En, None),
        ("Привет", Ru, None), ("Ns", En, Some("Ты")), ("Rjulf", En, Some("Когда")),
    ];
    let mut failed = vec![];
    for (text, lang, expected) in cases {
        let strokes = ls.get(*lang).strokes_for(text).unwrap_or_else(|| panic!("{text} not typeable"));
        check(&mut failed, &format!("{text} [{}]", lang.code()), decide(sp.as_ref(), &st, &ls, &strokes, *lang).map(|r| r.0), *expected);
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Abbreviations typed in the right layout stay; short words in the wrong layout still change.
#[test]
fn short_words_and_abbreviations() {
    let sp = speller();
    let ls = layouts();
    let st = Settings::default();
    let cases: &[(&str, Lang, Option<&str>)] = &[
        // Left alone: Hunspell knows "jr", "hr", "ha", "ля", "кг", "св", "сущ"...
        ("ок", Ru, None), ("ОК", Ru, None), ("Ок,", Ru, None), ("РК", Ru, None), ("РФ", Ru, None),
        ("тг", Ru, None), ("зп", Ru, None), ("спб", Ru, None), ("кг", Ru, None), ("см", Ru, None),
        ("KZ", En, None), ("RU", En, None), ("UK", En, None), ("cd", En, None), ("CEO", En, None),
        ("ceo", En, None), ("cfg", En, None), ("afk", En, None), ("hr", En, None), ("ok", En, None), ("vs", En, None), ("jr", En, None),
        ("Jr.", En, None),
        // Still changed: common short words in the wrong layout.
        ("lf", En, Some("да")), ("yt", En, Some("не")), ("jy", En, Some("он")), ("Ns", En, Some("Ты")),
        ("nj", En, Some("то")), ("pf", En, Some("за")), ("yj", En, Some("но")),
        ("ещ", Ru, Some("to")), ("шы", Ru, Some("is")), ("шт", Ru, Some("in")), ("щт", Ru, Some("on")),
        ("щл", Ru, Some("ok")), ("ьн", Ru, Some("my")),
    ];
    let mut failed = vec![];
    for (text, lang, expected) in cases {
        let strokes = ls.get(*lang).strokes_for(text).unwrap_or_else(|| panic!("{text} not typeable"));
        check(&mut failed, &format!("{text} [{}]", lang.code()), decide(sp.as_ref(), &st, &ls, &strokes, *lang).map(|r| r.0), *expected);
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn learned_words() {
    let sp = speller();
    let ls = layouts();
    let mut st = Settings::default();
    let mut failed = vec![];
    st.learn_never(&word_key(Lang::En, "ghbdtn"));
    let s = ls.get(Lang::En).strokes_for("ghbdtn").unwrap();
    check(&mut failed, "learned never: ghbdtn", decide(sp.as_ref(), &st, &ls, &s, Lang::En).map(|r| r.0), None);
    st.learn_always(&word_key(Lang::En, "zzxx"));
    let s = ls.get(Lang::En).strokes_for("zzxx").unwrap();
    check(&mut failed, "learned always: zzxx", decide(sp.as_ref(), &st, &ls, &s, Lang::En).map(|r| r.0), Some("яячч"));
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn selection_conversion() {
    let ls = layouts();
    let mut failed = vec![];
    for (text, expected) in [("ghbdtn vbh", "привет мир"), ("руддщ цщкдв", "hello world")] {
        check(&mut failed, &format!("selection {text}"), convert_text(text, &ls).map(|r| r.0), Some(expected));
    }
    assert_eq!(convert_text("ghbdtn", &ls).unwrap().1, Lang::Ru);
    assert_eq!(convert_text("123", &ls), None);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// A German-like table (y and z swapped, umlauts) and a Greek one, for the cycling hotkey.
fn test_layouts() -> Vec<Layout> {
    let de: Vec<(u16, String, String)> = US
        .iter()
        .map(|&(k, p, s)| match k {
            21 => (k, "z".into(), "Z".into()),
            44 => (k, "y".into(), "Y".into()),
            26 => (k, "ü".into(), "Ü".into()),
            39 => (k, "ö".into(), "Ö".into()),
            40 => (k, "ä".into(), "Ä".into()),
            _ => (k, p.into(), s.into()),
        })
        .collect();
    let greek_letters = [
        (17, "ς"), (18, "ε"), (19, "ρ"), (20, "τ"), (21, "υ"), (22, "θ"), (23, "ι"), (24, "ο"), (25, "π"),
        (30, "α"), (31, "σ"), (32, "δ"), (33, "φ"), (34, "γ"), (35, "η"), (36, "ξ"), (37, "κ"), (38, "λ"),
        (44, "ζ"), (45, "χ"), (46, "ψ"), (47, "ω"), (48, "β"), (49, "ν"), (50, "μ"),
    ];
    let el: Vec<(u16, String, String)> = greek_letters.iter().map(|&(k, c)| (k, c.to_string(), c.to_uppercase())).collect();
    let (de_lang, el_lang) = (Lang::new("de").unwrap(), Lang::new("el").unwrap());
    vec![Layout::us(), Layout::ru(), Layout::new(de_lang, "de", de), Layout::new(el_lang, "el", el)]
}

/// A tiny German "dictionary" standing in for the system spell checker.
struct GermanWords;

impl Speller for GermanWords {
    fn check(&self, word: &str, _: Lang) -> bool {
        ["zeit", "hallo", "zu", "über", "schön", "jetzt"].contains(&word.to_lowercase().as_str())
    }
    fn suggest(&self, _: &str, _: Lang) -> Vec<String> {
        Vec::new()
    }
    fn has(&self, lang: Lang) -> bool {
        lang.code() == "de"
    }
}

#[test]
fn many_languages() {
    let de = Lang::new("de").unwrap();
    let el = Lang::new("el").unwrap();
    assert_eq!(Lang::new("DE"), Some(de));
    assert_eq!(de.code(), "de");
    assert_eq!(Lang::new("x"), None);
    assert!(de.in_script('ä') && el.in_script('α') && Lang::new("kk").unwrap().in_script('қ'));
    assert!(!Lang::En.in_script('ä') && !de.in_script('я'));

    let t = test_layouts();
    let ls = Layouts::new([t[0].clone(), t[1].clone(), t[2].clone(), t[3].clone()]).unwrap();
    assert_eq!(ls.others(Lang::En), vec![Lang::Ru, de, el]);
    assert_eq!(ls.others(de), vec![el, Lang::En, Lang::Ru]);
    assert!(Layouts::new([Layout::us(), Layout::us()]).is_none(), "one language is not enough");

    let hunspell: Arc<dyn Speller> = speller();
    let sp = Spellers(vec![hunspell, Arc::new(GermanWords)]);
    assert!(sp.has(Lang::En) && sp.has(de) && !sp.has(el));
    let st = Settings::default();
    let mut failed = vec![];
    let cases: &[(&str, Lang, Option<(&str, Lang)>)] = &[
        // German typed with the English layout on: y and z swap places.
        ("yeit", Lang::En, Some(("zeit", de))),
        ("Yeit", Lang::En, Some(("Zeit", de))),
        // English and Russian work as before, Russian comes first in the list.
        ("ghbdtn", Lang::En, Some(("привет", Lang::Ru))),
        ("руддщ", Lang::Ru, Some(("hello", Lang::En))),
        // German typed with the Russian layout on.
        ("нуше", Lang::Ru, Some(("zeit", de))),
        // Russian typed with the German layout on.
        ("ghbdtn", de, Some(("привет", Lang::Ru))),
        // Same letters in English and German: nothing to change, no silent switch.
        ("hallo", Lang::En, None),
        // A two-letter German word stays; nothing becomes one ("yu" would be "zu").
        ("zu", de, None),
        ("yu", Lang::En, None),
        // Greek has no speller here: its words are left alone.
        ("γεια", el, None),
    ];
    for (text, lang, expected) in cases {
        let strokes = ls.get(*lang).strokes_for(text).unwrap_or_else(|| panic!("{text} not typeable"));
        let got = decide(&sp, &st, &ls, &strokes, *lang).map(|(t, l)| format!("{t} [{l}]"));
        let expected = expected.map(|(t, l)| format!("{t} [{l}]"));
        check(&mut failed, &format!("{text} [{lang}]"), got, expected.as_deref());
    }

    // ⇧⇧: to the layout where it is a word, else to the next one.
    let s = |w: &str| ls.get(Lang::En).strokes_for(w).unwrap();
    assert_eq!(pick_target(Some(&sp), &ls, &s("yeit"), Lang::En), Some(de));
    assert_eq!(pick_target(Some(&sp), &ls, &s("zzxx"), Lang::En), Some(Lang::Ru));
    assert_eq!(pick_target(None, &ls, &s("yeit"), Lang::En), Some(Lang::Ru));

    // Learned "always convert": English <-> Russian keep the old key format.
    assert_eq!(learn_always_key(&ls, Lang::En, "zzxx", Lang::Ru), "en:zzxx");
    assert_eq!(learn_always_key(&ls, Lang::En, "zzxx", de), "en>de:zzxx");
    let mut st = Settings::default();
    st.learn_always("en>de:zzxx");
    check(&mut failed, "always en>de: zzxx", decide(&sp, &st, &ls, &s("zzxx"), Lang::En).map(|r| r.0), Some("yyxx"));
    let words = raskladka_core::settings::word_entries(&st, &ls);
    assert_eq!((words[0].word.as_str(), words[0].detail.as_str()), ("zzxx", "всегда → yyxx"));
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn selection_cycle() {
    let mut failed = vec![];
    let two = vec![Layout::us(), Layout::ru()];
    let all = test_layouts();
    let mut c = |label: &str, got: Option<(String, usize)>, expected: Option<(&str, usize)>| {
        let got = got.map(|(t, i)| format!("{t} [{i}]"));
        let expected = expected.map(|(t, i)| format!("{t} [{i}]"));
        check(&mut failed, label, got, expected.as_deref());
    };
    // Two layouts: the same as before, and pressing again on our result goes back.
    c("two: ghbdtn vbh", cycle_text("ghbdtn vbh", &two, Some(0), None), Some(("привет мир", 1)));
    c("two: руддщ", cycle_text("руддщ", &two, Some(1), None), Some(("hello", 0)));
    c("two: again", cycle_text("привет мир", &two, None, Some(1)), Some(("ghbdtn vbh", 0)));
    c("two: digits only", cycle_text("123 ,.", &two, Some(0), None), None);
    // Four layouts: EN -> RU -> DE -> EL -> EN, skipping a layout that changes nothing.
    c("four: from en", cycle_text("zeit", &all, Some(0), None), Some(("яуше", 1)));
    c("four: ru -> de", cycle_text("яуше", &all, None, Some(1)), Some(("yeit", 2)));
    c("four: de -> el", cycle_text("yeit", &all, None, Some(2)), Some(("ζειτ", 3)));
    c("four: el -> en", cycle_text("ζειτ", &all, None, Some(3)), Some(("zeit", 0)));
    c("four: Greek source", cycle_text("γεια", &all, None, None), Some(("geia", 0)));
    // Latin text with no y, z or umlauts is the same in en and de: de is skipped.
    let en_de_ru = vec![Layout::us(), all[2].clone(), Layout::ru()];
    c("en, de, ru: de skipped", cycle_text("ghbdtn", &en_de_ru, Some(0), None), Some(("привет", 2)));
    // A tie between Latin layouts goes to the current one.
    c("four: tie, current de", cycle_text("zeit", &all, Some(2), None), Some(("υειτ", 3)));
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn update_check() {
    use raskladka_core::update::{is_newer, release_from_url, VERSION};
    assert!(is_newer("0.2.0", "0.1.0") && is_newer("1.0", "0.9.9") && is_newer("v0.1.1", "0.1.0"));
    assert!(!is_newer("0.1.0", "0.1.0") && !is_newer("0.1.0", "0.2.0") && !is_newer("garbage", "0.1.0"));
    assert!(!is_newer("0.10.0", "0.10.1") && is_newer("0.10.0", "0.9.0"));
    assert!(!VERSION.is_empty());
    let r = release_from_url("https://github.com/ALMAZY/raskladka/releases/tag/v0.2.0\n").unwrap();
    assert_eq!((r.version.as_str(), r.tag.as_str()), ("0.2.0", "v0.2.0"));
    assert_eq!(
        r.download_url("raskladka-windows-x86_64.exe"),
        "https://github.com/ALMAZY/raskladka/releases/download/v0.2.0/raskladka-windows-x86_64.exe"
    );
    // No release yet (GitHub shows the list), another repository, odd tags: nothing.
    assert_eq!(release_from_url("https://github.com/ALMAZY/raskladka/releases"), None);
    assert_eq!(release_from_url("https://github.com/someone/raskladka/releases/tag/v9.0.0"), None);
    assert_eq!(release_from_url("https://github.com/ALMAZY/raskladka/releases/tag/nightly"), None);
    assert_eq!(release_from_url("https://github.com/ALMAZY/raskladka/releases/tag/v1.0/../x"), None);
}

#[test]
fn typos() {
    let sp = speller();
    let st = Settings::default();
    let mut failed = vec![];
    for (text, lang, expected) in [
        ("превет", Ru, Some("привет")), ("Превет,", Ru, Some("Привет,")), ("teh", En, None),
        ("recieve", En, Some("receive")), ("привет", Ru, None), ("Kipsala", En, None),
    ] {
        check(&mut failed, &format!("typo {text}"), typo_fix(sp.as_ref(), &st, text, lang), expected);
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn yo_dictionary() {
    let yo = yo();
    let st = Settings::default();
    println!("Yo dictionary: {} word forms", yo.len());
    assert!(yo.len() > 100_000);
    let mut failed = vec![];
    for (text, expected) in [
        ("еще", Some("ещё")), ("Еще,", Some("Ещё,")), ("ЕЩЕ", Some("ЕЩЁ")), ("ее", Some("её")), ("елка", Some("ёлка")),
        ("темного", Some("тёмного")), ("все", None), ("привет", None), ("ещё", None),
    ] {
        check(&mut failed, &format!("yo {text}"), yo.apply(&st, text), expected);
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

// ---------- Engine flows ----------

struct Sim {
    e: Engine,
    lang: Lang,
    t: f64,
    mode: AppMode,
}

impl Sim {
    fn new(settings: Settings) -> Self {
        let sp: Arc<dyn Speller> = speller();
        Sim { e: Engine::new(Some(layouts()), Some(sp), yo(), settings), lang: Lang::En, t: 100.0, mode: AppMode::Full }
    }
    fn ctx(&self) -> Ctx {
        Ctx::new(Some(self.lang), self.mode, self.t)
    }
    /// Types `text` (as it would appear in the current layout); returns all actions.
    fn type_str(&mut self, text: &str) -> Vec<Action> {
        let ls = layouts();
        let mut out = vec![];
        for st in ls.get(self.lang).strokes_for(text).unwrap() {
            self.t += 0.1;
            let r = self.e.key_down(&self.ctx(), KeyPress { key: st.key, mods: Mods { shift: st.shift, ..Mods::default() }, caps: false });
            out.extend(self.apply(r.actions));
        }
        out
    }
    fn key(&mut self, key: u16) -> Vec<Action> {
        self.t += 0.1;
        let r = self.e.key_down(&self.ctx(), KeyPress { key, mods: Mods::default(), caps: false });
        self.apply(r.actions)
    }
    fn shift_tap(&mut self) -> Vec<Action> {
        self.t += 0.1;
        let a = self.e.modifiers(&self.ctx(), Mods { shift: true, ..Mods::default() });
        self.t += 0.05;
        let b = self.e.modifiers(&self.ctx(), Mods::default());
        let mut v = self.apply(a.actions);
        v.extend(self.apply(b.actions));
        v
    }
    fn chord_tap(&mut self, m: Mods) -> Vec<Action> {
        self.t += 0.1;
        let a = self.e.modifiers(&self.ctx(), Mods { shift: true, ..Mods::default() });
        let b = self.e.modifiers(&self.ctx(), m);
        self.t += 0.05;
        let c = self.e.modifiers(&self.ctx(), Mods::default());
        [a, b, c].into_iter().flat_map(|r| r.actions).collect()
    }
    /// Track layout switches like a front-end would.
    fn apply(&mut self, actions: Vec<Action>) -> Vec<Action> {
        for a in &actions {
            match a {
                Action::Replace { switch_to: Some(l), .. } | Action::Switch(l) => self.lang = *l,
                _ => {}
            }
        }
        actions
    }
}

/// Settings without changes while typing: the flows that end at the space.
fn classic() -> Settings {
    Settings { midword: false, ..Settings::default() }
}

fn replace(delete: usize, text: &str, text_layout: Lang, resend: Option<u16>, switch_to: Option<Lang>) -> Action {
    Action::Replace {
        delete,
        text: text.into(),
        text_layout,
        resend: resend.map(|k| KeyPress { key: k, mods: Mods::default(), caps: false }),
        switch_to,
        swallowed: None,
    }
}

/// A change while typing: like `replace`, plus the swallowed key's text in `from`.
fn mid(delete: usize, text: &str, to: Lang, from: Lang, key: &str) -> Action {
    match replace(delete, text, to, None, Some(to)) {
        Action::Replace { delete, text, text_layout, resend, switch_to, .. } => {
            Action::Replace { delete, text, text_layout, resend, switch_to, swallowed: Some((from, key.into())) }
        }
        _ => unreachable!(),
    }
}

#[test]
fn engine_converts_on_space_and_switches() {
    let mut s = Sim::new(classic());
    assert!(s.type_str("ghbdtn").is_empty());
    let a = s.key(keys::SPACE);
    assert_eq!(a, vec![replace(6, "привет", Lang::Ru, Some(keys::SPACE), Some(Lang::Ru)), Action::Sound(Sound::Switch)]);
    assert_eq!(s.lang, Lang::Ru);
    // A real word in the new layout is left alone.
    s.type_str("мир");
    assert!(s.key(keys::SPACE).is_empty());
}

#[test]
fn engine_double_shift_undo_learns_never() {
    let mut s = Sim::new(classic());
    s.type_str("ghbdtn");
    s.key(keys::SPACE);
    assert!(s.shift_tap().is_empty());
    let a = s.shift_tap();
    assert_eq!(a, vec![replace(7, "ghbdtn ", Lang::En, None, Some(Lang::En))]);
    assert!(s.e.settings.never.contains("en:ghbdtn"));
    assert!(s.e.dirty);
    // Next time it stays.
    s.type_str("ghbdtn");
    assert!(s.key(keys::SPACE).is_empty());
}

#[test]
fn engine_double_shift_converts_last_word_and_learns_always() {
    let mut s = Sim::new(classic());
    s.type_str("zzxx");
    assert!(s.key(keys::SPACE).is_empty());
    s.shift_tap();
    let a = s.shift_tap();
    assert_eq!(a, vec![replace(5, "яячч ", Lang::Ru, None, Some(Lang::Ru)), Action::Sound(Sound::Switch)]);
    assert!(s.e.settings.always.contains("en:zzxx"));
    // ⇧⇧ again undoes the manual change and forgets "always".
    s.shift_tap();
    let a = s.shift_tap();
    assert_eq!(a, vec![replace(5, "zzxx ", Lang::En, None, Some(Lang::En))]);
    assert!(!s.e.settings.always.contains("en:zzxx"));
    assert!(!s.e.settings.never.contains("en:zzxx"));
}

#[test]
fn engine_double_shift_mid_word() {
    let mut s = Sim::new(classic());
    s.type_str("ghb");
    s.shift_tap();
    let a = s.shift_tap();
    assert_eq!(a, vec![replace(3, "при", Lang::Ru, None, Some(Lang::Ru))]);
    // Keep typing in Russian; the word is complete and real.
    s.type_str("вет");
    assert!(s.key(keys::SPACE).is_empty());
}

#[test]
fn engine_double_shift_with_nothing_switches() {
    let mut s = Sim::new(classic());
    s.shift_tap();
    assert_eq!(s.shift_tap(), vec![Action::Switch(Lang::Ru)]);
    // Slow taps do nothing.
    s.shift_tap();
    s.t += 1.0;
    assert!(s.shift_tap().is_empty());
}

#[test]
fn engine_learns_by_erase_and_retype() {
    let mut s = Sim::new(classic());
    s.type_str("ghbdtn");
    s.key(keys::SPACE); // -> "привет ", layout RU
    for _ in 0..7 {
        s.key(keys::BACKSPACE);
    }
    s.lang = Lang::En; // the user switches back by hand
    s.type_str("ghbdtn");
    assert!(s.key(keys::SPACE).is_empty());
    assert!(s.e.settings.never.contains("en:ghbdtn"));
}

#[test]
fn engine_partial_erase_does_not_learn() {
    let mut s = Sim::new(classic());
    s.type_str("ghbdtn");
    s.key(keys::SPACE);
    for _ in 0..3 {
        s.key(keys::BACKSPACE);
    }
    s.lang = Lang::En;
    s.type_str("ghbdtn");
    s.key(keys::SPACE);
    assert!(!s.e.settings.never.contains("en:ghbdtn"));
}

#[test]
fn engine_yo_and_typos() {
    let mut s = Sim::new(Settings { typos: true, ..classic() });
    s.lang = Lang::Ru;
    s.type_str("еще");
    assert_eq!(s.key(keys::SPACE), vec![replace(3, "ещё", Lang::Ru, Some(keys::SPACE), None), Action::Sound(Sound::Fix)]);
    s.type_str("превет");
    assert_eq!(s.key(keys::ENTER), vec![replace(6, "привет", Lang::Ru, Some(keys::ENTER), None), Action::Sound(Sound::Fix)]);
    // Wrong layout + ё in one go: "ntvyjuj" -> "темного" -> "тёмного".
    s.lang = Lang::En;
    s.type_str("ntvyjuj");
    assert_eq!(s.key(keys::SPACE), vec![replace(7, "тёмного", Lang::Ru, Some(keys::SPACE), Some(Lang::Ru)), Action::Sound(Sound::Switch)]);
}

#[test]
fn engine_modes() {
    let mut s = Sim::new(classic());
    s.mode = AppMode::Manual;
    s.type_str("ghbdtn");
    assert!(s.key(keys::SPACE).is_empty(), "manual mode: no automatic change");
    s.shift_tap();
    assert_eq!(s.shift_tap()[0], replace(7, "привет ", Lang::Ru, None, Some(Lang::Ru)));
    s.mode = AppMode::Off;
    s.shift_tap();
    assert!(s.shift_tap().is_empty(), "off mode: nothing");
    s.mode = AppMode::Full;
    s.e.settings.enabled = false;
    s.lang = Lang::En;
    s.type_str("ghbdtn");
    assert!(s.key(keys::SPACE).is_empty(), "switching disabled");
}

#[test]
fn engine_selection_hotkey() {
    let mut s = Sim::new(Settings { selection_hotkey: SelectionHotkey::CtrlShift, ..Settings::default() });
    assert_eq!(s.chord_tap(Mods { shift: true, ctrl: true, ..Mods::default() }), vec![Action::ConvertSelection]);
    assert!(s.chord_tap(Mods { shift: true, alt: true, ..Mods::default() }).is_empty());
    s.e.settings.selection_hotkey = SelectionHotkey::AltShift;
    assert_eq!(s.chord_tap(Mods { shift: true, alt: true, ..Mods::default() }), vec![Action::ConvertSelection]);
    s.e.settings.selection_hotkey = SelectionHotkey::Off;
    assert!(s.chord_tap(Mods { shift: true, alt: true, ..Mods::default() }).is_empty());
}

#[test]
fn engine_shortcuts_and_digits_left_alone() {
    let mut s = Sim::new(classic());
    s.type_str("ghb");
    s.t += 0.1;
    let r = s.e.key_down(&s.ctx(), KeyPress { key: 46, mods: Mods { ctrl: true, ..Mods::default() }, caps: false });
    assert!(r.actions.is_empty() && !r.swallow);
    s.type_str("dtn"); // buffer was reset by Ctrl+C: "dtn" alone is not converted to a word
    s.key(keys::SPACE);
    s.type_str("abc123");
    assert!(s.key(keys::SPACE).is_empty());
}

#[test]
fn engine_require_typeable() {
    // "'nj" -> "это": typeable in Russian. A Russian word ending in a character the
    // English layout lacks would be skipped on Linux.
    let mut s = Sim::new(classic());
    s.e.require_typeable = true;
    s.type_str("'nj");
    assert_eq!(s.key(keys::SPACE)[0], replace(3, "это", Lang::Ru, Some(keys::SPACE), Some(Lang::Ru)));
}

#[test]
fn caps_lock_flips_letters_only() {
    let ls = layouts();
    let g = ls.get(Lang::En).stroke_for('g').unwrap();
    assert_eq!(ls.get(Lang::Ru).char(raskladka_core::Stroke { caps: true, ..g }), "П");
    assert_eq!(ls.get(Lang::Ru).char(raskladka_core::Stroke { caps: true, shift: true, ..g }), "п");
    let one = ls.get(Lang::En).stroke_for('1').unwrap();
    assert_eq!(ls.get(Lang::En).char(raskladka_core::Stroke { caps: true, ..one }), "1");
}

#[test]
fn settings_roundtrip_and_words() {
    use raskladka_core::settings::{add_word, word_entries, WordKind};
    let mut st = Settings::with_defaults(&["Code.exe"], SelectionHotkey::CtrlShift);
    assert_eq!(st.mode(Some("code.exe")), AppMode::Off);
    assert_eq!(st.mode(Some("notepad.exe")), AppMode::Full);
    add_word(&mut st, "ghbdtn", WordKind::Never);
    add_word(&mut st, "Ещё", WordKind::NoYo);
    add_word(&mut st, "zzxx", WordKind::Always);
    let e = word_entries(&st, &layouts());
    assert_eq!(e.iter().map(|e| e.detail.as_str()).collect::<Vec<_>>(), vec!["не переключать (привет)", "всегда → яячч", "не ставить ё"]);
    let dir = std::env::temp_dir().join(format!("raskladka-test-{}", std::process::id()));
    let path = dir.join("config.json");
    st.save(&path).unwrap();
    assert_eq!(Settings::load(&path, Settings::default()), st);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn icon_renders() {
    use raskladka_core::icon::{render, IconState};
    let px = render(32, Some(Lang::Ru), IconState::Active);
    assert_eq!(px.len(), 32 * 32 * 4);
    assert!(px.chunks(4).any(|p| p == [0xFF, 0xFF, 0xFF, 0xFF]));
}

/// Changes while typing: which first letters give the word away (both directions), and
/// which are left for the space (real words, abbreviations, names, quotes, learned words).
#[test]
fn midword_detection() {
    let sp = speller();
    let ls = layouts();
    let st = Settings::default();
    let cases: &[(&str, Lang, Option<&str>)] = &[
        // Typed in the wrong layout: caught from the 4th letter.
        ("ghbd", En, Some("прив")), ("Ghbd", En, Some("Прив")), ("cgfc", En, Some("спас")), ("ntrc", En, Some("текс")),
        ("ghb", En, None), // 3 letters: too early
        ("rjnjh", En, Some("котор")), ("vjkjl", En, Some("молод")),
        ("cnjk", En, Some("стол")),
        ("руддщ", Ru, None), // "руд" + ending could still be Russian: left for the space
        ("цщкдв", Ru, Some("world")), ("сщьз", Ru, Some("comp")), ("ызщк", Ru, Some("spor")),
        ("еру", Ru, None),
        // Typed right: left alone.
        ("hello", En, None), ("world", En, None), ("unhap", En, None), ("entri", En, None), ("cats", En, None),
        ("привет", Ru, None), ("ручна", Ru, None), ("туплю", Ru, None), ("удалос", Ru, None), ("прямог", Ru, None),
        // Abbreviations and quotes.
        ("DSVC", En, None), ("НДСУ", Ru, None), ("'hel", En, None),
    ];
    let mut failed = vec![];
    for (text, lang, expected) in cases {
        let strokes = ls.get(*lang).strokes_for(text).unwrap_or_else(|| panic!("{text} not typeable"));
        check(&mut failed, &format!("{text} [{}]", lang.code()), midword(sp.as_ref(), &st, &ls, &strokes, *lang).map(|r| r.0), *expected);
    }
    // Learned: the whole word, or its first letters.
    let ghbd = ls.get(En).strokes_for("ghbd").unwrap();
    for key in ["en:ghbdtn", "mid:en:ghbd"] {
        let mut st = Settings::default();
        st.never.insert(key.into());
        check(&mut failed, &format!("ghbd, never {key}"), midword(sp.as_ref(), &st, &ls, &ghbd, En).map(|r| r.0), None);
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}

#[test]
fn engine_changes_while_typing() {
    let mut s = Sim::new(Settings::default());
    assert!(s.type_str("ghb").is_empty());
    // The 4th key gives it away: it is swallowed and typed with the change.
    let a = s.type_str("d");
    assert_eq!(a, vec![mid(3, "прив", Ru, En, "d"), Action::Sound(Sound::Switch)]);
    assert_eq!(s.lang, Ru);
    // The rest is typed in Russian; nothing more happens at the space.
    assert!(s.type_str("ет").is_empty());
    assert!(s.key(keys::SPACE).is_empty());
    // ⇧⇧ right after the space undoes it, and the word is learned.
    s.shift_tap();
    assert_eq!(s.shift_tap(), vec![replace(7, "ghbdtn ", En, None, Some(En))]);
    assert!(s.e.settings.never.contains("en:ghbdtn"));
    // Next time neither the typing nor the space changes it.
    assert!(s.type_str("ghbdtn").is_empty());
    assert!(s.key(keys::SPACE).is_empty());
}

#[test]
fn engine_undo_while_typing() {
    let mut s = Sim::new(Settings::default());
    s.type_str("ghbd");
    assert_eq!(s.lang, Ru);
    // ⇧⇧ before the word ends: back to English, first letters learned.
    s.shift_tap();
    assert_eq!(s.shift_tap(), vec![replace(4, "ghbd", En, None, Some(En))]);
    assert!(s.e.settings.never.contains("mid:en:ghbd"));
    assert!(s.type_str("xyz").is_empty());
    s.key(keys::SPACE);
    assert!(s.type_str("ghbd").is_empty());
}

#[test]
fn engine_learns_while_typing_by_erase_and_retype() {
    let mut s = Sim::new(Settings::default());
    s.type_str("ghbd"); // -> "прив", Russian
    for _ in 0..4 {
        s.key(keys::BACKSPACE);
    }
    s.lang = En; // switched back by hand
    assert!(s.type_str("ghbd").is_empty());
    assert!(s.e.settings.never.contains("mid:en:ghbd"));
}

#[test]
fn engine_while_typing_respects_setting_and_modes() {
    let mut s = Sim::new(Settings { midword: false, ..Settings::default() });
    assert!(s.type_str("ghbd").is_empty());
    let mut s = Sim::new(Settings::default());
    s.mode = AppMode::Manual;
    assert!(s.type_str("ghbd").is_empty());
}

#[test]
fn builtin_sounds() {
    use raskladka_core::sound::{normalize, wav, DEFAULT_FIX, DEFAULT_SWITCH, SOUNDS};
    for (id, _) in SOUNDS {
        let w = wav(id).unwrap();
        assert!(w.starts_with(b"RIFF") && &w[8..16] == b"WAVEfmt " && w.len() > 1000, "{id}");
    }
    assert_eq!(normalize("Tink", DEFAULT_SWITCH), "click");
    assert_eq!(normalize("", DEFAULT_FIX), "");
    assert_eq!(normalize("pop", DEFAULT_FIX), "pop");
    // Old settings with system sound names load with the built-in defaults.
    let dir = std::env::temp_dir().join(format!("raskladka-snd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{"switch_sound":"audio-volume-change","fix_sound":""}"#).unwrap();
    let st = Settings::load(&path, Settings::default());
    assert_eq!((st.switch_sound.as_str(), st.fix_sound.as_str(), st.midword), ("click", "", true));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn app_languages() {
    use raskladka_core::AppLang;
    let mut st = Settings::with_defaults(&["Term"], SelectionHotkey::CtrlShift);
    st.set_app_lang("TERM", Some(Lang::En));
    st.set_app_lang("notes", Some(Lang::Ru));
    let (en, ru) = (Some(Lang::En), Some(Lang::Ru));
    let mut a = AppLang::default();
    // Into the terminal: English. Asked again for the same program: nothing, so switching
    // by hand inside it stays.
    assert_eq!(a.front(&st, "chat", ru, false), None);
    assert_eq!(a.front(&st, "term", ru, false), en);
    assert_eq!(a.front(&st, "Term", en, false), None);
    assert_eq!(a.front(&st, "term", ru, false), None);
    // Back to the chat without a manual switch: Russian again, once.
    let mut a = AppLang::default();
    a.front(&st, "term", ru, false);
    assert_eq!(a.front(&st, "chat", en, false), ru);
    assert_eq!(a.front(&st, "mail", ru, false), None);
    // The user switched in the terminal: that choice stays.
    let mut a = AppLang::default();
    a.front(&st, "term", en, false);
    assert_eq!(a.front(&st, "chat", ru, false), None);
    // Through two programs with a language each, then out: the first "before".
    let mut a = AppLang::default();
    a.front(&st, "term", ru, false);
    assert_eq!(a.front(&st, "notes", en, false), ru);
    assert_eq!(a.front(&st, "term", ru, false), en);
    assert_eq!(a.front(&st, "chat", en, false), ru);
    // The system keeps a layout per window: nothing is brought back.
    let mut a = AppLang::default();
    a.front(&st, "term", ru, true);
    assert_eq!(a.front(&st, "chat", en, true), None);
    // An unknown layout was active: still set, nothing to bring back.
    let mut a = AppLang::default();
    assert_eq!(a.front(&st, "term", None, false), en);
    assert_eq!(a.front(&st, "chat", en, false), None);
    // A changed setting applies to the program already in front; a removed one leaves the
    // layout as it is.
    st.set_app_lang("chat", ru);
    a.refresh();
    assert_eq!(a.front(&st, "chat", en, false), ru);
    st.set_app_lang("chat", None);
    a.refresh();
    assert_eq!(a.front(&st, "chat", ru, false), None);

    // The list, saving, removing, and a config from before this setting.
    assert_eq!(st.apps(), vec!["notes", "term"]);
    let json = serde_json::to_string(&st).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), st);
    st.remove_app("term");
    assert_eq!((st.app_lang(Some("term")), st.mode(Some("term"))), (None, AppMode::Full));
    let old: Settings = serde_json::from_str(r#"{"app_modes":{"code.exe":"off"}}"#).unwrap();
    assert!(old.app_langs.is_empty() && old.apps() == vec!["code.exe"]);
}
