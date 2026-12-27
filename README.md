<div align="center">

<img src="native/icons/icon.svg" width="140" alt="OrliGram logo">

# OrliGram

**A native Telegram client in Rust: light, no Electron, no TDLib.**

**English** · [Русский](README.ru.md)

</div>

My fork of [Oxigram](https://github.com/Timon2306/oxigram) by Timon2306, changed
to taste. It has its own version numbers, starting at 1.0.0.

## What is added

- **Several accounts**, no limit. All stay connected and notify; only the open
  one is loaded in full.
- **Vim-like keyboard control**: `f` link hints, hjkl and more (`?` lists all).
- **Folders in a column** on the left with icons, as in Telegram Desktop.
- **Interface scale** in percent, with a preview.
- **Chat list** resizes and shrinks to pictures while a chat is open.
- **Links**: a card in the message, a window before opening, and reading the
  article through Telegram (Instant View) without showing the site your IP.
- **Emoji, stickers, GIFs**: a popup on hover, a column on the right on click;
  all packs, unlimited pinning (right click), arrow keys.
- **Privacy** page in settings; the phone number hides behind an eye.
- Chats use the whole window width and remember where you were.

Everything else comes from the original: chats, media, voice messages, files,
proxies, passcode encryption, tray and notifications.

**Missing:** calls, stories, secret chats, animated stickers, MTProto proxies.

**About your IP:** only what comes from Telegram's servers (the preview and
Instant View) hides it. Opening in the browser connects directly.

## Build

Windows and Linux builds are in
[releases](https://github.com/kuanysh228/OrliGram/releases). On Arch:

```sh
git clone https://github.com/kuanysh228/OrliGram
cd OrliGram/packaging/aur/orligram-bin
makepkg -si
```

To build from source you need [Rust](https://rustup.rs).

```sh
git clone https://github.com/kuanysh228/OrliGram
cd OrliGram
cargo run --release -p oxigram-native
```

On Debian/Ubuntu first:

```sh
sudo apt install build-essential pkg-config libxkbcommon-dev libwayland-dev \
  libfontconfig1-dev libgtk-3-dev libayatana-appindicator3-dev \
  libdbus-1-dev libasound2-dev libssl-dev
# video inside the app: also libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
# and --features gstreamer
```

## Getting started

You need your own `api_id` and `api_hash`: <https://my.telegram.org> → **API
development tools**. Paste them on first start and sign in with your number.
They and the session stay on your computer.

## License

[MIT](LICENSE). Original © Timon2306, changes © kuanysh228.

The interface is made with [Slint](https://slint.dev) (royalty-free license,
copies in `native/vendor/`). Flags: [Twemoji](https://github.com/twitter/twemoji),
CC-BY 4.0, see `native/fonts/OxigramFlags-LICENSE.md`. Open Sans is under SIL OFL.

An unofficial client, not affiliated with Telegram.

<a href="https://slint.dev"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" height="48" alt="Made with Slint"></a>
