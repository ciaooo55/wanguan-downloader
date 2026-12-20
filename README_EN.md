<div align="center">
  <img src="assets/app-icon.png" alt="Wanguan Downloader" width="96" />

  <h1>Wanguan Downloader</h1>

  <p><strong>A fast, lightweight native Windows downloader built for streaming video and everyday files</strong></p>

  <p>
    <a href="https://github.com/ciaooo55/wanguan-downloader/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/ciaooo55/wanguan-downloader?style=flat-square" /></a>
    <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" /></a>
    <img alt="Platform: Windows x64" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6?style=flat-square&logo=windows" />
    <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Slint-DEA584?style=flat-square&logo=rust" />
  </p>

  <p>
    Multi-connection HTTP · HLS / DASH · Dual-track Muxing · Browser Handoff · Play While Downloading · LAN Casting
  </p>

  <p><a href="README.md">简体中文</a> · English · <a href="#-screenshots">Screenshots</a> · <a href="CHANGELOG.md">Changelog</a> · <a href="docs/README.md">Documentation</a></p>
</div>

<br />

**Wanguan Downloader** is a native **Rust + Slint** download manager for Windows (no Electron, no Java runtime). It brings multi-connection file downloads, HLS/DASH stream capture and lossless muxing, FTP/SFTP transfers, and browser download handoff into one clean, responsive workbench.

Active downloads run inside an independent background **Rust Core** — **closing the main window, the video player, or the browser never interrupts ongoing transfers**. Start watching a video while it downloads, or cast it straight to a TV on your local network.

> 🐕 **Wanguan is the name of my Siberian Husky.** Huskies are born sled dogs — energetic, tireless, and once they pick a direction they just keep pulling. That's exactly what this downloader aims to be. [About the name ↓](#-about-the-name)

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/workbench-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/workbench-light.png" />
    <img alt="Wanguan Downloader Main Workbench" src="assets/screenshots/workbench-light.png" width="100%" />
  </picture>
  <sub>Main workbench · Supports Light, Dark, and System themes (this preview adapts to your GitHub theme)</sub>
</div>

---

## 🚀 Quick Start

1. **Install the desktop app**: download `Wanguan-<version>-Windows-x64.exe` from [GitHub Releases](https://github.com/ciaooo55/wanguan-downloader/releases/latest) and run it. It installs for the current user, and you can choose the folder.
2. **Install the browser extension** (optional, for browser handoff):
   - **Firefox**: install from [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/wanguan-downloader/).
   - **Chrome / Edge**: download `Wanguan-Extension-<version>-Chromium.zip` from [Releases](https://github.com/ciaooo55/wanguan-downloader/releases/latest), unzip it to a permanent folder, enable *Developer mode* on the extensions page, then click *Load unpacked*.
   - If you have another download-handoff extension installed, disable it first so you don't get two download prompts. See the [extension guide](extension/README.md).
3. **Start downloading**: paste a link into the workbench, or hover over a web video and click a quality pill.

In-place upgrades keep your tasks and settings. If you uninstall before reinstalling, clear the option to delete local data to keep your download progress. Finished files are preserved. See the [local upgrade guide](docs/guides/v7-local-upgrade.md).

**The current source build** supports English and Simplified Chinese. By default, it uses Simplified Chinese for Chinese system display languages and English otherwise. Change this under *Settings → General → Language*.

---

## ✨ Key Features

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>⚡ Multi-Connection Speed &amp; Resume</strong><br />
      <sub>Dynamic HTTP Range tail splitting, global and per-task speed limits, and expired presigned URL refresh that keeps your downloaded bytes.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>🎬 HLS, DASH &amp; Dual-Track Muxing</strong><br />
      <sub>VOD/live HLS (<code>.m3u8</code>), DASH (<code>.mpd</code>), and split video+audio streams (such as Bilibili <code>.m4s</code>) with quality/track picking and lossless <code>.mp4</code> muxing with bundled FFmpeg.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🌐 Seamless Browser Handoff</strong><br />
      <sub>Quality pills appear when you hover over web videos. Choose a confirmation dialog or a silent one-click download. One-time <code>POST</code> / <code>Blob</code> downloads are handled safely, and <code>Alt</code>-click skips the handoff.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>📺 Play While Downloading &amp; LAN Cast</strong><br />
      <sub>A built-in standalone <code>libmpv</code> player supports playback during download, plus a local media proxy for casting to DLNA, Chromecast, and TVBox devices.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📦 One Queue for Every Protocol</strong><br />
      <sub>HTTP/HTTPS, HLS/DASH, FTP/FTPS, and SFTP (with HTTP CONNECT / SOCKS proxy tunneling) share named queues, schedules, wildcard batch URLs, and cURL import.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>🧠 Independent Rust Core</strong><br />
      <sub>SQLite persistence, Windows DPAPI credential encryption, Win32 Job Object child cleanup, real-time speed graphs, segment maps, and a full CLI.</sub>
    </td>
  </tr>
</table>

---

## 📸 Screenshots

<table>
  <tr>
    <td width="50%" align="center" valign="bottom">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/confirm-dark.png" />
        <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/confirm-light.png" />
        <img alt="Confirm download dialog" src="assets/screenshots/confirm-light.png" width="100%" />
      </picture>
      <br />
      <strong>Confirm Download Dialog</strong><br />
      <sub>Pick folder, category, or queue on browser handoff — or switch to silent one-click downloads</sub>
    </td>
    <td width="50%" align="center" valign="bottom">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/progress-dark.png" />
        <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/progress-light.png" />
        <img alt="Floating progress HUD with live speed graph and segments" src="assets/screenshots/progress-light.png" width="100%" />
      </picture>
      <br />
      <strong>Progress HUD · Live Speed &amp; Segments</strong><br />
      <sub>Lightweight floating HUD showing real-time speed history and multi-connection segment status</sub>
    </td>
  </tr>
</table>

<details>
<summary>🌓 More views: Light &amp; Dark comparison, Task Inspector &amp; Settings</summary>

<br />

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img alt="Main workbench in Light theme" src="assets/screenshots/workbench-light.png" width="100%" />
      <br />
      <sub>Light theme</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img alt="Main workbench in Dark theme" src="assets/screenshots/workbench-dark.png" width="100%" />
      <br />
      <sub>Dark theme</sub>
    </td>
  </tr>
</table>

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/inspector-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/inspector-light.png" />
    <img alt="Task Inspector Drawer" src="assets/screenshots/inspector-light.png" width="100%" />
  </picture>
  <sub>Right-hand task inspector drawer · Live speed bars, segment connection map, and log shortcut</sub>
</div>

<br />

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/settings-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/settings-light.png" />
    <img alt="Settings Window" src="assets/screenshots/settings-light.png" width="76%" />
  </picture>
  <br />
  <sub>Download settings · Save folders, file categories, and speed limits</sub>
</div>

</details>

---

## 🔌 Supported Capabilities

| Feature | Support | Notes |
| :--- | :---: | :--- |
| **HTTP / HTTPS** | ✅ | Multi-connection segmented acceleration, dynamic tail split, resume, presigned URL refresh |
| **HLS (`.m3u8`)** | ✅ | VOD / Live, AES-128 decryption, quality &amp; audio track selection, lossless `.mp4` muxing |
| **DASH (`.mpd` / `.m4s`)** | ✅ | Multi-representation &amp; dual-track video+audio concurrent download with FFmpeg `.mp4` muxing |
| **FTP / FTPS / SFTP** | ✅ | Multi-connection transfers, resume, SSH host-key verification, HTTP CONNECT / SOCKS proxy tunneling |
| **Browser Extensions (MV3)** | ✅ | Chrome / Edge / Firefox media capture, direct GET handoff, safe `POST` / `Blob` preservation, `Alt` bypass |
| **Local Playback &amp; LAN Cast** | ✅ | Standalone `libmpv` play-while-downloading, plus DLNA / Chromecast / TVBox streaming |
| **CLI** | ✅ | Scriptable batch downloads, queue controls, task import/export ([Tools guide](docs/free-edition.md)) |
| **Subtitle Translation** | Optional | Real-time web video speech-to-subtitle with your own API key ([QwenCloud guide](docs/guides/qwencloud-subtitles.md)) |

---

## 🧭 Reference &amp; Development

<details>
<summary>❓ FAQ &amp; Shortcuts</summary>

| Problem | Solution |
| :--- | :--- |
| A new task doesn't show up in the list | Check the status/queue filters on the left and the search box. If the app says the task is hidden, click *Show all* to clear the filters. |
| Download stopped because the link or signature expired | Select the task and press `Enter` to open *Details &amp; Log*, paste the new link, and click *Update and continue*. Or right-click and choose *Refresh download URL (browser-assisted)*. |
| The extension says the desktop app isn't detected | Start the desktop app first, then click *Detect again* or *Retry connection* in the extension popup. |
| The same file triggers two download prompts | Another download-handoff extension is probably active. Disable one of them. |
| Can't find a finished file | Right-click the task and choose *Open containing folder*. Files go to your Windows *Downloads* folder by default; you can change this in Settings. |
| Where are temporary files stored? | The current source build uses `.wanguan-tasks` in the download folder by default. Choose *Settings → Downloads → Temporary files* to change this for new tasks. Leave it blank to follow the download folder. |
| Where do I manage site rules and cookies? | In the current source build, open *More → Web download rules* to manage request headers, site rules, and credentials. |
| How do I cast to a TV or send a link to TVBox? | Connect both devices to the same LAN. Under *More*, choose *Cast to TV* to find DLNA or Chromecast devices, or *Send to TVBox* to find a box and send a temporary playback link. Keep the app running during playback. |
| I want to remove the task but keep the file | *Delete task* only clears temporary data and keeps the finished file. *Delete task and file* removes the local file too. |

</details>

<details>
<summary>💻 System Requirements</summary>

| Item | Requirement |
| :--- | :--- |
| **OS** | Windows 10 or Windows 11 (64-bit) |
| **Architecture** | **x64 only** (bundled `ffmpeg`, `libmpv`, and `curl-impersonate` target x64) |
| **Runtime** | Pure native Rust + Slint — no Java / JRE or extra runtimes needed |
| **Install Scope** | Per-user installer (default: `%LOCALAPPDATA%\Wanguan`; any writable folder can be chosen) |
| **Display** | 560×360 minimum; 1024×600+ recommended; automatic DPI scaling with Light / Dark / System themes |

</details>

<details>
<summary>🏗️ Architecture &amp; Repository Layout</summary>

**The Rust Core** is the only owner of download state, SQLite persistence, and DPAPI-encrypted credentials. The Slint workbench, HUD popups, Native Messaging Host, and CLI talk to the Core over overlapped Named Pipe IPC, while external helper processes are isolated with Win32 Job Objects.

```mermaid
flowchart LR
    B["Chrome / Edge / Firefox (MV3)"] -->|Native Messaging| H["Native Host"]
    H <-->|Named Pipe IPC| C["Rust Core"]
    UI["Rust + Slint Workbench"] <-->|Named Pipe IPC| C
    CLI["WanguanCli"] <-->|Named Pipe IPC| C
    C --> DB[(SQLite + DPAPI)]
    C --> E["HTTP · HLS · DASH · FTP · SFTP"]
    C --> M["FFmpeg · libmpv · LAN Cast"]
```

| Path | Responsibility |
| :--- | :--- |
| `native_shell/` | Rust Core daemon, SQLite store, multi-protocol transfer engines, and media services |
| `native_ui/` | Rust + Slint workbench, task inspector drawer, confirmation/progress HUDs, and player UI |
| `crates/` | Versioned IPC protocol (`wanguan-protocol`) and shared client library (`wanguan-client`) |
| `native_clients/` | Native Messaging Host, CLI, updater, and native desktop launcher |
| `extension/` | WXT-based Chromium and Firefox Manifest V3 browser extensions |
| `scripts/` | Windows build, NSIS packaging, installer, and validation scripts ([Script index](scripts/README.md)) |
| `docs/` | Guides, architecture notes, and release docs ([Documentation index](docs/README.md)) |
| `config/` | Versioned feature parity and dependency contracts ([Config overview](config/README.md)) |

</details>

<details>
<summary>🛠️ Build from Source &amp; Contributing</summary>

Development targets Windows x64 and requires the **Rust MSVC toolchain**, **Visual Studio C++ Build Tools**, **Node.js**, and **`pnpm`** (see [CONTRIBUTING.md](CONTRIBUTING.md) for pinned versions and engineering guidelines).

```powershell
# Run the integrated test suite
.\scripts\build-v7.ps1 -Task test

# Or test and build individual modules
cargo test --manifest-path native_shell/Cargo.toml --lib
cargo test --manifest-path native_ui/Cargo.toml

cd extension
pnpm install --frozen-lockfile
pnpm test
pnpm run build
```

Further reading: [Documentation index](docs/README.md) · [Runtime architecture](docs/architecture/v7-architecture.md) · [Module map](docs/architecture/v7-module-map.md) · [Cache &amp; play-while-downloading](docs/guides/download-cache-and-playback.md) · [Verification overview](docs/validation/v7-verification.md)

</details>

---

## 🐕 About the Name

<table>
  <tr>
    <td width="220" align="center" valign="middle">
      <img src="assets/wanguan-mascot.png" alt="Wanguan Siberian Husky mascot illustration" width="196" />
      <br />
      <sub>Wanguan mascot illustration</sub>
    </td>
    <td valign="middle">
      <p><strong>Wanguan is the name of my Siberian Husky.</strong></p>
      <p>Huskies were bred to pull sleds: full of energy, fast, with endless stamina — once they pick a direction, they keep going without complaint. That's what I want this downloader to be:</p>
      <ul>
        <li>🛷 <strong>Pulls hard</strong>: segmented multi-connection downloads that make full use of your bandwidth;</li>
        <li>🏃 <strong>Runs long</strong>: a background engine that keeps working after you close the window;</li>
        <li>🧭 <strong>Never gets lost</strong>: dropped connections and expired links pick up right where they left off.</li>
      </ul>
      <p>The biggest difference from a real Husky? This one doesn't chew up your furniture. 😄</p>
    </td>
  </tr>
</table>

---

## ⚖️ Lawful Use &amp; License

Only download content you are authorized to access, store, or process, and comply with applicable laws, website terms of service, and content licenses.

Released under the [MIT License](LICENSE). Project documents: [SECURITY](SECURITY.md) · [PRIVACY](PRIVACY.md) · [TERMS](TERMS.md) · [Third-party Notices](THIRD_PARTY_NOTICES.md)

<div align="center">
  <br />
  <sub>If Wanguan Downloader helps your workflow, consider giving it a ⭐ <strong>Star</strong> (Wanguan says thanks 🐾)! Bug reports and feature ideas are always welcome in <a href="https://github.com/ciaooo55/wanguan-downloader/issues">Issues</a>.</sub>
</div>
