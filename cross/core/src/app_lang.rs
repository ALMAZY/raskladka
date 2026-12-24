// SPDX-License-Identifier: GPL-3.0-or-later
//! A fixed language per program: a terminal always starts in English, say.
//!
//! The layout is set once, when the program comes to the front. Switching by hand inside it
//! still works. Leaving for a program without a fixed language brings back the layout from
//! before, unless the user has switched meanwhile.

use crate::layout::Lang;
use crate::settings::Settings;

#[derive(Debug, Default)]
pub struct AppLang {
    /// The program in front, as last reported.
    app: Option<String>,
    /// (language before, language we set), while a program with a fixed language is in front.
    set: Option<(Lang, Lang)>,
    /// The settings have changed since the last `front`.
    stale: bool,
}

impl AppLang {
    /// Program `app` is in front and `current` is the active language: the language to have
    /// there, if any (it may be the active one already). Repeated calls for the same program
    /// do nothing. `per_window`: the system itself keeps a layout per window, so nothing is
    /// brought back.
    pub fn front(&mut self, s: &Settings, app: &str, current: Option<Lang>, per_window: bool) -> Option<Lang> {
        let app = app.to_lowercase();
        let same = self.app.as_deref() == Some(app.as_str());
        if app.is_empty() || (same && !self.stale) {
            return None;
        }
        self.stale = false;
        let fixed = s.app_lang(Some(&app));
        self.app = Some(app);
        match fixed {
            Some(want) => {
                // From one program with a fixed language to another: keep the first "before".
                let before = self.set.map(|(b, _)| b).or(current);
                self.set = before.map(|b| (b, want));
                Some(want)
            }
            None => {
                let (before, ours) = self.set.take()?;
                // `same`: the user has just removed the setting, the layout stays.
                (!same && !per_window && current == Some(ours) && before != ours).then_some(before)
            }
        }
    }

    /// The settings have changed: the next `front` applies them to the program in front.
    pub fn refresh(&mut self) {
        self.stale = true;
    }
}
