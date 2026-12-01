// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries out engine actions: synthetic input, layout switches, clipboard, sounds.

use crate::app::{log, shared};
use crate::sys::{self, clipboard};
use crate::ui::WM_APP_REFRESH;
use raskladka_core::detector::convert_text;
use raskladka_core::{Action, Sound};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_C, VK_V};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

pub enum Job {
    Run(Vec<Action>),
    Save,
}

/// The focused control is a password field (classic edit box or UI Automation).
fn in_password_field(uia: Option<&IUIAutomation>) -> bool {
    if sys::focused_edit_is_password() {
        return true;
    }
    let Some(uia) = uia else { return false };
    unsafe {
        uia.GetFocusedElement()
            .and_then(|el| el.CurrentIsPassword())
            .map(|b| b.as_bool())
            .unwrap_or(false)
    }
}

fn convert_selection() {
    let s = shared();
    let Some(layouts) = s.engine().layouts.clone() else { return };
    let saved = clipboard::save();
    clipboard::clear();
    let seq = clipboard::sequence();
    sys::ctrl_combo(VK_C);
    let t = Instant::now();
    while clipboard::sequence() == seq && t.elapsed() < Duration::from_millis(400) {
        std::thread::sleep(Duration::from_millis(15));
    }
    let converted = clipboard::text().filter(|t| !t.is_empty()).and_then(|t| convert_text(&t, &layouts));
    match converted {
        None => clipboard::restore(&saved),
        Some((out, target)) => {
            clipboard::set_text(&out);
            sys::ctrl_combo(VK_V);
            std::thread::sleep(Duration::from_millis(80));
            s.switch_to(target);
            s.engine().reset();
            // Give the program time to read the clipboard before restoring it.
            std::thread::sleep(Duration::from_millis(500));
            clipboard::restore(&saved);
        }
    }
}

fn run(actions: Vec<Action>, uia: Option<&IUIAutomation>) {
    let s = shared();
    for a in actions {
        match a {
            Action::Replace { delete, text, resend, switch_to, .. } => {
                // An automatic change (it swallowed a boundary key) never touches a password.
                if let Some(k) = resend {
                    if in_password_field(uia) {
                        log("password field: change skipped");
                        sys::resend_boundary(k.key);
                        s.engine().reset();
                        return;
                    }
                }
                sys::backspaces(delete);
                sys::type_text(&text);
                if let Some(k) = resend {
                    sys::resend_boundary(k.key);
                }
                // Switch only after the text is posted.
                if let Some(l) = switch_to {
                    s.switch_to(l);
                }
            }
            Action::Switch(l) => s.switch_to(l),
            Action::ConvertSelection => convert_selection(),
            Action::Sound(kind) => {
                let name = {
                    let e = s.engine();
                    match kind {
                        Sound::Switch => e.settings.switch_sound.clone(),
                        Sound::Fix => e.settings.fix_sound.clone(),
                    }
                };
                sys::play(&name);
            }
        }
    }
    let hwnd = s.ui_hwnd.load(Ordering::Relaxed);
    if hwnd != 0 {
        unsafe { PostMessageW(hwnd as _, WM_APP_REFRESH, 0, 0) };
    }
}

pub fn spawn(rx: Receiver<Job>) {
    std::thread::spawn(move || {
        let uia: Option<IUIAutomation> = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
        };
        log(&format!("ui automation: {}", uia.is_some()));
        for job in rx {
            match job {
                Job::Run(actions) => run(actions, uia.as_ref()),
                Job::Save => shared().save(),
            }
        }
    });
}
