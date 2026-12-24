// SPDX-License-Identifier: GPL-3.0-or-later
//! Tray icon (StatusNotifierItem). Ubuntu shows it through its built-in
//! AppIndicator extension; on plain GNOME install "AppIndicator and KStatusNotifierItem Support".

use crate::app::{log, shared};
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem, ToolTip};
use raskladka_core::icon::{render, IconState};
use raskladka_core::{AppMode, Lang};
use std::sync::atomic::Ordering;
use std::sync::OnceLock;

static HANDLE: OnceLock<Handle<Tray>> = OnceLock::new();

pub struct Tray {
    lang: Option<Lang>,
    state: IconState,
}

fn state() -> (Option<Lang>, IconState) {
    let s = shared();
    let lang = s.gnome.current_lang();
    let app = s.gnome.app.lock().unwrap().clone();
    let e = s.engine();
    let broken = !s.extension_ok.load(Ordering::Relaxed) || e.layouts.is_none() || !s.errors.lock().unwrap().is_empty();
    let st = if broken {
        IconState::Error
    } else if !e.settings.enabled || e.settings.mode(app.as_deref()) != AppMode::Full {
        IconState::Paused
    } else {
        IconState::Active
    };
    (lang, st)
}

/// Problems, in Russian, for the menu and the tooltip.
fn problems() -> Vec<String> {
    let s = shared();
    let mut v = s.errors.lock().unwrap().clone();
    if !s.extension_ok.load(Ordering::Relaxed) {
        v.push("Расширение GNOME не запущено (см. README)".into());
    } else if s.engine().layouts.is_none() {
        v.push("Добавьте раскладки English (US) и Russian".into());
    }
    v
}

fn pixmap(size: usize, lang: Option<Lang>, st: IconState) -> Icon {
    let mut data = render(size, lang, st);
    for px in data.as_chunks_mut::<4>().0 {
        px.rotate_right(1); // RGBA -> ARGB
    }
    Icon { width: size as i32, height: size as i32, data }
}

/// Changes a setting from a menu callback. ksni holds the tray while it runs the
/// callback, so the icon is updated through `t`, not through the handle.
fn toggle(t: &mut Tray, f: impl Fn(&mut raskladka_core::Settings)) {
    let s = shared();
    {
        let mut e = s.engine();
        f(&mut e.settings);
        e.reset();
    }
    s.save();
    (t.lang, t.state) = state();
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "raskladka".into()
    }
    fn title(&self) -> String {
        "Raskladka".into()
    }
    fn icon_pixmap(&self) -> Vec<Icon> {
        [22, 32, 48].iter().map(|s| pixmap(*s, self.lang, self.state)).collect()
    }
    fn tool_tip(&self) -> ToolTip {
        let p = problems();
        let description = if p.is_empty() {
            self.lang.map(|l| l.code().to_uppercase()).unwrap_or_default()
        } else {
            p.join("\n")
        };
        ToolTip { title: "Raskladka".into(), description, ..Default::default() }
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = shared();
        let st = s.engine().settings.clone();
        let app = s.gnome.app.lock().unwrap().clone();
        let mut items: Vec<MenuItem<Self>> = Vec::new();
        for p in problems() {
            items.push(StandardItem { label: p, enabled: false, ..Default::default() }.into());
        }
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.push(
            CheckmarkItem {
                label: "Автопереключение".into(),
                checked: st.enabled,
                activate: Box::new(|t| toggle(t, |s| s.enabled = !s.enabled)),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            CheckmarkItem {
                label: "Менять во время набора".into(),
                checked: st.midword,
                enabled: st.enabled,
                activate: Box::new(|t| toggle(t, |s| s.midword = !s.midword)),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            CheckmarkItem {
                label: "Исправлять опечатки".into(),
                checked: st.typos,
                activate: Box::new(|t| toggle(t, |s| s.typos = !s.typos)),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            CheckmarkItem {
                label: "Ставить ё".into(),
                checked: st.yo,
                activate: Box::new(|t| toggle(t, |s| s.yo = !s.yo)),
                ..Default::default()
            }
            .into(),
        );
        let sounds_on = !st.switch_sound.is_empty() || !st.fix_sound.is_empty();
        items.push(
            CheckmarkItem {
                label: "Звуки".into(),
                checked: sounds_on,
                activate: Box::new(move |t| {
                    toggle(t, move |s| {
                        let d = crate::app::defaults();
                        if sounds_on {
                            s.switch_sound.clear();
                            s.fix_sound.clear();
                        } else {
                            s.switch_sound = d.switch_sound;
                            s.fix_sound = d.fix_sound;
                        }
                    })
                }),
                ..Default::default()
            }
            .into(),
        );
        if let Some(app) = app {
            let mode = st.mode(Some(&app));
            let app2 = app.clone();
            items.push(MenuItem::Separator);
            items.push(
                SubMenu {
                    label: format!("В «{app}»: {}", mode.title()),
                    submenu: vec![RadioGroup {
                        selected: AppMode::ALL.iter().position(|m| *m == mode).unwrap_or(0),
                        select: Box::new(move |t, i| toggle(t, |s| s.set_mode(&app2, Some(AppMode::ALL[i])))),
                        options: AppMode::ALL.iter().map(|m| RadioItem { label: m.title().into(), ..Default::default() }).collect(),
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
            let lang = st.app_lang(Some(&app));
            let title = |l: Option<Lang>| l.map_or("Не менять".to_string(), |l| l.title());
            let choices = [None, Some(Lang::En), Some(Lang::Ru)];
            let app3 = app.clone();
            items.push(
                SubMenu {
                    label: format!("Язык в «{app}»: {}", title(lang).to_lowercase()),
                    submenu: vec![RadioGroup {
                        selected: choices.iter().position(|l| *l == lang).unwrap_or(0),
                        select: Box::new(move |t, i| {
                            toggle(t, |s| s.set_app_lang(&app3, choices[i]));
                            shared().app_lang.lock().unwrap().refresh();
                            // Not here: ksni holds the tray during the callback.
                            std::thread::spawn(|| shared().apply_app_lang());
                        }),
                        options: choices.iter().map(|l| RadioItem { label: title(*l), ..Default::default() }).collect(),
                    }
                    .into()],
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(MenuItem::Separator);
        items.push(StandardItem { label: "⇧⇧  отменить / перевести последнее слово".into(), enabled: false, ..Default::default() }.into());
        let hk = match st.selection_hotkey {
            raskladka_core::SelectionHotkey::Off => "перевод выделенного выключен".to_string(),
            h => format!("{}  перевести выделенный текст", h.title()),
        };
        items.push(StandardItem { label: hk, enabled: false, ..Default::default() }.into());
        items.push(MenuItem::Separator);
        let update = s.update.lock().unwrap().clone();
        let note = s.update_note.lock().unwrap().clone();
        match update {
            Some(r) => items.push(
                StandardItem {
                    label: format!("Доступна версия {}: открыть страницу", r.version),
                    activate: Box::new(|_| crate::update::open_page()),
                    ..Default::default()
                }
                .into(),
            ),
            None => {
                if let Some(n) = note {
                    items.push(StandardItem { label: n, enabled: false, ..Default::default() }.into());
                }
                items.push(
                    StandardItem {
                        label: "Проверить обновления".into(),
                        activate: Box::new(|_| {
                            std::thread::spawn(|| crate::update::run_check(true));
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }
        items.push(
            CheckmarkItem {
                label: "Проверять обновления раз в день".into(),
                checked: st.updates,
                activate: Box::new(|t| toggle(t, |s| s.updates = !s.updates)),
                ..Default::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Открыть файл настроек…".into(),
                activate: Box::new(|_| {
                    let _ = std::process::Command::new("xdg-open").arg(&shared().config).spawn();
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Выйти".into(),
                activate: Box::new(|_| {
                    shared().save();
                    std::process::exit(0);
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

pub fn start() {
    let (lang, state) = state();
    let tray = Tray { lang, state };
    match tray.assume_sni_available(true).spawn() {
        Ok(h) => {
            let _ = HANDLE.set(h);
        }
        Err(e) => log(&format!("tray: {e}")),
    }
}

/// Redraws the icon and menu after a change.
pub fn refresh() {
    if let Some(h) = HANDLE.get() {
        let (lang, st) = state();
        h.update(|t| {
            t.lang = lang;
            t.state = st;
        });
    }
}
