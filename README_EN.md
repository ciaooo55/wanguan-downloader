<div align="center">
  <img src="assets/app-icon.png" alt="Wanguan Downloader" width="96" />

  <h1>Wanguan Downloader</h1>

  <p><strong>A fast, lightweight native Windows downloader built for streaming video and everyday files</strong></p>

  <p>
    Multi-connection HTTP · HLS / DASH · Dual-track Muxing · Browser Handoff · Play While Downloading · LAN Casting
  </p>

  <p><a href="README.md">简体中文</a> · English · <a href="CHANGELOG.md">Changelog</a> · <a href="docs/README.md">Documentation</a></p>
</div>

<br />

**Wanguan Downloader** is a native **Rust + Slint** desktop download manager for Windows (no Electron, no Java runtime). It brings multi-connection file downloads, HLS/DASH stream capture and lossless muxing, FTP/SFTP transfers, and browser download handoff into one clean, responsive workbench.

Active downloads live inside an independent background **Rust Core** — **closing the main window, video player, or browser never interrupts ongoing transfers**. Start watching a video while it downloads, or cast it straight to a TV on your local network.

---

## ✨ Key Features

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>⚡ Multi-Connection Speed &amp; Resume</strong><br />
      <sub>Dynamic HTTP Range tail splitting, global and per-task speed limits, and seamless expired presigned URL refresh without losing downloaded bytes.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>🎬 HLS, DASH &amp; Dual-Track Muxing</strong><br />
      <sub>VOD/live HLS (<code>.m3u8</code>), DASH (<code>.mpd</code>), and split video+audio streams (such as Bilibili <code>.m4s</code>) with quality/track picking and lossless FFmpeg <code>.mp4</code> muxing.</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🌐 Seamless Browser Handoff</strong><br />
      <sub>Hover quality pills on web videos, interactive confirmation or 1-click silent quick download, safe one-time <code>POST</code> / <code>Blob</code> handling, and instant <code>Alt</code>-click bypass.</sub>
    </td>
    <td width="50%" valign="top">
      <strong>📺 Play While Downloading &amp; LAN Cast</strong><br />
      <sub>Built-in standalone <code>libmpv</code> player supports playback during download, plus local media proxy casting to DLNA, Chromecast, and TVBox devices.</sub>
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

## Windows installation

Wanguan Downloader starts at version 1.0.0. Until the first installer is published, use the build instructions below. The Windows x64 installer uses the filename pattern `Wanguan-<version>-Windows-x64.exe`. It installs one application for the current user. The installation directory is selectable. User data lives in `%LOCALAPPDATA%\Wanguan Data`.

Read the [browser extension instructions](extension/README.md) for Firefox, Chrome and Edge. Use the extension built for Wanguan Downloader. Disable the previous extension before testing to avoid two download prompts.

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

## 🧭 Reference & Development

<details>
<summary>💻 System Requirements</summary>

| Item | Requirement |
| :--- | :--- |
| **OS** | Windows 10 or Windows 11 (64-bit) |
| **Architecture** | **x64 only** (bundled `ffmpeg`, `libmpv`, and `curl-impersonate` target x64) |
| **Runtime** | Pure native Rust + Slint — no Java / JRE or external runtimes needed |
| **Install Scope** | Per-user NSIS installer (default: `%LOCALAPPDATA%\Wanguan`; custom writable folders supported) |
| **Display** | 560×360 minimum; 1024×600+ recommended; automatic DPI scaling with Light / Dark / System themes |

</details>

<details>
<summary>🏗️ Architecture &amp; Repository Layout</summary>

**The Rust Core** owns download state, SQLite persistence, and DPAPI-encrypted credentials. The Slint workbench, HUD popups, Native Messaging Host, and CLI communicate with the Core over overlapped Named Pipe IPC, while external helper processes are isolated with Win32 Job Objects.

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

## ⚖️ Lawful Use & License

Only download content you are authorized to access, store, or process, and comply with applicable laws, website terms of service, and content licenses.

Project documents: [LICENSE](LICENSE) · [SECURITY](SECURITY.md) · [PRIVACY](PRIVACY.md) · [TERMS](TERMS.md) · [Third-party Notices](THIRD_PARTY_NOTICES.md)

<div align="center">
  <br />
  <sub>If Wanguan Downloader helps your workflow, consider giving it a ⭐ <strong>Star</strong>! Bug reports and feature ideas are always welcome in <a href="https://github.com/ciaooo55/wanguan-downloader/issues">Issues</a>.</sub>
</div>
