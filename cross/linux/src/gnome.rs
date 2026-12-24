// SPDX-License-Identifier: GPL-3.0-or-later
//! Talks to the Raskladka GNOME Shell extension over the session D-Bus.
//!
//! Since GNOME 3.x an outside program cannot switch the input source: the
//! `org.gnome.desktop.input-sources current` key is ignored and `Shell.Eval` is
//! disabled. The extension (gnome-extension/ in this repository) exports
//! `org.raskladka.Shell` with the input sources, the focused program and the
//! clipboard text.

use raskladka_core::Lang;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;
use zbus::blocking::{Connection, Proxy};

const NAME: &str = "org.raskladka.Shell";
const PATH: &str = "/org/raskladka/Shell";
const IFACE: &str = "org.raskladka.Shell";

/// A GNOME input source: ("xkb", "us").
pub type Source = (String, String);

/// Which language a source types. Only the plain "us" and "ru" XKB layouts are
/// supported: Raskladka converts with built-in tables of exactly these layouts.
pub fn lang_of(src: &Source) -> Option<Lang> {
    match (src.0.as_str(), src.1.as_str()) {
        ("xkb", "us") => Some(Lang::En),
        ("xkb", "ru") => Some(Lang::Ru),
        _ => None,
    }
}

pub struct Gnome {
    conn: Mutex<Option<Connection>>,
    pub sources: Mutex<Vec<Source>>,
    pub current: AtomicI32,
    pub app: Mutex<Option<String>>,
    /// GNOME keeps an input source per window (Settings → Keyboard).
    per_window: AtomicBool,
}

impl Gnome {
    pub fn new() -> Self {
        Gnome { conn: Mutex::new(None), sources: Mutex::new(Vec::new()), current: AtomicI32::new(-1), app: Mutex::new(None), per_window: AtomicBool::new(false) }
    }

    fn connection(&self) -> zbus::Result<Connection> {
        let mut c = self.conn.lock().unwrap();
        if let Some(c) = c.as_ref() {
            return Ok(c.clone());
        }
        let conn = Connection::session()?;
        *c = Some(conn.clone());
        Ok(conn)
    }

    fn proxy(&self) -> zbus::Result<Proxy<'static>> {
        Proxy::new_owned(self.connection()?, NAME, PATH, IFACE)
    }

    /// Reads sources, current source and focused program. Err = extension not running.
    pub fn refresh(&self) -> zbus::Result<()> {
        let p = self.proxy()?;
        let sources: Vec<Source> = p.call("Sources", &())?;
        let current: i32 = p.call("Current", &())?;
        let app: String = p.call("FocusApp", &())?;
        let per_window = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.input-sources", "per-window"])
            .output()
            .is_ok_and(|o| o.stdout.starts_with(b"true"));
        self.per_window.store(per_window, Ordering::Relaxed);
        *self.sources.lock().unwrap() = sources;
        self.current.store(current, Ordering::Relaxed);
        *self.app.lock().unwrap() = (!app.is_empty()).then(|| app.to_lowercase());
        Ok(())
    }

    pub fn per_window(&self) -> bool {
        self.per_window.load(Ordering::Relaxed)
    }

    pub fn current_lang(&self) -> Option<Lang> {
        let i = self.current.load(Ordering::Relaxed);
        let s = self.sources.lock().unwrap();
        usize::try_from(i).ok().and_then(|i| s.get(i)).and_then(lang_of)
    }

    pub fn index_of(&self, l: Lang) -> Option<usize> {
        self.sources.lock().unwrap().iter().position(|s| lang_of(s) == Some(l))
    }

    /// True if both an English ("us") and a Russian ("ru") source are configured.
    pub fn ready(&self) -> bool {
        self.index_of(Lang::En).is_some() && self.index_of(Lang::Ru).is_some()
    }

    /// Makes `l` the active input source. Returns once the Shell has done it.
    pub fn activate(&self, l: Lang) -> bool {
        let Some(i) = self.index_of(l) else { return false };
        let ok = self.proxy().and_then(|p| p.call::<_, _, ()>("Activate", &(i as u32))).is_ok();
        if ok {
            self.current.store(i as i32, Ordering::Relaxed);
        }
        ok
    }

    pub fn clipboard(&self) -> Option<String> {
        self.proxy().and_then(|p| p.call("GetClipboard", &())).ok()
    }

    pub fn set_clipboard(&self, s: &str) {
        let _ = self.proxy().and_then(|p| p.call::<_, _, ()>("SetClipboard", &(s,)));
    }

    /// Blocks, applying the extension's signals to the cache. Returns when the
    /// connection breaks.
    pub fn listen(&self, on_change: impl Fn(bool)) -> zbus::Result<()> {
        let p = self.proxy()?;
        for msg in p.receive_all_signals()? {
            let member = msg.header().member().map(|m| m.to_string()).unwrap_or_default();
            match member.as_str() {
                "SourceChanged" => {
                    if let Ok((i,)) = msg.body().deserialize::<(i32,)>() {
                        self.current.store(i, Ordering::Relaxed);
                    }
                    on_change(false);
                }
                "SourcesChanged" => {
                    let _ = self.refresh();
                    on_change(false);
                }
                "FocusChanged" => {
                    if let Ok((app,)) = msg.body().deserialize::<(String,)>() {
                        *self.app.lock().unwrap() = (!app.is_empty()).then(|| app.to_lowercase());
                    }
                    on_change(true);
                }
                _ => {}
            }
        }
        Ok(())
    }
}
