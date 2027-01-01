use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

struct RecordedOps {
    opened_targets: RefCell<Vec<String>>,
}

impl RecordedOps {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            opened_targets: RefCell::new(Vec::new()),
        })
    }

    fn hooks(self: &Rc<Self>) -> SystemHooks {
        let opened = Rc::clone(self);
        SystemHooks {
            install_root: Box::new(|| None),
            current_dir: Box::new(|| None),
            open_target: Box::new(move |target| {
                opened.opened_targets.borrow_mut().push(target.to_owned());
                Ok(())
            }),
        }
    }
}

struct TempTestDir(PathBuf);

impl TempTestDir {
    fn new(label: &str) -> Self {
        static NEXT_DIR: AtomicU64 = AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!(
            "wanguan-system-tools-{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tools() -> Rc<SystemTools> {
    crate::offscreen::OffscreenPlatform::init_test();
    let next = Cell::new(0);
    SystemTools::new(
        WorkbenchWindow::new().unwrap(),
        Rc::new(|_| true),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
    )
    .unwrap()
}

fn handoffs(request_id: u64, status: &str) -> CorePipeResponse {
    CorePipeResponse::Handoffs {
        request_id,
        items: vec![serde_json::json!({"status": status, "presentation": "pending"}).to_string()],
        next: None,
    }
}

fn overlapping_handoffs(order: [u64; 2]) {
    let tools = tools();
    assert!(tools.window.borrow().is_none());
    assert!(tools.decision.borrow().is_none());
    tools.action("handoffs");
    tools.action("handoffs");
    assert_eq!(tools.handoff_request.get(), Some(2));
    assert!(tools.keeps_ui_alive());
    for id in order {
        tools.response(&handoffs(id, if id == 1 { "stale" } else { "current" }));
        assert!(!tools.pending.borrow().contains(&id));
        if id == 1 {
            assert!(!tools.handoffs.borrow().contains("stale"));
        }
    }
    assert!(tools.pending.borrow().is_empty());
    assert_eq!(tools.handoff_request.get(), None);
    assert_eq!(tools.handoffs.borrow().as_str(), "current · 等待确认");
    tools.show("browser");
    assert_eq!(
        tools
            .window
            .borrow()
            .as_ref()
            .unwrap()
            .get_content()
            .as_str(),
        "current · 等待确认"
    );
    tools.close();
    assert!(!tools.keeps_ui_alive());
}

#[test]
fn superseded_handoff_response_before_current_releases_pending_id() {
    overlapping_handoffs([1, 2]);
}

#[test]
fn superseded_handoff_response_after_current_cannot_overwrite_display() {
    overlapping_handoffs([2, 1]);
}

#[test]
fn handoff_error_and_resync_clear_active_request() {
    let tools = tools();
    tools.action("handoffs");
    tools.response(&CorePipeResponse::Error {
        request_id: Some(1),
        code: "failed".into(),
        message: "failed".into(),
    });
    assert_eq!(tools.handoff_request.get(), None);
    assert!(!tools.keeps_ui_alive());
    tools.action("handoffs");
    tools.resynchronize();
    assert_eq!(tools.handoff_request.get(), None);
    assert!(!tools.keeps_ui_alive());
}

#[test]
fn unrelated_error_while_hidden_does_not_become_footer_notice() {
    let tools = tools();
    tools.event(&EventEnvelope {
        sequence: 8,
        event: CoreEvent::Error {
            code: "task_action".into(),
            message: "第 1 项：libmpv-2.dll 无法加载".into(),
        },
    });
    assert!(tools.notice.borrow().is_empty());
    tools.event(&EventEnvelope {
        sequence: 9,
        event: CoreEvent::Error {
            code: "update_failed".into(),
            message: "GitHub releases HTTP 403".into(),
        },
    });
    assert_eq!(tools.notice.borrow().as_str(), "GitHub releases HTTP 403");
}

#[test]
fn power_action_pending_does_not_open_decision_window() {
    let tools = tools();
    tools.event(&EventEnvelope {
        sequence: 7,
        event: CoreEvent::PowerActionPending {
            action: "shutdown".into(),
            title: "全部任务已完成".into(),
            delay_seconds: 30,
        },
    });
    assert!(tools.decisions.borrow().is_empty());
    assert!(tools.decision.borrow().is_none());
    assert!(tools
        .notices
        .borrow()
        .back()
        .is_some_and(|n| n.contains("关机") && n.contains("30")));
}

#[test]
fn themed_confirm_runs_callback_only_on_accept_and_deduplicates_by_tag() {
    let tools = tools();
    let fired = Rc::new(Cell::new(0u32));
    for _ in 0..2 {
        let fired = Rc::clone(&fired);
        tools.confirm(
            "delete",
            "删除任务",
            "将处理 1 个任务。".into(),
            "删除任务",
            true,
            Box::new(move || fired.set(fired.get() + 1)),
        );
    }
    assert_eq!(tools.decisions.borrow().len(), 1);
    let decision = tools.decision.borrow().as_ref().unwrap().clone_strong();
    assert!(decision.window().is_visible());
    assert_eq!(decision.get_heading().as_str(), "删除任务");
    assert_eq!(decision.get_confirm_label().as_str(), "删除任务");
    assert!(decision.get_danger());

    // Cancelling drops the pending confirmation without firing the callback.
    decision.invoke_decided(false);
    assert_eq!(fired.get(), 0);
    assert!(!decision.window().is_visible());

    // Confirming invokes the callback exactly once and closes DecisionWindow.
    let fired_accept = Rc::clone(&fired);
    tools.confirm(
        "delete",
        "删除任务",
        "确认删除？".into(),
        "删除任务",
        true,
        Box::new(move || fired_accept.set(fired_accept.get() + 1)),
    );
    decision.invoke_decided(true);
    assert_eq!(fired.get(), 1);
    assert!(!decision.window().is_visible());
}

#[test]
fn install_update_uses_themed_decision_window() {
    crate::offscreen::OffscreenPlatform::init_test();
    let sent = Rc::new(RefCell::new(Vec::<CorePipeRequest>::new()));
    let sent_ref = Rc::clone(&sent);
    let next = Cell::new(0);
    let tools = SystemTools::new(
        WorkbenchWindow::new().unwrap(),
        Rc::new(move |req| {
            sent_ref.borrow_mut().push(req);
            true
        }),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
    )
    .unwrap();
    tools.set_can_install(true);
    tools.action("install_update");
    assert!(sent.borrow().is_empty());
    let decision = tools.decision.borrow().as_ref().unwrap().clone_strong();
    assert!(decision.window().is_visible());
    assert_eq!(decision.get_heading().as_str(), "安装更新");
    decision.invoke_decided(true);
    assert_eq!(sent.borrow().len(), 1);
    assert!(matches!(
        sent.borrow()[0],
        CorePipeRequest::Command {
            command: CoreCommand::InstallUpdate { .. },
            ..
        }
    ));
    assert!(tools.busy.get());
}

#[test]
fn check_updates_menu_sends_once_and_reopens_pending_check() {
    let tools = tools();
    tools.show("updates");
    assert!(tools.pending.borrow().is_empty());
    tools.show_and_check_updates();
    assert_eq!(tools.update_request.get(), Some((1, UpdateStep::Check)));
    assert!(tools.busy.get());
    tools.close();
    tools.show_and_check_updates();
    assert_eq!(tools.pending.borrow().len(), 1);
    tools.response(&CorePipeResponse::Events {
        request_id: 1,
        events: vec![],
    });
    tools.event(&EventEnvelope {
        sequence: 1,
        event: CoreEvent::UpdateCurrent {
            current: "1.0.3".into(),
        },
    });
    assert!(!tools.busy.get());
    assert!(tools.current_content().contains("1.0.3"));
    tools.close();
}

#[test]
fn failed_recheck_invalidates_the_previous_offer_and_does_not_imply_installation() {
    let tools = tools();
    tools.event(&EventEnvelope {
        sequence: 1,
        event: CoreEvent::UpdateAvailable {
            current: "1.0.0".into(),
            latest: "1.0.1".into(),
            notes: String::new(),
            release_url: "https://github.com/ciaooo55/wanguan-downloader/releases/tag/v1.0.1"
                .into(),
            installer_name: "Wanguan-1.0.1-Windows-x64.exe".into(),
            installer_size: 1024,
            sha256_verified: true,
        },
    });
    tools.action("check_update");
    assert!(!tools.can_open_release.get());
    tools.action("handoffs");
    tools.response(&CorePipeResponse::Error {
        request_id: Some(2),
        code: "failed".into(),
        message: "交接状态不可用".into(),
    });
    assert!(tools.busy.get());
    tools.response(&CorePipeResponse::Error {
        request_id: Some(1),
        code: "ui_connection".into(),
        message: "连接中断".into(),
    });
    assert!(!tools.busy.get());
    assert!(!tools.can_download.get());
    assert!(!tools.can_install.get());
    assert_eq!(
        tools.release_url.borrow().as_deref(),
        Some(DEFAULT_GITHUB_RELEASES_URL)
    );
    assert!(tools.update.borrow().contains("检查更新失败"));
    assert!(!tools.update.borrow().contains("安装包"));
}

#[test]
fn disconnected_browser_drops_cached_version_even_when_page_was_closed() {
    let tools = tools();
    tools.main.set_browser_status("浏览器已连接".into());
    tools.event(&EventEnvelope {
        sequence: 1,
        event: CoreEvent::BrowserStatus {
            connected: true,
            version: "1.0.2".into(),
            browser: "Firefox".into(),
            message: "插件已连接".into(),
        },
    });
    tools.show("browser");
    assert!(tools.browser_status_text().contains("1.0.2"));
    tools.main.set_browser_status("浏览器未连接".into());
    tools.sync_browser_connection(false);
    assert_eq!(
        tools
            .window
            .borrow()
            .as_ref()
            .unwrap()
            .get_browser_status()
            .as_str(),
        "浏览器未连接"
    );
    tools.close();
    tools.main.set_browser_status("浏览器已连接".into());
    tools.sync_browser_connection(true);
    tools.show("browser");
    assert_eq!(tools.browser_status_text(), "浏览器已连接");
    tools.close();
}

#[test]
fn browser_actions_open_public_pages_without_local_extension_files() {
    crate::offscreen::OffscreenPlatform::init_test();
    let recorded = RecordedOps::new();
    let tools = SystemTools::new_with_hooks(
        WorkbenchWindow::new().unwrap(),
        Rc::new(|_| true),
        Rc::new(|| 1),
        recorded.hooks(),
    )
    .unwrap();
    tools.action("chromium");
    tools.action("firefox");
    tools.action("firefox_guide");
    assert_eq!(
        recorded.opened_targets.borrow().as_slice(),
        [
            "https://github.com/ciaooo55/wanguan-downloader/releases/latest",
            "https://addons.mozilla.org/zh-CN/firefox/addon/wanguan-downloader/",
            "https://github.com/ciaooo55/wanguan-downloader/blob/main/extension/README.md#firefox",
        ]
    );
}

#[test]
fn unsigned_build_disables_in_app_download_and_opens_github_release_page() {
    crate::offscreen::OffscreenPlatform::init_test();
    let recorded = RecordedOps::new();
    let sent = Rc::new(RefCell::new(Vec::<CorePipeRequest>::new()));
    let sent_ref = Rc::clone(&sent);
    let next = Cell::new(0);
    let tools = SystemTools::new_with_hooks(
        WorkbenchWindow::new().unwrap(),
        Rc::new(move |req| {
            sent_ref.borrow_mut().push(req);
            true
        }),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
        recorded.hooks(),
    )
    .unwrap();
    tools.signing_configured.set(false);

    let release_url = "https://github.com/ciaooo55/wanguan-downloader/releases/tag/v1.1.0";
    tools.show("updates");
    tools.close();
    tools.event(&EventEnvelope {
        sequence: 11,
        event: CoreEvent::UpdateAvailable {
            current: "1.0.0".into(),
            latest: "1.1.0".into(),
            notes: "Bug fixes".into(),
            release_url: release_url.into(),
            installer_name: "Wanguan-1.1.0-Windows-x64.exe".into(),
            installer_size: 154_453_055,
            sha256_verified: true,
        },
    });

    assert!(!tools.can_download.get());
    assert!(!tools.can_install.get());
    assert!(tools.can_open_release.get());
    assert!(!tools.window_visible());
    tools.show("updates");
    let window = tools.window.borrow().as_ref().unwrap().clone_strong();
    assert!(window.get_content().contains("1.1.0"));
    assert!(!window.get_can_download());
    assert!(window.get_can_open_release());
    assert!(tools.update.borrow().contains("未嵌入代码签名证书"));
    assert!(tools.update.borrow().contains("Windows x64 EXE"));
    assert!(tools.update.borrow().contains(release_url));

    // Attempting `download_update` on an unsigned build must never dispatch `DownloadUpdate`.
    tools.action("download_update");
    assert!(sent.borrow().is_empty());

    // Clicking `open_release` opens the retained GitHub Release page in the user's browser.
    tools.action("open_release");
    assert_eq!(recorded.opened_targets.borrow().as_slice(), [release_url]);
    assert_eq!(tools.notice_tone.borrow().as_str(), "success");
    tools.close();
}

#[test]
fn release_url_validation_accepts_only_https_github_urls() {
    assert_eq!(
        sanitize_github_release_url(
            "https://github.com/ciaooo55/wanguan-downloader/releases/tag/v1.1.0"
        )
        .as_deref(),
        Some("https://github.com/ciaooo55/wanguan-downloader/releases/tag/v1.1.0")
    );
    assert_eq!(
        sanitize_github_release_url(
            "  HTTPS://GitHub.com/ciaooo55/wanguan-downloader/releases/latest  "
        )
        .as_deref(),
        Some("https://github.com/ciaooo55/wanguan-downloader/releases/latest")
    );
    for rejected in [
        "",
        "http://github.com/ciaooo55/wanguan-downloader/releases/latest",
        "https://github.com/",
        "https://github.com.evil.test/ciaooo55/wanguan-downloader",
        "https://github.com@evil.test/ciaooo55/wanguan-downloader",
        "https://github.com:8443/ciaooo55/wanguan-downloader/releases",
        "https://github.com/ciaooo55/../evil/releases",
        "https://github.com/ciaooo55/%2e%2e/evil",
        "https://github.com/other-owner/other-repo/releases/latest",
        "https://github.com/ciaooo55/wanguan-downloader-evil/releases/latest",
        "https://evil.example/Wanguan.exe",
        "file:///C:/Windows/System32/calc.exe",
    ] {
        assert_eq!(
            sanitize_github_release_url(rejected),
            None,
            "expected {rejected} to be rejected"
        );
    }
    assert!(is_valid_signing_thumbprint(Some(
        "00112233445566778899aabbccddeeff00112233"
    )));
    assert!(!is_valid_signing_thumbprint(None));
    assert!(!is_valid_signing_thumbprint(Some("")));
    assert!(!is_valid_signing_thumbprint(Some("not-hex")));
}

#[test]
fn signed_build_preserves_download_install_flow_and_recovers_on_winverifytrust_error() {
    crate::offscreen::OffscreenPlatform::init_test();
    let recorded = RecordedOps::new();
    let sent = Rc::new(RefCell::new(Vec::<CorePipeRequest>::new()));
    let sent_ref = Rc::clone(&sent);
    let next = Cell::new(0);
    let tools = SystemTools::new_with_hooks(
        WorkbenchWindow::new().unwrap(),
        Rc::new(move |req| {
            sent_ref.borrow_mut().push(req);
            true
        }),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
        recorded.hooks(),
    )
    .unwrap();
    tools.signing_configured.set(true);

    let release_url = "https://github.com/ciaooo55/wanguan-downloader/releases/tag/v1.1.0";
    tools.event(&EventEnvelope {
        sequence: 30,
        event: CoreEvent::UpdateAvailable {
            current: "1.0.0".into(),
            latest: "1.1.0".into(),
            notes: "Signed release".into(),
            release_url: release_url.into(),
            installer_name: "Wanguan-1.1.0-Windows-x64.exe".into(),
            installer_size: 120_000_000,
            sha256_verified: true,
        },
    });
    assert!(tools.can_download.get());
    assert!(tools.can_open_release.get());

    // Signed build dispatches `DownloadUpdate`.
    tools.action("download_update");
    assert_eq!(sent.borrow().len(), 1);
    let req_id = match &sent.borrow()[0] {
        CorePipeRequest::Command {
            request_id,
            command: CoreCommand::DownloadUpdate,
        } => *request_id,
        other => panic!("expected DownloadUpdate, got {other:?}"),
    };

    // Simulate `WinVerifyTrust 0x800B0100` failure on the downloaded installer.
    tools.response(&CorePipeResponse::Error {
        request_id: Some(req_id),
        code: "update_failed".into(),
        message: "升级安装包 Authenticode 信任校验失败（WinVerifyTrust 0x800B0100）".into(),
    });
    assert!(!tools.busy.get());
    assert!(!tools.can_download.get());
    assert!(!tools.can_install.get());
    assert!(tools.can_open_release.get());
    assert!(tools.update.borrow().contains("安装包下载或校验失败"));
    assert!(tools.update.borrow().contains(release_url));

    // User can immediately open the retained GitHub Release page to upgrade manually.
    tools.action("open_release");
    assert_eq!(recorded.opened_targets.borrow().as_slice(), [release_url]);

    // Also verify normal `UpdateReady` -> `can_install` flow still works when verification passes.
    tools.event(&EventEnvelope {
        sequence: 31,
        event: CoreEvent::UpdateReady {
            latest: "1.1.0".into(),
            installer_path: r"C:\Temp\Wanguan-1.1.0-Windows-x64.exe".into(),
            sha256: "a".repeat(64),
            product_name: "Wanguan Downloader".into(),
            product_version: "1.1.0".into(),
            upgrade_code: "{F6C05927-DE89-47AA-8F8D-121ACD1F0799}".into(),
        },
    });
    assert!(tools.can_install.get());
    assert!(!tools.can_download.get());
    tools.close();
}

#[test]
fn legal_docs_renders_terms_and_privacy_inline_without_tripping_file_dialogs_open_guard() {
    crate::offscreen::OffscreenPlatform::init_test();
    let sandbox = TempTestDir::new("legal-docs-live-open");
    let app_root = sandbox.path().join("Wanguan");
    let presenter_dir = app_root.join("app").join("resources");
    std::fs::create_dir_all(&presenter_dir).unwrap();
    std::fs::write(app_root.join("TERMS.md"), "# 随包用户协议测试正文\n条款一").unwrap();
    std::fs::write(
        app_root.join("PRIVACY.md"),
        "# 随包隐私政策测试正文\n隐私一",
    )
    .unwrap();

    let next = Cell::new(0);
    let hooks = SystemHooks {
        install_root: Box::new(move || Some(presenter_dir.clone())),
        current_dir: Box::new(|| None),
        // Wire the REAL production `file_dialogs::open` guard (which rejects plain files)!
        open_target: Box::new(file_dialogs::open),
    };
    let tools = SystemTools::new_with_hooks(
        WorkbenchWindow::new().unwrap(),
        Rc::new(|_| true),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
        hooks,
    )
    .unwrap();

    tools.show("about");
    let window = tools.window.borrow().as_ref().unwrap().clone_strong();
    assert!(window
        .get_content()
        .contains(wanguan_client::LEGAL_TERMS_VERSION));

    // Clicking `legal_docs` renders both TERMS.md and PRIVACY.md inline with zero error!
    tools.action("legal_docs");
    assert_eq!(tools.notice_tone.borrow().as_str(), "success");
    let legal_content = window.get_content().to_string();
    assert!(legal_content.contains("随包用户协议测试正文"));
    assert!(legal_content.contains("随包隐私政策测试正文"));

    // Clicking `legal_docs` again returns to the About overview cleanly.
    tools.action("legal_docs");
    assert_eq!(tools.notice_tone.borrow().as_str(), "info");
    assert!(window.get_content().contains("配置与任务目录"));
    assert!(!window.get_content().contains("随包用户协议测试正文"));

    // Embedded fallback works even when no TERMS.md / PRIVACY.md exist on disk.
    let fallback_text = load_legal_and_privacy_text(None, None);
    assert!(fallback_text.contains("Wanguan Downloader 用户协议与免责声明"));
    assert!(fallback_text.contains("Wanguan Downloader 隐私政策"));
    tools.close();
}

#[test]
fn update_available_falls_back_to_default_github_releases_when_release_url_is_missing() {
    crate::offscreen::OffscreenPlatform::init_test();
    let recorded = RecordedOps::new();
    let next = Cell::new(0);
    let tools = SystemTools::new_with_hooks(
        WorkbenchWindow::new().unwrap(),
        Rc::new(|_| true),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
        recorded.hooks(),
    )
    .unwrap();

    // 1. Unsigned build + empty `release_url`: button must still be shown and open default URL.
    tools.signing_configured.set(false);
    tools.show_and_check_updates();
    tools.show("browser");
    tools.event(&EventEnvelope {
        sequence: 50,
        event: CoreEvent::UpdateAvailable {
            current: "1.0.0".into(),
            latest: "1.1.0".into(),
            notes: "Unsigned release notes".into(),
            release_url: String::new(),
            installer_name: "Wanguan-1.1.0-Windows-x64.exe".into(),
            installer_size: 120_000_000,
            sha256_verified: true,
        },
    });
    assert!(!tools.can_download.get());
    assert!(tools.can_open_release.get());
    let window = tools.window.borrow().as_ref().unwrap().clone_strong();
    assert_eq!(window.get_page().as_str(), "browser");
    tools.show("updates");
    assert!(window.get_can_open_release());
    assert!(tools.update.borrow().contains(DEFAULT_GITHUB_RELEASES_URL));
    assert!(tools.update.borrow().contains("打开发布页"));
    tools.action("open_release");
    assert_eq!(
        recorded.opened_targets.borrow().as_slice(),
        [DEFAULT_GITHUB_RELEASES_URL]
    );

    // 2. Signed build + missing/unverified EXE asset + invalid non-GitHub `release_url`:
    //    also falls back to `DEFAULT_GITHUB_RELEASES_URL` so button matches guidance text.
    recorded.opened_targets.borrow_mut().clear();
    tools.signing_configured.set(true);
    tools.event(&EventEnvelope {
        sequence: 51,
        event: CoreEvent::UpdateAvailable {
            current: "1.0.0".into(),
            latest: "1.1.1".into(),
            notes: "Portable only".into(),
            release_url: "https://evil.example/not-github".into(),
            installer_name: "Wanguan-1.1.1-Portable.zip".into(),
            installer_size: 90_000_000,
            sha256_verified: false,
        },
    });
    assert!(!tools.can_download.get());
    assert!(tools.can_open_release.get());
    assert!(window.get_can_open_release());
    assert!(tools.update.borrow().contains(DEFAULT_GITHUB_RELEASES_URL));
    tools.action("open_release");
    assert_eq!(
        recorded.opened_targets.borrow().as_slice(),
        [DEFAULT_GITHUB_RELEASES_URL]
    );
    tools.close();
}

#[test]
fn updates_tab_shows_empty_state_before_first_check() {
    let tools = tools();
    tools.show("updates");
    let window = tools.window.borrow().as_ref().unwrap().clone_strong();
    assert_eq!(window.get_page().as_str(), "updates");
    assert_eq!(
        window.get_content().as_str(),
        "",
        "updates tab must leave content empty before first check so system.slint renders the centered empty state"
    );
    tools.close();
}

#[test]
fn decision_window_error_does_not_leak_into_system_window_footer_notice() {
    crate::offscreen::OffscreenPlatform::init_test();
    let sent = Rc::new(RefCell::new(Vec::<CorePipeRequest>::new()));
    let sent_ref = Rc::clone(&sent);
    let next = Cell::new(0_u64);
    let tools = SystemTools::new(
        WorkbenchWindow::new().unwrap(),
        Rc::new(move |req| {
            sent_ref.borrow_mut().push(req);
            true
        }),
        Rc::new(move || {
            next.set(next.get() + 1);
            next.get()
        }),
    )
    .unwrap();
    tools.event(&EventEnvelope {
        sequence: 1,
        event: CoreEvent::DuplicateOffered {
            task_id: "dup-1".into(),
            action: "restart".into(),
            output_missing: false,
            message: "已有相同任务 archive.zip".into(),
        },
    });
    let decision = tools.decision.borrow().as_ref().unwrap().clone_strong();
    decision.invoke_decided(true);
    let req_id = match sent.borrow().last().expect("decision request sent") {
        CorePipeRequest::Command { request_id, .. } => *request_id,
        other => panic!("unexpected request: {other:?}"),
    };
    assert!(tools.response(&CorePipeResponse::Error {
        request_id: Some(req_id),
        code: "conflict".into(),
        message: "目标文件正在使用".into(),
    }));
    assert!(
        tools.notice.borrow().is_empty(),
        "DecisionWindow error must not leak into SystemWindow notice: {:?}",
        tools.notice.borrow()
    );
    assert!(tools.pending.borrow().is_empty());
    assert!(decision.get_message().as_str().contains("目标文件正在使用"));
    tools.close();
}
