// SPDX-License-Identifier: GPL-3.0-or-later
//! Start-up, the key loop and the actions.
//!
//! Threads: one reader per input device -> the key loop (engine + virtual
//! keyboard, strictly in order); a GNOME signal listener; a scanner for new
//! devices and config edits; the tray.

use crate::gnome::Gnome;
use crate::input::{self, Ev, Out};
use raskladka_core::detector::convert_text;
use raskladka_core::{keys, Action, AppLang, AppMode, Ctx, Engine, Hunspell, KeyPress, Lang, Mods, SelectionHotkey, Settings, Sound, Speller, Yo};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// WM classes (lower case) where Raskladka is off by default: terminals and code editors.
pub const DEFAULT_OFF: &[&str] = &[
    "gnome-terminal-server", "org.gnome.terminal", "org.gnome.console", "kgx", "org.gnome.ptyxis", "ptyxis",
    "kitty", "alacritty", "org.wezfurlong.wezterm", "wezterm", "xterm", "tilix", "terminator", "konsole",
    "code", "code-oss", "vscodium", "cursor", "jetbrains-idea", "jetbrains-pycharm", "jetbrains-clion",
    "jetbrains-idea-ce", "jetbrains-pycharm-ce", "jetbrains-goland", "jetbrains-rider", "jetbrains-webstorm",
    "zed", "dev.zed.zed", "emacs", "gvim",
];

pub struct Shared {
    pub engine: Mutex<Engine>,
    pub gnome: Gnome,
    /// Programs with a fixed language.
    pub app_lang: Mutex<AppLang>,
    pub open_devices: Mutex<HashSet<PathBuf>>,
    pub config: PathBuf,
    pub start: Instant,
    pub debug: AtomicBool,
    /// Problems to show in the tray menu.
    pub errors: Mutex<Vec<String>>,
    pub extension_ok: AtomicBool,
    pub saved_mtime: Mutex<Option<SystemTime>>,
    /// A newer release, once a check found one.
    pub update: Mutex<Option<raskladka_core::update::Release>>,
    /// The result of a check started from the menu, shown in the menu.
    pub update_note: Mutex<Option<String>>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

pub fn shared() -> &'static Shared {
    SHARED.get().expect("shared state")
}

pub fn defaults() -> Settings {
    Settings::with_defaults(DEFAULT_OFF, SelectionHotkey::AltShift)
}

pub fn log(msg: &str) {
    if SHARED.get().is_some_and(|s| s.debug.load(Ordering::Relaxed)) {
        eprintln!("raskladka: {msg}");
    }
}

/// $XDG_CONFIG_HOME/raskladka/config.json
pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("raskladka").join("config.json")
}

fn mtime(p: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Shared {
    pub fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn save(&self) {
        let s = {
            let mut e = self.engine();
            e.dirty = false;
            self.debug.store(e.settings.debug, Ordering::Relaxed);
            e.settings.clone()
        };
        if let Err(err) = s.save(&self.config) {
            eprintln!("raskladka: cannot save {}: {err}", self.config.display());
        }
        *self.saved_mtime.lock().unwrap() = mtime(&self.config);
    }

    /// Re-reads config.json after the user edited it by hand.
    fn reload_if_edited(&self) {
        let m = mtime(&self.config);
        if m.is_none() || m == *self.saved_mtime.lock().unwrap() {
            return;
        }
        *self.saved_mtime.lock().unwrap() = m;
        let s = Settings::load(&self.config, defaults());
        self.debug.store(s.debug, Ordering::Relaxed);
        let mut e = self.engine();
        e.settings = s;
        e.reset();
        self.app_lang.lock().unwrap().refresh();
        log("config reloaded");
    }

    pub fn ctx(&self) -> Ctx {
        let app = self.gnome.app.lock().unwrap().clone();
        let mode = self.engine.lock().map(|e| e.settings.mode(app.as_deref())).unwrap_or(AppMode::Full);
        Ctx::new(self.gnome.current_lang(), mode, self.start.elapsed().as_secs_f64())
    }

    /// The program in front may have changed: sets its fixed language, or brings back the
    /// one from before.
    pub fn apply_app_lang(&self) {
        let Some(app) = self.gnome.app.lock().unwrap().clone() else { return };
        let current = self.gnome.current_lang();
        let to = {
            let e = self.engine();
            self.app_lang.lock().unwrap().front(&e.settings, &app, current, self.gnome.per_window())
        };
        if let Some(l) = to.filter(|l| current != Some(*l)) {
            log(&format!("{app}: language {l}"));
            self.gnome.activate(l);
            self.engine().reset();
        }
    }

    /// Layouts are built in; they are "there" when GNOME has both sources.
    pub fn sync_layouts(&self) {
        let ready = self.gnome.ready();
        let mut e = self.engine();
        if ready != e.layouts.is_some() {
            e.layouts = ready.then(raskladka_core::Layouts::builtin);
            e.reset();
        }
    }
}

/// A built-in sound as a file the sound players can open: written once to the runtime
/// directory ($XDG_RUNTIME_DIR, private to the user).
fn sound_file(name: &str) -> Option<PathBuf> {
    let wav = raskladka_core::sound::wav(name)?;
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("raskladka");
    let path = dir.join(format!("{name}.wav"));
    if std::fs::metadata(&path).map(|m| m.len() as usize).ok() != Some(wav.len()) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, wav).ok()?;
    }
    Some(path)
}

/// Plays a built-in sound with the first player there is: paplay (PulseAudio and
/// PipeWire), pw-play, aplay.
pub fn play(name: &str) {
    let Some(path) = sound_file(name) else { return };
    for (player, args) in [("paplay", &[][..]), ("pw-play", &[][..]), ("aplay", &["-q"][..])] {
        let spawned = std::process::Command::new(player)
            .args(args)
            .arg(&path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        if spawned.is_ok() {
            return;
        }
    }
}

/// Held modifiers, left and right separately.
#[derive(Default, Clone, Copy)]
struct Held([bool; 8]);

const MODIFIERS: [u16; 8] = [
    keys::LEFT_SHIFT, keys::RIGHT_SHIFT, keys::LEFT_CTRL, keys::RIGHT_CTRL,
    keys::LEFT_ALT, keys::RIGHT_ALT, keys::LEFT_META, keys::RIGHT_META,
];

impl Held {
    fn mods(self) -> Mods {
        let h = self.0;
        Mods { shift: h[0] || h[1], ctrl: h[2] || h[3], alt: h[4] || h[5], meta: h[6] || h[7] }
    }
}

struct Loop {
    out: Out,
    held: Held,
    caps: bool,
    /// Keys whose press we swallowed; their release is swallowed too.
    swallowed: HashSet<u16>,
    switch_delay: Duration,
}

impl Loop {
    /// Makes `l` the active layout; false if GNOME did not switch.
    fn switch(&mut self, l: Lang) -> bool {
        let s = shared();
        if s.gnome.current_lang() == Some(l) {
            return true;
        }
        let ok = s.gnome.activate(l);
        if ok {
            // The Shell applies the new keymap asynchronously; give it a moment
            // before typing keys that must come out in the new layout.
            std::thread::sleep(self.switch_delay);
        }
        crate::tray::refresh();
        ok
    }

    /// Releases held modifiers on the virtual keyboard while typing, so a held
    /// Shift (Shift+Enter) does not turn the text upper case; returns them.
    fn lift_modifiers(&mut self) -> Vec<u16> {
        let held: Vec<u16> = MODIFIERS.iter().zip(self.held.0).filter(|(_, h)| *h).map(|(k, _)| *k).collect();
        for k in &held {
            self.out.key(*k, 0);
        }
        held
    }

    fn restore_modifiers(&mut self, held: Vec<u16>) {
        for k in held {
            self.out.key(k, 1);
        }
    }

    fn convert_selection(&mut self) {
        let s = shared();
        let Some(layouts) = s.engine().layouts.clone() else { return };
        let saved = s.gnome.clipboard().unwrap_or_default();
        s.gnome.set_clipboard("");
        self.out.ctrl(keys::C);
        let t = Instant::now();
        let mut text = String::new();
        while t.elapsed() < Duration::from_millis(400) {
            std::thread::sleep(Duration::from_millis(20));
            text = s.gnome.clipboard().unwrap_or_default();
            if !text.is_empty() {
                break;
            }
        }
        match convert_text(&text, &layouts) {
            None => s.gnome.set_clipboard(&saved),
            Some((out, target)) => {
                s.gnome.set_clipboard(&out);
                std::thread::sleep(Duration::from_millis(30));
                self.out.ctrl(keys::V);
                std::thread::sleep(Duration::from_millis(80));
                self.switch(target);
                s.engine().reset();
                std::thread::sleep(Duration::from_millis(500));
                s.gnome.set_clipboard(&saved);
            }
        }
    }

    fn run(&mut self, actions: Vec<Action>) {
        let s = shared();
        for a in actions {
            match a {
                Action::Replace { delete, text, text_layout, resend, switch_to, swallowed } => {
                    let Some(layouts) = s.engine().layouts.clone() else { return };
                    // Key codes type in the active layout: switch first. If that fails,
                    // leave the word as it is and give back the swallowed key.
                    if !self.switch(text_layout) {
                        log("layout switch failed: change skipped");
                        if let Some((from, typed)) = &swallowed {
                            self.out.type_text(layouts.get(*from), typed, self.caps);
                        }
                        if let Some(k) = resend {
                            self.out.tap(k.key);
                        }
                        s.engine().reset();
                        return;
                    }
                    let lifted = self.lift_modifiers();
                    self.out.taps(keys::BACKSPACE, delete);
                    self.out.type_text(layouts.get(text_layout), &text, self.caps);
                    self.restore_modifiers(lifted);
                    if let Some(k) = resend {
                        self.out.tap(k.key);
                    }
                    if let Some(l) = switch_to {
                        self.switch(l);
                    }
                }
                Action::Switch(l) => {
                    self.switch(l);
                }
                Action::ConvertSelection => self.convert_selection(),
                Action::Sound(kind) => {
                    let name = {
                        let e = s.engine();
                        match kind {
                            Sound::Switch => e.settings.switch_sound.clone(),
                            Sound::Fix => e.settings.fix_sound.clone(),
                        }
                    };
                    play(&name);
                }
            }
        }
    }

    fn after(&mut self, r: raskladka_core::Response) {
        let s = shared();
        let dirty = std::mem::take(&mut s.engine().dirty);
        if !r.actions.is_empty() {
            self.run(r.actions);
            crate::tray::refresh();
        }
        if dirty {
            s.save();
        }
    }

    fn key(&mut self, code: u16, value: i32) {
        let s = shared();
        if let Some(i) = MODIFIERS.iter().position(|k| *k == code) {
            self.out.key(code, value);
            if value == 2 {
                return;
            }
            let before = self.held.mods();
            self.held.0[i] = value == 1;
            let mods = self.held.mods();
            if mods != before {
                let ctx = s.ctx();
                let r = s.engine().modifiers(&ctx, mods);
                self.after(r);
            }
            return;
        }
        if value == 0 {
            if !self.swallowed.remove(&code) {
                self.out.key(code, 0);
            }
            return;
        }
        if code == keys::CAPS_LOCK {
            if value == 1 {
                self.caps = !self.caps;
            }
            self.out.key(code, value);
            return;
        }
        log(&format!("key {code} value {value}"));
        let ctx = s.ctx();
        let r = s.engine().key_down(&ctx, KeyPress { key: code, mods: self.held.mods(), caps: self.caps });
        if r.swallow {
            if value == 1 {
                self.swallowed.insert(code);
            }
        } else if !self.swallowed.contains(&code) {
            self.out.key(code, value);
        }
        self.after(r);
    }
}

fn key_loop(rx: Receiver<Ev>, out: Out) {
    let ms = std::env::var("RASKLADKA_SWITCH_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    let mut l = Loop { out, held: Held::default(), caps: false, swallowed: HashSet::new(), switch_delay: Duration::from_millis(ms) };
    for ev in rx {
        match ev {
            Ev::Key(code, value) => l.key(code, value),
            Ev::Click => shared().engine().mouse_down(),
        }
    }
}

/// Keeps the GNOME cache current; reconnects when the extension comes and goes.
fn gnome_thread() {
    let s = shared();
    loop {
        match s.gnome.refresh() {
            Ok(()) => {
                if !s.extension_ok.swap(true, Ordering::Relaxed) {
                    log("GNOME extension connected");
                }
                s.sync_layouts();
                s.apply_app_lang();
                crate::tray::refresh();
                let _ = s.gnome.listen(|focus| {
                    if focus {
                        shared().engine().reset();
                        shared().apply_app_lang();
                    }
                    shared().sync_layouts();
                    crate::tray::refresh();
                });
            }
            Err(e) => {
                if s.extension_ok.swap(false, Ordering::Relaxed) {
                    log(&format!("GNOME extension lost: {e}"));
                }
                s.sync_layouts();
                crate::tray::refresh();
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

pub fn run() {
    if std::env::args().any(|a| a == "--version") {
        println!("raskladka {}", raskladka_core::update::VERSION);
        return;
    }
    let config = config_path();
    let first_run = !config.exists();
    let settings = Settings::load(&config, defaults());
    let debug = settings.debug || std::env::args().any(|a| a == "--debug");
    let mut engine = Engine::new(None, None, Arc::new(Yo::bundled()), settings);
    engine.require_typeable = true;
    let _ = SHARED.set(Shared {
        engine: Mutex::new(engine),
        gnome: Gnome::new(),
        app_lang: Mutex::new(AppLang::default()),
        open_devices: Mutex::new(HashSet::new()),
        config,
        start: Instant::now(),
        debug: AtomicBool::new(debug),
        errors: Mutex::new(Vec::new()),
        extension_ok: AtomicBool::new(false),
        saved_mtime: Mutex::new(None),
        update: Mutex::new(None),
        update_note: Mutex::new(None),
    });
    let s = shared();
    if first_run {
        s.save();
    } else {
        *s.saved_mtime.lock().unwrap() = mtime(&s.config);
    }

    std::thread::spawn(|| {
        let sp: Arc<dyn Speller> = Arc::new(Hunspell::bundled());
        shared().engine().speller = Some(sp);
        log("dictionaries loaded");
    });
    std::thread::spawn(gnome_thread);
    crate::tray::start();
    crate::update::spawn_checker();

    let out = match Out::new() {
        Ok(o) => o,
        Err(e) => {
            let msg = format!("нет доступа к /dev/uinput ({e}): см. README, раздел Linux");
            eprintln!("raskladka: {msg}");
            s.errors.lock().unwrap().push(msg);
            crate::tray::refresh();
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
    };
    let (tx, rx) = channel();
    {
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            let mut errors = Vec::new();
            input::scan(&shared().open_devices, &tx, &mut errors);
            let changed = {
                let mut cur = shared().errors.lock().unwrap();
                let c = *cur != errors;
                *cur = errors;
                c
            };
            if changed {
                for e in shared().errors.lock().unwrap().iter() {
                    eprintln!("raskladka: {e}");
                }
                crate::tray::refresh();
            }
            shared().reload_if_edited();
            std::thread::sleep(Duration::from_secs(2));
        });
    }
    drop(tx);
    key_loop(rx, out);
}
