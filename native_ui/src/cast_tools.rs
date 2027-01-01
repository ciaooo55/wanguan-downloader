use crate::{file_dialogs, native_window, CastWindow, WorkbenchWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
use wanguan_client::{
    CastDeviceInfo, CoreCommand, CoreEvent, CoreIpcClient, CorePipeRequest, CorePipeResponse,
    EventEnvelope, MediaPushRequest,
};

enum Pending {
    Discover,
    Connect { push: String, device: String },
    Resolve { push: String, status: String },
    Restore,
    RestoreCurrent(String),
    Status,
    Control,
    Preference,
}

#[derive(Clone)]
struct CastUiState {
    page: String,
    mode: String,
    source_kind: String,
    path: String,
    url: String,
    media_title: String,
    task: Option<(String, String)>,
    selected_device: i32,
    discovering: bool,
    busy: bool,
    notice: String,
    notice_tone: String,
    active: bool,
    session_label: String,
    session_status: String,
    session_url: String,
    playing: bool,
    can_pause: bool,
    can_play: bool,
    can_seek: bool,
    can_stop: bool,
    position: f32,
    duration: f32,
    time: String,
}

impl Default for CastUiState {
    fn default() -> Self {
        Self {
            page: "source".into(),
            mode: "cast".into(),
            source_kind: "url".into(),
            path: String::new(),
            url: String::new(),
            media_title: String::new(),
            task: None,
            selected_device: -1,
            discovering: false,
            busy: false,
            notice: String::new(),
            notice_tone: "warning".into(),
            active: false,
            session_label: String::new(),
            session_status: String::new(),
            session_url: String::new(),
            playing: false,
            can_pause: false,
            can_play: false,
            can_seek: false,
            can_stop: false,
            position: 0.0,
            duration: 0.0,
            time: String::new(),
        }
    }
}

pub struct CastTools {
    main: WorkbenchWindow,
    window: RefCell<Option<CastWindow>>,
    state: RefCell<CastUiState>,
    jobs: mpsc::SyncSender<CorePipeRequest>,
    id: Rc<dyn Fn() -> u64>,
    pending: RefCell<HashMap<u64, Pending>>,
    devices: RefCell<Vec<CastDeviceInfo>>,
    pushes: RefCell<VecDeque<MediaPushRequest>>,
    resolved: RefCell<VecDeque<String>>,
    current_push: RefCell<Option<MediaPushRequest>>,
    preferred: RefCell<String>,
    sequence: Cell<u64>,
    session: Cell<u64>,
    scan_started: Cell<Option<(u64, Instant)>>,
    user_selected: Cell<bool>,
    next_poll: Cell<Instant>,
    refresh_when_idle: Cell<bool>,
    timer: slint::Timer,
}

impl CastTools {
    #[cfg(test)]
    pub(crate) fn has_allocated_window(&self) -> bool {
        self.window.borrow().is_some()
    }

    pub fn sync_appearance(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            native_window::inherit_appearance(window, &self.main);
        }
    }

    pub fn keeps_ui_alive(&self) -> bool {
        self.window
            .borrow()
            .as_ref()
            .is_some_and(|w| w.window().is_visible())
            || self.current_push.borrow().is_some()
            || !self.pushes.borrow().is_empty()
            || !self.pending.borrow().is_empty()
            || self.refresh_when_idle.get()
    }

    pub fn new(
        main: WorkbenchWindow,
        id: Rc<dyn Fn() -> u64>,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        // Discovery and receiver requests can wait for the network. A separate
        // bounded connection keeps download and local-player controls usable.
        let (jobs, receiver) = mpsc::sync_channel::<CorePipeRequest>(4);
        let weak = main.as_weak();
        std::thread::spawn(move || {
            let mut client = None;
            let mut last_request = Instant::now();
            while let Ok(request) = receiver.recv() {
                if last_request.elapsed() >= Duration::from_secs(60) {
                    client = None;
                }
                let request_id = request.request_id();
                let result = (|| {
                    let active = match client.as_mut() {
                        Some(existing) => existing,
                        None => client.insert(CoreIpcClient::connect()?),
                    };
                    active.request(&request)
                })();
                last_request = Instant::now();
                if result.is_err() {
                    client = None;
                }
                let response = result.unwrap_or_else(|message| CorePipeResponse::Error {
                    request_id,
                    code: "cast_connection".into(),
                    message,
                });
                if let Ok(json) = serde_json::to_string(&response) {
                    if weak
                        .upgrade_in_event_loop(move |ui| ui.invoke_response_json(json.into()))
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });
        Self::with_sender(main, jobs, id, true)
    }

    fn with_sender(
        main: WorkbenchWindow,
        jobs: mpsc::SyncSender<CorePipeRequest>,
        id: Rc<dyn Fn() -> u64>,
        bootstrap: bool,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        let this = Rc::new(Self {
            main,
            window: RefCell::new(None),
            state: RefCell::new(CastUiState::default()),
            jobs,
            id,
            pending: RefCell::new(HashMap::new()),
            devices: RefCell::new(Vec::new()),
            pushes: RefCell::new(VecDeque::new()),
            resolved: RefCell::new(VecDeque::new()),
            current_push: RefCell::new(None),
            preferred: RefCell::new(String::new()),
            sequence: Cell::new(0),
            session: Cell::new(0),
            scan_started: Cell::new(None),
            user_selected: Cell::new(false),
            next_poll: Cell::new(Instant::now()),
            refresh_when_idle: Cell::new(false),
            timer: slint::Timer::default(),
        });
        let weak = Rc::downgrade(&this);
        this.timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(1500),
            move || {
                if let Some(this) = weak.upgrade() {
                    if this.refresh_when_idle.get() && this.pending.borrow().is_empty() {
                        this.refresh();
                    }
                    // A reconnect or event history gap can lose the end-of-scan event.
                    if this
                        .scan_started
                        .get()
                        .is_some_and(|(_, start)| start.elapsed() > Duration::from_secs(6))
                    {
                        this.cancel_scan();
                        this.set_notice(
                            "warning",
                            tr!("搜索中断，请重新搜索", "Search interrupted. Please retry."),
                        );
                    }
                    // Switching tabs is local to Slint and sends no command.
                    this.next_push();
                    let should_poll = this
                        .window
                        .borrow()
                        .as_ref()
                        .is_some_and(|w| w.window().is_visible() && w.get_page() == "session")
                        && this.state.borrow().active
                        && !this.state.borrow().busy
                        && Instant::now() >= this.next_poll.get();
                    if should_poll {
                        this.poll_session();
                    }
                }
            },
        );
        if bootstrap {
            this.restore(None);
            this.poll_session();
        }
        Ok(this)
    }

    fn ensure_window(self: &Rc<Self>) -> Result<CastWindow, slint::PlatformError> {
        if let Some(existing) = self.window.borrow().as_ref() {
            return Ok(existing.clone_strong());
        }
        let window = CastWindow::new()?;
        window
            .window()
            .set_size(slint::LogicalSize::new(720.0, 610.0));
        native_window::inherit_appearance(&window, &self.main);
        self.apply_state_to_window(&window);
        let weak = Rc::downgrade(self);
        window.on_action(move |action| {
            if let Some(this) = weak.upgrade() {
                this.action(&action);
            }
        });
        let weak = Rc::downgrade(self);
        window.on_seek(move |seconds| {
            if let Some(this) = weak.upgrade() {
                this.control(&format!("seek_to:{}", seconds.max(0.0) as u64));
            }
        });
        let weak = Rc::downgrade(self);
        window.window().on_close_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.action("close");
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        *self.window.borrow_mut() = Some(window.clone_strong());
        Ok(window)
    }

    fn pull_window_inputs(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            let mut st = self.state.borrow_mut();
            st.page = window.get_page().to_string();
            st.mode = window.get_mode().to_string();
            st.source_kind = window.get_source_kind().to_string();
            st.path = window.get_path().to_string();
            st.url = window.get_url().to_string();
            st.media_title = window.get_media_title().to_string();
            st.selected_device = window.get_selected_device();
        }
    }

    fn apply_state_to_window(&self, window: &CastWindow) {
        let st = self.state.borrow();
        window.set_page(st.page.clone().into());
        window.set_mode(st.mode.clone().into());
        window.set_source_kind(st.source_kind.clone().into());
        window.set_path(st.path.clone().into());
        window.set_url(st.url.clone().into());
        window.set_media_title(st.media_title.clone().into());
        // The locked source is the same request used by connect(), never the manual form.
        let push = self.current_push.borrow();
        let label = push
            .as_ref()
            .map(|request| request.title.as_str())
            .or_else(|| st.task.as_ref().map(|(_, title)| title.as_str()));
        window.set_locked_source(label.is_some());
        window.set_source_label(label.unwrap_or_default().into());
        window.set_browser_request(push.is_some());
        window.set_devices(ModelRc::new(VecModel::from(
            self.devices
                .borrow()
                .iter()
                .map(|d| {
                    if d.service_type == "tvbox" {
                        let label = if d.id == "tvbox:configured" {
                            tr!("手动地址（未验证）", "Manual address (unverified)")
                        } else if d.id.starts_with("tvbox:unverified:") {
                            tr!("待确认设备", "Unverified device")
                        } else {
                            "TVBox"
                        };
                        return format!(
                            "{label} · {}",
                            d.control_url.trim_start_matches("http://")
                        )
                        .into();
                    }
                    d.label.clone().into()
                })
                .collect::<Vec<_>>(),
        )));
        window.set_selected_device(st.selected_device);
        window.set_discovering(st.discovering);
        window.set_busy(st.busy);
        window.set_notice(st.notice.clone().into());
        window.set_notice_tone(st.notice_tone.clone().into());
        window.set_active(st.active);
        window.set_session_label(st.session_label.clone().into());
        window.set_session_status(st.session_status.clone().into());
        window.set_session_url(st.session_url.clone().into());
        window.set_playing(st.playing);
        window.set_can_pause(st.can_pause);
        window.set_can_play(st.can_play);
        window.set_can_seek(st.can_seek);
        window.set_can_stop(st.can_stop);
        window.set_position(st.position);
        window.set_duration(st.duration);
        window.set_time(st.time.clone().into());
    }

    fn update_state(&self, f: impl FnOnce(&mut CastUiState)) {
        self.pull_window_inputs();
        {
            let mut st = self.state.borrow_mut();
            f(&mut st);
        }
        if let Some(window) = self.window.borrow().as_ref() {
            self.apply_state_to_window(window);
        }
    }

    fn set_notice(&self, tone: &str, text: impl Into<String>) {
        let text = text.into();
        self.update_state(|st| {
            st.notice_tone = tone.to_owned();
            st.notice = text;
        });
    }

    fn send(&self, request: CorePipeRequest, kind: Pending) -> bool {
        let id = request.request_id().unwrap_or(0);
        if self.jobs.try_send(request).is_err() {
            self.set_notice(
                "error",
                tr!(
                    "操作队列已满，请稍后重试",
                    "Too many requests. Try again shortly."
                ),
            );
            return false;
        }
        self.pending.borrow_mut().insert(id, kind);
        true
    }

    fn command(&self, command: CoreCommand, kind: Pending) -> bool {
        self.send(
            CorePipeRequest::Command {
                request_id: (self.id)(),
                command,
            },
            kind,
        )
    }

    fn restore(&self, after: Option<[i64; 2]>) {
        self.send(
            CorePipeRequest::LoadHandoffs {
                request_id: (self.id)(),
                handoff_id: None,
                client_request_id: None,
                pending_only: true,
                paged: true,
                after,
            },
            Pending::Restore,
        );
    }

    fn restore_current(&self) {
        let Some(push) = self
            .current_push
            .borrow()
            .as_ref()
            .map(|push| push.id.clone())
        else {
            return;
        };
        self.send(
            CorePipeRequest::LoadHandoffs {
                request_id: (self.id)(),
                handoff_id: Some(push.clone()),
                client_request_id: None,
                pending_only: false,
                paged: true,
                after: None,
            },
            Pending::RestoreCurrent(push),
        );
    }

    pub fn show(self: &Rc<Self>, mode: &str, task: Option<(&str, &str)>) {
        self.pull_window_inputs();
        if self.state.borrow().busy || self.current_push.borrow().is_some() {
            self.show_window();
            return;
        }
        let was_discovering = self.state.borrow().discovering;
        let mode_changed = self.state.borrow().mode != mode;
        self.update_state(|st| {
            st.task = task.map(|(id, title)| (id.to_owned(), title.to_owned()));
            st.mode = mode.to_owned();
            st.page = "source".into();
            st.notice.clear();
        });
        self.show_window();
        if !was_discovering || mode_changed {
            self.scan();
        }
    }

    fn show_window(self: &Rc<Self>) {
        let Ok(window) = self.ensure_window() else {
            return;
        };
        self.sync_appearance();
        self.apply_state_to_window(&window);
        let _ = window.show();
        window.invoke_focus_keys();
        native_window::prepare_dialog(&window, true, true, native_window::hwnd(self.main.window()));
    }

    fn scan(&self) {
        self.pull_window_inputs();
        if self.state.borrow().busy {
            return;
        }
        let mode = self.state.borrow().mode.clone();
        let scan_id = (self.id)();
        let request = CorePipeRequest::Command {
            request_id: scan_id,
            command: CoreCommand::SetCastDiscovery {
                scan_id,
                mode: Some(mode),
            },
        };
        self.scan_started.set(None);
        self.devices.borrow_mut().clear();
        self.user_selected.set(false);
        self.update_state(|st| {
            st.selected_device = -1;
            st.discovering = false;
            st.notice.clear();
        });
        if self.send(request, Pending::Discover) {
            self.scan_started.set(Some((scan_id, Instant::now())));
            self.update_state(|st| st.discovering = true);
        }
    }

    fn cancel_scan(&self) {
        if let Some((scan_id, _)) = self.scan_started.take() {
            self.update_state(|st| st.discovering = false);
            // A late reply must not replace the notice for the new source or session.
            let _ = self.jobs.try_send(CorePipeRequest::Command {
                request_id: (self.id)(),
                command: CoreCommand::SetCastDiscovery {
                    scan_id,
                    mode: None,
                },
            });
        }
    }

    fn add_receiver(&self, device: &CastDeviceInfo) {
        let mut devices = self.devices.borrow_mut();
        if devices
            .iter()
            .any(|d| d.id == device.id || d.control_url == device.control_url)
        {
            return;
        }
        let index = devices.len() as i32;
        devices.push(device.clone());
        drop(devices);
        self.update_state(|st| {
            if !self.user_selected.get()
                && !device.id.starts_with("tvbox:unverified:")
                && (st.selected_device < 0 || *self.preferred.borrow() == device.id)
            {
                st.selected_device = index;
            }
        });
    }

    fn action(self: &Rc<Self>, action: &str) {
        self.pull_window_inputs();
        let busy = self.state.borrow().busy;
        match action {
            "close" if !busy => {
                self.cancel_scan();
                if self.current_push.borrow().is_some() {
                    self.resolve(
                        "canceled",
                        tr!("已取消设备选择", "Device selection canceled"),
                        "",
                    );
                } else {
                    if let Some(window) = self.window.borrow().as_ref() {
                        let _ = window.hide();
                    }
                    self.next_push();
                }
            }
            "cancel_push" if !busy => self.resolve(
                "canceled",
                tr!("已取消设备选择", "Device selection canceled"),
                "",
            ),
            "select" => self.user_selected.set(true),
            "scan" => self.scan(),
            // 切换接收设备类型后直接搜索，TVBox 这类已配置好的接收端不用再手动点一次。
            "mode" => self.scan(),
            "file" if !busy => {
                let owner = self
                    .window
                    .borrow()
                    .as_ref()
                    .and_then(|w| native_window::hwnd(w.window()));
                match file_dialogs::files(owner, file_dialogs::FileDialog::OpenFile) {
                    Ok(paths) => {
                        if let Some(path) = paths.first() {
                            let path = path.clone();
                            self.update_state(|st| st.path = path);
                        }
                    }
                    Err(error) => self.set_notice("error", error),
                }
            }
            "connect" | "publish" if !busy => self.connect(action == "publish"),
            value if value.starts_with("control:") => self.control(&value[8..]),
            _ => {}
        }
    }

    fn connect(&self, publish: bool) {
        self.pull_window_inputs();
        let st_snapshot = self.state.borrow().clone();
        let device = if publish {
            String::new()
        } else {
            let Ok(index) = usize::try_from(st_snapshot.selected_device) else {
                return;
            };
            let Some(device) = self.devices.borrow().get(index).cloned() else {
                return;
            };
            device.id
        };
        let mut push = String::new();
        let command = if let Some(request) = self.current_push.borrow().as_ref() {
            push = request.id.clone();
            CoreCommand::ShareMedia {
                path: String::new(),
                url: request.url.clone(),
                title: request.title.clone(),
                device_id: device.clone(),
                request_id: push.clone(),
                presenter_trusted: false,
            }
        } else if let Some((task_id, _)) = st_snapshot.task {
            CoreCommand::CastToDevice {
                task_id,
                device_id: device.clone(),
            }
        } else {
            let (path, url) = if st_snapshot.source_kind == "file" {
                (st_snapshot.path.trim().to_owned(), String::new())
            } else {
                (String::new(), st_snapshot.url.trim().to_owned())
            };
            if path.is_empty() && url.is_empty() {
                self.set_notice(
                    "warning",
                    tr!(
                        "请选择媒体文件或输入媒体链接",
                        "Choose a media file or enter a media URL."
                    ),
                );
                return;
            }
            CoreCommand::ShareMedia {
                path,
                url,
                title: st_snapshot.media_title,
                device_id: device.clone(),
                request_id: String::new(),
                presenter_trusted: false,
            }
        };
        self.cancel_scan();
        if self.command(command, Pending::Connect { push, device }) {
            self.update_state(|st| {
                st.busy = true;
                st.notice_tone = "info".into();
                st.notice = if publish {
                    tr!(
                        "正在发布局域网播放地址…",
                        "Publishing a local playback URL…"
                    )
                } else {
                    tr!("正在连接接收端…", "Connecting to receiver…")
                }
                .into();
            });
        }
    }

    fn poll_session(&self) {
        if self.state.borrow().busy
            || self
                .pending
                .borrow()
                .values()
                .any(|p| matches!(p, Pending::Status))
        {
            return;
        }
        if self.command(
            CoreCommand::ControlCast {
                action: "status".into(),
            },
            Pending::Status,
        ) {
            self.next_poll.set(Instant::now() + Duration::from_secs(2));
        }
    }

    fn control(&self, action: &str) {
        if self.state.borrow().busy || !self.state.borrow().active {
            return;
        }
        let request = CorePipeRequest::CastControl {
            request_id: (self.id)(),
            session_generation: self.session.get(),
            action: action.into(),
        };
        if self.send(request, Pending::Control) {
            self.next_poll.set(Instant::now() + Duration::from_secs(2));
            self.update_state(|st| st.busy = true);
        }
    }

    fn resolve(&self, status: &str, message: &str, location: &str) {
        let Some(push) = self.current_push.borrow().clone() else {
            return;
        };
        if self.command(
            CoreCommand::ResolveMediaPush {
                request_id: push.id.clone(),
                status: status.into(),
                message: message.into(),
                location: location.into(),
            },
            Pending::Resolve {
                push: push.id,
                status: status.into(),
            },
        ) {
            self.update_state(|st| st.busy = true);
        }
    }

    fn is_current_push(&self, id: &str) -> bool {
        self.current_push
            .borrow()
            .as_ref()
            .is_some_and(|push| push.id == id)
    }

    fn offer(self: &Rc<Self>, request: MediaPushRequest) {
        if request.status != "pending"
            || self.resolved.borrow().contains(&request.id)
            || self.is_current_push(&request.id)
            || self.pushes.borrow().iter().any(|p| p.id == request.id)
        {
            return;
        }
        if self.pushes.borrow().len() < 256 {
            self.pushes.borrow_mut().push_back(request);
        }
        self.next_push();
    }

    fn remember_resolved(&self, id: &str) {
        let mut resolved = self.resolved.borrow_mut();
        if !resolved.iter().any(|value| value == id) {
            resolved.push_back(id.into());
            if resolved.len() > 256 {
                resolved.pop_front();
            }
        }
        self.pushes.borrow_mut().retain(|push| push.id != id);
    }

    fn finish_push(self: &Rc<Self>, id: &str, status: &str, message: Option<&str>) {
        self.remember_resolved(id);
        if !self.is_current_push(id) {
            return;
        }
        self.cancel_scan();
        self.current_push.borrow_mut().take();
        self.update_state(|st| {
            st.busy = false;
            if let Some(message) = message {
                st.notice_tone = if status == "done" {
                    "success"
                } else {
                    "warning"
                }
                .into();
                st.notice = message.into();
            }
        });
        if status != "done" && status != "missing" {
            if let Some(window) = self.window.borrow().as_ref() {
                let _ = window.hide();
            }
        }
        self.next_push();
    }

    fn next_push(self: &Rc<Self>) {
        if self.pushes.borrow().is_empty()
            || self.current_push.borrow().is_some()
            || self.state.borrow().busy
            || self.state.borrow().discovering
        {
            return;
        }
        if self
            .window
            .borrow()
            .as_ref()
            .is_some_and(|w| w.window().is_visible() && w.get_page() == "source")
        {
            return;
        }
        let Some(request) = self.pushes.borrow_mut().pop_front() else {
            return;
        };
        let mode = if request.push_kind == "tvbox" {
            "tvbox"
        } else {
            "cast"
        }
        .to_owned();
        *self.current_push.borrow_mut() = Some(request);
        self.update_state(|st| {
            st.task = None;
            st.mode = mode;
            st.page = "source".into();
            st.notice.clear();
        });
        self.show_window();
        self.scan();
    }

    pub fn event(self: &Rc<Self>, envelope: &EventEnvelope) {
        match &envelope.event {
            CoreEvent::CastDiscovery { scan_id, device }
                if self
                    .scan_started
                    .get()
                    .is_some_and(|(id, _)| id == *scan_id) =>
            {
                if let Some(device) = device {
                    self.add_receiver(device);
                } else {
                    self.scan_started.set(None);
                    self.update_state(|st| st.discovering = false);
                    self.next_push();
                }
            }
            CoreEvent::MediaPushRequested { request } => self.offer(request.clone()),
            CoreEvent::MediaPushResolved { request } => {
                if request.status == "pending" {
                    return;
                }
                self.finish_push(&request.id, &request.status, Some(&request.message));
            }
            CoreEvent::CastSession {
                active,
                session_generation,
                title,
                device,
                status,
                media_url,
                supported_actions,
                playing,
                paused,
                position_seconds,
                duration_seconds,
                position_available,
                ..
            } => {
                if envelope.sequence != 0 && envelope.sequence <= self.sequence.get() {
                    return;
                }
                self.sequence.set(envelope.sequence);
                let generation_changed =
                    self.session.replace(*session_generation) != *session_generation;
                self.update_state(|st| {
                    let device = match device.as_str() {
                        "局域网" => tr!("局域网", "Local network"),
                        "局域网播放地址" => tr!("局域网播放地址", "LAN playback URL"),
                        other => other,
                    };
                    if generation_changed {
                        st.session_label = device.to_owned();
                        st.session_url.clear();
                    }
                    st.active = *active;
                    if !st.active && st.notice_tone == "success" {
                        st.notice.clear();
                    }
                    if !title.is_empty() {
                        st.session_label = format!("{title} · {device}");
                    }
                    st.session_status = match status.as_str() {
                        "正在投屏" => tr!("正在投屏", "Casting"),
                        "已暂停投屏" => tr!("已暂停投屏", "Casting paused"),
                        "继续投屏" => tr!("继续投屏", "Casting resumed"),
                        "已后退 10 秒" => tr!("已后退 10 秒", "Rewound 10 seconds"),
                        "已快进 10 秒" => tr!("已快进 10 秒", "Skipped ahead 10 seconds"),
                        "已调整播放位置" | "已跳转" => {
                            tr!("已调整播放位置", "Playback position updated")
                        }
                        "已推送到 TVBox" => tr!("已推送到 TVBox", "Sent to TVBox"),
                        "已发出局域网投屏通知" => {
                            tr!("已发出局域网投屏通知", "Cast announcement sent")
                        }
                        "已在局域网发布播放地址" | "已发布局域网播放地址" => {
                            tr!("已发布局域网播放地址", "LAN playback URL published")
                        }
                        "STOPPED" if !st.active => tr!("投屏已停止", "Casting stopped"),
                        "PUBLISHED" => tr!("播放地址已发布", "Playback URL published"),
                        "PLAYING" => tr!("正在播放", "Playing"),
                        "PAUSED" | "PAUSED_PLAYBACK" => tr!("已暂停", "Paused"),
                        "BUFFERING" | "TRANSITIONING" => tr!("缓冲中", "Buffering"),
                        "STOPPED" | "IDLE" => tr!("已停止", "Stopped"),
                        other => other,
                    }
                    .into();
                    if !media_url.is_empty() || !active {
                        st.session_url = media_url.clone();
                    }
                    st.playing = *playing && !*paused;
                    st.can_play = supported_actions.iter().any(|s| s == "play");
                    st.can_pause = supported_actions.iter().any(|s| s == "pause");
                    st.can_seek =
                        *position_available && supported_actions.iter().any(|s| s == "seek_to");
                    st.can_stop = *active;
                    st.position = *position_seconds as f32;
                    st.duration = *duration_seconds as f32;
                    st.time = if *position_available {
                        format!(
                            "{} / {}",
                            clock(*position_seconds),
                            clock(*duration_seconds)
                        )
                    } else {
                        String::new()
                    };
                });
            }
            _ => {}
        }
    }

    pub fn response(self: &Rc<Self>, response: &CorePipeResponse) -> bool {
        if let CorePipeResponse::Settings {
            preferred_cast_device_id,
            ..
        } = response
        {
            *self.preferred.borrow_mut() = preferred_cast_device_id.clone();
        }
        let id = match response {
            CorePipeResponse::Events { request_id, .. }
            | CorePipeResponse::Handoffs { request_id, .. } => Some(*request_id),
            CorePipeResponse::Error { request_id, .. } => *request_id,
            _ => None,
        };
        let Some(kind) = id.and_then(|id| self.pending.borrow_mut().remove(&id)) else {
            return false;
        };
        if matches!(kind, Pending::Discover) && self.scan_started.get().map(|(id, _)| id) != id {
            return true;
        }
        let error = match response {
            CorePipeResponse::Error { message, .. } => Some(message.clone()),
            CorePipeResponse::Events { events, .. } => events.iter().find_map(|e| {
                if let CoreEvent::Error { message, .. } = &e.event {
                    Some(message.clone())
                } else {
                    None
                }
            }),
            _ => None,
        };
        if let CorePipeResponse::Events { events, .. } = response {
            for event in events {
                self.event(event);
            }
        }
        if let Pending::Connect { push, .. } | Pending::Resolve { push, .. } = &kind {
            if !push.is_empty() && !self.is_current_push(push) {
                return true;
            }
        }
        if let Some(error) = error {
            if matches!(kind, Pending::Status) && self.state.borrow().busy {
                // A newer user operation owns the progress and error message.
                return true;
            }
            let message = if matches!(response, CorePipeResponse::Error { code, .. } if code == "cast_connection")
                && matches!(kind, Pending::Connect { .. })
            {
                tr_format!("未能确认投送结果：{error}。请先核对当前会话和接收端，勿重复投送。", "Could not confirm playback: {error}. Check the current session and device before trying again.")
            } else {
                error
            };
            self.update_state(|st| {
                if matches!(kind, Pending::Discover) {
                    self.scan_started.set(None);
                    st.discovering = false;
                } else if matches!(
                    kind,
                    Pending::Connect { .. } | Pending::Resolve { .. } | Pending::Control
                ) {
                    st.busy = false;
                }
                st.notice_tone = "error".into();
                st.notice = message;
            });
            let push_gone = matches!(
                response,
                CorePipeResponse::Error { code, .. }
                    if matches!(code.as_str(), "media_push_not_found" | "media_push_resolved")
            ) || matches!(
                response,
                CorePipeResponse::Events { events, .. }
                    if events.iter().any(|item| matches!(
                        &item.event,
                        CoreEvent::Error { code, .. }
                            if matches!(code.as_str(), "media_push_not_found" | "media_push_resolved")
                    ))
            );
            if push_gone {
                if let Pending::Resolve { push, status } = &kind {
                    self.finish_push(push, status, None);
                    return true;
                }
            }
            if matches!(response, CorePipeResponse::Error { code, .. } if code == "cast_connection")
                && matches!(kind, Pending::Connect { .. } | Pending::Resolve { .. })
            {
                self.restore_current();
                self.poll_session();
            }
            return true;
        }
        match kind {
            Pending::Connect { push, device } => {
                let message = if device.is_empty() {
                    tr!(
                        "已发布局域网播放地址，请在接收端打开",
                        "Local playback URL published. Open it on the receiver."
                    )
                } else {
                    tr!("已提交到接收端", "Sent to receiver")
                };
                self.update_state(|st| {
                    st.busy = false;
                    st.page = "session".into();
                    // A newer stop event can arrive before the connect reply.
                    if st.active {
                        st.notice_tone = "success".into();
                        st.notice = message.into();
                    } else if st.notice_tone == "info" {
                        st.notice.clear();
                    }
                });
                if !device.is_empty() {
                    *self.preferred.borrow_mut() = device.clone();
                    self.command(
                        CoreCommand::SetSetting {
                            key: "preferred_cast_device_id".into(),
                            value: device.into(),
                        },
                        Pending::Preference,
                    );
                }
                if !push.is_empty() {
                    let session_url = self.state.borrow().session_url.clone();
                    self.resolve("done", message, &session_url);
                } else {
                    self.next_push();
                }
            }
            Pending::Resolve { push, status } => {
                // A command reply confirms durable resolution even if its
                // matching event was already consumed by the event connection.
                self.finish_push(&push, &status, None);
            }
            Pending::Restore => {
                if let CorePipeResponse::Handoffs { items, next, .. } = response {
                    for item in items {
                        if let Ok(push) = serde_json::from_str::<MediaPushRequest>(item) {
                            self.offer(push);
                        }
                    }
                    if next.is_some() && self.pushes.borrow().len() < 256 {
                        self.restore(*next);
                    }
                }
            }
            Pending::RestoreCurrent(id) => {
                if let CorePipeResponse::Handoffs { items, .. } = response {
                    if let Some(push) = items
                        .iter()
                        .filter_map(|item| serde_json::from_str::<MediaPushRequest>(item).ok())
                        .find(|push| push.id == id)
                    {
                        if push.status != "pending" {
                            self.event(&EventEnvelope {
                                sequence: 0,
                                event: CoreEvent::MediaPushResolved { request: push },
                            });
                        }
                    } else {
                        self.finish_push(&id, "missing", Some(tr!("未找到这次浏览器推送的保存记录，请核对接收端状态后关闭窗口；不会自动重复投送。", "The browser request could not be found. Check the receiver before closing this window. The request will not be sent again automatically.")));
                    }
                }
            }
            Pending::Control => self.update_state(|st| st.busy = false),
            Pending::Discover | Pending::Status | Pending::Preference => {}
        }
        true
    }

    pub fn resynchronize(&self) {
        // Let in-flight replies drain before queuing the refresh. Clearing the
        // map does not drain the bounded worker queue and can lose these reads.
        self.sequence.set(0);
        self.cancel_scan();
        self.update_state(|st| st.active = false);
        self.refresh_when_idle.set(true);
        if self.pending.borrow().is_empty() {
            self.refresh();
        }
    }

    fn refresh(&self) {
        self.refresh_when_idle.set(false);
        self.cancel_scan();
        self.update_state(|st| {
            st.busy = false;
            st.discovering = false;
        });
        self.restore_current();
        self.restore(None);
        self.poll_session();
    }
}

fn clock(seconds: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_poll_does_not_swallow_or_unlock_user_controls() {
        crate::offscreen::OffscreenPlatform::init_test();
        let (tx, rx) = mpsc::sync_channel(4);
        let id = Cell::new(0);
        let cast = CastTools::with_sender(
            WorkbenchWindow::new().unwrap(),
            tx,
            Rc::new(move || {
                id.set(id.get() + 1);
                id.get()
            }),
            false,
        )
        .unwrap();
        cast.session.set(42);
        cast.update_state(|st| st.active = true);
        cast.poll_session();
        cast.poll_session();
        cast.action("control:stop");
        assert_eq!(rx.try_recv().unwrap().request_id(), Some(1));
        assert!(matches!(
            rx.try_recv().unwrap(),
            CorePipeRequest::CastControl {
                request_id: 2,
                session_generation: 42,
                action,
            } if action == "stop"
        ));
        cast.response(&CorePipeResponse::Error {
            request_id: Some(1),
            code: "timeout".into(),
            message: "status unavailable".into(),
        });
        assert!(cast.state.borrow().busy);
        assert!(cast.state.borrow().notice.is_empty());
        cast.response(&CorePipeResponse::Events {
            request_id: 2,
            events: Vec::new(),
        });
        assert!(!cast.state.borrow().busy);
    }

    #[test]
    fn stop_clears_cast_success_even_with_a_late_connect_reply() {
        crate::offscreen::OffscreenPlatform::init_test();
        let (tx, _rx) = mpsc::sync_channel(8);
        let cast =
            CastTools::with_sender(WorkbenchWindow::new().unwrap(), tx, Rc::new(|| 1), false)
                .unwrap();
        let session = |sequence, active: bool| EventEnvelope {
            sequence,
            event: CoreEvent::CastSession {
                active,
                session_generation: 1,
                status: if active { "正在投屏" } else { "STOPPED" }.into(),
                title: String::new(),
                device: String::new(),
                task_id: String::new(),
                media_url: String::new(),
                device_kind: String::new(),
                supported_actions: Vec::new(),
                playing: active,
                paused: false,
                position_seconds: 0,
                duration_seconds: 0,
                position_available: false,
            },
        };
        let connect_reply = |request_id| {
            cast.pending.borrow_mut().insert(
                request_id,
                Pending::Connect {
                    push: String::new(),
                    device: String::new(),
                },
            );
            cast.response(&CorePipeResponse::Events {
                request_id,
                events: vec![session(1, true)],
            });
        };
        connect_reply(1);
        assert!(!cast.state.borrow().notice.is_empty());
        cast.event(&session(2, false));
        assert!(cast.state.borrow().notice.is_empty());
        connect_reply(2);
        assert!(!cast.state.borrow().active);
        assert!(cast.state.borrow().notice.is_empty());
        cast.set_notice("error", "连接中断");
        cast.event(&session(3, false));
        assert_eq!(cast.state.borrow().notice, "连接中断");
    }

    #[test]
    fn publishing_browser_media_restores_the_visible_manual_source() {
        crate::offscreen::OffscreenPlatform::init_test();
        let (tx, rx) = mpsc::sync_channel(8);
        let cast =
            CastTools::with_sender(WorkbenchWindow::new().unwrap(), tx, Rc::new(|| 1), false)
                .unwrap();
        cast.show("cast", None);
        let window = cast.window.borrow().as_ref().unwrap().clone_strong();
        window.set_source_kind("file".into());
        window.set_path("manual.mp4".into());
        window.set_media_title("manual".into());
        let reply = || {
            cast.event(&EventEnvelope {
                sequence: 1,
                event: CoreEvent::CastDiscovery {
                    scan_id: 1,
                    device: None,
                },
            });
            cast.response(&CorePipeResponse::Events {
                request_id: 1,
                events: vec![],
            });
        };
        assert!(matches!(rx.try_recv().unwrap(), CorePipeRequest::Command {
            command: CoreCommand::SetCastDiscovery { mode: Some(mode), .. }, ..
        } if mode == "cast"));
        reply();
        cast.offer(MediaPushRequest {
            id: "browser".into(),
            push_kind: "cast".into(),
            url: "https://example.org/video".into(),
            title: "web".into(),
            status: "pending".into(),
            mime_type: String::new(),
            credential_ref: None,
            location: String::new(),
            message: String::new(),
            created_at_ms: 0,
        });
        assert!(!window.get_locked_source());
        window.invoke_action("publish".into());
        assert!(matches!(
            rx.try_recv().unwrap(),
            CorePipeRequest::Command {
                command: CoreCommand::ShareMedia { path, request_id, .. }, ..
            } if path == "manual.mp4" && request_id.is_empty()
        ));
        reply();
        assert!(matches!(
            rx.try_recv().unwrap(),
            CorePipeRequest::Command {
                command: CoreCommand::SetCastDiscovery { mode: Some(_), .. },
                ..
            }
        ));
        reply();
        assert!(window.get_locked_source());
        assert_eq!(window.get_source_label().as_str(), "web");
        window.invoke_action("publish".into());
        assert!(matches!(
            rx.try_recv().unwrap(),
            CorePipeRequest::Command {
                command: CoreCommand::ShareMedia { path, url, title, request_id, .. }, ..
            } if path.is_empty() && url == "https://example.org/video" && title == "web" && request_id == "browser"
        ));
        reply();
        assert!(matches!(
            rx.try_recv().unwrap(),
            CorePipeRequest::Command {
                command: CoreCommand::ResolveMediaPush { message, .. }, ..
            } if message.contains("已发布局域网播放地址")
        ));
        reply();
        window.set_page("source".into());
        assert!(!window.get_locked_source());
        assert!(!window.get_browser_request());
        assert_eq!(window.get_path().as_str(), "manual.mp4");
        assert_eq!(window.get_media_title().as_str(), "manual");
        let _ = window.hide();
    }

    #[test]
    fn cast_window_is_lazy_and_show_during_discover_updates_mode_and_task() {
        crate::offscreen::OffscreenPlatform::init_test();
        let (tx, rx) = mpsc::sync_channel::<CorePipeRequest>(8);
        let next = Cell::new(0u64);
        let cast = CastTools::with_sender(
            WorkbenchWindow::new().unwrap(),
            tx,
            Rc::new(move || {
                next.set(next.get() + 1);
                next.get()
            }),
            false,
        )
        .unwrap();

        // Lazy initialization: no CastWindow allocated until show() is called.
        assert!(cast.window.borrow().is_none());

        // First show with task-1 in DLNA/Cast mode starts discovery (req #1).
        cast.show("cast", Some(("task-1", "lecture.mp4")));
        assert!(cast.window.borrow().is_some());
        assert!(cast.state.borrow().discovering);
        assert_eq!(cast.state.borrow().mode, "cast");
        assert_eq!(cast.state.borrow().task.as_ref().unwrap().0, "task-1");
        let first_req = rx.try_recv().expect("discover request sent");
        assert!(matches!(
            first_req,
            CorePipeRequest::Command {
                request_id: 1,
                command: CoreCommand::SetCastDiscovery { mode: Some(ref mode), .. }
            } if mode == "cast"
        ));

        // A new task can switch receiver type without waiting for the old scan.
        cast.show("tvbox", Some(("task-2", "episode.mp4")));
        assert_eq!(cast.state.borrow().mode, "tvbox");
        assert_eq!(cast.state.borrow().task.as_ref().unwrap().0, "task-2");
        let win = cast.window.borrow().as_ref().unwrap().clone_strong();
        assert!(win.get_locked_source());
        assert_eq!(win.get_mode().as_str(), "tvbox");
        assert_eq!(win.get_source_label().as_str(), "episode.mp4");

        // A stale result or completion must not change the new receiver list.
        let receiver = CastDeviceInfo {
            id: "tvbox:one".into(),
            label: "Box".into(),
            service_type: "tvbox".into(),
            location: String::new(),
            control_url: "http://192.168.0.2:9978".into(),
        };
        let notify = |scan_id, device| {
            cast.event(&EventEnvelope {
                sequence: 2,
                event: CoreEvent::CastDiscovery { scan_id, device },
            })
        };
        notify(1, Some(receiver.clone()));
        notify(1, None);
        assert!(cast.devices.borrow().is_empty());
        assert!(cast.state.borrow().discovering);
        notify(2, Some(receiver.clone()));
        assert_eq!(win.get_selected_device(), 0);
        assert!(win.get_discovering());
        notify(2, Some(receiver.clone()));
        assert_eq!(cast.devices.borrow().len(), 1);
        win.invoke_action("select".into());
        *cast.preferred.borrow_mut() = "tvbox:two".into();
        notify(
            2,
            Some(CastDeviceInfo {
                id: "tvbox:two".into(),
                control_url: "http://192.168.0.3:9978".into(),
                ..receiver
            }),
        );
        assert_eq!(cast.devices.borrow().len(), 2);
        assert_eq!(
            win.get_selected_device(),
            0,
            "a late preferred device must not override a manual choice"
        );
        let second_req = rx.try_recv().expect("follow-up tvbox discover sent");
        assert!(matches!(
            second_req,
            CorePipeRequest::Command {
                request_id: 2,
                command: CoreCommand::SetCastDiscovery { mode: Some(ref mode), .. }
            } if mode == "tvbox"
        ));
        win.invoke_action("close".into());
        assert!(matches!(
            rx.try_recv().unwrap(),
            CorePipeRequest::Command {
                command: CoreCommand::SetCastDiscovery {
                    scan_id: 2,
                    mode: None
                },
                ..
            }
        ));
        assert!(!win.get_discovering());
    }
}
