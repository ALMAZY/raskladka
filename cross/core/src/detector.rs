// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides whether a finished word was typed in the wrong layout, or has a typo.

use crate::layout::{Lang, Layout, Layouts, Stroke};
use crate::settings::Settings;

/// Spell checking.
pub trait Speller: Send + Sync {
    /// True if `word` is spelled correctly in `lang` (as written, case matters).
    fn check(&self, word: &str, lang: Lang) -> bool;
    /// Corrections for a misspelled word, best first.
    fn suggest(&self, word: &str, lang: Lang) -> Vec<String>;
    /// True if this speller knows `lang`. Without a speller a language takes no part in
    /// the automatic changes: its words are never checked, so they are never changed.
    fn has(&self, lang: Lang) -> bool {
        lang == Lang::En || lang == Lang::Ru
    }
}

/// Several spellers: for each language the first that has it answers.
pub struct Spellers(pub Vec<std::sync::Arc<dyn Speller>>);

impl Spellers {
    fn for_lang(&self, lang: Lang) -> Option<&dyn Speller> {
        self.0.iter().find(|s| s.has(lang)).map(|s| s.as_ref())
    }
}

impl Speller for Spellers {
    fn check(&self, word: &str, lang: Lang) -> bool {
        self.for_lang(lang).is_some_and(|s| s.check(word, lang))
    }
    fn suggest(&self, word: &str, lang: Lang) -> Vec<String> {
        self.for_lang(lang).map(|s| s.suggest(word, lang)).unwrap_or_default()
    }
    fn has(&self, lang: Lang) -> bool {
        self.for_lang(lang).is_some()
    }
}

/// Hunspell en_US + ru_RU dictionaries, compiled into the binary.
pub struct Hunspell {
    en: spellbook::Dictionary,
    ru: spellbook::Dictionary,
}

const EN_AFF: &str = include_str!("../../vendor/hunspell/en_US/en_US.aff");
const EN_DIC: &str = include_str!("../../vendor/hunspell/en_US/en_US.dic");
const RU_AFF: &str = include_str!("../../vendor/hunspell/ru_RU/ru_RU.aff");
const RU_DIC: &str = include_str!("../../vendor/hunspell/ru_RU/ru_RU.dic");

impl Hunspell {
    /// Parses the bundled dictionaries (a fraction of a second; do it off the input thread).
    pub fn bundled() -> Self {
        let (en, ru) = std::thread::scope(|s| {
            let en = s.spawn(|| spellbook::Dictionary::new(EN_AFF, EN_DIC).expect("en_US dictionary"));
            let ru = s.spawn(|| spellbook::Dictionary::new(RU_AFF, RU_DIC).expect("ru_RU dictionary"));
            (en.join().unwrap(), ru.join().unwrap())
        });
        Hunspell { en, ru }
    }
    fn dict(&self, lang: Lang) -> Option<&spellbook::Dictionary> {
        match lang {
            Lang::En => Some(&self.en),
            Lang::Ru => Some(&self.ru),
            _ => None,
        }
    }
}

impl Speller for Hunspell {
    fn check(&self, word: &str, lang: Lang) -> bool {
        self.dict(lang).is_some_and(|d| d.check(word))
    }
    fn suggest(&self, word: &str, lang: Lang) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(d) = self.dict(lang) {
            d.suggest(word, &mut out);
        }
        out
    }
}

/// Splits "«слово»," into ("«", "слово", "»,").
pub fn split_core(s: &str) -> (&str, &str, &str) {
    let first = s.char_indices().find(|(_, c)| c.is_alphabetic()).map(|(i, _)| i);
    let last = s.char_indices().rev().find(|(_, c)| c.is_alphabetic()).map(|(i, c)| i + c.len_utf8());
    match (first, last) {
        (Some(f), Some(l)) => (&s[..f], &s[f..l], &s[l..]),
        _ => (s, "", ""),
    }
}

/// Learned-word key: "en:ghbdtn", "ru:руддщ".
pub fn word_key(lang: Lang, typed: &str) -> String {
    format!("{}:{}", lang.code(), typed.to_lowercase())
}

/// "Always convert" key with the language to convert to: "en>ru:ghbdtn".
pub fn always_key(from: Lang, typed: &str, to: Lang) -> String {
    format!("{}>{}:{}", from.code(), to.code(), typed.to_lowercase())
}

/// Where a key without a target ("en:ghbdtn", as all keys were with two languages) goes:
/// English and Russian to each other, other languages to the next layout.
pub(crate) fn plain_target(layouts: &Layouts, from: Lang) -> Option<Lang> {
    let others = layouts.others(from);
    let pair = match from {
        Lang::En => Some(Lang::Ru),
        Lang::Ru => Some(Lang::En),
        _ => None,
    };
    pair.filter(|l| others.contains(l)).or_else(|| others.first().copied())
}

/// The key to learn "always convert `typed` from `from` to `to`": the plain key when that
/// is where a plain key goes anyway (so English and Russian keep the old format).
pub fn learn_always_key(layouts: &Layouts, from: Lang, typed: &str, to: Lang) -> String {
    if plain_target(layouts, from) == Some(to) {
        word_key(from, typed)
    } else {
        always_key(from, typed, to)
    }
}

/// The language a learned "always convert" word goes to, if it is learned.
pub fn always_target(settings: &Settings, layouts: &Layouts, from: Lang, typed: &str) -> Option<Lang> {
    let others = layouts.others(from);
    if let Some(to) = others.iter().copied().find(|to| settings.always.contains(&always_key(from, typed, *to))) {
        return Some(to);
    }
    if settings.always.contains(&word_key(from, typed)) {
        plain_target(layouts, from)
    } else {
        None
    }
}

/// Rare words and abbreviations the Hunspell dictionaries accept that collide with
/// very common words of the other language ("еру" = "the", "ша" = "if", "pf" = "за").
/// They are never treated as words, so the common reading wins.
const NOT_WORDS: &[&str] = &["еру", "шт", "иге", "ша", "pf", "ult", "ye"];

/// Two-letter strings count as words only if they are listed here. Hunspell accepts
/// many two-letter abbreviations ("кг", "ул", "св", "hr", "jr", "cd"), and they collide
/// with common abbreviations of the other language: "ок" would become "jr", "РК" "HR",
/// "РФ" "HA", "KZ" "ЛЯ", "RU" "КГ".
const SHORT_EN: &[&str] = &[
    "am", "an", "as", "at", "be", "by", "do", "go", "he", "hi", "id", "if", "in", "is", "it", "jr", "me", "my",
    "no", "of", "oh", "ok", "on", "or", "so", "to", "up", "us", "vs", "we",
];
const SHORT_RU: &[&str] = &[
    "аж", "ай", "ах", "бы", "во", "вы", "да", "до", "ее", "её", "ей", "же", "за", "из", "им", "их", "ко", "ли",
    "мы", "на", "не", "ни", "но", "ну", "об", "ой", "ок", "он", "от", "ох", "по", "со", "та", "те", "то", "ту",
    "ты", "уж", "ух", "эй", "эх",
];

/// Abbreviations Hunspell lacks whose other-layout reading is a rare word
/// ("ceo" -> "сущ", "cfg" -> "сап", "afk" -> "фал"). They count as words, so they stay.
const EXTRA_WORDS: &[&str] = &["afk", "ceo", "cfg"];

/// True if `s` (punctuation trimmed from both ends) is a real word in `lang`.
/// Checked in lower case, because spell checkers accept short capitalised strings
/// ("Еру", "Yt") as possible names. `allow_names` also accepts a capitalised form
/// of 5+ letters ("Латвия").
pub fn is_word(sp: &dyn Speller, s: &str, lang: Lang, allow_names: bool) -> bool {
    let chars: Vec<char> = s.chars().collect();
    let Some(start) = chars.iter().position(|c| c.is_alphabetic()) else { return false };
    let end = chars.iter().rposition(|c| c.is_alphabetic()).unwrap() + 1;
    let core = &chars[start..end];
    if core.len() < 2 {
        return false;
    }
    for &c in core {
        if c.is_alphabetic() {
            if !lang.in_script(c) {
                return false;
            }
        } else if !"'’-".contains(c) {
            return false;
        }
    }
    let word: String = core.iter().collect();
    let lower = word.to_lowercase();
    if NOT_WORDS.contains(&lower.as_str()) {
        return false;
    }
    if core.len() == 2 {
        return match lang {
            Lang::En => SHORT_EN.contains(&lower.as_str()),
            Lang::Ru => SHORT_RU.contains(&lower.as_str()),
            // No list for this language: a two-letter word stays where it was typed (the
            // spell checker decides), but nothing is ever changed into one.
            _ => !allow_names && sp.check(&lower, lang),
        };
    }
    if EXTRA_WORDS.contains(&lower.as_str()) {
        return true;
    }
    if sp.check(&lower, lang) {
        return true;
    }
    allow_names && word != lower && core.len() >= 5 && sp.check(&word, lang)
}

/// The text typed with `strokes` in `to`, if it is a word there and looks different from
/// what was typed in `from`. Tries the whole word, then peels trailing keys that are
/// punctuation in `from` ("ghbdtn," -> "привет,").
fn word_in(sp: &dyn Speller, layouts: &Layouts, strokes: &[Stroke], from: Lang, to: Lang) -> Option<String> {
    let (src, dst) = (layouts.get(from), layouts.get(to));
    let mut cut = strokes.len();
    while cut >= 2 {
        let alt = dst.text(&strokes[..cut]);
        // Layouts that agree on these keys (English and German without y, z or
        // umlauts) would change nothing but the layout: leave those alone.
        if alt != src.text(&strokes[..cut]) && is_word(sp, &alt, to, true) {
            return Some(alt + &src.text(&strokes[cut..]));
        }
        let last = src.char(strokes[cut - 1]);
        if last.chars().all(char::is_alphabetic) {
            break;
        }
        cut -= 1;
    }
    None
}

/// Returns the replacement text and its language if the word should be converted,
/// None to leave it alone. The other layouts are tried in the user's order; only
/// languages the speller has take part.
pub fn decide(
    sp: &dyn Speller,
    settings: &Settings,
    layouts: &Layouts,
    strokes: &[Stroke],
    from: Lang,
) -> Option<(String, Lang)> {
    let src = layouts.get(from);
    let typed = src.text(strokes);
    if settings.never.contains(&word_key(from, &typed)) {
        return None;
    }
    if let Some(to) = always_target(settings, layouts, from, &typed) {
        return Some((layouts.get(to).text(strokes), to));
    }
    if strokes.len() < 2 || typed.chars().any(|c| c.is_ascii_digit()) || !sp.has(from) {
        return None;
    }
    if is_word(sp, &typed, from, false) {
        return None;
    }
    layouts
        .others(from)
        .into_iter()
        .filter(|to| sp.has(*to))
        .find_map(|to| word_in(sp, layouts, strokes, from, to).map(|t| (t, to)))
}

/// Where ⇧⇧ sends a word: the first other layout in which it is a word, else the next layout.
pub fn pick_target(sp: Option<&dyn Speller>, layouts: &Layouts, strokes: &[Stroke], from: Lang) -> Option<Lang> {
    let others = layouts.others(from);
    sp.and_then(|sp| others.iter().copied().filter(|to| sp.has(*to)).find(|to| word_in(sp, layouts, strokes, from, *to).is_some()))
        .or_else(|| others.first().copied())
}

/// Optimal string alignment distance (Levenshtein + adjacent transposition).
fn osa_distance(a: &[char], b: &[char]) -> usize {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, v) in d[0].iter_mut().enumerate() {
        *v = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[n][m]
}

/// Copies the letter case of `model` onto `word` (Title, UPPER or as is).
fn match_case(model: &str, word: &str) -> String {
    let upper = model.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase);
    if upper && model.chars().filter(|c| c.is_alphabetic()).count() > 1 {
        return word.to_uppercase();
    }
    if model.chars().next().is_some_and(char::is_uppercase) {
        let mut c = word.chars();
        return match c.next() {
            Some(f) => f.to_uppercase().chain(c).collect(),
            None => String::new(),
        };
    }
    word.to_string()
}

/// Typo fix ("превет" -> "привет"), None if there is no obvious one.
/// Only a single edit (one wrong, missing, extra or swapped letter) counts as obvious.
pub fn typo_fix(sp: &dyn Speller, settings: &Settings, text: &str, lang: Lang) -> Option<String> {
    let (pre, core, post) = split_core(text);
    let n = core.chars().count();
    if !(4..=30).contains(&n)
        || !sp.has(lang)
        || !core.chars().all(|c| lang.in_script(c))
        || settings.never.contains(&format!("fix:{}", core.to_lowercase()))
        || is_word(sp, core, lang, true)
    {
        return None;
    }
    let lower: Vec<char> = core.to_lowercase().chars().collect();
    // Single-edit suggestions only. Prefer a wrong or swapped letter over a missing or
    // extra one, and the same first letter (people rarely mistype the first letter).
    let mut cands: Vec<Vec<char>> = sp
        .suggest(&core.to_lowercase(), lang)
        .into_iter()
        .filter(|s| s.chars().all(|c| lang.in_script(c)))
        .map(|s| s.to_lowercase().chars().collect::<Vec<char>>())
        .filter(|c| *c != lower && osa_distance(&lower, c) == 1)
        .collect();
    cands.sort_by_key(|c| (c.first() != lower.first(), c.len() != lower.len()));
    let best: String = cands.first()?.iter().collect();
    let fixed = match_case(core, &best);
    Some(format!("{pre}{fixed}{post}"))
}

/// Converts selected text to the other layout. The direction follows the script
/// that dominates the text. Returns the new text and the target layout.
pub fn convert_text(s: &str, layouts: &Layouts) -> Option<(String, Lang)> {
    let (mut cyr, mut lat) = (0, 0);
    for c in s.chars() {
        if Lang::Ru.in_script(c) {
            cyr += 1;
        } else if Lang::En.in_script(c) {
            lat += 1;
        }
    }
    if cyr + lat == 0 {
        return None;
    }
    let (src, dst) = if cyr > lat { (Lang::Ru, Lang::En) } else { (Lang::En, Lang::Ru) };
    let (sl, dl) = (layouts.find(src)?, layouts.find(dst)?);
    let out = s
        .chars()
        .map(|c| match sl.stroke_for(c) {
            Some(st) if !c.is_whitespace() => dl.char(st),
            _ => c.to_string(),
        })
        .collect();
    Some((out, dst))
}

/// `s` retyped with the same keys in `dst`. Whitespace, characters `src` lacks and keys
/// `dst` lacks stay as they are.
fn retype(s: &str, src: &Layout, dst: &Layout) -> String {
    s.chars()
        .map(|c| match src.stroke_for(c) {
            Some(st) if !c.is_whitespace() => Some(dst.char(st)).filter(|t| !t.is_empty()).unwrap_or_else(|| c.to_string()),
            _ => c.to_string(),
        })
        .collect()
}

/// The selection hotkey with any number of layouts: `s` rewritten for the next layout of
/// `list` (the user's layouts, in their order), so pressing the hotkey again cycles through
/// them. Only the key tables are used; `lang` of these layouts does not matter.
///
/// `from` is the layout `s` is in when it is known (our own previous result). Otherwise it is
/// the layout that types most of the letters of `s`, preferring `current`, then list order.
/// Layouts that would leave the text unchanged are skipped (Latin layouts often agree).
/// Returns the new text and the index of its layout.
pub fn cycle_text(s: &str, list: &[Layout], current: Option<usize>, from: Option<usize>) -> Option<(String, usize)> {
    let n = list.len();
    if n < 2 {
        return None;
    }
    let src = match from.filter(|&i| i < n) {
        Some(i) => i,
        None => {
            let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
            let score = |l: &Layout| letters.iter().filter(|&&c| l.stroke_for(c).is_some()).count();
            let best = list.iter().map(score).max().unwrap_or(0);
            if best == 0 {
                return None;
            }
            match current.filter(|&i| i < n && score(&list[i]) == best) {
                Some(i) => i,
                None => list.iter().position(|l| score(l) == best)?,
            }
        }
    };
    (1..n).map(|k| (src + k) % n).find_map(|i| {
        let out = retype(s, &list[src], &list[i]);
        (out != s).then_some((out, i))
    })
}
