// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes the built-in sounds to `sounds/*.wav` (44.1 kHz, 16-bit, mono). They are
//! synthesised here, so they carry no third-party rights.
//!     cd cross && cargo run -p raskladka-core --example make_sounds

use std::f64::consts::TAU;

const RATE: f64 = 44_100.0;

/// `secs` of samples from `f(t)`, with a 2 ms fade-in and fade-out against clicks.
fn render(secs: f64, f: impl Fn(f64) -> f64) -> Vec<f64> {
    let n = (secs * RATE) as usize;
    let fade = (0.002 * RATE) as usize;
    (0..n)
        .map(|i| {
            let edge = (i.min(n - 1 - i) as f64 / fade as f64).min(1.0);
            f(i as f64 / RATE) * edge
        })
        .collect()
}

/// A tone gliding from `f0` to `f1` Hz with an exponential decay of time constant `tau`.
fn glide(secs: f64, f0: f64, f1: f64, tau: f64) -> Vec<f64> {
    let k = (f1 / f0).ln() / secs;
    render(secs, |t| {
        // Phase of an exponential sweep: integral of f0 * e^(k t).
        let phase = if k.abs() < 1e-9 { f0 * t } else { f0 * ((k * t).exp() - 1.0) / k };
        (TAU * phase).sin() * (-t / tau).exp()
    })
}

fn wav(samples: &[f64], gain: f64) -> Vec<u8> {
    let peak = samples.iter().fold(0.0f64, |m, s| m.max(s.abs())).max(1e-9);
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|s| ((s / peak * gain * i16::MAX as f64).round() as i16).to_le_bytes())
        .collect();
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&(RATE as u32).to_le_bytes());
    out.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

fn main() {
    // A tiny fixed noise source, so the files come out the same every time.
    let mut seed = 0x2545_F491u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f64 / u32::MAX as f64 * 2.0 - 1.0
    };
    let noise_burst: Vec<f64> = (0..(0.03 * RATE) as usize).map(|_| noise()).collect();

    let click = {
        let tone = glide(0.03, 2400.0, 1800.0, 0.006);
        tone.iter().zip(&noise_burst).enumerate().map(|(i, (t, n))| t + 0.35 * n * (-(i as f64) / RATE / 0.002).exp()).collect::<Vec<_>>()
    };
    let tick = glide(0.02, 4200.0, 4000.0, 0.003);
    let drop = glide(0.12, 1400.0, 520.0, 0.04);
    let pop = glide(0.07, 380.0, 900.0, 0.02);
    let soft = render(0.16, |t| (TAU * 660.0 * t).sin() * (t / 0.015).min(1.0) * (-t / 0.05).exp());
    let chime = render(0.45, |t| {
        let env = (-t / 0.12).exp();
        ((TAU * 1318.5 * t).sin() + 0.4 * (TAU * 2637.0 * t).sin() + 0.15 * (TAU * 3955.5 * t).sin()) * env
    });

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sounds");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, s, gain) in [
        ("click", click, 0.5),
        ("tick", tick, 0.45),
        ("drop", drop, 0.5),
        ("pop", pop, 0.55),
        ("soft", soft, 0.5),
        ("chime", chime, 0.4),
    ] {
        let path = dir.join(format!("{name}.wav"));
        std::fs::write(&path, wav(&s, gain)).unwrap();
        println!("{}", path.display());
    }
}
