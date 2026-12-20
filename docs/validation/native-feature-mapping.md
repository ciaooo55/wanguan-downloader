# 原生功能映射

以下列出代码入口和调用关系。验收状态见[验证索引](current-evidence.json)。

| 功能 ID | 原生入口 / 所属模块 | Core 合同 |
|---|---|--- |
| architecture.single_core | `native_ui/src/workbench.rs`、`crates/client` | Hello、Capabilities、ListTasks、WaitEventBatch |
| workbench.geometry | `native_window.rs`、`workbench.slint` | 现有窗口 properties |
| workbench.foundation_component_architecture | `ui/theme.slint`、`workbench_components.slint` 与页面组件 | 无业务状态所有权 |
| tasks.selection_keyboard_queue | `task_list.rs`、工作台列表和右键菜单 | TaskAction、ReorderQueue、PlaceQueue |
| tasks.named_queue_profiles | `queue_editor.rs`、`queues.slint` | StoreSettings、AssignQueue |
| tasks.details_logs_speed_connections | `DetailsWindow`、`workbench.rs` | GetTaskLog、TaskAction(speed) |
| tasks.refresh_signed_url | 详情“更新并继续” | RefreshTaskRequest |
| create.protocols_and_recognition | `TaskEditorWindow`、`resource_tools.rs` | ProbeUrl、CreateTask、HarvestPage、ImportPaths |
| import.file_picker_and_drop | 文件选择器、winit DroppedFile、共享 Windows 文件交互 | ImportPaths |
| export.normalized_task_list | 工作台导出 | ExportTasks |
| import.exported_task_json | 工作台导入 | ImportPaths |
| workbench.automatic_responsive_layout | 工作台、主题设置 | 窗口尺寸、task_sort |
| media.hls_transfer_parity | 新建 HLS、任务动作 | CreateTask、TaskAction、RefreshTaskRequest |
| media.local_player_controls | `media_controller.rs`、`media.slint` | PlayTask、PlayerControl、PlayerEmbed、PlayerThumbnail |
| media.cast_dlna_chromecast | `cast_tools.rs`、`cast_tools.slint` | SetCastDiscovery、DiscoverCastDevices、CastToDevice、ShareMedia、CastControl |
| media.lan_share | 投屏窗口的局域网发布与会话页 | ShareMedia、CastToDevice、CastControl |
| media.tvbox_push | 右键 TVBox、工具菜单 | SetCastDiscovery、DiscoverCastDevices、ShareMedia |
| media.cast_and_player_concurrency | 播放器控制与独立投屏会话 | PlayerControl、ControlCast |
| torrent.multi_file_selection | `ResourceToolsWindow` 种子模式 | ProbeTorrent、SelectTorrentFiles、SetTaskTorrentFiles |
| settings.current | `SettingsEditor`、`ServiceSettingsWindow` | LoadSettings、StoreSettings、SetDefaultCookie、SetSiteRuleCredential、Subtitle |
| updates.confirmed_download | `SystemWindow` 更新页 | CheckUpdate、DownloadUpdate、InstallUpdate |
| browser.request_context_replay | 扩展、轻 Host、Core | OfferResource、AdmitHandoff |
| browser.takeover_and_recovery | Presenter、`SystemWindow` 浏览器页 | PresentHandoff、AcceptHandoff、RejectHandoff、LoadHandoffs |
| browser.media_push_device_selection | `cast_tools.rs` 推送裁决 | RequestMediaPush、ResolveMediaPush、LoadHandoffs |
| browser.hot_confirmation_process | `hot_main.rs`、激活管道 | PresentHandoff |
| browser.online_subtitle_translation | 扩展字幕、`ServiceSettingsWindow`、`player_subtitles.rs` | configuration/configure/start/audio/reset/poll/stop |
| accessibility.automation | Slint accessibility、工作台控件与列表标签 | 无 |
| performance.release_thresholds | Release 构建和性能脚本 | 完整组合 |
| package.install_upgrade_rollback | 原生 launcher、WiX、Portable、Updater | 既有更新合同 |
| free.cli | `native_clients` CLI | 共享客户端、原有命令 |
| free.crawl_sync | `ResourceToolsWindow` 抓站模式 | Crawl 各动作 |
| free.zip_preview | `ResourceToolsWindow` ZIP 模式 | PreviewZip |
| http.active_tail_split | 现有实验开关、Core RangeScheduler | 调度内部 |
| http.coordinated_range_stop | `http_engine.rs` 范围 worker、正文循环及 TCP/WinHTTP/curl 等待 | 调度内部，无协议变化 |
| http.ipv6_download | `http_engine.rs`、`credentials.rs` | 既有 HTTP 下载与媒体请求 |
