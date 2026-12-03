// SPDX-License-Identifier: GPL-3.0-or-later
//! Low-level keyboard and mouse hooks on their own thread.
//!
//! The hook procedure only feeds the engine and decides whether to swallow the
//! key; synthetic input runs on the worker thread, so the hook returns fast
//! (Windows removes a low-level hook that keeps timing out).

use crate::app::{log, shared};
use crate::sys::MARKER;
use crate::worker::Job;
use raskladka_core::{KeyPress, Mods, Response};
use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::atomic::Ordering;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Held modifiers, left and right separately.
#[derive(Clone, Copy, Default)]
struct Held {
    lshift: bool,
    rshift: bool,
    lctrl: bool,
    rctrl: bool,
    lalt: bool,
    ralt: bool,
    lwin: bool,
    rwin: bool,
}

impl Held {
    fn mods(self) -> Mods {
        Mods {
            shift: self.lshift || self.rshift,
            ctrl: self.lctrl || self.rctrl,
            alt: self.lalt || self.ralt,
            meta: self.lwin || self.rwin,
        }
    }
    /// Updates the state for a modifier key; None if `vk` is not a modifier.
    fn set(&mut self, vk: u16, extended: bool, down: bool) -> Option<()> {
        let slot = match vk {
            VK_LSHIFT => &mut self.lshift,
            VK_RSHIFT => &mut self.rshift,
            VK_SHIFT => &mut self.lshift,
            VK_LCONTROL => &mut self.lctrl,
            VK_RCONTROL => &mut self.rctrl,
            VK_CONTROL if extended => &mut self.rctrl,
            VK_CONTROL => &mut self.lctrl,
            VK_LMENU => &mut self.lalt,
            VK_RMENU => &mut self.ralt,
            VK_MENU if extended => &mut self.ralt,
            VK_MENU => &mut self.lalt,
            VK_LWIN => &mut self.lwin,
            VK_RWIN => &mut self.rwin,
            _ => return None,
        };
        *slot = down;
        Some(())
    }
}

thread_local! {
    static HELD: Cell<Held> = Cell::new(Held::default());
}

/// Scan code -> evdev key code. The main block is identical; a few extended keys
/// get their evdev codes; other extended keys map outside the layout tables.
fn evdev_code(kb: &KBDLLHOOKSTRUCT) -> u16 {
    let mut sc = kb.scanCode as u16;
    if sc == 0 {
        sc = unsafe { MapVirtualKeyW(kb.vkCode, MAPVK_VK_TO_VSC) } as u16;
    }
    if kb.flags & LLKHF_EXTENDED == 0 {
        return sc;
    }
    match sc {
        0x1C => 96,  // keypad Enter
        0x1D => 97,  // right Ctrl
        0x38 => 100, // right Alt
        _ => 0x200 | sc,
    }
}

fn dispatch(r: Response, dirty: bool) {
    let s = shared();
    if !r.actions.is_empty() {
        let _ = s.jobs.send(Job::Run(r.actions));
    }
    if dirty {
        let _ = s.jobs.send(Job::Save);
    }
}

/// Returns true to swallow the event.
fn on_key(msg: u32, kb: &KBDLLHOOKSTRUCT) -> bool {
    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let vk = kb.vkCode as u16;
    let s = shared();
    if vk == VK_PACKET {
        // Text from voice typing, the emoji panel and the like: it still ends a selection cycle.
        if down {
            s.events.fetch_add(1, Ordering::Relaxed);
        }
        return false;
    }
    let extended = kb.flags & LLKHF_EXTENDED != 0;

    // Paused: keep track of the modifiers, change nothing.
    let paused = s.paused.load(Ordering::Relaxed);
    let mut held = HELD.with(Cell::get);
    let before = held.mods();
    if held.set(vk, extended, down).is_some() {
        HELD.with(|h| h.set(held));
        let mods = held.mods();
        if mods != before && !paused {
            let mut e = s.engine();
            let ctx = s.ctx(&mut e);
            let r = e.modifiers(&ctx, mods);
            let dirty = e.dirty;
            drop(e);
            dispatch(r, dirty);
        }
        return false;
    }
    if !down || paused {
        return false;
    }
    s.events.fetch_add(1, Ordering::Relaxed);
    let key = evdev_code(kb);
    log(&format!("key vk={vk:#04x} sc={:#04x} flags={:#x} -> {key}", kb.scanCode, kb.flags));
    let caps = unsafe { GetKeyState(VK_CAPITAL as i32) } & 1 != 0;
    let mut e = s.engine();
    let ctx = s.ctx(&mut e);
    let r = e.key_down(&ctx, KeyPress { key, mods: held.mods(), caps });
    let dirty = e.dirty;
    drop(e);
    let swallow = r.swallow;
    dispatch(r, dirty);
    swallow
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
        if kb.dwExtraInfo != MARKER && on_key(wparam as u32, kb) {
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let ms = &*(lparam as *const MSLLHOOKSTRUCT);
        let click = matches!(wparam as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
        if click && ms.dwExtraInfo != MARKER {
            shared().events.fetch_add(1, Ordering::Relaxed);
            shared().engine().mouse_down();
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

pub fn spawn() {
    std::thread::spawn(|| unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0);
        let ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
        shared().hook_ok.store(!kb.is_null(), Ordering::Relaxed);
        log(&format!("hooks: keyboard={} mouse={}", !kb.is_null(), !ms.is_null()));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}
