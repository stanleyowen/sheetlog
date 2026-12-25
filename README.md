<div align="center">

<img src="apps/desktop/icons/icon.svg" width="96" height="96" alt="Sheetlog logo" />

# Sheetlog

**No more `final_v3_REAL.docx`.**

Every save of your Excel, Word and PowerPoint files is kept. See what changed in plain words, and go back any time.

![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8D8?style=flat-square&logo=tauri&logoColor=white)
![React 19](https://img.shields.io/badge/React-19-149eca?style=flat-square&logo=react&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-3178C6?style=flat-square&logo=typescript&logoColor=white)
![SQLite](https://img.shields.io/badge/SQLite-003B57?style=flat-square&logo=sqlite&logoColor=white)
[![License: AGPL 3.0](https://img.shields.io/badge/license-AGPL--3.0-14594a?style=flat-square)](LICENSE)
![Status: early version](https://img.shields.io/badge/status-early%20version-f0a53a?style=flat-square)

[Website](https://sheetlog.stanleyowen.com) · [Download](#get-started) · [Why](#why) · [Features](#features) · [How it works](#how-it-works) · [Privacy](#privacy-and-safety) · [Development](#development)

<br />

<a href="https://sheetlog.stanleyowen.com/#film">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/film-still.webp" />
    <img src="docs/film.webp" alt="Preview of the Sheetlog film: copies of a budget pile up, one file is left, each save is kept, and a formula that someone typed over is marked" width="900" />
  </picture>
</a>

**[▶ Watch the 50-second film with sound](https://sheetlog.stanleyowen.com/#film)**

</div>

## Why

Office only keeps version history for files in OneDrive or SharePoint. Files on a **hard drive, USB drive, network share or another cloud folder** get none, so people save copy after copy and still can't tell what changed.

Sheetlog gives those files a history. Choose a folder and keep working as usual. There is nothing new to learn: no commits, no save button, no account.

## Features

<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/changes-dark.png" />
  <img src="docs/screenshots/changes-light.png" alt="Sheetlog showing what changed in a budget: a formula replaced by a typed value, three edited cells and one new row" width="900" />
</picture>

<br /><br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/word-dark.png" />
  <img src="docs/screenshots/word-light.png" alt="Sheetlog showing what changed in a Word contract: 30 days became 14, one paragraph added and one deleted" width="900" />
</picture>

</div>

| | |
|---|---|
| 🕒 **Every save is kept** | Sheetlog watches your folders and keeps a version each time an Excel, Word or PowerPoint file is saved |
| 🔍 **Changes in plain words** | "1 formula replaced by a typed value, 3 cells edited, 1 row added", then the cells themselves |
| 📄 **Reads documents and slides** | Word: which words, paragraphs, table rows, pictures and comments changed. PowerPoint: slides added, moved, hidden or edited, and speaker notes |
| ⚠️ **Catches costly mistakes** | Points out formulas that were typed over, cells that now show an error, and tracked changes left in a document |
| 🛡️ **Warns about risky changes** | Tells you when a file gained macros, or now loads something from the internet |
| 🧭 **Follows rows and columns** | Inserting, deleting, moving or sorting rows doesn't make everything below look changed |
| ↩️ **Restoring is safe** | Save an old version as a copy, or replace the file. The current one is always kept first |
| 🏷️ **Named versions** | Mark one "Sent to tax office" and it is never cleaned up |
| 💾 **Small on disk** | Pictures and videos that didn't change between saves of a large file are stored once |
| 🗂️ **Tames old copies** | Suggests adding `final_v2` files to the timeline of the file they came from |
| 🌗 **Light and dark** | Follows your system theme, and works with the keyboard alone |

<div align="center">
<br />
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/restore-dark.png" />
  <img src="docs/screenshots/restore-light.png" alt="Restoring a version: save it as a copy, or replace the current file" width="760" />
</picture>
<br /><br />
</div>

## Get started

> [!NOTE]
> Word and PowerPoint support is new and isn't in version 0.1.0 yet. Until the next release, build it yourself.

| System | Download |
|---|---|
| Mac (Apple and Intel) | [Sheetlog_0.1.0_universal.dmg](https://github.com/stanleyowen/sheetlog/releases/download/v0.1.0/Sheetlog_0.1.0_universal.dmg) |
| Windows (most computers) | [Sheetlog_0.1.0_x64-setup.exe](https://github.com/stanleyowen/sheetlog/releases/download/v0.1.0/Sheetlog_0.1.0_x64-setup.exe) |
| Windows on ARM | [Sheetlog_0.1.0_arm64-setup.exe](https://github.com/stanleyowen/sheetlog/releases/download/v0.1.0/Sheetlog_0.1.0_arm64-setup.exe) |
| Linux | [AppImage](https://github.com/stanleyowen/sheetlog/releases/download/v0.1.0/Sheetlog_0.1.0_amd64.AppImage) or [.deb](https://github.com/stanleyowen/sheetlog/releases/download/v0.1.0/Sheetlog_0.1.0_amd64.deb) |

Open it, click **Choose a folder**, and save a file in it to see its first change.

The app isn't signed with a paid certificate yet, so your computer will warn you the first time. The [release notes](https://github.com/stanleyowen/sheetlog/releases/tag/v0.1.0) explain how to open it.

### Build it yourself

You need [Rust](https://rustup.rs), Node 20.19 or later, and [Tauri's system requirements](https://v2.tauri.app/start/prerequisites/).

```sh
cd ui
npm install
npm run tauri -- build
```

The app is saved in `target/release/bundle`.

> [!NOTE]
> This is an early version. It has been tested on a Mac and on Windows 11 with real Excel saves. The Linux version builds and passes its tests, but hasn't been tried by hand.

### Good to know

- History starts when you add a folder. Earlier saves can't be recovered.
- `.xlsx`, `.xlsm`, `.docx`, `.docm`, `.pptx` and `.pptm` files are supported. You choose which types to keep. Password-protected files are kept and can be restored, but not compared.
- Folders are checked every 3 seconds, and up to every 60 seconds if they are large or slow. Two saves between checks become one version.
- Every version is kept for 30 days, then one a day for a year, then one a month. Named and latest versions always stay.
- For PowerPoint, Sheetlog shows text, tables, notes and which pictures changed, not how slides look. For Word, changes to formatting alone aren't listed.
- "Saved by" is the name Office stored in the file. It can be missing or wrong.

## How it works

```mermaid
flowchart LR
    E[You save in Office] --> W[Sheetlog notices]
    W --> K[(Version kept<br/>on your computer)]
    K --> C[See what changed]
    K --> R[Restore any version]
```

The comparison lines up columns, then matches rows, before looking at single cells. Formulas are compared by what they refer to, so `=SUM(B2:B10)` turning into `=SUM(B2:B11)` after a row is inserted isn't reported as a change.

Word documents are compared paragraph by paragraph, then word by word. Slides are matched by the number PowerPoint gives them, so moving one isn't reported as deleting and adding it.

## Privacy and safety

- **Your files stay on your computer.** There are no accounts, analytics or uploads. Only the optional Office panel uses the internet, and it is off until you connect it.
- **Files are treated as untrusted.** Macros and formulas never run, links are never followed, and files built to exhaust memory are refused.
- **Restored files stay untrusted.** If a file was marked as coming from the internet when it was saved, its restored copy is too, so Office still blocks its macros.
- **The interface has few powers.** It can only call a short list of named commands and has no general access to files.

> [!IMPORTANT]
> Sheetlog is not a backup. Versions are on the same computer as your files, so they are lost if its disk fails. They are not separately encrypted.

[What Sheetlog protects against, and what it doesn't →](docs/security.md)

### Office panel (experimental)

An optional side panel shows a file's versions inside Excel, Word and PowerPoint. It can only read your documents, not change them. It passes encrypted messages through a small server that stores nothing. The encryption hasn't been independently reviewed yet, so don't use the panel with sensitive files. [Read how it works and how to run your own server →](docs/office-panel.md)

## Development

```sh
# In ui/
npm run dev              # the interface alone, with sample data, at http://127.0.0.1:1420
npm run tauri -- dev     # the real app

# In the top folder
cargo test --workspace

# The panel's server, tested together with the app's side of the connection
cargo build -p sheetlog-link --example echo
cd apps/relay && npm install && npm test
```

After changing dependencies, run `python3 scripts/notices.py` to update the library notices, and `cargo deny check advisories bans sources` to look for known problems.

In development builds, set `SHEETLOG_DATA=/some/folder` to keep test history apart from your own.

| Path | What it does |
|---|---|
| [`crates/core`](crates/core) | Reads and compares Excel, Word and PowerPoint files. No disk or network access |
| [`crates/history`](crates/history) | Watches folders, stores versions, restores and cleans up |
| [`crates/link`](crates/link) | The encrypted connection between the app and the Office panel |
| [`apps/desktop`](apps/desktop) | The Tauri app: window, tray icon, and the commands the interface may call |
| [`apps/relay`](apps/relay) | Hosts the website and the Office panel, and passes the panel's messages on |
| [`ui`](ui) | The interface, the Office panel in `ui/src/panel`, and the website in `ui/site`. All text is in `ui/src/strings.ts` |
| [`fixtures`](fixtures) | Pairs of files with the comparison each should give |

## License

Copyright © 2026 Stanley Owen. Licensed under the [GNU Affero General Public License v3.0](LICENSE).

You may use, change and share Sheetlog, including commercially. If you share a changed version, or let people use one over a network, you must offer them its source code under the same license. It comes without any warranty.

The libraries it includes are listed with their licenses in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
