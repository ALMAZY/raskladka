// SPDX-License-Identifier: GPL-3.0-or-later
//! Spell checkers of Windows (the Spell Checking API) for languages other than the
//! built-in English and Russian. Windows has one for every language whose language
//! features are installed (Settings -> Time & language -> Language); Raskladka itself
//! downloads nothing.

use raskladka_core::{Lang, Speller};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Globalization::{ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory};
use windows::Win32::System::Com::{CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

/// The spell checker objects live in the multithreaded apartment and may be called from
/// any thread of it, the keyboard hook thread included.
struct Checker(ISpellChecker);
unsafe impl Send for Checker {}
unsafe impl Sync for Checker {}

pub struct WinSpeller {
    checkers: Vec<(Lang, Checker)>,
}

impl WinSpeller {
    /// Checkers for the languages of `locales` ("de-DE") that Windows supports, except
    /// English and Russian. Loads the dictionaries: call it off the input thread.
    pub fn new(locales: &[(Lang, String)]) -> Self {
        let mut checkers = Vec::new();
        unsafe {
            // Keep the multithreaded apartment alive for the whole process.
            let _ = CoIncrementMTAUsage();
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(factory) = CoCreateInstance::<_, ISpellCheckerFactory>(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) else {
                return WinSpeller { checkers };
            };
            for (lang, locale) in locales {
                if *lang == Lang::En || *lang == Lang::Ru || checkers.iter().any(|(l, _)| l == lang) {
                    continue;
                }
                if let Ok(c) = factory.CreateSpellChecker(&HSTRING::from(locale.as_str())) {
                    // The first check loads the dictionary: do it now, not in the keyboard hook.
                    check(&c, "warmup");
                    checkers.push((*lang, Checker(c)));
                }
            }
        }
        WinSpeller { checkers }
    }

    fn get(&self, lang: Lang) -> Option<&ISpellChecker> {
        self.checkers.iter().find(|(l, _)| *l == lang).map(|(_, c)| &c.0)
    }
}

fn check(c: &ISpellChecker, word: &str) -> bool {
    unsafe {
        let Ok(errors) = c.Check(&HSTRING::from(word)) else { return false };
        let mut e = None;
        errors.Next(&mut e) != S_OK || e.is_none()
    }
}

impl Speller for WinSpeller {
    fn check(&self, word: &str, lang: Lang) -> bool {
        self.get(lang).is_some_and(|c| check(c, word))
    }

    fn suggest(&self, word: &str, lang: Lang) -> Vec<String> {
        let mut out = Vec::new();
        let Some(c) = self.get(lang) else { return out };
        unsafe {
            let Ok(list) = c.Suggest(&HSTRING::from(word)) else { return out };
            loop {
                let mut s = [PWSTR::null(); 1];
                let mut n = 0u32;
                if list.Next(&mut s, Some(&mut n)) != S_OK || n == 0 {
                    break;
                }
                out.push(s[0].to_string().unwrap_or_default());
                CoTaskMemFree(Some(s[0].0 as _));
            }
        }
        out
    }

    fn has(&self, lang: Lang) -> bool {
        self.get(lang).is_some()
    }
}
