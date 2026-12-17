// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries out engine actions: synthetic input, layout switches, clipboard, sounds.

use crate::app::{log, shared, Cycle};
use crate::sys::{self, clipboard};
use crate::ui::WM_APP_REFRESH;
use raskladka_core::detector::cycle_text;
use raskladka_core::{Action, Layout, Sound};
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

/// The hotkey pressed again within this time, with nothing typed or clicked since,
/// takes our last result on to the next layout.
const CYCLE_AGAIN: Duration = Duration::from_secs(5);
/// Longer results are not selected again by the cycle (one arrow key per character).
const CYCLE_MAX_CHARS: usize = 2000;

/// Copies the selection; the clipboard change also tells that the program has handled
/// all the input sent before. None if nothing was copied.
fn copy_selection() -> Option<String> {
    clipboard::clear();
    let seq = clipboard::sequence();
    sys::ctrl_combo(VK_C);
    let t = Instant::now();
    while clipboard::sequence() == seq && t.elapsed() < Duration::from_millis(400) {
        std::thread::sleep(Duration::from_millis(15));
    }
    clipboard::text().filter(|t| !t.is_empty())
}

/// Copies the selection, rewrites it for the next installed layout and pastes it.
/// Pressed again right away, replaces that result with the next layout, and so on in a circle.
fn convert_selection() {
    let s = shared();
    let list = sys::all_layouts();
    let tables: Vec<Layout> = list.iter().map(|(_, l)| l.clone()).collect();
    let now_hkl = sys::current_hkl();
    let current = list.iter().position(|(h, _)| *h == now_hkl);
    let events = s.events.load(Ordering::Relaxed);
    let again = s.cycle.lock().unwrap().take().filter(|c| c.events == events && c.at.elapsed() < CYCLE_AGAIN);
    let steps = |t: &str| t.chars().filter(|&ch| ch != '\r').count();
    let again = again.filter(|c| steps(&c.text) <= CYCLE_MAX_CHARS);
    let saved = clipboard::save();

    let converted = match &again {
        Some(c) => {
            // Select our previous result again (the caret is right after it; "\r\n" is one
            // step) and replace it only if it is still exactly there.
            sys::select_left(steps(&c.text));
            let norm = |t: &str| t.replace("\r\n", "\n");
            if copy_selection().map(|t| norm(&t)) != Some(norm(&c.text)) {
                sys::collapse_right();
                clipboard::restore(&saved);
                log("cycle: previous result not found, nothing changed");
                return;
            }
            let from = list.iter().position(|(h, _)| *h == c.hkl);
            cycle_text(&c.text, &tables, current, from)
        }
        None => copy_selection().and_then(|t| cycle_text(&t, &tables, current, None)),
    };
    let Some((out, i)) = converted else {
        if again.is_some() {
            sys::collapse_right();
        }
        clipboard::restore(&saved);
        return;
    };
    clipboard::set_text(&out);
    sys::ctrl_combo(VK_V);
    std::thread::sleep(Duration::from_millis(80));
    let hkl = list[i].0;
    s.switch_hkl(hkl);
    s.engine().reset();
    *s.cycle.lock().unwrap() = Some(Cycle { text: out, hkl, events, at: Instant::now() });
    // Give the program time to read the clipboard before restoring it.
    std::thread::sleep(Duration::from_millis(500));
    clipboard::restore(&saved);
}

fn run(actions: Vec<Action>, uia: Option<&IUIAutomation>) {
    let s = shared();
    for a in actions {
        match a {
            Action::Replace { delete, text, resend, switch_to, swallowed, .. } => {
                // An automatic change (it swallowed a key) never touches a password: give
                // the key back as it was.
                if (resend.is_some() || swallowed.is_some()) && in_password_field(uia) {
                    log("password field: change skipped");
                    if let Some((_, typed)) = &swallowed {
                        sys::type_text(typed);
                    }
                    if let Some(k) = resend {
                        sys::resend_boundary(k.key);
                    }
                    s.engine().reset();
                    return;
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
