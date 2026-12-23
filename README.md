# Nácar

**English** · [Español](README.es.md)

A clipboard history for Windows that knows what you copied and lets you paste it in another form. Native Rust with [Rune](https://github.com/anomalyco/rune) and a custom shader: no browser, no Electron, no Tauri.

![Nácar showing a link with its paste forms](docs/img/en/link.png)

## Highlights

- **Knows what you copied.** Colors, links, JSON, JWTs, curl commands, dates and timestamps, lists of numbers and plain text each get their own preview.
- **Pastes it in another form.** JSON as TypeScript, Zod or Pydantic. A color as RGB, HSL, OKLCH or a CSS variable. A link without trackers or as Markdown. A curl command as `fetch` or `httpx`. Numbers as a sum, an average or a JSON list.
- **Reads the text in images.** Copy a screenshot and a **Text** form appears next to it, ready to paste; searching the history finds it too. It uses the reader built into Windows, so the image never leaves your PC.
- **Fast and light.** It opens in about 40 ms. While hidden it draws nothing and uses no CPU.
- **Private by default.** The history lives in memory unless you ask Nácar to keep it, and whatever is saved is encrypted with your Windows account. API keys and tokens forget themselves after a few minutes, apps you choose are ignored, and content that password managers mark as private is never stored.
- **Stays out of the way.** Drag it anywhere and it reopens there.
- **Speaks your language.** English or Spanish, following the Windows display language.

![JSON pasted as Pydantic models](docs/img/en/types.png)

## Install

Nácar runs on Windows 11 (64-bit) and has not been tested on Windows 10. Download `nacar.exe` from the [latest release](https://github.com/Fdiazg/nacar/releases/latest) and open it. The file is not signed, so Windows SmartScreen may warn the first time: choose **More info** and then **Run anyway**.

After that you don't need to come back here: once a day Nácar checks for a new release and offers it at the bottom of the list. **Update** downloads it, checks it against the release's SHA-256 digest, and reopens on the new version. To look right away, use **Check for updates** in the settings or the tray menu.

To build it from source instead:

```powershell
.\scripts\fetch-rune.ps1   # once: clones Rune at the pinned revision into .deps/rune
cargo build --release
.\target\release\nacar.exe
```

The Rust toolchain version is pinned in `rust-toolchain.toml`, and `rustup` installs it on the first build.

The first time you open `nacar.exe`, Nácar installs itself for your user, with no admin rights. It copies itself to `%LOCALAPPDATA%\Programs\Nacar`, adds a Start menu entry and an entry in Settings > Apps, and starts with Windows. After that, the build folder can be deleted. To remove it, use **Uninstall** in Settings > Apps or in the tray menu: it also deletes the saved history, pinned items and settings.

## Usage

`Win + V` or `Ctrl + Alt + V` opens it, and it pastes into the window you were in. While Nácar is running it takes over `Win + V` with a keyboard hook. Windows settings are left untouched, and the built-in history comes back when Nácar exits. The sliders button next to the search box, `Ctrl + ,` or **Settings…** in the tray menu opens the settings: `Win + V`, startup with Windows, update notices, keeping the history after closing, how soon keys and tokens are forgotten, and which apps to ignore. The tray menu also puts the window back in the center.

| Key | Action |
| --- | --- |
| `↑` `↓` | Choose an entry |
| `←` `→` | Choose a form |
| `Enter` | Paste into the previous window |
| `Ctrl + Enter` | Add the form to the paste queue, or remove it. `Ctrl + click` on a row does the same |
| `Ctrl + C` | Copy the form without pasting |
| `Page Up` `Page Down` | Jump through the list, or scroll the settings |
| `Tab` | Expand or shrink the panel |
| `Ctrl + P` | Pin the entry to the top, or unpin it |
| `Delete` | Remove the entry (with an empty search box) |
| `Ctrl + 1` … `Ctrl + 9` | Paste that row right away; the first nine rows show their number |
| `Ctrl + ,` | Open or close the settings |
| `Esc` | Empty the queue, or close |

The selected row, or the one under the pointer, also has pin and delete buttons. **Clear history**, at the end of the list, removes everything that is not pinned and asks first.

**Paste queue.** Mark several entries in order, such as an email and a password, and press `Enter`: the first one is pasted right away and each `Ctrl + V` after that pastes the next. The queue ends when it runs out, when you copy something else, when you open Nácar, or after two minutes without pasting.

![Two entries in the paste queue](docs/img/en/queue.png)

Typing filters the history. An expression such as `12990*1.19` shows its result.

![The expanded panel](docs/img/en/expanded.png)

![Text read from a screenshot](docs/img/en/image.png)

![Settings](docs/img/en/settings.png)

## Privacy

By default the history is lost when Nácar exits, except pinned items. Those are stored in `%LOCALAPPDATA%\Nacar\pinned.bin`, encrypted with Windows DPAPI, so only your account on this PC can read them. If you turn on **Keep history after closing**, the rest goes to `history.bin` next to it, encrypted the same way, for 1, 7 or 30 days or forever; images and anything that looks like a key or token are left out. Turning it off deletes the file. `settings.txt` keeps the settings and the window position. Text in images is read on this PC and kept in memory only. The keyboard hook only reacts to `Win + V`; a second one reacts to `Ctrl + V`, only while a paste queue has entries left. Neither records anything.

The only network request is the update check, once a day or when you press **Check for updates**: it asks GitHub for the public details of the latest release and sends nothing about you or what you copied. The daily one can be turned off with **Tell me about new versions**.

To try another language, set `NACAR_LANG` to `en` or `es` before starting it.

## Development

```powershell
cargo test
cargo clippy
.\scripts\screenshots.ps1   # renders docs/img from sample data (debug builds only)
```

| Path | Role |
| --- | --- |
| `src/forms.rs`, `src/typegen.rs` | Recognize the copied text and build its forms |
| `src/history.rs` | History, selection and window state |
| `src/platform.rs` | Windows: clipboard listener, paste, `Win + V` hook, settings |
| `src/store.rs` | Encrypted storage for pinned items |
| `src/install.rs` | Per-user install and uninstall |
| `src/i18n.rs` | English and Spanish texts |
| `src/view.rs` | Interface |
| `src/material.rs`, `src/material.wgsl` | The nacre material shader |

Code identifiers are in English; some comments are in Spanish.

## License

[MIT](LICENSE). Bundled fonts and Rune keep their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
