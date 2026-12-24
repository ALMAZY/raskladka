// SPDX-License-Identifier: GPL-3.0-or-later
//! Raskladka core: everything that does not touch the operating system.
//!
//! - `layout`: key -> character tables for the English and Russian layouts
//! - `detector`: is this a word, should it be converted, typo fixes, selection conversion
//! - `yo`: the ёфикатор
//! - `settings`: settings and learned words (JSON)
//! - `app_lang`: a fixed language per program
//! - `engine`: the keystroke state machine that front-ends drive
//! - `icon`: the tray icon picture
//! - `sound`: the built-in sounds
//! - `update`: which release is the latest (the only network question Raskladka asks)

pub mod app_lang;
pub mod detector;
pub mod engine;
pub mod icon;
pub mod layout;
pub mod settings;
pub mod sound;
pub mod update;
pub mod yo;

pub use app_lang::AppLang;
pub use detector::{Hunspell, Speller};
pub use engine::{Action, Ctx, Engine, KeyPress, Mods, Response, Sound};
pub use layout::{keys, Lang, Layout, Layouts, Stroke};
pub use settings::{AppMode, SelectionHotkey, Settings};
pub use yo::Yo;
