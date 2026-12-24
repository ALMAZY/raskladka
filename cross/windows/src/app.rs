// SPDX-License-Identifier: GPL-3.0-or-later
//! Start-up and state shared by the three threads:
//! the hook thread (keyboard/mouse hooks), the worker (synthetic input, clipboard)
//! and the UI thread (tray icon, settings window).

use crate::sys::{self, Hkls};
use crate::worker::Job;
use raskladka_core::detector::Spellers;
use raskladka_core::{AppLang, AppMode, Ctx, Engine, Hunspell, Lang, SelectionHotkey, Settings, Speller, Yo};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Programs where Raskladka is off by default: terminals and code editors.
pub const DEFAULT_OFF: &[&str] = &[
    "windowsterminal.exe", "conhost.exe", "cmd.exe", "powershell.exe", "pwsh.exe", "mintty.exe",
    "wezterm-gui.exe", "alacritty.exe", "putty.exe", "code.exe", "cursor.exe", "devenv.exe",
    "idea64.exe", "pycharm64.exe", "clion64.exe", "rider64.exe", "webstorm64.exe", "goland64.exe",
];

/// The program in front, as last seen.
#[derive(Default)]
pub struct Front {
    pub hwnd: isize,
    pub app: Option<String>,
    /// Runs as administrator while we do not: our input would be dropped.
    pub blocked: bool,
}

/// The last selection conversion: the hotkey pressed again right away goes on to the next layout.
pub struct Cycle {
    /// What we pasted; the caret is right after it.
    pub text: String,
    /// Its layout.
    pub hkl: isize,
    /// `Shared::events` when it was pasted: anything typed or clicked since ends the cycle.
    pub events: u64,
    pub at: Instant,
}

pub struct Shared {
    pub engine: Mutex<Engine>,
    /// Key presses (not modifiers) and mouse clicks by the user, counted by the hook.
    pub events: AtomicU64,
    pub cycle: Mutex<Option<Cycle>>,
    pub hkls: Mutex<Hkls>,
    /// Locale names ("de-DE") of the languages of the layouts, for the spell checkers.
    pub locales: Mutex<Vec<(Lang, String)>>,
    /// The built-in English and Russian dictionaries, once loaded.
    pub hunspell: OnceLock<Arc<dyn Speller>>,
    pub front: Mutex<Front>,
    /// Programs with a fixed language.
    pub app_lang: Mutex<AppLang>,
    /// Layout we just asked for; the program may take a moment to switch.
    pub pending_switch: Mutex<Option<(Lang, Instant)>>,
    pub jobs: Sender<Job>,
    pub start: Instant,
    pub config: PathBuf,
    pub hook_ok: AtomicBool,
    /// "Пауза" in the tray menu: keys pass through untouched until "Продолжить".
    pub paused: AtomicBool,
    /// A newer release, once a check found one.
    pub update: Mutex<Option<raskladka_core::update::Release>>,
    /// An update is being downloaded and installed.
    pub updating: AtomicBool,
    pub ui_hwnd: AtomicIsize,
    pub debug: AtomicBool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

pub fn shared() -> &'static Shared {
    SHARED.get().expect("shared state")
}

pub fn defaults() -> Settings {
    Settings::with_defaults(DEFAULT_OFF, SelectionHotkey::CtrlShift)
}

impl Shared {
    pub fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Current layout, trusting our own recent switch request for a moment.
    pub fn current_lang(&self) -> Option<Lang> {
        let actual = self.hkls.lock().unwrap().lang_of(sys::current_hkl());
        let mut p = self.pending_switch.lock().unwrap();
        match *p {
            Some((l, t)) if t.elapsed() < Duration::from_millis(400) => {
                if actual == Some(l) {
                    *p = None;
                }
                Some(l)
            }
            _ => {
                *p = None;
                actual
            }
        }
    }

    /// Refreshes the foreground program; on a change, forgets the word state.
    pub fn update_front(&self, engine: &mut Engine) -> (Option<String>, bool) {
        let (hwnd, _, pid) = sys::foreground();
        let mut f = self.front.lock().unwrap();
        if f.hwnd != hwnd {
            f.hwnd = hwnd;
            f.app = sys::exe_name(pid);
            // Our own settings window counts as "off", like a blocked program.
            f.blocked = pid == std::process::id() || sys::input_blocked(pid);
            engine.reset();
        }
        (f.app.clone(), f.blocked)
    }

    /// Context for an engine call. Takes the engine so the caller holds one lock.
    pub fn ctx(&self, engine: &mut Engine) -> Ctx {
        let (app, blocked) = self.update_front(engine);
        let mode = if blocked { AppMode::Off } else { engine.settings.mode(app.as_deref()) };
        Ctx::new(self.current_lang(), mode, self.now())
    }

    /// `app` came to the front: sets its fixed language, or brings back the one from before.
    pub fn apply_app_lang(&self, app: &str) {
        if self.paused.load(Ordering::Relaxed) {
            return;
        }
        let current = self.current_lang();
        let to = {
            let e = self.engine();
            self.app_lang.lock().unwrap().front(&e.settings, app, current, sys::layout_per_window())
        };
        if let Some(l) = to {
            log(&format!("{app}: language {l}"));
            self.switch_to(l);
            self.engine().reset();
        }
    }

    pub fn switch_to(&self, l: Lang) {
        let hkl = self.hkls.lock().unwrap().get(l);
        self.switch_hkl(hkl);
    }

    /// Switches to any installed layout; remembers the request if Raskladka uses that layout.
    pub fn switch_hkl(&self, hkl: isize) {
        sys::switch_layout(hkl);
        if let Some(l) = self.hkls.lock().unwrap().lang_of(hkl) {
            *self.pending_switch.lock().unwrap() = Some((l, Instant::now()));
        }
    }

    /// Pauses or resumes Raskladka without quitting; either way the word state is forgotten.
    pub fn set_paused(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
        *self.cycle.lock().unwrap() = None;
        self.engine().reset();
    }

    /// Saves settings now.
    pub fn save(&self) {
        let s = {
            let mut e = self.engine();
            e.dirty = false;
            self.debug.store(e.settings.debug, Ordering::Relaxed);
            e.settings.clone()
        };
        if let Err(err) = s.save(&self.config) {
            log(&format!("save settings: {err}"));
        }
    }

    /// Re-reads the installed layouts (the user may add or remove one) and, in the
    /// background, the spell checkers of their languages.
    pub fn reload_layouts(&self) {
        let (layouts, hkls, locales) = sys::read_layouts();
        *self.hkls.lock().unwrap() = hkls;
        *self.locales.lock().unwrap() = locales;
        {
            let mut e = self.engine();
            e.layouts = layouts;
            e.reset();
        }
        if self.hunspell.get().is_some() {
            std::thread::spawn(install_spellers);
        }
    }
}

/// Writes to %APPDATA%\Raskladka\raskladka.log when "debug" is on in config.json.
/// Logs key codes only, never text.
pub fn log(msg: &str) {
    let Some(s) = SHARED.get() else { return };
    if !s.debug.load(Ordering::Relaxed) {
        return;
    }
    use std::io::Write;
    let path = s.config.with_file_name("raskladka.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{:.3} {msg}", s.now());
    }
}

/// The built-in dictionaries plus the Windows spell checkers of the other languages.
fn install_spellers() {
    let s = shared();
    let Some(hunspell) = s.hunspell.get().cloned() else { return };
    let locales = s.locales.lock().unwrap().clone();
    let win = crate::spell::WinSpeller::new(&locales);
    let langs: Vec<String> = locales.iter().filter(|(l, _)| win.has(*l)).map(|(_, n)| n.clone()).collect();
    let sp: Arc<dyn Speller> = Arc::new(Spellers(vec![hunspell, Arc::new(win)]));
    s.engine().speller = Some(sp);
    log(&format!("dictionaries loaded; Windows spell checkers: {}", langs.join(", ")));
    let hwnd = s.ui_hwnd.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd as _, crate::ui::WM_APP_REFRESH, 0, 0) };
    }
}

pub fn run() {
    // After an update the old copy may still be quitting: wait for it, remove its file.
    crate::update::after_start();
    // One instance only.
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = sys::wide("Local\\RaskladkaSingleInstance");
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
    }

    let config = sys::config_dir().join("config.json");
    let first_run = !config.exists();
    let settings = Settings::load(&config, defaults());
    let debug = settings.debug;
    let (layouts, hkls, locales) = sys::read_layouts();
    let yo = Arc::new(Yo::bundled());
    let engine = Engine::new(layouts, None, yo, settings);
    let (tx, rx) = std::sync::mpsc::channel();

    let _ = SHARED.set(Shared {
        engine: Mutex::new(engine),
        events: AtomicU64::new(0),
        cycle: Mutex::new(None),
        hkls: Mutex::new(hkls),
        locales: Mutex::new(locales),
        hunspell: OnceLock::new(),
        front: Mutex::new(Front::default()),
        app_lang: Mutex::new(AppLang::default()),
        pending_switch: Mutex::new(None),
        jobs: tx,
        start: Instant::now(),
        config,
        hook_ok: AtomicBool::new(false),
        paused: AtomicBool::new(false),
        update: Mutex::new(None),
        updating: AtomicBool::new(false),
        ui_hwnd: AtomicIsize::new(0),
        debug: AtomicBool::new(debug),
    });
    if first_run {
        shared().save();
    }

    // Dictionaries take a moment; automatic changes start once they are ready.
    std::thread::spawn(|| {
        let _ = shared().hunspell.set(Arc::new(Hunspell::bundled()));
        install_spellers();
    });
    crate::worker::spawn(rx);
    crate::hook::spawn();
    crate::update::spawn_checker();
    crate::ui::run(first_run);
    shared().save();
}
