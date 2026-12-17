// SPDX-License-Identifier: GPL-3.0-or-later
//! The keystroke state machine: watches keys, converts wrong-layout words,
//! handles ⇧⇧ and the selection hotkey, learns from undo and retyping.
//!
//! The engine does no I/O. A front-end feeds it key events and carries out the
//! returned actions (delete, type, switch layout, play a sound).

use crate::detector::{self, split_core, word_key, Speller};
use crate::layout::{keys, Lang, Layouts, Stroke};
use crate::settings::{AppMode, SelectionHotkey, Settings};
use crate::yo::Yo;
use std::sync::Arc;

/// Held modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

impl Mods {
    pub fn any(self) -> bool {
        self.shift || self.ctrl || self.alt || self.meta
    }
    fn union(self, o: Mods) -> Mods {
        Mods { shift: self.shift || o.shift, ctrl: self.ctrl || o.ctrl, alt: self.alt || o.alt, meta: self.meta || o.meta }
    }
}

/// A key press (also auto-repeat) of a non-modifier key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    /// evdev key code (see `layout::keys`).
    pub key: u16,
    pub mods: Mods,
    pub caps: bool,
}

/// What the world looks like when an event happens.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    /// The active layout, None if it is neither the English nor the Russian one.
    pub current: Option<Lang>,
    /// Mode of the program in front.
    pub mode: AppMode,
    /// Seconds, monotonic.
    pub now: f64,
}

impl Ctx {
    pub fn new(current: Option<Lang>, mode: AppMode, now: f64) -> Self {
        Ctx { current, mode, now }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Switch,
    Fix,
}

/// Something the front-end must do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Press Backspace `delete` times, type `text` (meant for layout `text_layout`),
    /// re-send the swallowed boundary key if any, and make `switch_to` the active layout.
    ///
    /// Windows types Unicode, so it can switch last (the macOS lesson: switch only after
    /// the text is posted). Linux types key codes, so it must switch to `text_layout`
    /// before typing; `text` is always typeable there.
    Replace {
        delete: usize,
        text: String,
        text_layout: Lang,
        resend: Option<KeyPress>,
        switch_to: Option<Lang>,
        /// A change while typing swallows the key just pressed: here is what that key typed,
        /// and in which layout. A front-end that skips the change (a password field, a failed
        /// switch) types it instead, so nothing is lost.
        swallowed: Option<(Lang, String)>,
    },
    /// Just switch the layout.
    Switch(Lang),
    /// Copy the selection, convert it with `detector::convert_text`, paste, restore the
    /// clipboard, switch the layout, then call `Engine::reset`.
    ConvertSelection,
    Sound(Sound),
}

/// The engine's answer to an event.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    /// Do not pass the original event on to the program.
    pub swallow: bool,
    pub actions: Vec<Action>,
}

impl Response {
    fn pass() -> Self {
        Response::default()
    }
}

/// Last conversion, for ⇧⇧ undo. `key` is what ⇧⇧ teaches: never (automatic change
/// undone) or drop from always (manual change undone).
#[derive(Clone, Debug)]
struct Undo {
    delete: usize,
    restore: String,
    restore_layout: Lang,
    key: String,
    manual: bool,
}

/// A change made while typing (`detector::midword`): what ⇧⇧ and retyping undo.
#[derive(Clone, Debug)]
struct MidChange {
    /// The keys typed when the change was made.
    strokes: Vec<Stroke>,
    from: Lang,
    to: Lang,
    /// "mid:en:ghb", learned as never when the change is undone.
    key: String,
}

#[derive(Clone, Debug)]
struct Reject {
    strokes: Vec<Stroke>,
    key: String,
    lang: Lang,
}

pub struct Engine {
    pub layouts: Option<Layouts>,
    pub speller: Option<Arc<dyn Speller>>,
    pub yo: Arc<Yo>,
    pub settings: Settings,
    /// Settings changed by learning; the front-end saves and clears it.
    pub dirty: bool,
    /// Text must be typeable as key codes in its layout (Linux). A change that is
    /// not typeable is skipped.
    pub require_typeable: bool,

    buffer: Vec<Stroke>,
    buffer_lang: Option<Lang>,
    /// Last finished word (ended with space), while nothing else was typed.
    last_word: Option<(Vec<Stroke>, Lang)>,
    last_action: Option<Undo>,
    /// Learning by retyping: the user erased an automatic change completely
    /// (`remaining` counts the backspaces left), then typed the same keys again.
    pending_reject: Option<(Reject, usize)>,
    rejected: Option<Reject>,
    /// The word in progress was already checked while typing (changed, or undone).
    mid_done: bool,
    /// The change made while typing the word in progress.
    mid_change: Option<MidChange>,
    /// The user erased a change made while typing; typing the same keys in the old layout
    /// again teaches to leave them alone.
    mid_rejected: Option<MidChange>,
    // Modifier-tap tracking.
    mods: Mods,
    chord_peak: Mods,
    chord_key_pressed: bool,
    chord_start: f64,
    last_shift_tap: f64,
}

/// Max time a modifier chord may be held to count as a tap.
pub const TAP_MAX: f64 = 0.6;
/// Max time between the two Shift taps of ⇧⇧.
pub const DOUBLE_TAP: f64 = 0.45;

impl Engine {
    pub fn new(layouts: Option<Layouts>, speller: Option<Arc<dyn Speller>>, yo: Arc<Yo>, settings: Settings) -> Self {
        Engine {
            layouts,
            speller,
            yo,
            settings,
            dirty: false,
            require_typeable: false,
            buffer: Vec::new(),
            buffer_lang: None,
            last_word: None,
            last_action: None,
            pending_reject: None,
            rejected: None,
            mid_done: false,
            mid_change: None,
            mid_rejected: None,
            mods: Mods::default(),
            chord_peak: Mods::default(),
            chord_key_pressed: false,
            chord_start: 0.0,
            last_shift_tap: 0.0,
        }
    }

    /// Forget the word state (focus change, mouse click, settings change).
    pub fn reset(&mut self) {
        self.buffer.clear();
        self.buffer_lang = None;
        self.last_word = None;
        self.last_action = None;
        self.pending_reject = None;
        self.rejected = None;
        self.mid_done = false;
        self.mid_change = None;
        self.mid_rejected = None;
    }

    /// ⇧⇧ / selection hotkey work here.
    fn active(&self, ctx: &Ctx) -> bool {
        self.layouts.is_some() && ctx.mode != AppMode::Off
    }

    /// Automatic changes (layout, typos, ё) are allowed here.
    fn auto_allowed(&self, ctx: &Ctx) -> bool {
        self.layouts.is_some() && self.speller.is_some() && ctx.mode == AppMode::Full
    }

    pub fn mouse_down(&mut self) {
        self.reset();
        self.chord_key_pressed = true;
        self.last_shift_tap = 0.0;
    }

    /// A non-modifier key went down (or repeats).
    pub fn key_down(&mut self, ctx: &Ctx, k: KeyPress) -> Response {
        self.chord_key_pressed = true;
        self.last_shift_tap = 0.0;
        if !self.active(ctx) {
            self.reset();
            return Response::pass();
        }
        if k.mods.ctrl || k.mods.alt || k.mods.meta {
            // Keep `rejected`: the user may switch the layout with a shortcut before retyping.
            let keep = (self.rejected.take(), self.mid_rejected.take());
            self.reset();
            (self.rejected, self.mid_rejected) = keep;
            return Response::pass();
        }
        if k.key == keys::BACKSPACE {
            self.last_action = None;
            self.last_word = None;
            if self.buffer.pop().is_some() {
                self.pending_reject = None;
                if self.buffer.is_empty() {
                    // A change made while typing, erased: watch for the same keys again.
                    if let Some(m) = self.mid_change.take() {
                        self.mid_rejected = Some(m);
                    }
                    self.mid_done = false;
                }
            } else if let Some((r, remaining)) = self.pending_reject.take() {
                if remaining <= 1 {
                    self.rejected = Some(r);
                } else {
                    self.pending_reject = Some((r, remaining - 1));
                }
            }
            return Response::pass();
        }
        if keys::is_boundary(k.key) {
            return self.boundary(ctx, k);
        }
        let stroke = Stroke::new(k.key, k.mods.shift, k.caps);
        let layouts = self.layouts.as_ref().unwrap();
        let Some(cur) = ctx.current.filter(|l| layouts.find(*l).is_some_and(|x| !x.char(stroke).is_empty())) else {
            self.reset();
            return Response::pass();
        };
        if self.buffer_lang != Some(cur) {
            self.buffer.clear();
            self.buffer_lang = Some(cur);
            self.mid_done = false;
            self.mid_change = None;
        }
        self.buffer.push(stroke);
        if self.buffer.len() > 60 {
            self.buffer.clear(); // not a word
        }
        self.last_action = None;
        self.last_word = None;
        self.pending_reject = None;
        self.midword(ctx, cur)
    }

    /// The word in progress may be typed in the wrong layout: change it now, from its first
    /// letters, and switch, so the rest of it is typed right. The key just pressed is
    /// swallowed and typed as part of the change.
    fn midword(&mut self, ctx: &Ctx, cur: Lang) -> Response {
        if self.mid_done || !self.auto_allowed(ctx) || !self.settings.enabled || !self.settings.midword {
            return Response::pass();
        }
        let n = self.buffer.len();
        if n > detector::MID_MAX {
            self.mid_done = true;
            return Response::pass();
        }
        // The same keys again in the layout we changed away from: the user wants them.
        if let Some(r) = self.mid_rejected.as_ref() {
            if r.from == cur && r.strokes == self.buffer {
                self.settings.learn_never(&r.key);
                self.dirty = true;
                self.mid_rejected = None;
                self.mid_done = true;
                return Response::pass();
            }
            if !r.strokes.starts_with(&self.buffer) {
                self.mid_rejected = None;
            }
        }
        let layouts = self.layouts.clone().unwrap();
        let sp = self.speller.clone().unwrap();
        let Some((text, to)) = detector::midword(sp.as_ref(), &self.settings, &layouts, &self.buffer, cur) else {
            return Response::pass();
        };
        if self.require_typeable && layouts.get(to).strokes_for(&text).is_none() {
            return Response::pass();
        }
        let typed = layouts.get(cur).text(&self.buffer);
        let before = layouts.get(cur).text(&self.buffer[..n - 1]).chars().count();
        let last = layouts.get(cur).text(&self.buffer[n - 1..]);
        self.mid_done = true;
        self.mid_change = Some(MidChange { strokes: self.buffer.clone(), from: cur, to, key: detector::mid_key(cur, &typed) });
        self.buffer_lang = Some(to);
        Response {
            swallow: true,
            actions: vec![
                Action::Replace { delete: before, text, text_layout: to, resend: None, switch_to: Some(to), swallowed: Some((cur, last)) },
                Action::Sound(Sound::Switch),
            ],
        }
    }

    fn boundary(&mut self, ctx: &Ctx, k: KeyPress) -> Response {
        self.last_action = None;
        self.last_word = None;
        let strokes = std::mem::take(&mut self.buffer);
        let buffer_lang = self.buffer_lang;
        let mid = self.mid_change.take();
        self.mid_done = false;
        self.mid_rejected = None;
        let (Some(from), false) = (ctx.current, strokes.is_empty()) else { return Response::pass() };
        if Some(from) != buffer_lang {
            return Response::pass();
        }
        let is_space = k.key == keys::SPACE;
        let layouts = self.layouts.clone().unwrap();
        let typed = layouts.get(from).text(&strokes);

        // The user erased our change and typed the same keys again: remember, leave alone.
        let retyped = self.rejected.take();
        self.pending_reject = None;
        if let Some(r) = retyped {
            if r.strokes == strokes && r.lang == from {
                self.settings.learn_never(&r.key);
                self.dirty = true;
                if is_space {
                    self.last_word = Some((strokes, from));
                }
                return Response::pass();
            }
        }

        // 1. Wrong layout?  2. Otherwise a typo?  3. Then ё on the Russian result.
        let mut out: Option<String> = None;
        let mut target = from;
        let mut undo_key = String::new();
        if self.auto_allowed(ctx) {
            let sp = self.speller.clone().unwrap();
            if self.settings.enabled {
                if let Some((conv, to)) = detector::decide(sp.as_ref(), &self.settings, &layouts, &strokes, from) {
                    out = Some(conv);
                    target = to;
                    undo_key = word_key(from, &typed);
                }
            }
            if out.is_none() && self.settings.typos {
                if let Some(fixed) = detector::typo_fix(sp.as_ref(), &self.settings, &typed, from) {
                    out = Some(fixed);
                    undo_key = format!("fix:{}", split_core(&typed).1.to_lowercase());
                }
            }
            if self.settings.yo && target == Lang::Ru {
                let base = out.clone().unwrap_or_else(|| typed.clone());
                if let Some(y) = self.yo.apply(&self.settings, &base) {
                    out = Some(y);
                    if undo_key.is_empty() {
                        undo_key = format!("yo:{}", split_core(&base).1.to_lowercase());
                    }
                }
            }
        }
        let out = match out {
            Some(o) if o != typed => o,
            _ => {
                if is_space {
                    match mid {
                        // Changed while typing: ⇧⇧ right after the space undoes that change.
                        Some(m) if m.to == from && layouts.find(m.from).is_some() => {
                            // Learned as the whole word, which also stops the change while typing.
                            let original = layouts.get(m.from).text(&strokes);
                            self.last_action = Some(Undo {
                                delete: typed.chars().count() + 1,
                                restore: format!("{original} "),
                                restore_layout: m.from,
                                key: word_key(m.from, &original),
                                manual: false,
                            });
                        }
                        _ => self.last_word = Some((strokes, from)),
                    }
                }
                return Response::pass();
            }
        };
        if self.require_typeable && layouts.get(target).strokes_for(&out).is_none() {
            if is_space {
                self.last_word = Some((strokes, from));
            }
            return Response::pass();
        }
        let out_len = out.chars().count();
        if is_space {
            self.last_action = Some(Undo {
                delete: out_len + 1,
                restore: format!("{typed} "),
                restore_layout: from,
                key: undo_key.clone(),
                manual: false,
            });
        }
        // The word plus its space/return.
        self.pending_reject = Some((Reject { strokes, key: undo_key, lang: from }, out_len + 1));
        let switched = target != from;
        Response {
            swallow: true,
            actions: vec![
                Action::Replace {
                    delete: typed.chars().count(),
                    text: out,
                    text_layout: target,
                    resend: Some(k),
                    switch_to: switched.then_some(target),
                    swallowed: None,
                },
                Action::Sound(if switched { Sound::Switch } else { Sound::Fix }),
            ],
        }
    }

    /// The set of held modifiers changed. Detects ⇧⇧ and the selection hotkey taps.
    pub fn modifiers(&mut self, ctx: &Ctx, mods: Mods) -> Response {
        self.mods = mods;
        if mods.any() {
            if !self.chord_peak.any() {
                self.chord_start = ctx.now;
                self.chord_key_pressed = false;
            }
            self.chord_peak = self.chord_peak.union(mods);
            return Response::pass();
        }
        if !self.chord_peak.any() {
            return Response::pass();
        }
        let peak = std::mem::take(&mut self.chord_peak);
        if self.chord_key_pressed || ctx.now - self.chord_start >= TAP_MAX || !self.active(ctx) {
            return Response::pass();
        }
        let shift_only = Mods { shift: true, ..Mods::default() };
        let hotkey = match self.settings.selection_hotkey {
            SelectionHotkey::AltShift => Some(Mods { shift: true, alt: true, ..Mods::default() }),
            SelectionHotkey::CtrlShift => Some(Mods { shift: true, ctrl: true, ..Mods::default() }),
            SelectionHotkey::Off => None,
        };
        if peak == shift_only {
            if ctx.now - self.last_shift_tap < DOUBLE_TAP {
                self.last_shift_tap = 0.0;
                return self.double_shift(ctx);
            }
            self.last_shift_tap = ctx.now;
        } else if Some(peak) == hotkey {
            self.last_shift_tap = 0.0;
            return Response { swallow: false, actions: vec![Action::ConvertSelection] };
        }
        Response::pass()
    }

    /// ⇧⇧: undo the last conversion, or convert the word just typed.
    pub fn double_shift(&mut self, ctx: &Ctx) -> Response {
        let Some(layouts) = self.layouts.clone() else { return Response::pass() };
        if let Some(a) = self.last_action.take() {
            if a.manual {
                self.settings.always.remove(&a.key);
            } else {
                self.settings.learn_never(&a.key);
            }
            self.dirty = true;
            self.reset();
            return Response {
                swallow: false,
                actions: vec![Action::Replace {
                    delete: a.delete,
                    text: a.restore,
                    text_layout: a.restore_layout,
                    resend: None,
                    switch_to: Some(a.restore_layout),
                    swallowed: None,
                }],
            };
        }
        let Some(from) = ctx.current.filter(|l| layouts.find(*l).is_some()) else { return Response::pass() };
        let sp = self.speller.clone();
        if !self.buffer.is_empty() && self.buffer_lang == Some(from) {
            // Undo a change made while typing this word: back to the old layout, and learn
            // to leave these first letters alone.
            if let Some(m) = self.mid_change.take().filter(|m| m.to == from && layouts.find(m.from).is_some()) {
                self.settings.learn_never(&m.key);
                self.dirty = true;
                let typed = layouts.get(from).text(&self.buffer);
                let text = layouts.get(m.from).text(&self.buffer);
                self.buffer_lang = Some(m.from);
                return Response {
                    swallow: false,
                    actions: vec![Action::Replace {
                        delete: typed.chars().count(),
                        text,
                        text_layout: m.from,
                        resend: None,
                        switch_to: Some(m.from),
                        swallowed: None,
                    }],
                };
            }
            // Mid-word: convert what is typed so far and keep typing in the new layout.
            self.mid_done = true;
            let Some(to) = detector::pick_target(sp.as_deref(), &layouts, &self.buffer, from) else { return Response::pass() };
            let typed = layouts.get(from).text(&self.buffer);
            let text = layouts.get(to).text(&self.buffer);
            self.buffer_lang = Some(to);
            return Response {
                swallow: false,
                actions: vec![Action::Replace {
                    delete: typed.chars().count(),
                    text,
                    text_layout: to,
                    resend: None,
                    switch_to: Some(to),
                    swallowed: None,
                }],
            };
        }
        if let Some((strokes, src)) = self.last_word.take().filter(|(_, l)| layouts.find(*l).is_some()) {
            let Some(dst) = detector::pick_target(sp.as_deref(), &layouts, &strokes, src) else { return Response::pass() };
            let typed = layouts.get(src).text(&strokes);
            let out = layouts.get(dst).text(&strokes);
            let key = detector::learn_always_key(&layouts, src, &typed, dst);
            self.settings.learn_always(&key);
            self.dirty = true;
            self.last_action = Some(Undo {
                delete: out.chars().count() + 1,
                restore: format!("{typed} "),
                restore_layout: src,
                key,
                manual: true,
            });
            return Response {
                swallow: false,
                actions: vec![
                    Action::Replace {
                        delete: typed.chars().count() + 1,
                        text: format!("{out} "),
                        text_layout: dst,
                        resend: None,
                        switch_to: Some(dst),
                        swallowed: None,
                    },
                    Action::Sound(Sound::Switch),
                ],
            };
        }
        // Nothing to convert: just switch to the next layout.
        match layouts.others(from).first() {
            Some(&to) => Response { swallow: false, actions: vec![Action::Switch(to)] },
            None => Response::pass(),
        }
    }

    /// For the front-end's status line.
    pub fn held_mods(&self) -> Mods {
        self.mods
    }
}
