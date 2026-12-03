// SPDX-License-Identifier: GPL-3.0-or-later
//! Timing of dictionary load, word checks and typo suggestions: `cargo run --release --example bench`.
use raskladka_core::*;
use std::time::Instant;
fn main() {
    let t = Instant::now();
    let sp = Hunspell::bundled();
    println!("load dictionaries: {:?}", t.elapsed());
    let t = Instant::now();
    let yo = Yo::bundled();
    println!("load yo ({} forms): {:?}", yo.len(), t.elapsed());
    let ls = Layouts::builtin();
    let st = Settings::default();
    let t = Instant::now();
    for _ in 0..100 {
        detector::decide(&sp, &st, &ls, &ls.get(Lang::En).strokes_for("ghbdtn,").unwrap(), Lang::En);
    }
    println!("decide x100: {:?}", t.elapsed());
    for (w, l) in [("превет", Lang::Ru), ("сабака", Lang::Ru), ("recieve", Lang::En), ("Kipsala", Lang::En)] {
        let t = Instant::now();
        let r = detector::typo_fix(&sp, &st, w, l);
        println!("typo {w}: {r:?} {:?}", t.elapsed());
    }
}
