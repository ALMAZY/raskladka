// SPDX-License-Identifier: GPL-3.0-or-later
//! Raskladka — EN ↔ RU keyboard layout switcher for Linux (GNOME on Wayland).

#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod gnome;
#[cfg(target_os = "linux")]
mod input;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "linux")]
mod update;

#[cfg(target_os = "linux")]
fn main() {
    app::run();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("raskladka-linux runs on Linux only.");
    std::process::exit(1);
}
