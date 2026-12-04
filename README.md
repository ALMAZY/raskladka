# Raskladka

Переключатель раскладки EN/RU для macOS, Windows и Linux. Если слово набрано не в той раскладке, Raskladka после пробела перепечатывает его в правильной и переключает раскладку.

| Набрали | После пробела |
|---|---|
| ![ghbdtn](docs/typed.png) | ![привет](docs/switched.png) |

Ещё ставит ё там, где она обязательна (`еще` → `ещё`):

<img src="docs/yo.png" width="330" alt="ещё">

## Возможности

Что нового — в [CHANGELOG.md](CHANGELOG.md).

- Автопереключение после пробела, Enter или Tab: `ghbdtn` → `привет`, `руддщ` → `hello`.
- Другие языки на Windows и macOS: немецкий, греческий, украинский и любой, чья раскладка включена и у которого в системе есть проверка орфографии (на Windows: Параметры → Время и язык → Язык; на Mac словари уже встроены). Например, `yeit` → `zeit`, если стоит немецкая. Raskladka ничего не скачивает.
- ⇧⇧ (два раза Shift): отменить замену или перевести последнее слово.
- Перевод выделенного текста: ⌥⇧ на macOS, Ctrl+Shift на Windows, Alt+Shift на Linux. На Windows и macOS нажмите ещё раз, и текст перейдёт в следующую установленную раскладку, по кругу (английская, русская, немецкая, греческая...).
- Ё по словарю [e2yo](https://github.com/e2yo/eyo-kernel).
- Опечатки в одну букву: `превет` → `привет`. По умолчанию выключено.
- Режим для каждой программы: включено, только ⇧⇧ и перевод выделенного, выключено. В терминалах и редакторах кода выключено сразу.
- Пауза на Windows и macOS: пункт «Пауза» в меню значка, Raskladka ничего не меняет до «Продолжить».
- Обучение. Если отменить замену через ⇧⇧ или стереть её и набрать слово заново, слово больше не меняется. Если перевести слово через ⇧⇧, в следующий раз оно поменяется само.

Слово меняется, только если в текущей раскладке это не слово, а в другой раскладке слово, и выглядит оно там иначе (одинаковые в английской и немецкой раскладке слова не трогаются). Слова с цифрами, ссылки и однобуквенные не трогаются.

<img src="docs/settings-general.png" width="420" alt="Настройки"> <img src="docs/settings-words.png" width="420" alt="Выученные слова">

## Установка

### macOS 13 и новее

1. Скачайте `Raskladka-macos.zip` со страницы [последнего релиза](https://github.com/ALMAZY/raskladka/releases/latest), распакуйте и перенесите `Raskladka.app` в «Программы».
2. Первый запуск: правой кнопкой по `Raskladka.app` → «Открыть» → «Открыть». Сборка не подписана сертификатом Apple, поэтому macOS спрашивает один раз.
3. Системные настройки → Конфиденциальность и безопасность → Универсальный доступ → включить Raskladka.

Значок ⌨ EN/RU появится в строке меню. После обновления на новую версию доступ, возможно, придётся выдать заново.

Или соберите сами (нужны Command Line Tools, `xcode-select --install`):

```bash
git clone https://github.com/ALMAZY/raskladka.git
cd raskladka
./build.sh
open ~/Applications/Raskladka.app
```

### Windows 10 и 11

1. Скачайте `raskladka-windows-x86_64.exe` со страницы [последнего релиза](https://github.com/ALMAZY/raskladka/releases/latest).
2. Запустите его. Установка не нужна.
3. В Windows должны быть раскладки English и Russian.

Значок EN/RU появится в трее. В программах, запущенных от администратора, Raskladka не работает.

### Linux (Ubuntu 24.04+, GNOME на Wayland)

Скачайте `raskladka-linux-x86_64.tar.gz` со страницы [последнего релиза](https://github.com/ALMAZY/raskladka/releases/latest) и выполните:

```bash
tar xzf raskladka-linux-x86_64.tar.gz
cd raskladka-linux
./install.sh
sudo ./setup-permissions.sh
```

Потом выйдите из системы и войдите снова. Нужны источники ввода English (US) и Russian.

`setup-permissions.sh` добавляет вас в группу `input`: без этого на Wayland нельзя читать клавиатуру. После этого любая программа вашего пользователя тоже может читать нажатия клавиш. Если клавиатура перестала отвечать, выполните `pkill raskladka`.

## Состояние

Версия для macOS работает и проверена; декабрьские новинки для Mac (языки, перевод по кругу, пауза) пока проверены самопроверкой на Mac-машине GitHub. Версия для Windows проверена на Windows 11. Версия для Linux собирается и проходит тесты в GitHub Actions, но на настоящем компьютере ещё не запускалась. Как проверить вручную: [TESTING.md](TESTING.md).

## Сборка

- macOS: `./build.sh`, самопроверка `./build.sh --test`, универсальная сборка в zip `./build.sh --release`.
- Windows: `cd cross && cargo build --release -p raskladka-windows`.
- Linux: `cd cross && cargo build --release -p raskladka-linux`.
- Тесты ядра: `cd cross && cargo test -p raskladka-core`.

## Лицензия

GPL-3.0-or-later. Словарь ё: e2yo (MIT). Словари проверки: Hunspell en_US и ru_RU, см. [cross/vendor/hunspell](cross/vendor/hunspell/README.md).
