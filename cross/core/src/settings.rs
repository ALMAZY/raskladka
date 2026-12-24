// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings and learned words, stored as JSON.

use crate::layout::Lang;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What Raskladka does inside one program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppMode {
    /// Everything.
    Full,
    /// Only ⇧⇧ and the selection hotkey.
    Manual,
    /// Nothing.
    Off,
}

impl AppMode {
    pub const ALL: [AppMode; 3] = [AppMode::Full, AppMode::Manual, AppMode::Off];
    pub fn title(self) -> &'static str {
        match self {
            AppMode::Full => "Всё",
            AppMode::Manual => "Только ⇧⇧ и перевод выделенного",
            AppMode::Off => "Выключено",
        }
    }
}

/// Modifier chord that converts the selected text when tapped (pressed and released alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionHotkey {
    AltShift,
    CtrlShift,
    Off,
}

impl SelectionHotkey {
    pub const ALL: [SelectionHotkey; 3] = [SelectionHotkey::CtrlShift, SelectionHotkey::AltShift, SelectionHotkey::Off];
    pub fn title(self) -> &'static str {
        match self {
            SelectionHotkey::AltShift => "Alt+Shift",
            SelectionHotkey::CtrlShift => "Ctrl+Shift",
            SelectionHotkey::Off => "Выключено",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Automatic layout switching.
    pub enabled: bool,
    /// Change a word while it is typed, from its first letters (see `detector::midword`).
    pub midword: bool,
    pub typos: bool,
    pub yo: bool,
    /// Built-in sound ids (`sound::SOUNDS`); "" = silent.
    pub switch_sound: String,
    pub fix_sound: String,
    pub selection_hotkey: SelectionHotkey,
    /// Program id (exe name on Windows, WM class on Linux, lower case) -> mode.
    /// Programs not listed run in `Full`.
    pub app_modes: BTreeMap<String, AppMode>,
    /// Program id -> the language it always starts in (see `app_lang`).
    pub app_langs: BTreeMap<String, Lang>,
    /// Learned keys. "en:ghbdtn" / "ru:руддщ" = layout words, "fix:превет" = typo fixes,
    /// "yo:еще" = ё fixes. never = leave alone, always = always convert (layout words only).
    pub never: BTreeSet<String>,
    pub always: BTreeSet<String>,
    /// Write key codes (no text) to the log.
    pub debug: bool,
    /// Ask GitHub once a day whether a newer version is out (nothing else is sent).
    pub updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: true,
            midword: true,
            typos: false,
            yo: true,
            switch_sound: crate::sound::DEFAULT_SWITCH.into(),
            fix_sound: crate::sound::DEFAULT_FIX.into(),
            selection_hotkey: SelectionHotkey::CtrlShift,
            app_modes: BTreeMap::new(),
            app_langs: BTreeMap::new(),
            never: BTreeSet::new(),
            always: BTreeSet::new(),
            debug: false,
            updates: true,
        }
    }
}

impl Settings {
    /// Defaults for a platform: programs switched off and the selection hotkey.
    pub fn with_defaults(off: &[&str], hotkey: SelectionHotkey) -> Self {
        Settings {
            app_modes: off.iter().map(|a| (a.to_lowercase(), AppMode::Off)).collect(),
            selection_hotkey: hotkey,
            ..Settings::default()
        }
    }

    pub fn mode(&self, app: Option<&str>) -> AppMode {
        match app {
            Some(a) => self.app_modes.get(&a.to_lowercase()).copied().unwrap_or(AppMode::Full),
            None => AppMode::Full,
        }
    }

    /// `None` removes the program from the list (= Full).
    pub fn set_mode(&mut self, app: &str, mode: Option<AppMode>) {
        let a = app.to_lowercase();
        match mode {
            Some(AppMode::Full) | None => {
                self.app_modes.remove(&a);
            }
            Some(m) => {
                self.app_modes.insert(a, m);
            }
        }
    }

    /// The language `app` always starts in, if one is set.
    pub fn app_lang(&self, app: Option<&str>) -> Option<Lang> {
        self.app_langs.get(&app?.to_lowercase()).copied()
    }

    /// `None`: the program keeps whatever layout is active.
    pub fn set_app_lang(&mut self, app: &str, lang: Option<Lang>) {
        let a = app.to_lowercase();
        match lang {
            Some(l) => self.app_langs.insert(a, l),
            None => self.app_langs.remove(&a),
        };
    }

    /// Programs with a mode or a language of their own, for the settings UI.
    pub fn apps(&self) -> Vec<String> {
        self.app_modes.keys().chain(self.app_langs.keys()).cloned().collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Back to the defaults for `app`.
    pub fn remove_app(&mut self, app: &str) {
        self.set_mode(app, None);
        self.set_app_lang(app, None);
    }

    /// Older versions stored system sound names: those become the built-in defaults.
    fn builtin_sounds(mut self) -> Self {
        self.switch_sound = crate::sound::normalize(&self.switch_sound, crate::sound::DEFAULT_SWITCH);
        self.fix_sound = crate::sound::normalize(&self.fix_sound, crate::sound::DEFAULT_FIX);
        self
    }

    pub fn learn_never(&mut self, key: &str) {
        self.always.remove(key);
        self.never.insert(key.to_string());
    }

    pub fn learn_always(&mut self, key: &str) {
        self.never.remove(key);
        self.always.insert(key.to_string());
    }

    /// Loads settings; a missing or broken file gives `defaults`.
    pub fn load(path: &Path, defaults: Settings) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(s) => serde_json::from_str::<Settings>(&s).map(Settings::builtin_sounds).unwrap_or(defaults),
            Err(_) => defaults,
        }
    }

    /// Saves atomically (write to a temp file, then rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).expect("settings serialise"))?;
        std::fs::rename(&tmp, path)
    }
}

/// Kind of a learned-word entry, for the settings UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordKind {
    Never,
    Always,
    NoFix,
    NoYo,
}

impl WordKind {
    pub const ALL: [WordKind; 4] = [WordKind::Never, WordKind::Always, WordKind::NoFix, WordKind::NoYo];
    pub fn title(self) -> &'static str {
        match self {
            WordKind::Never => "Не переключать",
            WordKind::Always => "Всегда переключать",
            WordKind::NoFix => "Не исправлять опечатку",
            WordKind::NoYo => "Не ставить ё",
        }
    }
}

/// One row of the learned-word list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordEntry {
    /// The stored key ("en:ghbdtn").
    pub key: String,
    /// The word as typed.
    pub word: String,
    pub kind: WordKind,
    /// "не переключать (привет)" etc.
    pub detail: String,
}

/// Learned words for display, sorted by word.
pub fn word_entries(s: &Settings, layouts: &crate::layout::Layouts) -> Vec<WordEntry> {
    let entry = |key: &String, always: bool| {
        let (prefix, word) = key.split_once(':').unwrap_or(("", key.as_str()));
        if prefix == "mid" {
            // "mid:en:ghb": first letters left alone while typing.
            let (from, start) = word.split_once(':').unwrap_or(("en", word));
            let from = Lang::new(from).unwrap_or(Lang::En);
            let conv = crate::detector::plain_target(layouts, from)
                .zip(layouts.find(from))
                .and_then(|(to, src)| src.strokes_for(start).map(|st| layouts.get(to).text(&st)))
                .unwrap_or_default();
            return WordEntry {
                key: key.clone(),
                word: format!("{start}…"),
                kind: WordKind::Never,
                detail: format!("не менять при наборе ({conv}…)"),
            };
        }
        let (kind, detail) = match prefix {
            "fix" => (WordKind::NoFix, "не исправлять опечатку".to_string()),
            "yo" => (WordKind::NoYo, "не ставить ё".to_string()),
            _ => {
                // "en", or "en>de" with the language to convert to.
                let (from, to) = prefix.split_once('>').unwrap_or((prefix, ""));
                let from = Lang::new(from).unwrap_or(Lang::En);
                let to = Lang::new(to).or_else(|| crate::detector::plain_target(layouts, from));
                let conv = layouts
                    .find(from)
                    .zip(to.and_then(|t| layouts.find(t)))
                    .and_then(|(src, dst)| src.strokes_for(word).map(|st| dst.text(&st)))
                    .unwrap_or_default();
                if always {
                    (WordKind::Always, format!("всегда → {conv}"))
                } else {
                    (WordKind::Never, format!("не переключать ({conv})"))
                }
            }
        };
        WordEntry { key: key.clone(), word: word.to_string(), kind, detail }
    };
    let mut out: Vec<WordEntry> = s.never.iter().map(|k| entry(k, false)).chain(s.always.iter().map(|k| entry(k, true))).collect();
    out.sort_by(|a, b| a.word.cmp(&b.word));
    out
}

/// The stored key for a word the user adds by hand.
pub fn key_for(word: &str, kind: WordKind) -> String {
    let w = word.trim().to_lowercase();
    match kind {
        WordKind::NoFix => format!("fix:{w}"),
        WordKind::NoYo => format!("yo:{}", w.replace('ё', "е")),
        _ => {
            let cyr = w.chars().any(|c| Lang::Ru.in_script(c));
            format!("{}:{w}", if cyr { "ru" } else { "en" })
        }
    }
}

/// Adds a word by hand.
pub fn add_word(s: &mut Settings, word: &str, kind: WordKind) {
    if word.trim().is_empty() {
        return;
    }
    let k = key_for(word, kind);
    if kind == WordKind::Always {
        s.learn_always(&k)
    } else {
        s.learn_never(&k)
    }
}

/// Removes an entry.
pub fn remove_word(s: &mut Settings, e: &WordEntry) {
    if e.kind == WordKind::Always {
        s.always.remove(&e.key);
    } else {
        s.never.remove(&e.key);
    }
}
