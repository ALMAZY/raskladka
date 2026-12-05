// SPDX-License-Identifier: GPL-3.0-or-later
//! Raskladka — EN ↔ RU keyboard layout switcher for Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod hook;
#[cfg(windows)]
mod spell;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod update;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("raskladka-windows runs on Windows only.");
    std::process::exit(1);
}
