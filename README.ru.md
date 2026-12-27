<div align="center">

<img src="native/icons/icon.svg" width="140" alt="Логотип OrliGram">

# OrliGram

**Нативный клиент Telegram на Rust: лёгкий, без Electron и TDLib.**

[English](README.md) · **Русский**

</div>

Это мой форк [Oxigram](https://github.com/Timon2306/oxigram) от Timon2306,
допиленный под себя. Нумерация версий своя, с 1.0.0.

## Что добавлено

- **Несколько аккаунтов** без лимита. Все на связи и присылают уведомления,
  полностью грузится только открытый.
- **Клавиатура в духе Vim**: подсказки по `f`, hjkl и прочее (`?` покажет всё).
- **Папки колонкой слева** с иконками, как в Telegram Desktop.
- **Масштаб интерфейса** в процентах с предпросмотром.
- **Список чатов** тянется по ширине и сжимается до аватарок, когда открыт чат.
- **Ссылки**: карточка в сообщении, окно перед открытием и чтение статьи через
  Telegram (Instant View), чтобы не светить свой IP.
- **Эмодзи, стикеры, GIF**: всплывают по наведению, по клику встают колонкой
  справа; все паки, закрепление без ограничений (ПКМ), выбор стрелками.
- **Приватность** отдельным разделом настроек, номер телефона скрыт под глазком.
- Чат на всю ширину окна и запоминание места в чате.

Всё остальное от оригинала: чаты, медиа, голосовые, файлы, прокси и обход
блокировок, код-пароль с шифрованием, трей и уведомления.

**Чего нет:** звонков, историй, секретных чатов, анимированных стикеров,
MTProto-прокси.

**Про IP:** скрыто только то, что приходит с серверов Telegram (предпросмотр и
Instant View). Открытие в браузере идёт напрямую.

## Сборка

Готовые файлы для Windows и Linux лежат в
[релизах](https://github.com/kuanysh228/OrliGram/releases). На Arch:

```sh
git clone https://github.com/kuanysh228/OrliGram
cd OrliGram/packaging/aur/orligram-bin
makepkg -si
```

Из исходников нужен [Rust](https://rustup.rs).

```sh
git clone https://github.com/kuanysh228/OrliGram
cd OrliGram
cargo run --release -p oxigram-native
```

Debian/Ubuntu сначала:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev \
  libfontconfig1-dev libgtk-3-dev libayatana-appindicator3-dev \
  libdbus-1-dev libasound2-dev libssl-dev
# видео внутри программы: ещё libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
# и --features gstreamer
```

## Как начать

Нужны свои `api_id` и `api_hash`: <https://my.telegram.org> → **API development
tools**. Вставьте их при первом запуске и войдите по номеру. Они и сессия
хранятся только на вашем компьютере.

## Лицензия

[MIT](LICENSE). Оригинал © Timon2306, доработки © kuanysh228.

Интерфейс на [Slint](https://slint.dev) (Royalty-free лицензия, копии в
`native/vendor/`). Флаги: [Twemoji](https://github.com/twitter/twemoji), CC-BY
4.0, см. `native/fonts/OxigramFlags-LICENSE.md`. Шрифт Open Sans под SIL OFL.

Неофициальный клиент, с Telegram не связан.

<a href="https://slint.dev"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" height="48" alt="Made with Slint"></a>
