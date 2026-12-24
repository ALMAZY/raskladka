// SPDX-License-Identifier: GPL-3.0-or-later
//! Tray icon with a menu, and a small settings window. Plain Win32.

use crate::app::shared;
use crate::sys::{self, wide};
use raskladka_core::icon::{render, IconState};
use raskladka_core::settings::{add_word, remove_word, word_entries, WordEntry, WordKind};
use raskladka_core::{AppMode, Lang, Layouts, SelectionHotkey};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_TRAY: u32 = WM_APP + 1;
pub const WM_APP_REFRESH: u32 = WM_APP + 2;
/// Quit (from another thread: after an update the new copy is starting).
const WM_APP_QUIT: u32 = WM_APP + 3;

const CMD_ENABLED: usize = 1;
const CMD_TYPOS: usize = 2;
const CMD_YO: usize = 3;
const CMD_MODE: usize = 10; // + index in AppMode::ALL
const CMD_SETTINGS: usize = 20;
const CMD_QUIT: usize = 21;
const CMD_PAUSE: usize = 22;
const CMD_UPDATE: usize = 23;
const CMD_UPDATE_PAGE: usize = 24;
const CMD_CHECK: usize = 25;
const CMD_MIDWORD: usize = 26;
const CMD_APP_LANG: usize = 100; // 100 = none, then + 1 + index in the layouts

// Settings window controls.
const ID_STATUS: i32 = 100;
const ID_ENABLED: i32 = 101;
const ID_TYPOS: i32 = 102;
const ID_YO: i32 = 103;
const ID_HOTKEY: i32 = 104;
const ID_SND_SWITCH: i32 = 105;
const ID_SND_FIX: i32 = 106;
const ID_AUTOSTART: i32 = 107;
const ID_UPDATES: i32 = 108;
const ID_MIDWORD: i32 = 109;
const ID_APPS: i32 = 200;
const ID_APP_EDIT: i32 = 201;
const ID_APP_MODE: i32 = 202;
const ID_APP_SAVE: i32 = 203;
const ID_APP_REMOVE: i32 = 204;
const ID_APP_LAST: i32 = 205;
const ID_APP_LANG: i32 = 206;
const ID_WORDS: i32 = 300;
const ID_WORD_EDIT: i32 = 301;
const ID_WORD_KIND: i32 = 302;
const ID_WORD_ADD: i32 = 303;
const ID_WORD_REMOVE: i32 = 304;
const ID_WORD_CLEAR: i32 = 305;

thread_local! {
    static MAIN: Cell<HWND> = const { Cell::new(null_mut()) };
    static SETTINGS: Cell<HWND> = const { Cell::new(null_mut()) };
    static ICON: Cell<HICON> = const { Cell::new(null_mut()) };
    static ICON_KEY: Cell<Option<(Option<Lang>, IconState)>> = const { Cell::new(None) };
    static LAST_LANG: Cell<Option<Lang>> = const { Cell::new(None) };
    static LAST_APP: RefCell<Option<String>> = const { RefCell::new(None) };
    static LAYOUT_LIST: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    static APP_KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The window in front and since when.
    static FRONT_SINCE: Cell<Option<(isize, Instant)>> = const { Cell::new(None) };
    static APP_LANGS: RefCell<Vec<Option<Lang>>> = const { RefCell::new(Vec::new()) };
    static WORD_ROWS: RefCell<Vec<WordEntry>> = const { RefCell::new(Vec::new()) };
    static FONT: Cell<HFONT> = const { Cell::new(null_mut()) };
}

fn scale(v: i32) -> i32 {
    let dpi = unsafe { GetDpiForSystem() } as i32;
    v * dpi.max(96) / 96
}

// ---------- Icon ----------

fn make_icon(size: i32, lang: Option<Lang>, state: IconState) -> HICON {
    let px = render(size as usize, lang, state);
    unsafe {
        let mut bi: BITMAPV5HEADER = std::mem::zeroed();
        bi.bV5Size = std::mem::size_of::<BITMAPV5HEADER>() as u32;
        bi.bV5Width = size;
        bi.bV5Height = -size; // top-down
        bi.bV5Planes = 1;
        bi.bV5BitCount = 32;
        bi.bV5Compression = BI_BITFIELDS;
        bi.bV5RedMask = 0x00FF_0000;
        bi.bV5GreenMask = 0x0000_FF00;
        bi.bV5BlueMask = 0x0000_00FF;
        bi.bV5AlphaMask = 0xFF00_0000;
        let dc = GetDC(null_mut());
        let mut bits: *mut c_void = null_mut();
        let color = CreateDIBSection(dc, &bi as *const _ as *const BITMAPINFO, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), dc);
        if color.is_null() || bits.is_null() {
            return LoadIconW(null_mut(), IDI_APPLICATION);
        }
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, px.len());
        for (d, s) in dst.chunks_mut(4).zip(px.chunks(4)) {
            d.copy_from_slice(&[s[2], s[1], s[0], s[3]]); // RGBA -> BGRA
        }
        let mask_bits = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
        let mask = CreateBitmap(size, size, 1, 1, mask_bits.as_ptr() as *const c_void);
        let ii = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&ii);
        DeleteObject(color as HGDIOBJ);
        DeleteObject(mask as HGDIOBJ);
        icon
    }
}

fn icon_state() -> (Option<Lang>, IconState) {
    let s = shared();
    let ours = {
        let (hwnd, _, _) = sys::foreground();
        hwnd == MAIN.get() as isize || hwnd == SETTINGS.get() as isize
    };
    let lang = if ours { LAST_LANG.get() } else { s.current_lang() };
    LAST_LANG.set(lang);
    let e = s.engine();
    let app = LAST_APP.with(|a| a.borrow().clone());
    let state = if !s.hook_ok.load(Ordering::Relaxed) || e.layouts.is_none() {
        IconState::Error
    } else if s.paused.load(Ordering::Relaxed) || !e.settings.enabled || e.settings.mode(app.as_deref()) != AppMode::Full {
        IconState::Paused
    } else {
        IconState::Active
    };
    (lang, state)
}

/// Redraws the tray icon and the settings window (from any thread).
pub fn refresh() {
    let hwnd = shared().ui_hwnd.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe { PostMessageW(hwnd as HWND, WM_APP_REFRESH, 0, 0) };
    }
}

/// Quits Raskladka (from any thread).
pub fn quit() {
    let hwnd = shared().ui_hwnd.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe { PostMessageW(hwnd as HWND, WM_APP_QUIT, 0, 0) };
    }
}

/// A balloon notification from the tray icon (from any thread).
pub fn notify(title: &str, text: &str) {
    let hwnd = shared().ui_hwnd.load(Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd as HWND;
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    for (d, s) in nid.szInfoTitle.iter_mut().zip(title.encode_utf16().take(63)) {
        *d = s;
    }
    for (d, s) in nid.szInfo.iter_mut().zip(text.encode_utf16().take(255)) {
        *d = s;
    }
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

fn tray_data() -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = MAIN.get();
    nid.uID = 1;
    nid
}

fn update_tray(add: bool) {
    let key = icon_state();
    if !add && ICON_KEY.get() == Some(key) {
        return;
    }
    ICON_KEY.set(Some(key));
    let (lang, state) = key;
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let icon = make_icon(size, lang, state);
    let mut nid = tray_data();
    nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    nid.uCallbackMessage = WM_APP_TRAY;
    nid.hIcon = icon;
    let tip = match (state, lang) {
        (IconState::Error, _) => "Raskladka — нужна помощь (откройте меню)".to_string(),
        (_, Some(l)) if shared().paused.load(Ordering::Relaxed) => format!("Raskladka — {} (пауза)", l.code().to_uppercase()),
        (_, Some(l)) => format!("Raskladka — {}", l.code().to_uppercase()),
        (_, None) => "Raskladka".to_string(),
    };
    for (d, s) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *d = s;
    }
    unsafe {
        if add || Shell_NotifyIconW(NIM_MODIFY, &nid) == 0 {
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
        let old = ICON.replace(icon);
        if !old.is_null() {
            DestroyIcon(old);
        }
    }
}

// ---------- Tray menu ----------

fn append(menu: HMENU, flags: u32, id: usize, text: &str) {
    let w = wide(text);
    unsafe { AppendMenuW(menu, flags, id, w.as_ptr()) };
}

fn hotkey_label(h: SelectionHotkey) -> String {
    match h {
        SelectionHotkey::Off => "перевод выделенного выключен".into(),
        _ => format!("{}  перевести выделенное (ещё раз: следующая раскладка)", h.title()),
    }
}

fn show_menu(hwnd: HWND) {
    let s = shared();
    let (enabled, midword, typos, yo, hotkey, ready) = {
        let e = s.engine();
        let st = &e.settings;
        (st.enabled, st.midword, st.typos, st.yo, st.selection_hotkey, e.layouts.is_some())
    };
    let app = LAST_APP.with(|a| a.borrow().clone());
    let (mode, app_lang) = {
        let e = s.engine();
        (e.settings.mode(app.as_deref()), e.settings.app_lang(app.as_deref()))
    };
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        let m = CreatePopupMenu();
        if !s.hook_ok.load(Ordering::Relaxed) {
            append(m, MF_GRAYED, 0, "Перехват клавиатуры не запустился");
            append(m, MF_SEPARATOR, 0, "");
        }
        if !ready {
            append(m, MF_GRAYED, 0, "Добавьте вторую раскладку");
            append(m, MF_SEPARATOR, 0, "");
        }
        let paused = s.paused.load(Ordering::Relaxed);
        if paused {
            append(m, MF_GRAYED, 0, "На паузе: ничего не меняется");
            append(m, MF_SEPARATOR, 0, "");
        }
        append(m, MF_STRING | check(enabled), CMD_ENABLED, "Автопереключение");
        let mid_flags = if enabled { MF_STRING | check(midword) } else { MF_GRAYED | check(midword) };
        append(m, mid_flags, CMD_MIDWORD, "Менять во время набора");
        append(m, MF_STRING | check(typos), CMD_TYPOS, "Исправлять опечатки");
        append(m, MF_STRING | check(yo), CMD_YO, "Ставить ё");
        if let Some(app) = &app {
            append(m, MF_SEPARATOR, 0, "");
            let sub = CreatePopupMenu();
            for (i, md) in AppMode::ALL.iter().enumerate() {
                append(sub, MF_STRING | check(*md == mode), CMD_MODE + i, md.title());
            }
            append(m, MF_POPUP, sub as usize, &format!("В «{app}»: {}", mode.title()));
            let langs = CreatePopupMenu();
            for (i, l) in app_lang_choices(app_lang).iter().enumerate() {
                append(langs, MF_STRING | check(*l == app_lang), CMD_APP_LANG + i, &app_lang_title(*l));
            }
            append(m, MF_POPUP, langs as usize, &format!("Язык в «{app}»: {}", app_lang_title(app_lang).to_lowercase()));
        }
        append(m, MF_SEPARATOR, 0, "");
        append(m, MF_GRAYED, 0, "⇧⇧  отменить / перевести последнее слово");
        append(m, MF_GRAYED, 0, &hotkey_label(hotkey));
        append(m, MF_SEPARATOR, 0, "");
        let update = s.update.lock().unwrap().clone();
        match &update {
            Some(r) if s.updating.load(Ordering::Relaxed) => append(m, MF_GRAYED, 0, &format!("Обновляю до {}…", r.version)),
            Some(r) if crate::update::can_install(r) => append(m, MF_STRING, CMD_UPDATE, &format!("Обновить до {}", r.version)),
            Some(r) => append(m, MF_STRING, CMD_UPDATE_PAGE, &format!("Доступна версия {}: открыть страницу", r.version)),
            None => append(m, MF_STRING, CMD_CHECK, "Проверить обновления"),
        }
        append(m, MF_STRING, CMD_SETTINGS, "Настройки…");
        append(m, MF_STRING, CMD_PAUSE, if paused { "Продолжить" } else { "Пауза" });
        append(m, MF_STRING, CMD_QUIT, "Выйти");

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0, hwnd, null()) as usize;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(m);
        on_menu(cmd, app.as_deref());
    }
}

fn on_menu(cmd: usize, app: Option<&str>) {
    let s = shared();
    match cmd {
        CMD_ENABLED | CMD_MIDWORD | CMD_TYPOS | CMD_YO => {
            {
                let mut e = s.engine();
                match cmd {
                    CMD_ENABLED => e.settings.enabled = !e.settings.enabled,
                    CMD_MIDWORD => e.settings.midword = !e.settings.midword,
                    CMD_TYPOS => e.settings.typos = !e.settings.typos,
                    _ => e.settings.yo = !e.settings.yo,
                }
                e.reset();
            }
            s.save();
        }
        c if (CMD_MODE..CMD_MODE + 3).contains(&c) => {
            if let Some(app) = app {
                s.engine().settings.set_mode(app, Some(AppMode::ALL[c - CMD_MODE]));
                s.engine().reset();
                s.save();
            }
        }
        c if (CMD_APP_LANG..CMD_APP_LANG + 100).contains(&c) => {
            if let Some(app) = app {
                {
                    let mut e = s.engine();
                    let old = e.settings.app_lang(Some(app));
                    let Some(l) = app_lang_choices_of(e.layouts.as_ref(), old).get(c - CMD_APP_LANG).copied() else { return };
                    e.settings.set_app_lang(app, l);
                }
                s.app_lang.lock().unwrap().refresh();
                s.save();
                refresh_settings();
            }
        }
        CMD_SETTINGS => open_settings(),
        CMD_UPDATE => crate::update::start_install(),
        CMD_UPDATE_PAGE => crate::update::open_page(),
        CMD_CHECK => {
            std::thread::spawn(|| crate::update::run_check(true));
        }
        CMD_PAUSE => s.set_paused(!s.paused.load(Ordering::Relaxed)),
        CMD_QUIT => unsafe {
            let nid = tray_data();
            Shell_NotifyIconW(NIM_DELETE, &nid);
            PostQuitMessage(0);
        },
        _ => return,
    }
    update_tray(false);
    refresh_settings();
}

// ---------- Main (hidden) window ----------

/// Polls what has no notification: the layout list and the program in front.
fn on_timer() {
    let s = shared();
    let list = sys::layout_list();
    let changed = LAYOUT_LIST.with(|l| {
        let mut l = l.borrow_mut();
        let c = *l != list;
        *l = list;
        c
    });
    if changed {
        s.reload_layouts();
        refresh_settings();
    }
    let (hwnd, _, pid) = sys::foreground();
    if hwnd != 0 && hwnd != MAIN.get() as isize && hwnd != SETTINGS.get() as isize && pid != std::process::id() {
        if let Some(app) = sys::exe_name(pid) {
            if settled(hwnd) {
                s.apply_app_lang(&app);
            }
            LAST_APP.with(|a| *a.borrow_mut() = Some(app));
        }
    }
    update_tray(false);
}

/// True once `hwnd` has been in front for a moment. Right after the change its thread may
/// still report the layout it had the last time; a second look is scheduled.
fn settled(hwnd: isize) -> bool {
    let (seen, since) = FRONT_SINCE.get().unwrap_or((0, Instant::now()));
    if seen != hwnd {
        FRONT_SINCE.set(Some((hwnd, Instant::now())));
        unsafe { SetTimer(MAIN.get(), 2, 120, None) };
        return false;
    }
    since.elapsed() >= Duration::from_millis(100)
}

/// Another window came to the front: no need to wait for the timer.
unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    on_timer();
}

/// The languages a program can start in: "do not change", then the installed ones, then
/// the one already set if its layout is gone.
fn app_lang_choices_of(layouts: Option<&Layouts>, set: Option<Lang>) -> Vec<Option<Lang>> {
    let mut v = vec![None];
    v.extend(layouts.into_iter().flat_map(|l| l.langs()).map(Some));
    if !v.contains(&set) {
        v.push(set);
    }
    v
}

fn app_lang_choices(set: Option<Lang>) -> Vec<Option<Lang>> {
    app_lang_choices_of(shared().engine().layouts.as_ref(), set)
}

fn app_lang_title(l: Option<Lang>) -> String {
    l.map_or("Не менять".to_string(), |l| l.title())
}

/// Fills the language box for a program and selects its language.
fn fill_app_lang(set: Option<Lang>) {
    let list = app_lang_choices(set);
    let titles: Vec<String> = list.iter().map(|l| app_lang_title(*l)).collect();
    combo_fill(ID_APP_LANG, &titles.iter().map(String::as_str).collect::<Vec<_>>(), list.iter().position(|l| *l == set).unwrap_or(0));
    APP_LANGS.with(|a| *a.borrow_mut() = list);
}

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_APP_TRAY => {
            match lparam as u32 {
                WM_LBUTTONUP | WM_RBUTTONUP => show_menu(hwnd),
                WM_LBUTTONDBLCLK => open_settings(),
                _ => {}
            }
            0
        }
        WM_APP_REFRESH => {
            update_tray(false);
            refresh_settings();
            0
        }
        WM_APP_QUIT => {
            let nid = tray_data();
            Shell_NotifyIconW(NIM_DELETE, &nid);
            PostQuitMessage(0);
            0
        }
        WM_TIMER => {
            if wparam == 2 {
                KillTimer(hwnd, 2);
            }
            on_timer();
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        m if m == TASKBAR_CREATED.get() && m != 0 => {
            update_tray(true);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------- Settings window ----------

#[allow(clippy::too_many_arguments)]
fn ctl(parent: HWND, class: &str, text: &str, style: u32, ex: u32, id: i32, x: i32, y: i32, w: i32, h: i32) -> HWND {
    let (c, t) = (wide(class), wide(text));
    unsafe {
        let hwnd = CreateWindowExW(
            ex,
            c.as_ptr(),
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            scale(x),
            scale(y),
            scale(w),
            scale(h),
            parent,
            id as usize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(hwnd, WM_SETFONT, FONT.get() as WPARAM, 1);
        hwnd
    }
}

fn item(id: i32) -> HWND {
    unsafe { GetDlgItem(SETTINGS.get(), id) }
}

fn set_check(id: i32, on: bool) {
    unsafe { SendMessageW(item(id), BM_SETCHECK, on as usize, 0) };
}

fn checked(id: i32) -> bool {
    unsafe { SendMessageW(item(id), BM_GETCHECK, 0, 0) == 1 }
}

fn combo_fill(id: i32, items: &[&str], sel: usize) {
    let h = item(id);
    unsafe {
        SendMessageW(h, CB_RESETCONTENT, 0, 0);
        for i in items {
            let w = wide(i);
            SendMessageW(h, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        }
        SendMessageW(h, CB_SETCURSEL, sel, 0);
    }
}

fn combo_sel(id: i32) -> usize {
    unsafe { SendMessageW(item(id), CB_GETCURSEL, 0, 0) }.max(0) as usize
}

fn list_fill(id: i32, items: &[String]) {
    let h = item(id);
    unsafe {
        SendMessageW(h, LB_RESETCONTENT, 0, 0);
        for i in items {
            let w = wide(i);
            SendMessageW(h, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        }
    }
}

fn list_sel(id: i32) -> Option<usize> {
    let r = unsafe { SendMessageW(item(id), LB_GETCURSEL, 0, 0) };
    (r >= 0).then_some(r as usize)
}

fn text_of(id: i32) -> String {
    unsafe {
        let h = item(id);
        let n = GetWindowTextLengthW(h);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn set_text(id: i32, s: &str) {
    let w = wide(s);
    unsafe { SetWindowTextW(item(id), w.as_ptr()) };
}

fn status_text() -> String {
    let s = shared();
    let e = s.engine();
    let mut lines = vec![if s.hook_ok.load(Ordering::Relaxed) {
        format!("Перехват клавиатуры: работает. Версия {}{}.", raskladka_core::update::VERSION,
            s.update.lock().unwrap().as_ref().map_or(String::new(), |r| format!(", доступна {}", r.version)))
    } else {
        "Перехват клавиатуры НЕ запустился. Перезапустите Raskladka.".to_string()
    }];
    match &e.layouts {
        Some(l) => {
            let many = l.iter().count() > 2;
            let names: Vec<String> = l
                .iter()
                .map(|x| if many { x.lang.code().to_uppercase() } else { format!("{} ({})", x.lang.code().to_uppercase(), x.id) })
                .collect();
            let no_dict: Vec<String> = match &e.speller {
                Some(sp) => l.langs().filter(|x| !sp.has(*x)).map(|x| x.code().to_uppercase()).collect(),
                None => Vec::new(),
            };
            let no_dict = if no_dict.is_empty() { String::new() } else { format!(" Без словаря: {}.", no_dict.join(", ")) };
            lines.push(format!("Раскладки: {}.{no_dict} Словарь ё: {} форм.", names.join(", "), e.yo.len()));
        }
        None => lines.push("Раскладки: нужны хотя бы две, добавьте в Параметры → Время и язык → Язык.".into()),
    }
    if e.speller.is_none() {
        lines.push("Словари загружаются…".into());
    }
    lines.join("\r\n")
}

fn hotkey_index(h: SelectionHotkey) -> usize {
    SelectionHotkey::ALL.iter().position(|x| *x == h).unwrap_or(0)
}

fn sound_index(name: &str) -> usize {
    sys::sounds().iter().position(|(n, _)| n == name).unwrap_or(0)
}

/// Puts the current settings into the window's controls.
fn refresh_settings() {
    if SETTINGS.get().is_null() {
        return;
    }
    let s = shared();
    set_text(ID_STATUS, &status_text());
    let (st, layouts) = {
        let e = s.engine();
        (e.settings.clone(), e.layouts.clone())
    };
    set_check(ID_ENABLED, st.enabled);
    set_check(ID_MIDWORD, st.midword);
    set_check(ID_TYPOS, st.typos);
    set_check(ID_YO, st.yo);
    set_check(ID_AUTOSTART, sys::autostart_enabled());
    set_check(ID_UPDATES, st.updates);
    unsafe {
        SendMessageW(item(ID_HOTKEY), CB_SETCURSEL, hotkey_index(st.selection_hotkey), 0);
        SendMessageW(item(ID_SND_SWITCH), CB_SETCURSEL, sound_index(&st.switch_sound), 0);
        SendMessageW(item(ID_SND_FIX), CB_SETCURSEL, sound_index(&st.fix_sound), 0);
    }
    let keys = st.apps();
    let row = |k: &String| {
        let lang = st.app_lang(Some(k)).map_or(String::new(), |l| format!(", язык: {}", l.title().to_lowercase()));
        format!("{k}  —  {}{lang}", st.mode(Some(k)).title())
    };
    list_fill(ID_APPS, &keys.iter().map(row).collect::<Vec<_>>());
    APP_KEYS.with(|a| *a.borrow_mut() = keys);
    let rows = layouts.map(|l| word_entries(&st, &l)).unwrap_or_default();
    list_fill(ID_WORDS, &rows.iter().map(|r| format!("{}  —  {}", r.word, r.detail)).collect::<Vec<_>>());
    WORD_ROWS.with(|w| *w.borrow_mut() = rows);
}

fn build_settings(hwnd: HWND) {
    const BS_GROUPBOX_: u32 = BS_GROUPBOX as u32;
    const CHECK: u32 = BS_AUTOCHECKBOX as u32 | WS_TABSTOP;
    const COMBO: u32 = CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP;
    const LIST: u32 = LBS_NOTIFY as u32 | WS_VSCROLL | WS_BORDER | WS_TABSTOP;
    const EDIT: u32 = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
    const BUTTON: u32 = BS_PUSHBUTTON as u32 | WS_TABSTOP;
    let st = 0u32; // static

    // Left column.
    ctl(hwnd, "STATIC", "", st, 0, ID_STATUS, 16, 10, 380, 52);
    ctl(hwnd, "BUTTON", "Автоматически", BS_GROUPBOX_, 0, -1, 16, 66, 380, 124);
    ctl(hwnd, "BUTTON", "Переключать раскладку (ghbdtn → привет)", CHECK, 0, ID_ENABLED, 28, 86, 360, 22);
    ctl(hwnd, "BUTTON", "Менять во время набора (ghbd → прив…)", CHECK, 0, ID_MIDWORD, 44, 110, 344, 22);
    ctl(hwnd, "BUTTON", "Исправлять опечатки (превет → привет)", CHECK, 0, ID_TYPOS, 28, 134, 360, 22);
    ctl(hwnd, "BUTTON", "Ставить ё (еще → ещё)", CHECK, 0, ID_YO, 28, 158, 360, 22);

    ctl(hwnd, "BUTTON", "Клавиши", BS_GROUPBOX_, 0, -1, 16, 198, 380, 84);
    ctl(hwnd, "STATIC", "⇧⇧ (дважды Shift): отменить замену / перевести последнее слово", st, 0, -1, 28, 218, 360, 34);
    ctl(hwnd, "STATIC", "Перевод выделенного:", st, 0, -1, 28, 253, 160, 20);
    ctl(hwnd, "COMBOBOX", "", COMBO, 0, ID_HOTKEY, 196, 249, 188, 200);

    ctl(hwnd, "BUTTON", "Звуки", BS_GROUPBOX_, 0, -1, 16, 290, 380, 84);
    ctl(hwnd, "STATIC", "При переключении:", st, 0, -1, 28, 314, 160, 20);
    ctl(hwnd, "COMBOBOX", "", COMBO, 0, ID_SND_SWITCH, 196, 310, 188, 200);
    ctl(hwnd, "STATIC", "При исправлении и ё:", st, 0, -1, 28, 344, 160, 20);
    ctl(hwnd, "COMBOBOX", "", COMBO, 0, ID_SND_FIX, 196, 340, 188, 200);

    ctl(hwnd, "BUTTON", "Обучение", BS_GROUPBOX_, 0, -1, 16, 382, 380, 104);
    ctl(
        hwnd,
        "STATIC",
        "⇧⇧ после замены — слово запоминается и больше не меняется. Стёрли замену и набрали слово заново — тоже запоминается. ⇧⇧ по слову без замены — в следующий раз оно переключится само.",
        st,
        0,
        -1,
        28,
        402,
        360,
        78,
    );
    ctl(hwnd, "BUTTON", "Запускать при входе в Windows", CHECK, 0, ID_AUTOSTART, 16, 496, 380, 22);
    ctl(hwnd, "BUTTON", "Проверять обновления (раз в день спрашивает GitHub номер версии)", CHECK, 0, ID_UPDATES, 16, 522, 788, 22);

    // Right column: programs.
    ctl(hwnd, "BUTTON", "Программы", BS_GROUPBOX_, 0, -1, 412, 10, 392, 240);
    ctl(hwnd, "STATIC", "Где Raskladka работает иначе. Все остальные — «Всё».", st, 0, -1, 424, 30, 370, 20);
    ctl(hwnd, "LISTBOX", "", LIST, 0, ID_APPS, 424, 52, 368, 80);
    ctl(hwnd, "EDIT", "", EDIT, WS_EX_CLIENTEDGE, ID_APP_EDIT, 424, 138, 150, 24);
    ctl(hwnd, "COMBOBOX", "", COMBO, 0, ID_APP_MODE, 580, 138, 212, 200);
    ctl(hwnd, "STATIC", "Язык при входе:", st, 0, -1, 424, 176, 150, 20);
    ctl(hwnd, "COMBOBOX", "", COMBO, 0, ID_APP_LANG, 580, 172, 212, 200);
    ctl(hwnd, "BUTTON", "Сохранить", BUTTON, 0, ID_APP_SAVE, 424, 206, 100, 28);
    ctl(hwnd, "BUTTON", "Удалить", BUTTON, 0, ID_APP_REMOVE, 530, 206, 100, 28);
    ctl(hwnd, "BUTTON", "Последняя программа", BUTTON, 0, ID_APP_LAST, 636, 206, 156, 28);

    // Right column: words.
    ctl(hwnd, "BUTTON", "Слова", BS_GROUPBOX_, 0, -1, 412, 258, 392, 260);
    ctl(hwnd, "STATIC", "Выученные и добавленные слова. Слово пишется так, как набирается (ghbdtn).", st, 0, -1, 424, 278, 370, 34);
    ctl(hwnd, "LISTBOX", "", LIST, 0, ID_WORDS, 424, 314, 368, 120);
    ctl(hwnd, "EDIT", "", EDIT, WS_EX_CLIENTEDGE, ID_WORD_EDIT, 424, 442, 150, 24);
    ctl(hwnd, "COMBOBOX", "", COMBO, 0, ID_WORD_KIND, 580, 442, 212, 200);
    ctl(hwnd, "BUTTON", "Добавить", BUTTON, 0, ID_WORD_ADD, 424, 478, 100, 28);
    ctl(hwnd, "BUTTON", "Удалить", BUTTON, 0, ID_WORD_REMOVE, 530, 478, 100, 28);
    ctl(hwnd, "BUTTON", "Очистить всё", BUTTON, 0, ID_WORD_CLEAR, 636, 478, 156, 28);

    combo_fill(ID_HOTKEY, &SelectionHotkey::ALL.map(|h| h.title()), 0);
    let sounds: Vec<&str> = sys::sounds().iter().map(|(_, t)| t.as_str()).collect();
    combo_fill(ID_SND_SWITCH, &sounds, 0);
    combo_fill(ID_SND_FIX, &sounds, 0);
    combo_fill(ID_APP_MODE, &AppMode::ALL.map(|m| m.title()), 2);
    fill_app_lang(None);
    combo_fill(ID_WORD_KIND, &WordKind::ALL.map(|k| k.title()), 0);
}

fn on_settings_command(id: i32, code: u32) {
    let s = shared();
    let mut changed = true;
    match (id, code) {
        (ID_ENABLED | ID_MIDWORD | ID_TYPOS | ID_YO, BN_CLICKED) => {
            let mut e = s.engine();
            e.settings.enabled = checked(ID_ENABLED);
            e.settings.midword = checked(ID_MIDWORD);
            e.settings.typos = checked(ID_TYPOS);
            e.settings.yo = checked(ID_YO);
            e.reset();
        }
        (ID_UPDATES, BN_CLICKED) => s.engine().settings.updates = checked(ID_UPDATES),
        (ID_AUTOSTART, BN_CLICKED) => {
            sys::set_autostart(checked(ID_AUTOSTART));
            changed = false;
        }
        (ID_HOTKEY, CBN_SELCHANGE) => s.engine().settings.selection_hotkey = SelectionHotkey::ALL[combo_sel(ID_HOTKEY).min(2)],
        (ID_SND_SWITCH | ID_SND_FIX, CBN_SELCHANGE) => {
            let list = sys::sounds();
            let name = list[combo_sel(id).min(list.len() - 1)].0.clone();
            sys::play(&name);
            let mut e = s.engine();
            if id == ID_SND_SWITCH {
                e.settings.switch_sound = name;
            } else {
                e.settings.fix_sound = name;
            }
        }
        (ID_APPS, LBN_SELCHANGE) => {
            if let Some(i) = list_sel(ID_APPS) {
                let key = APP_KEYS.with(|a| a.borrow().get(i).cloned());
                if let Some(k) = key {
                    let (mode, lang) = {
                        let e = s.engine();
                        (e.settings.mode(Some(&k)), e.settings.app_lang(Some(&k)))
                    };
                    fill_app_lang(lang);
                    set_text(ID_APP_EDIT, &k);
                    unsafe { SendMessageW(item(ID_APP_MODE), CB_SETCURSEL, AppMode::ALL.iter().position(|m| *m == mode).unwrap_or(2), 0) };
                }
            }
            changed = false;
        }
        (ID_APP_SAVE, BN_CLICKED) | (1, _) if id != 1 || unsafe { GetFocus() } == item(ID_APP_EDIT) => {
            let name = text_of(ID_APP_EDIT).trim().to_lowercase();
            if name.is_empty() {
                return;
            }
            let mode = AppMode::ALL[combo_sel(ID_APP_MODE).min(2)];
            let lang = APP_LANGS.with(|a| a.borrow().get(combo_sel(ID_APP_LANG)).copied().flatten());
            {
                let mut e = s.engine();
                e.settings.set_mode(&name, Some(mode));
                e.settings.set_app_lang(&name, lang);
            }
            s.app_lang.lock().unwrap().refresh();
            fill_app_lang(None);
            set_text(ID_APP_EDIT, "");
        }
        (ID_APP_REMOVE, BN_CLICKED) => {
            let key = list_sel(ID_APPS).and_then(|i| APP_KEYS.with(|a| a.borrow().get(i).cloned()));
            let Some(k) = key else { return };
            s.engine().settings.remove_app(&k);
            s.app_lang.lock().unwrap().refresh();
        }
        (ID_APP_LAST, BN_CLICKED) => {
            let app = LAST_APP.with(|a| a.borrow().clone()).unwrap_or_default();
            set_text(ID_APP_EDIT, &app);
            let lang = s.engine().settings.app_lang(Some(&app));
            fill_app_lang(lang);
            changed = false;
        }
        (ID_WORD_ADD, BN_CLICKED) | (1, _) if id != 1 || unsafe { GetFocus() } == item(ID_WORD_EDIT) => {
            let w = text_of(ID_WORD_EDIT);
            if w.trim().is_empty() {
                return;
            }
            add_word(&mut s.engine().settings, &w, WordKind::ALL[combo_sel(ID_WORD_KIND).min(3)]);
            set_text(ID_WORD_EDIT, "");
        }
        (ID_WORDS, LBN_SELCHANGE) => {
            if let Some(r) = list_sel(ID_WORDS).and_then(|i| WORD_ROWS.with(|w| w.borrow().get(i).cloned())) {
                set_text(ID_WORD_EDIT, &r.word);
                unsafe { SendMessageW(item(ID_WORD_KIND), CB_SETCURSEL, WordKind::ALL.iter().position(|k| *k == r.kind).unwrap_or(0), 0) };
            }
            changed = false;
        }
        (ID_WORD_REMOVE, BN_CLICKED) => {
            let Some(r) = list_sel(ID_WORDS).and_then(|i| WORD_ROWS.with(|w| w.borrow().get(i).cloned())) else { return };
            remove_word(&mut s.engine().settings, &r);
        }
        (ID_WORD_CLEAR, BN_CLICKED) => {
            let mut e = s.engine();
            e.settings.never.clear();
            e.settings.always.clear();
        }
        _ => changed = false,
    }
    if changed {
        s.save();
        refresh_settings();
        update_tray(false);
    }
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            on_settings_command((wparam & 0xFFFF) as i32, ((wparam >> 16) & 0xFFFF) as u32);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            SETTINGS.set(null_mut());
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn open_settings() {
    unsafe {
        let existing = SETTINGS.get();
        if !existing.is_null() {
            ShowWindow(existing, SW_SHOWNORMAL);
            SetForegroundWindow(existing);
            return;
        }
        let class = wide("RaskladkaSettings");
        let title = wide("Raskladka — настройки");
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rc = RECT { left: 0, top: 0, right: scale(820), bottom: scale(556) };
        AdjustWindowRectEx(&mut rc, style, 0, 0);
        let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            style,
            x.max(0),
            y.max(0),
            w,
            h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        SETTINGS.set(hwnd);
        let big = make_icon(GetSystemMetrics(SM_CXICON).max(32), Some(Lang::Ru), IconState::Active);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as LPARAM);
        let small = make_icon(GetSystemMetrics(SM_CXSMICON).max(16), Some(Lang::Ru), IconState::Active);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as LPARAM);
        build_settings(hwnd);
        refresh_settings();
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
}

fn register(name: &str, proc_: WNDPROC) {
    let class = wide(name);
    unsafe {
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: proc_,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(null()),
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);
    }
}

/// Runs the UI message loop on the main thread until "Выйти".
pub fn run(first_run: bool) {
    unsafe {
        let mut ncm: NONCLIENTMETRICSW = std::mem::zeroed();
        ncm.cbSize = std::mem::size_of::<NONCLIENTMETRICSW>() as u32;
        SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, ncm.cbSize, &mut ncm as *mut _ as *mut c_void, 0);
        FONT.set(CreateFontIndirectW(&ncm.lfMessageFont));

        register("RaskladkaMain", Some(main_proc));
        register("RaskladkaSettings", Some(settings_proc));
        let class = wide("RaskladkaMain");
        let main = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        MAIN.set(main);
        shared().ui_hwnd.store(main as isize, Ordering::Relaxed);
        let tc = wide("TaskbarCreated");
        TASKBAR_CREATED.set(RegisterWindowMessageW(tc.as_ptr()));
        LAYOUT_LIST.with(|l| *l.borrow_mut() = sys::layout_list());
        update_tray(true);
        SetTimer(main, 1, 500, None);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null_mut(), Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        if first_run {
            // The tray icon may be hidden in the overflow area: show the settings once.
            open_settings();
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            let sw = SETTINGS.get();
            if !sw.is_null() && IsDialogMessageW(sw, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let nid = tray_data();
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}
