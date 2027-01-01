use crate::{file_dialogs, native_window, DecisionWindow, SystemWindow, WorkbenchWindow};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
};
use wanguan_client::{CoreCommand, CoreEvent, CorePipeRequest, CorePipeResponse, EventEnvelope};

const DEFAULT_GITHUB_RELEASES_URL: &str =
    "https://github.com/ciaooo55/wanguan-downloader/releases/latest";
const EMBEDDED_TERMS_MD: &str = include_str!("../../TERMS.md");
const EMBEDDED_PRIVACY_MD: &str = include_str!("../../PRIVACY.md");
const FIREFOX_GUIDE_URL: &str =
    "https://github.com/ciaooo55/wanguan-downloader/blob/main/extension/README.md#firefox";
// Only CheckUpdate sends a failure on the event stream. IPC errors carry a request ID.
const UPDATE_CHECK_FAILED_CODE: &str = "update_failed";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateStep {
    Check,
    Download,
    Install,
}

type PathQueryHook = Box<dyn Fn() -> Option<PathBuf>>;
type StrActionHook = Box<dyn Fn(&str) -> Result<(), String>>;
struct SystemHooks {
    install_root: PathQueryHook,
    current_dir: PathQueryHook,
    open_target: StrActionHook,
}

impl SystemHooks {
    fn live() -> Self {
        Self {
            install_root: Box::new(wanguan_client::install_root),
            current_dir: Box::new(|| std::env::current_dir().ok()),
            open_target: Box::new(file_dialogs::open),
        }
    }
}

enum Decision {
    Duplicate {
        task_id: String,
        action: String,
        message: String,
    },
    Confirm {
        tag: String,
        heading: String,
        message: String,
        confirm_label: String,
        danger: bool,
        owner_system: bool,
        on_confirm: Option<Box<dyn FnOnce()>>,
    },
}

pub struct SystemTools {
    main: WorkbenchWindow,
    window: RefCell<Option<SystemWindow>>,
    decision: RefCell<Option<DecisionWindow>>,
    page: RefCell<String>,
    /// Detail from the last `BrowserStatus` event; until one arrives the page shows
    /// the workbench's connection summary.
    browser_status: RefCell<Option<(String, String)>>,
    notice: RefCell<String>,
    notice_tone: RefCell<String>,
    can_download: Cell<bool>,
    can_install: Cell<bool>,
    can_open_release: Cell<bool>,
    signing_configured: Cell<bool>,
    about_showing_legal: Cell<bool>,
    busy: Cell<bool>,
    decision_busy: Cell<bool>,
    decisions: RefCell<VecDeque<Decision>>,
    notices: RefCell<VecDeque<String>>,
    seen: RefCell<VecDeque<u64>>,
    handoffs: RefCell<String>,
    update: RefCell<String>,
    release_url: RefCell<Option<String>>,
    pending: RefCell<HashSet<u64>>,
    handoff_request: Cell<Option<u64>>,
    decision_request: Cell<Option<u64>>,
    update_request: Cell<Option<(u64, UpdateStep)>>,
    hooks: SystemHooks,
    request: Rc<dyn Fn(CorePipeRequest) -> bool>,
    id: Rc<dyn Fn() -> u64>,
}

impl SystemTools {
    #[cfg(test)]
    pub(crate) fn has_allocated_windows(&self) -> bool {
        self.window.borrow().is_some() || self.decision.borrow().is_some()
    }

    pub fn sync_language(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_browser_status(self.browser_status_text().into());
            if window.get_page() == "about" && !self.about_showing_legal.get() {
                self.render();
            }
        }
    }

    pub fn sync_appearance(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            native_window::inherit_appearance(window, &self.main);
        }
        if let Some(decision) = self.decision.borrow().as_ref() {
            native_window::inherit_appearance(decision, &self.main);
        }
    }

    /// Unrelated Core errors and toasts reach every controller; only a visible system
    /// window shows them in its footer so a later open does not surface a stale message.
    fn window_visible(&self) -> bool {
        self.window
            .borrow()
            .as_ref()
            .is_some_and(|w| w.window().is_visible())
    }

    pub fn keeps_ui_alive(&self) -> bool {
        self.window
            .borrow()
            .as_ref()
            .is_some_and(|w| w.window().is_visible())
            || self
                .decision
                .borrow()
                .as_ref()
                .is_some_and(|d| d.window().is_visible())
            || !self.decisions.borrow().is_empty()
            || !self.pending.borrow().is_empty()
    }

    pub fn new(
        main: WorkbenchWindow,
        request: Rc<dyn Fn(CorePipeRequest) -> bool>,
        id: Rc<dyn Fn() -> u64>,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        Self::new_with_hooks(main, request, id, SystemHooks::live())
    }

    fn new_with_hooks(
        main: WorkbenchWindow,
        request: Rc<dyn Fn(CorePipeRequest) -> bool>,
        id: Rc<dyn Fn() -> u64>,
        hooks: SystemHooks,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        Ok(Rc::new(Self {
            main,
            window: RefCell::new(None),
            decision: RefCell::new(None),
            page: RefCell::new("browser".into()),
            browser_status: RefCell::new(None),
            notice: RefCell::new(String::new()),
            notice_tone: RefCell::new("warning".into()),
            can_download: Cell::new(false),
            can_install: Cell::new(false),
            can_open_release: Cell::new(false),
            signing_configured: Cell::new(has_embedded_signing_pin()),
            about_showing_legal: Cell::new(false),
            busy: Cell::new(false),
            decision_busy: Cell::new(false),
            decisions: RefCell::new(VecDeque::new()),
            notices: RefCell::new(VecDeque::new()),
            seen: RefCell::new(VecDeque::new()),
            handoffs: RefCell::new(String::new()),
            update: RefCell::new(String::new()),
            release_url: RefCell::new(None),
            pending: RefCell::new(HashSet::new()),
            handoff_request: Cell::new(None),
            decision_request: Cell::new(None),
            update_request: Cell::new(None),
            hooks,
            request,
            id,
        }))
    }

    fn ensure_window(self: &Rc<Self>) -> Result<SystemWindow, slint::PlatformError> {
        if let Some(existing) = self.window.borrow().as_ref() {
            return Ok(existing.clone_strong());
        }
        let window = SystemWindow::new()?;
        window
            .window()
            .set_size(slint::LogicalSize::new(780.0, 560.0));
        native_window::inherit_appearance(&window, &self.main);
        window.set_page(self.page.borrow().clone().into());
        window.set_browser_status(self.browser_status_text().into());
        window.set_notice(self.notice.borrow().clone().into());
        window.set_notice_tone(self.notice_tone.borrow().clone().into());
        window.set_can_download(self.can_download.get());
        window.set_can_install(self.can_install.get());
        window.set_can_open_release(self.can_open_release.get());
        window.set_busy(self.busy.get());
        window.set_content(self.current_content().into());
        window.set_showing_legal(self.about_showing_legal.get());
        self.bind_window(&window);
        *self.window.borrow_mut() = Some(window.clone_strong());
        Ok(window)
    }

    fn ensure_decision(self: &Rc<Self>) -> Result<DecisionWindow, slint::PlatformError> {
        if let Some(existing) = self.decision.borrow().as_ref() {
            return Ok(existing.clone_strong());
        }
        let decision = DecisionWindow::new()?;
        decision
            .window()
            .set_size(slint::LogicalSize::new(480.0, 220.0));
        decision.set_busy(self.decision_busy.get());
        let weak = Rc::downgrade(self);
        decision.on_decided(move |accepted| {
            if let Some(this) = weak.upgrade() {
                this.decide(accepted);
            }
        });
        let weak = Rc::downgrade(self);
        decision.window().on_close_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.decide(false);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        *self.decision.borrow_mut() = Some(decision.clone_strong());
        Ok(decision)
    }

    fn bind_window(self: &Rc<Self>, window: &SystemWindow) {
        let weak = Rc::downgrade(self);
        window.on_action(move |action| {
            if let Some(this) = weak.upgrade() {
                this.action(&action);
            }
        });
        let weak = Rc::downgrade(self);
        window.window().on_close_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.close();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
    }

    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_busy(busy);
        }
    }

    fn set_can_download(&self, value: bool) {
        self.can_download.set(value);
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_can_download(value);
        }
    }

    fn set_can_install(&self, value: bool) {
        self.can_install.set(value);
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_can_install(value);
        }
    }

    fn set_can_open_release(&self, value: bool) {
        self.can_open_release.set(value);
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_can_open_release(value);
        }
    }

    fn set_notice(&self, tone: &str, text: impl Into<String>) {
        let text = text.into();
        *self.notice_tone.borrow_mut() = tone.to_owned();
        *self.notice.borrow_mut() = text.clone();
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_notice_tone(tone.into());
            window.set_notice(text.into());
        }
    }

    fn clear_notice(&self) {
        self.notice.borrow_mut().clear();
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_notice("".into());
        }
    }

    fn browser_status_text(&self) -> String {
        if let Some((browser, version)) = self.browser_status.borrow().as_ref() {
            tr_format!(
                "已连接 · {browser} {version}",
                "Connected · {browser} {version}"
            )
        } else {
            self.main.get_browser_status().to_string()
        }
    }

    pub fn sync_browser_connection(&self, connected: bool) {
        if !connected {
            self.browser_status.borrow_mut().take();
        }
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_browser_status(self.browser_status_text().into());
        }
    }

    fn set_decision_busy(&self, busy: bool) {
        self.decision_busy.set(busy);
        if let Some(decision) = self.decision.borrow().as_ref() {
            decision.set_busy(busy);
        }
    }

    fn close(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            let _ = window.hide();
        }
    }

    pub fn show_and_check_updates(self: &Rc<Self>) {
        self.show("updates");
        if !self.busy.get() {
            self.action("check_update");
        }
    }

    pub fn show(self: &Rc<Self>, page: &str) {
        *self.page.borrow_mut() = page.to_owned();
        self.about_showing_legal.set(false);
        let Ok(window) = self.ensure_window() else {
            return;
        };
        native_window::inherit_appearance(&window, &self.main);
        window.set_page(page.into());
        window.set_browser_status(self.browser_status_text().into());
        self.render();
        let _ = window.show();
        window.invoke_focus_keys();
        native_window::prepare_dialog(&window, true, true, native_window::hwnd(self.main.window()));
    }

    fn send(&self, command: CoreCommand) -> Option<u64> {
        let id = (self.id)();
        self.send_request(
            id,
            CorePipeRequest::Command {
                request_id: id,
                command,
            },
        )
        .then_some(id)
    }

    fn send_request(&self, id: u64, request: CorePipeRequest) -> bool {
        if !(self.request)(request) {
            self.set_notice(
                "error",
                tr!(
                    "命令队列已满，请稍后重试",
                    "Too many requests. Try again shortly."
                ),
            );
            return false;
        }
        self.pending.borrow_mut().insert(id);
        true
    }

    fn open_extension_page(&self, url: &str, page: &str) {
        match (self.hooks.open_target)(url) {
            Ok(()) => self.set_notice("success", tr_format!("已打开{page}", "Opened {page}")),
            Err(error) => self.set_notice(
                "error",
                tr_format!(
                    "{error}，请在浏览器中打开 {url}",
                    "{error}. Open {url} in your browser."
                ),
            ),
        }
    }

    fn open_release_page(&self) {
        let candidate = self.release_url.borrow().clone();
        let Some(url) = candidate.as_deref().and_then(sanitize_github_release_url) else {
            self.set_notice(
                "error",
                tr!(
                    "没有可用的官方 GitHub 发布页链接",
                    "No official GitHub release URL available."
                ),
            );
            return;
        };
        match (self.hooks.open_target)(&url) {
            Ok(()) => self.set_notice(
                "success",
                tr_format!(
                    "已在浏览器打开官方发布页：{url}",
                    "Opened the official release page: {url}"
                ),
            ),
            Err(error) => self.set_notice("error", error),
        }
    }

    fn ensure_fallback_release_url(&self) -> String {
        if let Some(existing) = self
            .release_url
            .borrow()
            .as_deref()
            .and_then(sanitize_github_release_url)
        {
            self.set_can_open_release(true);
            return existing;
        }
        let fallback = DEFAULT_GITHUB_RELEASES_URL.to_owned();
        *self.release_url.borrow_mut() = Some(fallback.clone());
        self.set_can_open_release(true);
        fallback
    }

    fn reset_update_offer(&self) {
        self.release_url.borrow_mut().take();
        self.set_can_open_release(false);
        self.set_can_download(false);
        self.set_can_install(false);
    }

    fn update_failed(&self, step: UpdateStep, message: &str, install_log: Option<&str>) {
        self.set_busy(false);
        let mut summary = match step {
            UpdateStep::Check => {
                self.reset_update_offer();
                self.ensure_fallback_release_url();
                tr_format!(
                    "检查更新失败\n{message}\n\n请稍后重试，或打开发布页查看可用版本。",
                    "Update check failed\n{message}\n\nTry again later or check the releases page."
                )
            }
            UpdateStep::Download | UpdateStep::Install => {
                self.set_can_download(false);
                self.set_can_install(false);
                let url = self.ensure_fallback_release_url();
                let phase = if step == UpdateStep::Download {
                    tr!(
                        "安装包下载或校验失败",
                        "Installer download or verification failed"
                    )
                } else {
                    tr!("安装更新失败", "Update installation failed")
                };
                tr_format!("{phase}\n{message}\n\n可打开发布页下载 Windows x64 EXE 安装包手动升级。\n官方发布页：{url}", "{phase}\n{message}\n\nTo update manually, download the Windows x64 EXE installer from the releases page.\nReleases: {url}")
            }
        };
        if let Some(log) = install_log.filter(|log| !log.trim().is_empty()) {
            summary.push_str(&tr_format!("\n日志：{log}", "\nLog: {log}"));
        }
        *self.update.borrow_mut() = summary;
        self.set_notice("error", message.to_owned());
        self.render();
    }

    fn finish_request(&self, id: u64, error: Option<&str>) {
        if self.handoff_request.get() == Some(id) {
            self.handoff_request.set(None);
        }
        if let Some((_, step)) = self
            .update_request
            .get()
            .filter(|(request, _)| *request == id)
        {
            self.update_request.set(None);
            if let Some(message) = error {
                self.update_failed(step, message, None);
            }
        } else if let Some(message) = error {
            self.set_notice("error", message.to_owned());
        }
    }

    fn action(self: &Rc<Self>, action: &str) {
        self.clear_notice();
        match action {
            "page:browser" => self.show("browser"),
            "page:notices" => self.show("notices"),
            "page:updates" => self.show("updates"),
            "page:about" => self.show("about"),
            "close" => self.close(),
            "clear_notices" => {
                self.notices.borrow_mut().clear();
                self.render();
            }
            "handoffs" => {
                let id = (self.id)();
                if self.send_request(
                    id,
                    CorePipeRequest::LoadHandoffs {
                        request_id: id,
                        handoff_id: None,
                        client_request_id: None,
                        pending_only: true,
                        paged: true,
                        after: None,
                    },
                ) {
                    self.handoff_request.set(Some(id));
                }
            }
            "check_update" if !self.busy.get() => {
                if let Some(id) = self.send(CoreCommand::CheckUpdate { silent: false }) {
                    self.update_request.set(Some((id, UpdateStep::Check)));
                    self.reset_update_offer();
                    self.set_busy(true);
                    *self.update.borrow_mut() =
                        tr!("正在检查更新…", "Checking for updates…").into();
                    self.render();
                }
            }
            "open_release" => self.open_release_page(),
            "download_update"
                if self.can_download.get() && self.signing_configured.get() && !self.busy.get() =>
            {
                if let Some(id) = self.send(CoreCommand::DownloadUpdate) {
                    self.update_request.set(Some((id, UpdateStep::Download)));
                    self.set_busy(true);
                    *self.update.borrow_mut() = tr!(
                        "正在下载并校验安装包…",
                        "Downloading and verifying the installer…"
                    )
                    .into();
                    self.render();
                }
            }
            "install_update" if self.can_install.get() && !self.busy.get() => {
                let weak = Rc::downgrade(self);
                self.push_confirm(
                    "install_update",
                    tr!("安装更新", "Install update"),
                    tr!("将暂停活动任务并保存断点，退出当前程序后运行已校验的安装包。继续安装？", "Active downloads will pause and save their progress. The app will close and run the verified installer. Continue?").into(),
                    tr!("安装更新", "Install update"),
                    false,
                    true,
                    Box::new(move || {
                        if let Some(this) = weak.upgrade() {
                            if this.can_install.get() && !this.busy.get() {
                                if let Some(id) = this.send(CoreCommand::InstallUpdate {
                                    workbench_pid: std::process::id(),
                                }) {
                                    this.update_request.set(Some((id, UpdateStep::Install)));
                                    this.set_busy(true);
                                    *this.update.borrow_mut() = tr!("正在准备安装更新…", "Preparing to install the update…").into();
                                    this.render();
                                }
                            }
                        }
                    }),
                );
            }
            "chromium" => self.open_extension_page(
                DEFAULT_GITHUB_RELEASES_URL,
                tr!("GitHub 下载页", "GitHub downloads"),
            ),
            "firefox" => self.open_extension_page(
                wanguan_client::FIREFOX_ADDON_URL,
                tr!("Firefox 扩展商店", "Firefox Add-ons"),
            ),
            "firefox_guide" => self.open_extension_page(
                FIREFOX_GUIDE_URL,
                tr!("Firefox 安装说明", "Firefox installation guide"),
            ),
            "logs" => {
                let path = wanguan_client::default_v7_database_path()
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join("logs");
                if let Err(error) = (self.hooks.open_target)(&path.to_string_lossy()) {
                    self.set_notice("error", error);
                }
            }
            "legal_docs" => {
                let next_showing = !self.about_showing_legal.get();
                self.about_showing_legal.set(next_showing);
                self.render();
                if next_showing {
                    self.set_notice(
                        "success",
                        tr!("已显示《用户协议与免责声明》（TERMS.md）与《隐私政策》（PRIVACY.md）全文；再次点击可返回关于概览", "Showing the full Terms (TERMS.md) and Privacy Policy (PRIVACY.md) in Chinese. Click again to return to About."),
                    );
                } else {
                    self.set_notice("info", tr!("已返回关于概览", "Back to About"));
                }
            }
            _ => {}
        }
    }

    fn current_content(&self) -> String {
        match self.page.borrow().as_str() {
            "browser" => self.handoffs.borrow().clone(),
            "notices" => self
                .notices
                .borrow()
                .iter()
                .rev()
                .cloned()
                .collect::<Vec<_>>()
                .join("\n\n"),
            "updates" => self.update.borrow().clone(),
            _ if self.about_showing_legal.get() => {
                let install_root = (self.hooks.install_root)();
                let current_dir = (self.hooks.current_dir)();
                load_legal_and_privacy_text(install_root.as_deref(), current_dir.as_deref())
            }
            _ => tr_format!(
                "版本 {}\n\nHTTP / HTTPS、FTP / SFTP、HLS / DASH、直播、边播边下、字幕与投屏。\n\n用户协议与隐私政策版本：{}\n配置与任务目录：{}", "Version {}\n\nHTTP / HTTPS, FTP / SFTP, HLS / DASH, live recording, playback while downloading, subtitles and casting.\n\nTerms and Privacy Policy version: {}\nSettings and tasks: {}",
                env!("CARGO_PKG_VERSION"),
                wanguan_client::LEGAL_TERMS_VERSION,
                wanguan_client::default_v7_database_path()
                    .parent()
                    .unwrap_or(Path::new("."))
                    .display()
            ),
        }
    }

    fn render(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            let page = window.get_page().to_string();
            *self.page.borrow_mut() = page;
            window.set_content(self.current_content().into());
            window.set_showing_legal(self.about_showing_legal.get());
        }
    }

    pub fn notify(&self, text: String) {
        let mut notices = self.notices.borrow_mut();
        notices.push_back(text.chars().take(8192).collect());
        while notices.len() > 128 {
            notices.pop_front();
        }
        drop(notices);
        self.render();
    }

    pub fn confirm(
        self: &Rc<Self>,
        tag: &str,
        heading: &str,
        message: String,
        confirm_label: &str,
        danger: bool,
        on_confirm: Box<dyn FnOnce()>,
    ) {
        self.push_confirm(
            tag,
            heading,
            message,
            confirm_label,
            danger,
            false,
            on_confirm,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push_confirm(
        self: &Rc<Self>,
        tag: &str,
        heading: &str,
        message: String,
        confirm_label: &str,
        danger: bool,
        owner_system: bool,
        on_confirm: Box<dyn FnOnce()>,
    ) {
        let mut decisions = self.decisions.borrow_mut();
        if decisions.len() >= 32
            || decisions
                .iter()
                .any(|d| matches!(d, Decision::Confirm { tag: existing, .. } if existing == tag))
        {
            return;
        }
        decisions.push_back(Decision::Confirm {
            tag: tag.to_owned(),
            heading: heading.to_owned(),
            message,
            confirm_label: confirm_label.to_owned(),
            danger,
            owner_system,
            on_confirm: Some(on_confirm),
        });
        drop(decisions);
        self.show_decision();
    }

    pub fn event(self: &Rc<Self>, envelope: &EventEnvelope) {
        if envelope.sequence != 0 {
            let mut seen = self.seen.borrow_mut();
            if seen.contains(&envelope.sequence) {
                return;
            }
            seen.push_back(envelope.sequence);
            if seen.len() > 256 {
                seen.pop_front();
            }
        }
        match &envelope.event {
            CoreEvent::BrowserStatus {
                connected,
                version,
                browser,
                ..
            } if *connected => {
                *self.browser_status.borrow_mut() =
                    (!browser.is_empty()).then(|| (browser.clone(), version.clone()));
                self.sync_browser_connection(true);
            }
            CoreEvent::Error { code, message } => {
                self.notify(message.clone());
                if code == UPDATE_CHECK_FAILED_CODE {
                    self.update_failed(UpdateStep::Check, message, None);
                } else if self.window_visible() {
                    self.set_notice("error", message.clone());
                }
            }
            CoreEvent::Toast { level, message } => {
                self.notify(message.clone());
                if self.window_visible() {
                    self.set_notice(level.as_str(), message.clone());
                }
            }
            CoreEvent::UpdateAvailable {
                current,
                latest,
                notes,
                release_url,
                installer_name,
                installer_size,
                sha256_verified,
            } => {
                let valid_release_url = sanitize_github_release_url(release_url);
                *self.release_url.borrow_mut() = valid_release_url.clone();
                self.set_can_open_release(valid_release_url.is_some());
                self.set_can_install(false);
                self.set_busy(false);
                if wanguan_client::portable_v7_root().is_some() {
                    let url = self.ensure_fallback_release_url();
                    self.set_can_download(false);
                    *self.update.borrow_mut() = tr_format!(
                        "便携版 {current} → {latest}\n\n新版提供 Windows x64 EXE 安装包。请先退出程序并备份 data 和 downloads。安装版使用独立的数据目录，不会自动迁移便携版任务。\n\n{}\n官方发布页：{url}", "Portable {current} → {latest}\n\nThe new version uses a Windows x64 EXE installer. Exit the app and back up data and downloads first. The installed app uses a separate data folder and does not migrate portable tasks automatically.\n\n{}\nReleases: {url}",
                        notes.trim()
                    );
                    self.render();
                    return;
                }
                let signing_ready = self.signing_configured.get();
                let asset_ready = *sha256_verified
                    && *installer_size > 0
                    && installer_name.to_ascii_lowercase().ends_with(".exe");
                let effective_release_url =
                    if (!signing_ready || !asset_ready) && valid_release_url.is_none() {
                        Some(self.ensure_fallback_release_url())
                    } else {
                        valid_release_url
                    };
                *self.update.borrow_mut() = format_update_available_summary(
                    current,
                    latest,
                    notes,
                    installer_name,
                    *installer_size,
                    *sha256_verified,
                    signing_ready,
                    effective_release_url.as_deref(),
                );
                self.set_can_download(signing_ready && asset_ready);
                self.render();
            }
            CoreEvent::UpdateCurrent { current } => {
                *self.update.borrow_mut() =
                    tr_format!("当前已是最新版本：{current}", "Up to date: {current}");
                self.reset_update_offer();
                self.set_busy(false);
                self.render();
            }
            CoreEvent::UpdateReady {
                latest,
                installer_path,
                product_name,
                product_version,
                ..
            } => {
                *self.update.borrow_mut() = tr_format!(
                    "更新已下载并校验\n\n版本：{latest}\n产品：{product_name} {product_version}\n安装包：{installer_path}\n\n安装会暂停活动任务并保存断点；保留配置、任务数据库和下载文件。", "Update downloaded and verified\n\nVersion: {latest}\nProduct: {product_name} {product_version}\nInstaller: {installer_path}\n\nInstallation will pause active tasks and save their progress. Settings, tasks and downloaded files will be kept."
                );
                self.set_busy(false);
                self.set_can_download(false);
                self.set_can_install(true);
                self.render();
            }
            CoreEvent::UpdateInstallStarted {
                latest,
                install_log,
                ..
            } => {
                *self.update.borrow_mut() = tr_format!(
                    "正在安装 {latest}\n日志：{install_log}",
                    "Installing {latest}\nLog: {install_log}"
                );
                self.set_busy(true);
                self.render();
            }
            CoreEvent::UpdateInstallResult {
                status,
                message,
                install_log,
                ..
            } => {
                self.set_busy(false);
                self.set_can_install(false);
                if status != "success" {
                    self.update_failed(UpdateStep::Install, message, Some(install_log));
                } else {
                    *self.update.borrow_mut() = tr_format!(
                        "{message}\n日志：{install_log}",
                        "{message}\nLog: {install_log}"
                    );
                }
                self.show("updates");
            }
            CoreEvent::DuplicateOffered {
                task_id,
                action,
                message,
                ..
            } if action != "save_as" => {
                if self.decisions.borrow().len() < 32
                    && !self.decisions.borrow().iter().any(
                        |d| matches!(d, Decision::Duplicate { task_id: id, .. } if id == task_id),
                    )
                {
                    self.decisions.borrow_mut().push_back(Decision::Duplicate {
                        task_id: task_id.clone(),
                        action: action.clone(),
                        message: message.clone(),
                    });
                    self.show_decision();
                }
            }
            CoreEvent::PowerActionPending {
                action,
                title,
                delay_seconds,
            } => {
                // Power countdown is owned exclusively by CompleteWindow in hot_main.rs;
                // record a passive entry in Notification Center without popping a second dialog.
                let label = crate::presenter::power_label(action);
                self.notify(tr_format!(
                    "{title} · 将在 {delay_seconds} 秒后执行{label}",
                    "{title} · {label} in {delay_seconds}s"
                ));
            }
            CoreEvent::HandoffResolved { task_id, .. } => self.notify(
                if task_id.is_some() {
                    tr!("已接管浏览器下载", "Browser download taken over")
                } else {
                    tr!(
                        "已取消本次浏览器下载接管",
                        "Browser download takeover canceled"
                    )
                }
                .into(),
            ),
            _ => {}
        }
    }

    fn show_decision(self: &Rc<Self>) {
        let decisions = self.decisions.borrow();
        let Some(next) = decisions.front() else {
            if let Some(decision) = self.decision.borrow().as_ref() {
                let _ = decision.hide();
            }
            return;
        };
        let (title, message, confirm, danger, owner_system) = match next {
            Decision::Duplicate {
                message, action, ..
            } => {
                let (message, label) = match action.as_str() {
                    "open" => (
                        tr!("该链接已下载完成，文件仍在本地。是否打开已有文件？", "This URL has already been downloaded. Open the existing file?").into(),
                        tr!("打开已有文件", "Open file"),
                    ),
                    "focus" => (
                        tr!("已有相同链接的任务正在处理中，可以在任务列表中查看进度。", "This URL is already being processed. Check its progress in the task list.").into(),
                        tr!("查看已有任务", "View task"),
                    ),
                    "none" => (
                        tr!("已有相同链接的任务，可以在任务列表中查看详情。", "This URL already has a task. See its details in the task list.").into(),
                        tr!("查看已有任务", "View task"),
                    ),
                    _ => (message.clone(), tr!("继续已有任务", "Continue task")),
                };
                (
                    tr!("发现重复任务", "Duplicate task").to_owned(),
                    message,
                    label.to_owned(),
                    false,
                    false,
                )
            }
            Decision::Confirm {
                heading,
                message,
                confirm_label,
                danger,
                owner_system,
                ..
            } => (
                heading.clone(),
                message.clone(),
                confirm_label.clone(),
                *danger,
                *owner_system,
            ),
        };
        drop(decisions);
        let Ok(decision) = self.ensure_decision() else {
            return;
        };
        native_window::inherit_appearance(&decision, &self.main);
        decision.set_heading(title.into());
        decision.set_message(message.into());
        decision.set_confirm_label(confirm.into());
        decision.set_danger(danger);
        if !decision.window().is_visible() {
            decision.invoke_enter();
        }
        let _ = decision.show();
        let owner = if owner_system {
            self.window
                .borrow()
                .as_ref()
                .filter(|w| w.window().is_visible())
                .and_then(|w| native_window::hwnd(w.window()))
                .or_else(|| native_window::hwnd(self.main.window()))
        } else {
            native_window::hwnd(self.main.window())
        };
        native_window::prepare_dialog(&decision, true, true, owner);
    }

    fn decide(self: &Rc<Self>, accepted: bool) {
        if self.decision_request.get().is_some() {
            return;
        }
        if matches!(
            self.decisions.borrow().front(),
            Some(Decision::Confirm { .. })
        ) {
            let entry = self.decisions.borrow_mut().pop_front();
            self.show_decision();
            if accepted {
                if let Some(Decision::Confirm {
                    on_confirm: Some(callback),
                    ..
                }) = entry
                {
                    callback();
                }
            }
            return;
        }
        let command = match self.decisions.borrow().front() {
            Some(Decision::Duplicate {
                task_id, action, ..
            }) if accepted && !matches!(action.as_str(), "focus" | "none") => {
                Some(CoreCommand::TaskAction {
                    task_id: task_id.clone(),
                    action: action.clone(),
                })
            }
            Some(Decision::Duplicate {
                task_id, action, ..
            }) if accepted && matches!(action.as_str(), "focus" | "none") => {
                self.main
                    .invoke_action(format!("focus_task:{task_id}").into());
                None
            }
            _ => None,
        };
        if let Some(command) = command {
            let id = (self.id)();
            if self.send_request(
                id,
                CorePipeRequest::Command {
                    request_id: id,
                    command,
                },
            ) {
                self.decision_request.set(Some(id));
                self.set_decision_busy(true);
            } else if let Some(decision) = self.decision.borrow().as_ref() {
                decision.set_message(
                    tr!(
                        "命令队列已满，操作尚未提交，请稍后重试。",
                        "Too many requests. The action was not submitted. Try again shortly."
                    )
                    .into(),
                );
            }
            return;
        }
        self.decisions.borrow_mut().pop_front();
        self.show_decision();
    }

    pub fn response(self: &Rc<Self>, response: &CorePipeResponse) -> bool {
        let mut handled = false;
        let id = match response {
            CorePipeResponse::Events { request_id, .. } => Some(*request_id),
            CorePipeResponse::Error { request_id, .. } => *request_id,
            _ => None,
        };
        if self.decision_request.get().is_some() && id == self.decision_request.get() {
            if let Some(req_id) = id {
                self.pending.borrow_mut().remove(&req_id);
            }
            self.decision_request.set(None);
            self.set_decision_busy(false);
            let error = match response {
                CorePipeResponse::Error { message, .. } => Some(message.as_str()),
                CorePipeResponse::Events { events, .. } => events.iter().find_map(|e| {
                    if let CoreEvent::Error { message, .. } = &e.event {
                        Some(message.as_str())
                    } else {
                        None
                    }
                }),
                _ => None,
            };
            if let Some(message) = error {
                if let Some(decision) = self.decision.borrow().as_ref() {
                    decision.set_message(
                        tr_format!("操作未确认成功：{message}\n请检查当前状态后重试。", "Could not confirm the action: {message}\nCheck the current status before retrying.").into(),
                    );
                }
            } else {
                self.decisions.borrow_mut().pop_front();
                self.show_decision();
            }
            return true;
        }
        match response {
            CorePipeResponse::Error {
                request_id: Some(id),
                message,
                ..
            } if self.pending.borrow_mut().remove(id) => {
                handled = true;
                self.finish_request(*id, Some(message));
            }
            CorePipeResponse::Events { request_id, events }
                if self.pending.borrow_mut().remove(request_id) =>
            {
                handled = true;
                let error = events.iter().find_map(|e| match &e.event {
                    CoreEvent::Error { message, .. } => Some(message.as_str()),
                    _ => None,
                });
                self.finish_request(*request_id, error);
            }
            CorePipeResponse::Handoffs {
                request_id,
                items,
                next,
            } if self.pending.borrow_mut().remove(request_id) => {
                handled = true;
                if self.handoff_request.get() != Some(*request_id) {
                    return true;
                }
                self.handoff_request.set(None);
                *self.handoffs.borrow_mut() = if items.is_empty() {
                    tr!("没有待恢复的浏览器交接", "No browser downloads to restore").into()
                } else {
                    items
                        .iter()
                        .filter_map(|text| {
                            let item: serde_json::Value = serde_json::from_str(text).ok()?;
                            Some(format!(
                                "{} · {}",
                                format_handoff_term(item["status"].as_str()),
                                format_handoff_term(item["presentation"].as_str())
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                        + if next.is_some() {
                            tr!("\n尚有更多待处理记录", "\nMore requests pending")
                        } else {
                            ""
                        }
                };
                self.render();
            }
            _ => {}
        }
        handled
    }

    pub fn resynchronize(&self) {
        self.seen.borrow_mut().clear();
        if self.busy.get() {
            self.reset_update_offer();
            *self.update.borrow_mut() = tr!(
                "与下载引擎的连接已恢复，请重新检查更新",
                "Reconnected to the download engine. Check for updates again."
            )
            .into();
            self.render();
        }
        self.set_busy(false);
        self.pending.borrow_mut().clear();
        self.handoff_request.set(None);
        self.decision_request.set(None);
        self.update_request.set(None);
        self.set_decision_busy(false);
    }
}

fn format_handoff_term(raw: Option<&str>) -> &str {
    match raw.map(str::trim).unwrap_or("") {
        "" | "pending" => tr!("等待确认", "Awaiting confirmation"),
        "presented" => tr!("已展示", "Shown"),
        "accepted" | "done" => tr!("已接管", "Taken over"),
        "rejected" | "canceled" => tr!("已取消", "Canceled"),
        "fallback" => tr!("已回退浏览器", "Returned to browser"),
        other => other,
    }
}

/// Core 提示级别 → 页脚状态语气；未知级别按说明处理。
fn read_bundled_doc(
    file_name: &str,
    install_root: Option<&Path>,
    current_dir: Option<&Path>,
) -> Option<String> {
    if let Some(root) = install_root {
        for ancestor in root.ancestors().take(4) {
            let candidate = ancestor.join(file_name);
            if let Ok(text) = std::fs::read_to_string(&candidate) {
                if !text.trim().is_empty() {
                    return Some(text);
                }
            }
        }
    }
    if let Some(cwd) = current_dir {
        let candidate = cwd.join(file_name);
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
    }
    None
}

fn load_legal_and_privacy_text(install_root: Option<&Path>, current_dir: Option<&Path>) -> String {
    let terms = read_bundled_doc("TERMS.md", install_root, current_dir)
        .unwrap_or_else(|| EMBEDDED_TERMS_MD.to_owned());
    let privacy = read_bundled_doc("PRIVACY.md", install_root, current_dir)
        .unwrap_or_else(|| EMBEDDED_PRIVACY_MD.to_owned());
    format!(
        "{}\n\n{}\n\n{}",
        terms.trim(),
        "────────────────────────────────────────────────",
        privacy.trim()
    )
}

fn has_embedded_signing_pin() -> bool {
    is_valid_signing_thumbprint(option_env!("WANGUAN_SIGN_CERT_THUMBPRINT"))
}

fn is_valid_signing_thumbprint(raw: Option<&str>) -> bool {
    let Some(value) = raw else {
        return false;
    };
    let mut digits = 0usize;
    for ch in value.chars().filter(|ch| !ch.is_ascii_whitespace()) {
        if !ch.is_ascii_hexdigit() {
            return false;
        }
        digits += 1;
    }
    digits == 40
}

fn sanitize_github_release_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if !file_dialogs::is_safe_web_url(trimmed) || trimmed.contains('\\') {
        return None;
    }
    let rest = trimmed.get(8..).filter(|_| {
        trimmed
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    })?;
    let (authority, path_and_query) = rest.split_once('/')?;
    if authority.contains('@') || authority.contains(['?', '#']) {
        return None;
    }
    let host_ok = match authority.split_once(':') {
        Some((host, "443")) => host.eq_ignore_ascii_case("github.com"),
        Some(_) => false,
        None => authority.eq_ignore_ascii_case("github.com"),
    };
    if !host_ok || path_and_query.is_empty() {
        return None;
    }
    let path_only = path_and_query.split(['?', '#']).next().unwrap_or("");
    if path_only.is_empty()
        || !path_only
            .to_ascii_lowercase()
            .starts_with("ciaooo55/wanguan-downloader/")
    {
        return None;
    }
    for segment in path_only.split('/') {
        if segment == "." || segment == ".." {
            return None;
        }
        let lower = segment.to_ascii_lowercase();
        if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
            return None;
        }
    }
    Some(format!("https://github.com/{path_and_query}"))
}

#[allow(clippy::too_many_arguments)]
fn format_update_available_summary(
    current: &str,
    latest: &str,
    notes: &str,
    installer_name: &str,
    installer_size: u64,
    sha256_verified: bool,
    signing_ready: bool,
    release_url: Option<&str>,
) -> String {
    let asset_line = if installer_name.trim().is_empty() {
        tr!("未找到可校验的安装包", "No verifiable installer found").to_owned()
    } else {
        tr_format!(
            "{installer_name} · {installer_size} 字节",
            "{installer_name} · {installer_size} bytes"
        )
    };
    let digest_status = if sha256_verified {
        tr!("已确认", "Verified")
    } else {
        tr!(
            "缺失，自动下载不可用",
            "Missing, automatic downloads unavailable"
        )
    };
    let mut summary = tr_format!(
        "当前：{current} → 可用：{latest}",
        "Current: {current} → Available: {latest}"
    );
    if !notes.trim().is_empty() {
        summary.push_str(&format!("\n\n{}", notes.trim()));
    }
    summary.push_str(&tr_format!(
        "\n\n{asset_line}\n发布摘要：{digest_status}",
        "\n\n{asset_line}\nRelease checksum: {digest_status}"
    ));
    if !signing_ready {
        summary.push_str(
            tr!("\n\n当前构建未嵌入代码签名证书指纹，自动更新已停用。请点击「打开发布页」下载 Windows x64 EXE 安装包手动升级。", "\n\nAutomatic updates are disabled because this build has no signing certificate fingerprint. Select Open releases to download the Windows x64 EXE installer and update manually."),
        );
    } else if !sha256_verified
        || installer_size == 0
        || !installer_name.to_ascii_lowercase().ends_with(".exe")
    {
        summary.push_str(tr!("\n\n请点击「打开发布页」下载 Windows x64 EXE 安装包手动升级。", "\n\nSelect Open releases to download the Windows x64 EXE installer and update manually."));
    }
    if let Some(url) = release_url {
        summary.push_str(&tr_format!("\n官方发布页：{url}", "\nReleases: {url}"));
    }
    summary
}

#[cfg(test)]
mod tests;
