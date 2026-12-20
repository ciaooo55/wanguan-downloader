<div align="center">
  <img src="assets/app-icon.png" alt="Wanguan Downloader" width="96" />

  <h1>Wanguan Downloader</h1>

  <p><strong>轻量、快速的 Windows 原生下载器，专为网页视频与日常大文件而生</strong></p>

  <p>
    <a href="https://github.com/ciaooo55/wanguan-downloader/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/ciaooo55/wanguan-downloader?style=flat-square" /></a>
    <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" /></a>
    <img alt="Platform: Windows x64" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6?style=flat-square&logo=windows" />
    <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Slint-DEA584?style=flat-square&logo=rust" />
  </p>

  <p>
    多线程加速 · HLS / DASH 流媒体 · 双轨无损合流 · 浏览器接管 · 边下边播 · 局域网投屏
  </p>

  <p>简体中文 · <a href="README_EN.md">English</a> · <a href="#-界面预览">界面预览</a> · <a href="CHANGELOG.md">更新日志</a> · <a href="docs/README.md">完整文档</a></p>
</div>

<br />

**Wanguan Downloader** 是一款纯原生 **Rust + Slint** 打造的 Windows 下载器（不套 Electron、无需 Java 运行库），把大文件多线程下载、网页 HLS/DASH 流媒体抓取与合流、FTP/SFTP 传输和浏览器接管，集中到一个清爽顺手的桌面工作台里。

下载引擎在后台独立常驻：**关掉主窗口、关掉浏览器，甚至退出播放器，正在下载的任务都会继续**。视频下到一半就能边下边播，也可以一键投到局域网电视上。

> 🐕 **Wanguan 是我家哈士奇的名字。** 哈士奇是天生的雪橇犬，精力旺盛、耐力十足，认准方向就一路往前拉——这也是这个下载器想做到的样子。[名字由来 ↓](#-名字由来)

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/workbench-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/workbench-light.png" />
    <img alt="Wanguan Downloader 主工作台" src="assets/screenshots/workbench-light.png" width="100%" />
  </picture>
  <sub>主工作台 · 支持浅色 / 深色 / 跟随系统主题（预览随 GitHub 主题自动切换）</sub>
</div>

---

## 🚀 快速开始

1. **安装桌面程序**：从 [GitHub Releases](https://github.com/ciaooo55/wanguan-downloader/releases/latest) 下载 `Wanguan-版本号-Windows-x64.exe`，运行后选择安装位置（仅为当前用户安装）。
2. **安装浏览器扩展**（可选，用于网页接管）：
   - **Firefox**：从 [Firefox 扩展商店](https://addons.mozilla.org/zh-CN/firefox/addon/wanguan-downloader/) 安装。
   - **Chrome / Edge**：从 [Releases](https://github.com/ciaooo55/wanguan-downloader/releases/latest) 下载 `Wanguan-Extension-版本号-Chromium.zip`，解压到固定目录后，在扩展管理页开启「开发者模式」→「加载已解压的扩展」。
   - 如果之前装过其他下载接管扩展，请先停用，避免同一个文件弹出两次下载。详见 [扩展安装说明](extension/README.md)。
3. **开始下载**：在工作台粘贴链接，或者在网页视频上悬停，点击画质胶囊一键抓取。

直接升级会保留任务和设置。如果先卸载再重装，请取消勾选「同时删除本机的设置、任务记录、下载缓存、凭据和日志」，以保留续传进度。已下载的成品文件会保留。详见 [本地升级指南](docs/guides/v7-local-upgrade.md)。

**当前源码版**支持简体中文和 English。首次启动跟随系统显示语言，中文环境使用简体中文，其他环境使用英语。可在「设置 → 通用 → 语言 / Language」中切换。

---

## ✨ 核心特性

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>⚡ 多线程加速 &amp; 断点续传</strong><br />
      <sub>动态拆分尾块，尽量跑满带宽，支持全局 / 单任务限速。临时签名链接过期后，可手动或借助浏览器刷新地址继续下载，已下载的进度不会丢。</sub>
    </td>
    <td width="50%" valign="top">
      <strong>🎬 流媒体抓取 &amp; 双轨无损合流</strong><br />
      <sub>原生解析点播 / 直播 HLS（<code>.m3u8</code>）、DASH（<code>.mpd</code>）与音视频分离的双轨流（如 Bilibili <code>.m4s</code>），可自选画质和音轨，由内置 FFmpeg 无损封装为 <code>.mp4</code>。</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🌐 无打扰的浏览器接管</strong><br />
      <sub>网页视频悬停即出现画质胶囊，支持确认窗口与静默快速下载两种模式。一次性 <code>POST</code> 表单与 <code>Blob</code> 导出会被安全保全，按住 <code>Alt</code> 点击即可绕过接管。</sub>
    </td>
    <td width="50%" valign="top">
      <strong>📺 边下边播 &amp; 局域网投屏</strong><br />
      <sub>内置独立窗口的 <code>libmpv</code> 播放器，兼容的流媒体和支持 Range 的文件可以边下边看；还能发布局域网代理，推送到 DLNA、Chromecast 与 TVBox 设备。</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📦 全协议统一队列</strong><br />
      <sub>HTTP/HTTPS、HLS/DASH、FTP/FTPS、SFTP（支持 HTTP CONNECT / SOCKS 代理隧道）共用命名队列与定时计划，支持通配符批量建任务与 cURL 命令导入。</sub>
    </td>
    <td width="50%" valign="top">
      <strong>🧠 独立 Rust Core 守护</strong><br />
      <sub>SQLite 持久化任务库 + Windows DPAPI 凭据加密，通过 Win32 Job Object 托管子进程、退出不留残留；提供实时速率曲线、分段监控与命令行 CLI。</sub>
    </td>
  </tr>
</table>

---

## 📸 界面预览

<table>
  <tr>
    <td width="50%" align="center" valign="bottom">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/confirm-dark.png" />
        <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/confirm-light.png" />
        <img alt="确认下载弹窗" src="assets/screenshots/confirm-light.png" width="100%" />
      </picture>
      <br />
      <strong>确认下载弹窗</strong><br />
      <sub>浏览器接管时可选择目录、分类与稍后下载，也支持静默一键直下</sub>
    </td>
    <td width="50%" align="center" valign="bottom">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/progress-dark.png" />
        <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/progress-light.png" />
        <img alt="下载进度浮窗与实时速率曲线" src="assets/screenshots/progress-light.png" width="100%" />
      </picture>
      <br />
      <strong>进度浮窗 · 速率曲线与多线程分段</strong><br />
      <sub>轻量浮窗实时呈现速率波动与各分段连接状态，不打断当前窗口</sub>
    </td>
  </tr>
</table>

<details>
<summary>🌓 查看深浅色主题对比、任务检视面板与设置界面</summary>

<br />

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img alt="浅色主题主工作台" src="assets/screenshots/workbench-light.png" width="100%" />
      <br />
      <sub>浅色主题</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img alt="深色主题主工作台" src="assets/screenshots/workbench-dark.png" width="100%" />
      <br />
      <sub>深色主题</sub>
    </td>
  </tr>
</table>

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/inspector-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/inspector-light.png" />
    <img alt="任务检视面板" src="assets/screenshots/inspector-light.png" width="100%" />
  </picture>
  <sub>右侧任务检视抽屉 · 实时速率柱状图、分段连接状态与日志入口</sub>
</div>

<br />

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/settings-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/screenshots/settings-light.png" />
    <img alt="设置界面" src="assets/screenshots/settings-light.png" width="76%" />
  </picture>
  <br />
  <sub>下载设置 · 保存位置、文件分类与速度限制</sub>
</div>

</details>

---

## 🔌 支持协议与功能

| 类型 | 支持 | 说明 |
| :--- | :---: | :--- |
| **HTTP / HTTPS** | ✅ | 多线程分段加速、动态尾块切分、断点续传、过期签名链接刷新续传 |
| **HLS（`.m3u8`）** | ✅ | 点播 / 直播、AES-128 解密、画质与音轨选择、FFmpeg 无损 `.mp4` 封装 |
| **DASH（`.mpd` / `.m4s`）** | ✅ | 多轨道流媒体、音视频分离双轨并发下载、自动无损混流为 `.mp4` |
| **FTP / FTPS / SFTP** | ✅ | 多连接传输、断点续传、SSH 主机密钥校验、HTTP CONNECT / SOCKS 代理隧道 |
| **浏览器接管（MV3）** | ✅ | Chrome / Edge / Firefox 网页嗅探、GET 直连接管、`POST` / `Blob` 安全移交、`Alt` 绕过 |
| **本地播放 &amp; 局域网投屏** | ✅ | 独立窗口 `libmpv` 边下边播，支持 DLNA / Chromecast / TVBox 推送 |
| **命令行工具（CLI）** | ✅ | 批量建任务、队列控制与任务导入导出（见 [CLI 与高级工具指南](docs/free-edition.md)） |
| **在线字幕翻译** | 可选 | 网页视频实时语音识别与字幕翻译，需自备 API Key（见 [QwenCloud 配置指南](docs/guides/qwencloud-subtitles.md)） |

---

## 🧭 更多信息与开发者指南

<details>
<summary>❓ 常见问题与快捷操作</summary>

| 遇到的问题 | 解决办法 |
| :--- | :--- |
| 添加任务后列表里看不到 | 检查左侧状态 / 队列筛选与顶部搜索框；添加时提示「已隐藏」的话，点击「查看全部」即可清除筛选。 |
| 链接失效或签名过期导致中断 | 选中任务按 `Enter` 打开「详情与日志」，填入新链接后点击「更新并继续」；或右键选择「刷新下载地址（浏览器辅助）」。 |
| 扩展提示未检测到桌面端 | 先启动桌面程序，再在扩展弹窗中点击「重新检测」或「重试连接」。 |
| 同一个文件弹出两次下载 | 通常是同时启用了其他下载接管扩展，停用其中一个即可。 |
| 找不到下载好的文件 | 在任务上右键选择「打开所在位置」（默认保存到 Windows「下载」文件夹，可在设置中修改）。 |
| 临时文件放在哪里 | 当前源码版默认在保存目录的 `.wanguan-tasks` 下缓存。可在「设置 → 下载 → 临时文件位置」更改，留空跟随保存位置。新设置只影响新任务。 |
| 哪里管理站点规则和 Cookie | 当前源码版从主窗口「更多 → 网页下载规则」进入，可管理请求头、站点规则和登录信息。 |
| 怎样投屏或推送到 TVBox | 电脑和设备接入同一局域网，在「更多」中选「投屏到电视」搜索 DLNA 或 Chromecast，或选「推送到 TVBox」搜索盒子并推送临时链接。播放期间请保持程序运行。 |
| 只想删记录，不想删文件 | 「删除任务」只清理过程缓存、保留成品文件；「删除任务和文件」才会同时删除本地成品。 |

</details>

<details>
<summary>💻 系统要求</summary>

| 项目 | 要求 |
| :--- | :--- |
| **操作系统** | Windows 10 或 Windows 11（64 位） |
| **处理器架构** | 仅支持 **x64**（内置的 `ffmpeg`、`libmpv`、`curl-impersonate` 均为 x64 构建） |
| **运行环境** | 纯原生 Rust + Slint 构建，无需安装 Java / JRE 或其他运行库 |
| **安装目录** | 仅为当前用户安装，默认位于 `%LOCALAPPDATA%\Wanguan`，首次安装可选择任意可写目录 |
| **窗口与显示** | 最小 560×360，推荐 1024×600 及以上；自动适配系统高 DPI 与深浅色主题 |

</details>

<details>
<summary>🏗️ 架构与项目结构</summary>

**Rust Core** 是下载状态、SQLite 数据库与 DPAPI 加密凭据的唯一持有者；Slint 工作台、轻量弹窗、Native Messaging Host 与 CLI 都通过 Overlapped Named Pipe IPC 与它通信，外部媒体进程则由 Win32 Job Object 隔离托管。

```mermaid
flowchart LR
    B["Chrome / Edge / Firefox (MV3)"] -->|Native Messaging| H["Native Host"]
    H <-->|Named Pipe IPC| C["Rust Core"]
    UI["Rust + Slint 工作台"] <-->|Named Pipe IPC| C
    CLI["WanguanCli"] <-->|Named Pipe IPC| C
    C --> DB[(SQLite + DPAPI)]
    C --> E["HTTP · HLS · DASH · FTP · SFTP"]
    C --> M["FFmpeg · libmpv · LAN Cast"]
```

| 目录 | 职责 |
| :--- | :--- |
| `native_shell/` | Rust Core 后台守护引擎、SQLite 持久化、多协议传输器与媒体服务 |
| `native_ui/` | Rust + Slint 原生桌面工作台、任务检视抽屉、弹窗与内置播放器界面 |
| `crates/` | 版本化 IPC 协议契约（`wanguan-protocol`）与共享客户端库（`wanguan-client`） |
| `native_clients/` | Native Messaging Host、命令行工具（CLI）、更新器与启动器 |
| `extension/` | 基于 WXT 构建的 Chromium / Firefox Manifest V3 浏览器扩展 |
| `scripts/` | Windows 构建、NSIS 打包、安装升级与自动化验证脚本（[脚本索引](scripts/README.md)） |
| `docs/` | 使用指南、运行架构与版本发布说明（[文档索引](docs/README.md)） |
| `config/` | 版本化功能契约与第三方依赖清单（[配置说明](config/README.md)） |

</details>

<details>
<summary>🛠️ 从源码构建与参与贡献</summary>

开发环境需要 Windows x64，并准备 **Rust MSVC 工具链**、**Visual Studio C++ Build Tools**、**Node.js** 与 **`pnpm`**（版本锁定与贡献规范见 [CONTRIBUTING.md](CONTRIBUTING.md)）。

```powershell
# 运行全仓库集成测试
.\scripts\build-v7.ps1 -Task test

# 或按模块单独测试与构建
cargo test --manifest-path native_shell/Cargo.toml --lib
cargo test --manifest-path native_ui/Cargo.toml

cd extension
pnpm install --frozen-lockfile
pnpm test
pnpm run build
```

延伸文档：[完整文档索引](docs/README.md) · [运行架构](docs/architecture/v7-architecture.md) · [模块职责映射](docs/architecture/v7-module-map.md) · [下载缓存与边下边播](docs/guides/download-cache-and-playback.md) · [验证状态](docs/validation/v7-verification.md)

</details>

---

## 🐕 名字由来

<table>
  <tr>
    <td width="220" align="center" valign="middle">
      <img src="assets/wanguan-mascot.png" alt="Wanguan 哈士奇吉祥物插画" width="196" />
      <br />
      <sub>Wanguan 吉祥物插画</sub>
    </td>
    <td valign="middle">
      <p><strong>Wanguan 是我家哈士奇的名字。</strong></p>
      <p>哈士奇本来就是拉雪橇的狗：精力旺盛、跑得快、耐力好，认准方向就一路往前拉，从不喊累。我希望这个下载器也是这样——</p>
      <ul>
        <li>🛷 <strong>拉得动</strong>：多线程分段并发，把带宽跑满；</li>
        <li>🏃 <strong>跑得久</strong>：后台引擎常驻，关掉窗口也照样干活；</li>
        <li>🧭 <strong>不走丢</strong>：断线、签名过期也能接着上次的进度继续跑。</li>
      </ul>
      <p>至于它和真哈士奇最大的区别嘛——它不拆家。😄</p>
    </td>
  </tr>
</table>

---

## ⚖️ 合法使用与开源许可

请仅下载你有权访问、保存或处理的内容，并遵守当地法律法规、目标网站服务条款及内容许可协议。

本项目基于 [MIT License](LICENSE) 开源。相关文档：[SECURITY](SECURITY.md) · [PRIVACY](PRIVACY.md) · [TERMS](TERMS.md) · [Third-party Notices](THIRD_PARTY_NOTICES.md)

<div align="center">
  <br />
  <sub>如果 Wanguan Downloader 帮到了你，欢迎点一颗 ⭐ <strong>Star</strong>（顺便替 Wanguan 谢谢你 🐾）！遇到 Bug 或站点兼容问题，欢迎提交 <a href="https://github.com/ciaooo55/wanguan-downloader/issues">Issue</a>。</sub>
</div>
