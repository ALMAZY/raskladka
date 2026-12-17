// SPDX-License-Identifier: GPL-3.0-or-later
//! The built-in sounds: short WAV files made by `examples/make_sounds.rs` (no recordings,
//! no third-party sounds), compiled into the program. The macOS app bundles the same files.

/// (id, title). The id is what the settings store.
pub const SOUNDS: &[(&str, &str)] = &[
    ("click", "Щелчок"),
    ("tick", "Тик"),
    ("drop", "Капля"),
    ("pop", "Пузырь"),
    ("soft", "Мягкий"),
    ("chime", "Колокольчик"),
];

pub const DEFAULT_SWITCH: &str = "click";
pub const DEFAULT_FIX: &str = "drop";

/// The WAV file of a built-in sound.
pub fn wav(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "click" => include_bytes!("../../../sounds/click.wav"),
        "tick" => include_bytes!("../../../sounds/tick.wav"),
        "drop" => include_bytes!("../../../sounds/drop.wav"),
        "pop" => include_bytes!("../../../sounds/pop.wav"),
        "soft" => include_bytes!("../../../sounds/soft.wav"),
        "chime" => include_bytes!("../../../sounds/chime.wav"),
        _ => return None,
    })
}

/// The title of a sound id; "Без звука" for "".
pub fn title(id: &str) -> &'static str {
    SOUNDS.iter().find(|(i, _)| *i == id).map_or("Без звука", |(_, t)| t)
}

/// `id` if it is a built-in sound or "" (silent); anything else (a system sound name
/// stored by an older version) becomes `default`.
pub fn normalize(id: &str, default: &str) -> String {
    if id.is_empty() || wav(id).is_some() {
        id.to_string()
    } else {
        default.to_string()
    }
}
