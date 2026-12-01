// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboards in, one virtual keyboard out.
//!
//! Every physical keyboard is grabbed (EVIOCGRAB) so only Raskladka reads it;
//! its key events are passed on through a uinput keyboard, except the ones the
//! engine swallows. Mice are read without a grab, only to notice clicks.
//! A grab ends when the process exits, so the keyboard never stays captured.

use evdev::raw_stream::RawDevice;
use evdev::uinput::{VirtualDevice, VirtualDeviceBuilder};
use evdev::{AttributeSet, EventType, InputEvent, Key};
use raskladka_core::Layout;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const VIRTUAL_NAME: &str = "Raskladka virtual keyboard";

pub enum Ev {
    /// Key event from a grabbed keyboard: code, value (0 up, 1 down, 2 repeat).
    Key(u16, i32),
    /// Mouse button pressed.
    Click,
}

fn is_keyboard(d: &RawDevice) -> bool {
    let Some(keys) = d.supported_keys() else { return false };
    let typing = [Key::KEY_A, Key::KEY_Z, Key::KEY_SPACE, Key::KEY_ENTER, Key::KEY_BACKSPACE].iter().all(|k| keys.contains(*k));
    // Never grab a device that also moves a pointer (combined keyboard/touchpad).
    let pointer = d.supported_events().contains(EventType::RELATIVE) || d.supported_events().contains(EventType::ABSOLUTE);
    typing && !pointer && d.name() != Some(VIRTUAL_NAME)
}

fn is_mouse(d: &RawDevice) -> bool {
    d.supported_keys().is_some_and(|k| k.contains(Key::BTN_LEFT)) && d.name() != Some(VIRTUAL_NAME)
}

/// Waits (up to 2 s) until no key is held, so no press is cut off from its release.
fn wait_keys_released(d: &RawDevice) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) {
        match d.get_key_state() {
            Ok(s) if s.iter().next().is_some() => std::thread::sleep(Duration::from_millis(20)),
            _ => return,
        }
    }
}

/// Opens new keyboards and mice; call periodically for hot-plugged devices.
pub fn scan(open: &'static Mutex<HashSet<PathBuf>>, tx: &Sender<Ev>, errors: &mut Vec<String>) -> usize {
    let mut found = 0;
    let entries = match std::fs::read_dir("/dev/input") {
        Ok(e) => e,
        Err(e) => {
            errors.push(format!("/dev/input: {e}"));
            return 0;
        }
    };
    let mut denied = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")) {
            continue;
        }
        if open.lock().unwrap().contains(&path) {
            continue;
        }
        let mut dev = match RawDevice::open(&path) {
            Ok(d) => d,
            Err(e) => {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    denied += 1;
                }
                continue;
            }
        };
        let keyboard = is_keyboard(&dev);
        if !keyboard && !is_mouse(&dev) {
            continue;
        }
        if keyboard {
            wait_keys_released(&dev);
            if let Err(e) = dev.grab() {
                errors.push(format!("grab {}: {e}", path.display()));
                continue;
            }
        }
        found += 1;
        open.lock().unwrap().insert(path.clone());
        crate::app::log(&format!("{} {} ({})", if keyboard { "keyboard" } else { "mouse" }, path.display(), dev.name().unwrap_or("?")));
        let tx = tx.clone();
        std::thread::spawn(move || {
            'read: loop {
                let events = match dev.fetch_events() {
                    Ok(ev) => ev.collect::<Vec<_>>(),
                    Err(_) => break 'read, // unplugged
                };
                for e in events {
                    let msg = match (keyboard, e.event_type()) {
                        (true, EventType::KEY) => Ev::Key(e.code(), e.value()),
                        (false, EventType::KEY) if e.value() == 1 && (0x110..0x118).contains(&e.code()) => Ev::Click,
                        _ => continue,
                    };
                    if tx.send(msg).is_err() {
                        break 'read;
                    }
                }
            }
            open.lock().unwrap().remove(&path);
        });
    }
    if denied > 0 && found == 0 && open.lock().unwrap().is_empty() {
        errors.push("нет доступа к /dev/input/event* (нужна группа input)".into());
    }
    found
}

/// The uinput keyboard all keys go out through.
pub struct Out {
    dev: VirtualDevice,
    /// Pause between synthetic keystrokes.
    pub key_delay: Duration,
}

impl Out {
    pub fn new() -> std::io::Result<Out> {
        let mut keys = AttributeSet::<Key>::new();
        for code in (1u16..0x100).chain(0x160..0x2ff) {
            keys.insert(Key::new(code));
        }
        let dev = VirtualDeviceBuilder::new()?.name(VIRTUAL_NAME).with_keys(&keys)?.build()?;
        let ms = std::env::var("RASKLADKA_KEY_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2);
        Ok(Out { dev, key_delay: Duration::from_millis(ms) })
    }

    pub fn key(&mut self, code: u16, value: i32) {
        let _ = self.dev.emit(&[InputEvent::new(EventType::KEY, code, value)]);
    }

    pub fn tap(&mut self, code: u16) {
        self.key(code, 1);
        self.key(code, 0);
        std::thread::sleep(self.key_delay);
    }

    pub fn taps(&mut self, code: u16, n: usize) {
        for _ in 0..n {
            self.tap(code);
        }
    }

    /// Ctrl+<code>.
    pub fn ctrl(&mut self, code: u16) {
        self.key(raskladka_core::keys::LEFT_CTRL, 1);
        self.tap(code);
        self.key(raskladka_core::keys::LEFT_CTRL, 0);
        std::thread::sleep(self.key_delay);
    }

    /// Types `text` with the keys of `layout` (which must be the active one).
    /// With Caps Lock on, Shift is inverted for letters.
    pub fn type_text(&mut self, layout: &Layout, text: &str, caps: bool) {
        let Some(strokes) = layout.strokes_for(text) else { return };
        for st in strokes {
            let ch = layout.char(st);
            let letter = ch.chars().all(char::is_alphabetic) && !ch.is_empty();
            let shift = st.shift != (caps && letter);
            if shift {
                self.key(raskladka_core::keys::LEFT_SHIFT, 1);
            }
            self.tap(st.key);
            if shift {
                self.key(raskladka_core::keys::LEFT_SHIFT, 0);
            }
        }
    }
}
