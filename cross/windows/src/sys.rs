// SPDX-License-Identifier: GPL-3.0-or-later
//! Thin wrappers over Win32: synthetic input, layouts, foreground program,
//! password fields, clipboard, sounds, autostart.

use raskladka_core::layout::{keys, Lang, Layout, Layouts, US};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::LCIDToLocaleName;
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Tags our own synthetic events ("RASK"), so the hook lets them through.
pub const MARKER: usize = 0x5241_534B;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------- Synthetic input ----------

fn key_input(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: MARKER } },
    }
}

fn send(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

fn tap(vk: u16, extended: bool) -> [INPUT; 2] {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let ext = if extended { KEYEVENTF_EXTENDEDKEY } else { 0 };
    [key_input(vk, scan, ext), key_input(vk, scan, ext | KEYEVENTF_KEYUP)]
}

pub fn backspaces(n: usize) {
    let v: Vec<INPUT> = (0..n).flat_map(|_| tap(VK_BACK, false)).collect();
    send(&v);
}

/// Types text as Unicode characters; independent of the active layout.
pub fn type_text(s: &str) {
    let mut v = Vec::new();
    for ch in s.chars() {
        match ch {
            '\n' => v.extend(tap(VK_RETURN, false)),
            '\t' => v.extend(tap(VK_TAB, false)),
            _ => {
                let mut buf = [0u16; 2];
                for unit in ch.encode_utf16(&mut buf) {
                    v.push(key_input(0, *unit, KEYEVENTF_UNICODE));
                    v.push(key_input(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                }
            }
        }
    }
    send(&v);
}

/// Re-sends a swallowed boundary key (key-down only: the real key-up follows on its own).
pub fn resend_boundary(key: u16) {
    let (vk, ext) = match key {
        keys::SPACE => (VK_SPACE, false),
        keys::TAB => (VK_TAB, false),
        keys::KP_ENTER => (VK_RETURN, true),
        _ => (VK_RETURN, false),
    };
    send(&tap(vk, ext)[..1]);
}

/// Shift+Left `n` times: selects the `n` characters before the caret.
pub fn select_left(n: usize) {
    let [sd, su] = tap(VK_SHIFT, false);
    let mut v = vec![sd];
    v.extend((0..n).flat_map(|_| tap(VK_LEFT, true)));
    v.push(su);
    send(&v);
}

/// Right arrow: drops a selection, leaving the caret at its end.
pub fn collapse_right() {
    send(&tap(VK_RIGHT, true));
}

/// Ctrl+<vk>, e.g. Ctrl+C.
pub fn ctrl_combo(vk: u16) {
    let mut v = Vec::new();
    let [cd, cu] = tap(VK_CONTROL, false);
    let [kd, ku] = tap(vk, false);
    v.extend([cd, kd, ku, cu]);
    send(&v);
}

// ---------- Layouts ----------

/// The layout (HKL) Raskladka uses for each language.
#[derive(Clone, Debug, Default)]
pub struct Hkls(Vec<(Lang, isize)>);

impl Hkls {
    pub fn get(&self, l: Lang) -> isize {
        self.0.iter().find(|(x, _)| *x == l).map_or(0, |(_, h)| *h)
    }
    pub fn lang_of(&self, hkl: isize) -> Option<Lang> {
        if hkl == 0 {
            return None;
        }
        self.0.iter().find(|(_, h)| *h == hkl).map(|(l, _)| *l)
    }
}

/// Language and locale name ("de-DE") of a layout.
fn locale_of(hkl: isize) -> Option<(Lang, String)> {
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName((hkl as usize & 0xFFFF) as u32, buf.as_mut_ptr(), buf.len() as i32, 0) };
    if n <= 1 {
        return None;
    }
    let name = String::from_utf16_lossy(&buf[..n as usize - 1]);
    let lang = Lang::new(name.split('-').next()?)?;
    Some((lang, name))
}

pub fn layout_list() -> Vec<isize> {
    unsafe {
        let n = GetKeyboardLayoutList(0, null_mut());
        let mut v: Vec<HKL> = vec![null_mut(); n.max(0) as usize];
        let n = GetKeyboardLayoutList(n, v.as_mut_ptr());
        v.truncate(n.max(0) as usize);
        v.into_iter().map(|h| h as isize).collect()
    }
}

fn to_unicode(vk: u32, scan: u32, shift: bool, hkl: isize) -> String {
    let mut state = [0u8; 256];
    if shift {
        state[VK_SHIFT as usize] = 0x80;
        state[VK_LSHIFT as usize] = 0x80;
    }
    let mut buf = [0u16; 8];
    // Flag 0x4: do not change the keyboard state (no dead-key side effects).
    let n = unsafe { ToUnicodeEx(vk, scan, state.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, 0x4, hkl as HKL) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        String::new()
    }
}

/// The key table of an installed layout as Windows reports it.
fn table_from_hkl(hkl: isize, lang: Lang) -> Layout {
    let entries: Vec<(u16, String, String)> = US
        .iter()
        .filter_map(|&(code, _, _)| {
            let vk = unsafe { MapVirtualKeyExW(code as u32, MAPVK_VSC_TO_VK_EX, hkl as HKL) };
            (vk != 0).then(|| (code, to_unicode(vk, code as u32, false, hkl), to_unicode(vk, code as u32, true, hkl)))
        })
        .collect();
    Layout::new(lang, format!("{:08X}", hkl as usize & 0xFFFF_FFFF), entries)
}

/// Every installed layout in the user's order, with its key table, for the selection
/// hotkey, which cycles through all of them. Only the tables matter there, not `lang`.
pub fn all_layouts() -> Vec<(isize, Layout)> {
    layout_list()
        .into_iter()
        .map(|h| (h, table_from_hkl(h, locale_of(h).map_or(Lang::En, |(l, _)| l))))
        .collect()
}

/// Builds the key table of an installed layout; falls back to the built-in table
/// when the layout does not look like a normal one.
fn layout_from_hkl(hkl: isize, lang: Lang) -> Layout {
    let l = table_from_hkl(hkl, lang);
    let need = if lang == Lang::En { 26 } else { 32 };
    if l.letter_count() >= need {
        l
    } else {
        let mut b = if lang == Lang::En { Layout::us() } else { Layout::ru() };
        b.id = format!("{:08X}", hkl as usize & 0xFFFF_FFFF);
        b
    }
}

/// The user's layouts, the first of each language, with the locale names of their
/// languages (for the spell checkers). Layouts need two languages to be of use.
pub fn read_layouts() -> (Option<Layouts>, Hkls, Vec<(Lang, String)>) {
    let mut layouts = Vec::new();
    let mut hkls = Vec::new();
    let mut locales = Vec::new();
    for hkl in layout_list() {
        let Some((lang, locale)) = locale_of(hkl) else { continue };
        if hkls.iter().any(|(l, _)| *l == lang) {
            continue;
        }
        let layout = if lang == Lang::En || lang == Lang::Ru { layout_from_hkl(hkl, lang) } else { table_from_hkl(hkl, lang) };
        // A table without the letters of its language is not something we can retype.
        if layout.letter_count() < 20 {
            continue;
        }
        hkls.push((lang, hkl));
        locales.push((lang, locale));
        layouts.push(layout);
    }
    (Layouts::new(layouts), Hkls(hkls), locales)
}

pub fn foreground() -> (isize, u32, u32) {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(hwnd, &mut pid);
        (hwnd as isize, tid, pid)
    }
}

/// Layout of the program in front.
pub fn current_hkl() -> isize {
    let (_, tid, _) = foreground();
    unsafe { GetKeyboardLayout(tid) as isize }
}

fn focus_window() -> HWND {
    unsafe {
        let (fg, tid, _) = foreground();
        let mut gti: GUITHREADINFO = std::mem::zeroed();
        gti.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(tid, &mut gti) != 0 && !gti.hwndFocus.is_null() {
            gti.hwndFocus
        } else {
            fg as HWND
        }
    }
}

/// Asks the focused window to switch its input language.
pub fn switch_layout(hkl: isize) {
    if hkl == 0 {
        return;
    }
    unsafe { PostMessageW(focus_window(), WM_INPUTLANGCHANGEREQUEST, 0, hkl) };
}

// ---------- Programs ----------

/// "notepad.exe" for a process id.
pub fn exe_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().map(|s| s.to_lowercase())
    }
}

fn token_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut tok: HANDLE = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut tok) == 0 {
            return None;
        }
        let mut el = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            &mut el as *mut _ as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(tok);
        (ok != 0).then_some(el.TokenIsElevated != 0)
    }
}

/// True if our synthetic input cannot reach the process (it runs as administrator
/// and we do not): Windows drops the input, so we must not swallow keys there.
pub fn input_blocked(pid: u32) -> bool {
    static SELF_ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let me = *SELF_ELEVATED.get_or_init(|| token_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false));
    if me || pid == 0 {
        return false;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return true;
        }
        let el = token_elevated(h);
        CloseHandle(h);
        el.unwrap_or(true)
    }
}

/// Classic Win32 password edit box in focus.
pub fn focused_edit_is_password() -> bool {
    unsafe {
        let hwnd = focus_window();
        if hwnd.is_null() {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
        let name = String::from_utf16_lossy(&cls[..n.max(0) as usize]).to_lowercase();
        name.contains("edit") && (GetWindowLongW(hwnd, GWL_STYLE) as u32 & ES_PASSWORD as u32) != 0
    }
}

// ---------- Sounds ----------

/// Windows event sounds (aliases): they follow the user's sound scheme. "" = silent.
const ALIASES: &[(&str, &str)] = &[
    ("", "Без звука"),
    ("SystemAsterisk", "Звездочка"),
    ("SystemDefault", "Стандартный звук"),
    ("SystemExclamation", "Восклицание"),
    ("SystemNotification", "Уведомление"),
    ("SystemQuestion", "Вопрос"),
];

/// Defaults, like the macOS version: a tick when the layout switches, a softer sound for fixes.
pub const DEFAULT_SWITCH_SOUND: &str = "Windows Navigation Start";
pub const DEFAULT_FIX_SOUND: &str = "Windows Information Bar";

/// %WINDIR%\Media, where Windows keeps its sound files.
fn media_dir() -> PathBuf {
    std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows")).join("Media")
}

/// Sound choices as (stored value, title): silence, the event sounds, then every sound file
/// of %WINDIR%\Media by name, without the long ringtones and alarms.
pub fn sounds() -> &'static [(String, String)] {
    static LIST: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let mut files: Vec<String> = std::fs::read_dir(media_dir())
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
            .filter_map(|p| p.file_stem().and_then(|s| s.to_str()).map(String::from))
            .filter(|n| !n.starts_with("Alarm") && !n.starts_with("Ring"))
            .collect();
        files.sort_by_key(|n| n.to_lowercase());
        let mut v: Vec<(String, String)> = ALIASES.iter().map(|(a, t)| (a.to_string(), t.to_string())).collect();
        v.extend(files.into_iter().map(|n| (n.clone(), n)));
        v
    })
}

/// Plays a sound file of %WINDIR%\Media by name, or an event sound alias.
pub fn play(name: &str) {
    if name.is_empty() {
        return;
    }
    let file = media_dir().join(format!("{name}.wav"));
    if file.is_file() {
        let w = wide(&file.to_string_lossy());
        unsafe { PlaySoundW(w.as_ptr(), null_mut(), SND_FILENAME | SND_ASYNC | SND_NODEFAULT) };
    } else {
        let w = wide(name);
        unsafe { PlaySoundW(w.as_ptr(), null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
    }
}

/// Opens a web page in the default browser.
pub fn open_url(url: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let (op, u) = (wide("open"), wide(url));
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), u.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

// ---------- Autostart ----------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Raskladka";

pub fn autostart_enabled() -> bool {
    let (k, v) = (wide(RUN_KEY), wide(RUN_VALUE));
    let mut size = 0u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut size)
            == ERROR_SUCCESS
    }
}

pub fn set_autostart(on: bool) {
    let (k, v) = (wide(RUN_KEY), wide(RUN_VALUE));
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let data = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                k.as_ptr(),
                v.as_ptr(),
                REG_SZ,
                data.as_ptr() as *const c_void,
                (data.len() * 2) as u32,
            );
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr());
        }
    }
}

// ---------- Files ----------

/// %APPDATA%\Raskladka
pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Raskladka")
}

// ---------- Clipboard ----------

pub mod clipboard {
    use super::*;

    const CF_UNICODETEXT: u32 = 13;
    /// Formats that are GDI handles or synthesized, not plain memory: skipped when saving.
    const SKIP: &[u32] = &[2, 3, 9, 14, 0x80, 0x82, 0x83, 0x8E];

    struct Open;
    impl Open {
        fn new() -> Option<Open> {
            for _ in 0..20 {
                if unsafe { OpenClipboard(null_mut()) } != 0 {
                    return Some(Open);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            None
        }
    }
    impl Drop for Open {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    pub type Saved = Vec<(u32, Vec<u8>)>;

    pub fn sequence() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    /// Copies every memory-based format.
    pub fn save() -> Saved {
        let Some(_g) = Open::new() else { return Vec::new() };
        let mut out = Vec::new();
        let mut fmt = 0u32;
        loop {
            fmt = unsafe { EnumClipboardFormats(fmt) };
            if fmt == 0 {
                break;
            }
            if SKIP.contains(&fmt) {
                continue;
            }
            unsafe {
                let h = GetClipboardData(fmt);
                if h.is_null() {
                    continue;
                }
                let size = GlobalSize(h as HGLOBAL);
                let p = GlobalLock(h as HGLOBAL) as *const u8;
                if p.is_null() {
                    continue;
                }
                out.push((fmt, std::slice::from_raw_parts(p, size).to_vec()));
                GlobalUnlock(h as HGLOBAL);
            }
        }
        out
    }

    fn put(fmt: u32, data: &[u8]) {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
            if h.is_null() {
                return;
            }
            let p = GlobalLock(h) as *mut u8;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                GlobalUnlock(h);
            }
            if SetClipboardData(fmt, h as HANDLE).is_null() {
                GlobalFree(h);
            }
        }
    }

    pub fn restore(saved: &Saved) {
        let Some(_g) = Open::new() else { return };
        unsafe { EmptyClipboard() };
        for (fmt, data) in saved {
            put(*fmt, data);
        }
    }

    pub fn clear() {
        if let Some(_g) = Open::new() {
            unsafe { EmptyClipboard() };
        }
    }

    pub fn text() -> Option<String> {
        let _g = Open::new()?;
        unsafe {
            let h = GetClipboardData(CF_UNICODETEXT);
            if h.is_null() {
                return None;
            }
            let p = GlobalLock(h as HGLOBAL) as *const u16;
            if p.is_null() {
                return None;
            }
            let max = GlobalSize(h as HGLOBAL) / 2;
            let len = (0..max).find(|&i| *p.add(i) == 0).unwrap_or(max);
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            GlobalUnlock(h as HGLOBAL);
            Some(s)
        }
    }

    pub fn set_text(s: &str) {
        let Some(_g) = Open::new() else { return };
        unsafe { EmptyClipboard() };
        let w = wide(s);
        let bytes: Vec<u8> = w.iter().flat_map(|u| u.to_le_bytes()).collect();
        put(CF_UNICODETEXT, &bytes);
    }
}
