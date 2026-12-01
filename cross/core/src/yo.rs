// SPDX-License-Identifier: GPL-3.0-or-later
//! Ёфикатор: puts ё into words where it is mandatory ("еще" -> "ещё").
//! Uses the "safe" dictionary of the e2yo project (MIT), compiled into the binary.
//! Line format: "стем(окончание1|окончание2)" or a plain word; a leading "_" is ignored.

use crate::detector::split_core;
use crate::settings::Settings;
use std::collections::HashMap;

const SAFE: &str = include_str!("../../../vendor/eyo/safe.txt");

#[derive(Default)]
pub struct Yo {
    /// е-form (lower case) -> bit mask of character positions that take ё.
    map: HashMap<String, u64>,
}

impl Yo {
    pub fn bundled() -> Self {
        Yo::parse(SAFE)
    }

    pub fn parse(text: &str) -> Self {
        let mut map = HashMap::with_capacity(120_000);
        for raw in text.lines() {
            let mut line = raw.trim();
            if let Some(rest) = line.strip_prefix('_') {
                line = rest;
            }
            if line.is_empty() || line.contains(' ') {
                continue;
            }
            let words: Vec<String> = match (line.find('('), line.rfind(')')) {
                (Some(open), Some(close)) if open < close => {
                    let stem = &line[..open];
                    line[open + 1..close].split('|').map(|e| format!("{stem}{e}")).collect()
                }
                _ => vec![line.to_string()],
            };
            for w in words {
                let lower: Vec<char> = w.to_lowercase().chars().collect();
                if lower.len() > 64 {
                    continue;
                }
                let mut mask = 0u64;
                for (i, c) in lower.iter().enumerate() {
                    if *c == 'ё' {
                        mask |= 1 << i;
                    }
                }
                if mask == 0 {
                    continue;
                }
                let key: String = lower.iter().map(|&c| if c == 'ё' { 'е' } else { c }).collect();
                map.insert(key, mask);
            }
        }
        Yo { map }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Returns the text with ё restored in its word, or None if nothing changes.
    pub fn apply(&self, settings: &Settings, text: &str) -> Option<String> {
        let (pre, core, post) = split_core(text);
        let lower = core.to_lowercase();
        if !lower.contains('е') || settings.never.contains(&format!("yo:{lower}")) {
            return None;
        }
        let mask = *self.map.get(&lower)?;
        let fixed: String = core
            .chars()
            .enumerate()
            .map(|(i, c)| match c {
                'е' if i < 64 && mask & (1 << i) != 0 => 'ё',
                'Е' if i < 64 && mask & (1 << i) != 0 => 'Ё',
                c => c,
            })
            .collect();
        (fixed != core).then(|| format!("{pre}{fixed}{post}"))
    }
}
