# Hunspell dictionaries

Compiled into the Windows and Linux binaries (`include_str!` in `core/src/detector.rs`).
Taken unchanged from [wooorm/dictionaries](https://github.com/wooorm/dictionaries)
(`dictionaries/en`, `dictionaries/ru`), which packages them from
[LibreOffice/dictionaries](https://github.com/LibreOffice/dictionaries) and converts them to UTF-8.

| Folder | Source | Licence |
|---|---|---|
| `en_US/` | SCOWL / wordlist.sourceforge.net, en_US Hunspell dictionary | permissive (MIT/BSD-style), see `en_US/LICENSE` |
| `ru_RU/` | Alexander I. Lebedev, ru_RU Hunspell dictionary | BSD-style, see `ru_RU/LICENSE` |

`ru_RU` modified version notice (required by its licence): this copy differs from the
original in encoding only (KOI8-R converted to UTF-8 by wooorm/dictionaries) and in the
TRY line added by LibreOffice (see `ru_RU/LICENSE`). Raskladka does not change the words.
