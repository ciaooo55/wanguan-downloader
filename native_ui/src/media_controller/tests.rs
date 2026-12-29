use super::*;
use slint::Model;

fn track_event(sequence: u64, title: &str) -> EventEnvelope {
    serde_json::from_value(serde_json::json!({
        "sequence": sequence,
        "event": {"kind": "player_session", "active": true, "title": "test.mp4",
            "session_generation": 42, "status": "PLAYING", "duration_seconds": 120.0,
            "position_seconds": sequence as f64,
            "tracks": [
                {"id": "1", "kind": "audio", "title": title, "language": "en", "selected": true},
                {"id": "2", "kind": "audio", "title": "Chinese", "language": "zh", "selected": false},
                {"id": "3", "kind": "sub", "title": "Captions", "language": "en", "selected": false}
            ]}
    })).unwrap()
}

fn observed_controller() -> (Rc<MediaController>, Rc<RefCell<Vec<CorePipeRequest>>>) {
    let main = WorkbenchWindow::new().unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let ids = Cell::new(0);
    let controller = MediaController::new(
        main,
        {
            let requests = requests.clone();
            Rc::new(move |request| {
                requests.borrow_mut().push(request);
                true
            })
        },
        Rc::new(move || {
            let id = ids.get() + 1;
            ids.set(id);
            id
        }),
    );
    (controller, requests)
}

#[test]
fn preview_hides_old_frame_and_retries_a_failed_second_after_reentry() {
    crate::offscreen::OffscreenPlatform::init_test();
    let (controller, _) = observed_controller();
    controller.event(&track_event(1, ""));
    let player = controller.player.borrow().as_ref().unwrap().clone_strong();
    let (jobs, rx) = mpsc::sync_channel(1);
    *controller.thumbnails.borrow_mut() = Some(jobs);
    player.invoke_preview(2.0);
    controller.show_thumbnail(
        slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(1, 1)),
        2,
    );
    let preview = controller
        .preview_window
        .borrow()
        .as_ref()
        .unwrap()
        .clone_strong();
    player.invoke_preview(2.9);
    assert_eq!(preview.get_thumbnail().size().width, 1);
    player.invoke_preview(3.2);
    assert_eq!(preview.get_thumbnail().size().width, 0);
    assert!(!preview.window().is_visible());

    controller.preview_due.set(Some(Instant::now()));
    controller.tick();
    let (request_id, _, seconds) = rx.try_recv().unwrap();
    assert_eq!(seconds, 3.0);
    controller.response(&CorePipeResponse::PlayerThumbnail {
        request_id,
        jpeg_base64: "invalid".into(),
    });
    controller.tick();
    assert!(rx.try_recv().is_err());
    assert_eq!(preview.get_thumbnail().size().width, 0);
    player.invoke_preview(-1.0);
    player.invoke_preview(3.2);
    assert!(controller.preview_due.get().is_some());
}

#[test]
fn recovery_retries_initial_status_before_a_player_session_is_known() {
    crate::offscreen::OffscreenPlatform::init_test();
    let (controller, requests) = observed_controller();
    let initial_status = controller.pending_status.get().unwrap();
    controller.response(&CorePipeResponse::Error {
        request_id: Some(initial_status),
        code: "ui_connection".into(),
        message: "connection interrupted".into(),
    });
    assert!(!controller.active.get());
    controller
        .next_status
        .set(Instant::now() + Duration::from_secs(60));
    requests.borrow_mut().clear();
    controller.tick();
    assert!(requests.borrow().is_empty(), "wait before retrying status");
    controller.next_status.set(Instant::now());
    controller.tick();
    assert!(matches!(requests.borrow().as_slice(),
        [CorePipeRequest::Command { command: CoreCommand::PlayerControl { action }, .. }]
        if action == "status"));
    let status_id = controller.pending_status.get().unwrap();
    controller.response(&CorePipeResponse::Events {
        request_id: status_id,
        events: Vec::new(),
    });
    let mut inactive = track_event(1, "");
    if let CoreEvent::PlayerSession { active, .. } = &mut inactive.event {
        *active = false;
    }
    controller.event(&inactive);
    requests.borrow_mut().clear();
    controller.next_status.set(Instant::now());
    controller.tick();
    assert!(
        requests.borrow().is_empty(),
        "an idle player must not keep polling"
    );
}

#[test]
fn resync_waits_for_session_before_embedding_and_resuming_subtitles() {
    crate::offscreen::OffscreenPlatform::init_test();
    let (controller, requests) = observed_controller();
    let session = |sequence| {
        let mut event = track_event(sequence, "English");
        if let CoreEvent::PlayerSession {
            layout_generation,
            paused,
            ..
        } = &mut event.event
        {
            *layout_generation = 19;
            *paused = true;
        }
        event
    };
    controller.event(&session(1));
    controller
        .subtitles
        .borrow()
        .playback_command_sent(90, true);
    assert!(controller.subtitles.borrow().playback_response(90, true));
    controller
        .subtitles
        .borrow()
        .playback_command_sent(91, false);
    controller.resynchronize();
    requests.borrow_mut().clear();
    controller.tick();
    assert!(
        requests.borrow().is_empty(),
        "reconnection cannot establish the current player layout without a status response"
    );
    let status_id = controller.pending_status.get().unwrap();
    controller.response(&CorePipeResponse::Error {
        request_id: Some(status_id),
        code: "ui_connection".into(),
        message: "retry status".into(),
    });
    controller.next_status.set(Instant::now());
    controller.tick();
    assert!(requests.borrow().iter().all(|request| matches!(request,
        CorePipeRequest::Command { command: CoreCommand::PlayerControl { action }, .. } if action == "status")));
    assert!(
        !requests.borrow().is_empty(),
        "failed resync status must be retried"
    );
    controller.event(&session(2));
    requests.borrow_mut().clear();
    controller.tick();
    assert!(requests.borrow().iter().any(|request| matches!(request,
        CorePipeRequest::PlayerEmbed { embed, .. } if embed.layout_generation > 19)));
    assert!(requests.borrow().iter().any(|request| matches!(request,
        CorePipeRequest::PlayerControl { session_generation: 42, action, .. } if action == "resume")),
        "an automatic pause must remain recoverable after reconnect");
}

#[test]
fn failed_stop_refreshes_status_without_losing_subtitle_pause_ownership() {
    crate::offscreen::OffscreenPlatform::init_test();
    let (controller, requests) = observed_controller();
    let session = |sequence| {
        let mut event = track_event(sequence, "English");
        if let CoreEvent::PlayerSession { paused, .. } = &mut event.event {
            *paused = true;
        }
        event
    };
    controller.event(&session(1));
    let status_id = controller.pending_status.get().unwrap();
    controller.response(&CorePipeResponse::Events {
        request_id: status_id,
        events: Vec::new(),
    });
    controller
        .subtitles
        .borrow()
        .playback_command_sent(90, true);
    assert!(controller.subtitles.borrow().playback_response(90, true));
    controller
        .subtitles
        .borrow()
        .playback_command_sent(91, false);
    controller.action("stop");
    let stop_id = controller.pending_stop.get().unwrap();
    controller.event(&session(2));
    requests.borrow_mut().clear();
    controller.response(&CorePipeResponse::Error {
        request_id: Some(stop_id),
        code: "stop_failed".into(),
        message: "still playing".into(),
    });
    assert!(controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    assert!(requests.borrow().iter().any(|request| matches!(request,
        CorePipeRequest::Command { command: CoreCommand::PlayerControl { action }, .. } if action == "status")));
    requests.borrow_mut().clear();
    controller.tick();
    assert!(
        requests.borrow().is_empty(),
        "failed stop must wait for fresh playback state"
    );
    controller.event(&session(3));
    controller.tick();
    assert!(requests.borrow().iter().any(|request| matches!(request,
        CorePipeRequest::PlayerControl { action, .. } if action == "resume")));
}

#[test]
fn player_options_keep_playback_shortcuts() {
    use slint::platform::{Key, PointerEventButton, WindowEvent};
    crate::offscreen::OffscreenPlatform::init_test();
    for x in [642., 692.] {
        let player = PlayerWindow::new().unwrap();
        player.set_state(MediaView {
            duration: 120.,
            speed: 1.,
            ..Default::default()
        });
        let actions = Rc::new(RefCell::new(Vec::new()));
        player.on_action({
            let actions = actions.clone();
            move |action| actions.borrow_mut().push(action.to_string())
        });
        player.show().unwrap();
        player
            .window()
            .dispatch_event(WindowEvent::WindowActiveChanged(true));
        player.window().dispatch_event(WindowEvent::Resized {
            size: slint::LogicalSize::new(760., 480.),
        });
        slint::platform::update_timers_and_animations();
        let position = slint::LogicalPosition::new(x, 438.);
        for event in [
            WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            },
            WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            },
        ] {
            player.window().dispatch_event(event);
        }
        assert!(player.get_options_open());
        for text in ["m".into(), "f".into(), " ".into(), Key::Escape.into()] {
            player
                .window()
                .dispatch_event(WindowEvent::KeyPressed { text });
        }
        assert_eq!(
            *actions.borrow(),
            ["mute", "fullscreen", "pause", "escape"],
            "opening options must retain player keyboard focus"
        );
        player.hide().unwrap();
    }
}

#[test]
fn track_click_survives_status_poll() {
    use slint::platform::{PointerEventButton, WindowEvent};
    crate::offscreen::OffscreenPlatform::init_test();
    let main = WorkbenchWindow::new().unwrap();
    let ids = Rc::new(Cell::new(0));
    let controller = MediaController::new(
        main,
        Rc::new(|_| true),
        Rc::new(move || {
            let id = ids.get() + 1;
            ids.set(id);
            id
        }),
    );
    controller.event(&track_event(1, "English"));
    let player = controller.player.borrow().as_ref().unwrap().clone_strong();
    player.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(760., 480.),
    });
    player.set_options_open(true);
    let selected = Rc::new(RefCell::new(Vec::new()));
    player.on_audio({
        let selected = selected.clone();
        move |index| selected.borrow_mut().push(index)
    });
    slint::platform::update_timers_and_animations();
    let position = slint::LogicalPosition::new(200., 414.);
    player.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    controller.event(&track_event(2, "English"));
    slint::platform::update_timers_and_animations();
    player
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    assert_eq!(
        *selected.borrow(),
        [0],
        "unchanged tracks must not destroy a pressed choice"
    );
    controller.event(&track_event(3, "Updated audio"));
    assert!(player
        .get_state()
        .audio
        .row_data(0)
        .unwrap()
        .contains("Updated audio"));
    player.hide().unwrap();
}

#[test]
fn playback_opens_a_separate_window_and_closing_only_stops_the_player() {
    crate::offscreen::OffscreenPlatform::init_test();
    let main = WorkbenchWindow::new().unwrap();
    main.show().unwrap();
    let requests = Rc::new(RefCell::new(Vec::new()));
    let ids = Rc::new(Cell::new(0));
    let reject_stop = Rc::new(Cell::new(false));
    let controller = MediaController::new(
        main.clone_strong(),
        {
            let requests = requests.clone();
            let reject_stop = reject_stop.clone();
            Rc::new(move |request| {
                let sent = !(reject_stop.get()
                    && matches!(&request, CorePipeRequest::PlayerControl { action, .. } if action == "stop"));
                requests.borrow_mut().push(request);
                sent
            })
        },
        Rc::new(move || {
            let id = ids.get() + 1;
            ids.set(id);
            id
        }),
    );
    let event = |generation, sequence| {
        serde_json::from_value::<EventEnvelope>(serde_json::json!({
        "sequence": sequence,
        "event": {"kind": "player_session", "active": true, "title": "test.mp4", "session_generation": generation, "status": "PLAYING", "volume": 60.0}
    })).unwrap()
    };
    controller.event(&event(42, 1));
    assert!(controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .dispatch_event(slint::platform::WindowEvent::CloseRequested);
    assert!(!controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    assert!(main.window().is_visible());
    assert!(
        matches!(requests.borrow().last(), Some(CorePipeRequest::PlayerControl { session_generation: 42, action, .. }) if action == "stop")
    );
    assert!(requests.borrow().iter().all(|request| matches!(
        request,
        CorePipeRequest::Command {
            command: CoreCommand::PlayerControl { .. },
            ..
        } | CorePipeRequest::PlayerControl { .. }
    )));
    // An in-flight status event cannot reopen a window the user just closed.
    let pending_stop = controller.pending_stop.get();
    controller.resynchronize();
    assert!(controller.closing.get());
    assert_eq!(controller.pending_stop.get(), pending_stop);
    controller.event(&event(42, 2));
    assert!(!controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    controller.event(&event(43, 3));
    assert!(controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    controller.resynchronize();
    assert!(controller.keeps_ui_alive());
    assert!(controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    controller.event(&event(43, 4));
    reject_stop.set(true);
    controller.action("stop");
    assert!(!controller.closing.get());
    assert!(controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    reject_stop.set(false);
    controller.action("stop");
    let request_id = controller.pending_stop.get().unwrap();
    controller.response(&CorePipeResponse::Error {
        request_id: Some(request_id),
        code: "stop_failed".into(),
        message: "Cannot stop playback".into(),
    });
    assert!(!controller.closing.get());
    assert!(controller
        .player
        .borrow()
        .as_ref()
        .unwrap()
        .window()
        .is_visible());
    controller.action("stop");
    main.hide().unwrap();
}

#[cfg(windows)]
#[test]
fn shrinking_the_fullscreen_video_exposes_parent_pixels() {
    let fullscreen = VideoHost {
        parent: Some(42),
        x: 0,
        y: 45,
        width: 1600,
        height: 1015,
    };
    let docked = VideoHost {
        parent: fullscreen.parent,
        x: 0,
        y: 502,
        width: 1400,
        height: 206,
    };
    assert!(fullscreen.exposes_parent_pixels(&docked));
    assert!(!docked.exposes_parent_pixels(&fullscreen));
    assert!(!docked.exposes_parent_pixels(&docked));
}

#[test]
fn escape_closes_options_drawer_before_exiting_fullscreen_and_click_keeps_space_shortcut() {
    use slint::platform::{PointerEventButton, WindowEvent};
    crate::offscreen::OffscreenPlatform::init_test();
    let main = WorkbenchWindow::new().unwrap();
    let ids = Rc::new(Cell::new(0));
    let controller = MediaController::new(
        main,
        Rc::new(|_| true),
        Rc::new(move || {
            let id = ids.get() + 1;
            ids.set(id);
            id
        }),
    );
    controller.event(&track_event(1, "English"));
    let player = controller.player.borrow().as_ref().unwrap().clone_strong();
    player.set_fullscreen(true);
    player.set_options_open(true);
    controller.action("escape");
    assert!(
        !player.get_options_open(),
        "first Escape must close the track/speed options drawer"
    );
    assert!(
        player.get_fullscreen(),
        "first Escape while options are open must keep fullscreen active"
    );
    controller.action("escape");
    assert!(
        !player.get_fullscreen(),
        "second Escape must exit fullscreen"
    );

    // Even after Tab-focusing a control button, clicking Mute with the mouse must
    // return focus to `keys` so Space still toggles Play/Pause.
    let actions = Rc::new(RefCell::new(Vec::new()));
    player.on_action({
        let actions = actions.clone();
        move |action| actions.borrow_mut().push(action.to_string())
    });
    player
        .window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    player.window().dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(760., 480.),
    });
    slint::platform::update_timers_and_animations();
    for _ in 0..3 {
        player.window().dispatch_event(WindowEvent::KeyPressed {
            text: slint::platform::Key::Tab.into(),
        });
        player.window().dispatch_event(WindowEvent::KeyReleased {
            text: slint::platform::Key::Tab.into(),
        });
    }
    // Mute button sits just left of the 72px volume slider (around x=520, y=438).
    let mute_pos = slint::LogicalPosition::new(518., 438.);
    for event in [
        WindowEvent::PointerPressed {
            position: mute_pos,
            button: PointerEventButton::Left,
        },
        WindowEvent::PointerReleased {
            position: mute_pos,
            button: PointerEventButton::Left,
        },
    ] {
        player.window().dispatch_event(event);
    }
    player
        .window()
        .dispatch_event(WindowEvent::KeyPressed { text: " ".into() });
    assert_eq!(
        *actions.borrow(),
        ["mute", "pause"],
        "clicking Mute must keep Space bound to playback pause/resume"
    );
    player.hide().unwrap();
}

#[test]
fn notice_clears_on_successful_control_new_session_and_external_inactive() {
    crate::offscreen::OffscreenPlatform::init_test();
    let main = WorkbenchWindow::new().unwrap();
    let ids = Rc::new(Cell::new(0));
    let controller = MediaController::new(
        main,
        Rc::new(|_| true),
        Rc::new(move || {
            let id = ids.get() + 1;
            ids.set(id);
            id
        }),
    );
    controller.event(&track_event(1, "English"));
    let player = controller.player.borrow().as_ref().unwrap().clone_strong();

    // Control error sets notice; subsequent successful control clears it.
    controller.action("pause");
    let first_id = *controller.pending_controls.borrow().iter().next().unwrap();
    controller.response(&CorePipeResponse::Error {
        request_id: Some(first_id),
        code: "busy".into(),
        message: "temporary error".into(),
    });
    assert_eq!(player.get_notice().as_str(), "temporary error");

    controller.action("pause");
    let second_id = *controller.pending_controls.borrow().iter().next().unwrap();
    controller.response(&CorePipeResponse::Events {
        request_id: second_id,
        events: Vec::new(),
    });
    assert_eq!(
        player.get_notice().as_str(),
        "",
        "successful control reply must clear previous notice"
    );

    // A stale error must also clear on new session generation and external active=false (plus closing options).
    controller.notice("stale error");
    player.set_options_open(true);
    let inactive_event: EventEnvelope = serde_json::from_value(serde_json::json!({
        "sequence": 2,
        "event": {
            "kind": "player_session",
            "active": false,
            "session_generation": 42,
            "status": "IDLE",
            "title": "",
            "duration_seconds": 0.0,
            "position_seconds": 0.0,
            "tracks": []
        }
    }))
    .unwrap();
    controller.event(&inactive_event);
    assert_eq!(player.get_notice().as_str(), "");
    assert!(!player.get_options_open());

    controller.notice("stale before new session");
    let next_session_event: EventEnvelope = serde_json::from_value(serde_json::json!({
        "sequence": 3,
        "event": {
            "kind": "player_session",
            "active": true,
            "session_generation": 43,
            "task_id": "t2",
            "status": "PLAYING",
            "title": "Next",
            "duration_seconds": 60.0,
            "position_seconds": 0.0,
            "tracks": []
        }
    }))
    .unwrap();
    controller.event(&next_session_event);
    assert_eq!(player.get_notice().as_str(), "");

    // PlayerEmbed success clears an embed error but MUST preserve an active control error.
    let host = VideoHost {
        parent: Some(100),
        x: 0,
        y: 0,
        width: 640,
        height: 360,
    };
    controller
        .pending_embed
        .replace(Some((901, 43, host.clone())));
    controller.response(&CorePipeResponse::Error {
        request_id: Some(901),
        code: "embed_failed".into(),
        message: "视频画面初始化失败".into(),
    });
    assert_eq!(player.get_notice().as_str(), "视频画面初始化失败");
    controller
        .pending_embed
        .replace(Some((902, 43, host.clone())));
    controller.response(&CorePipeResponse::Events {
        request_id: 902,
        events: Vec::new(),
    });
    assert_eq!(
        player.get_notice().as_str(),
        "",
        "embed success must clear a previous embed error"
    );

    controller.action("pause");
    let ctrl_id = *controller.pending_controls.borrow().iter().next().unwrap();
    controller.response(&CorePipeResponse::Error {
        request_id: Some(ctrl_id),
        code: "busy".into(),
        message: "暂停失败，请重试".into(),
    });
    assert_eq!(player.get_notice().as_str(), "暂停失败，请重试");
    controller.pending_embed.replace(Some((903, 43, host)));
    controller.response(&CorePipeResponse::Events {
        request_id: 903,
        events: Vec::new(),
    });
    assert_eq!(
        player.get_notice().as_str(),
        "暂停失败，请重试",
        "embed success must NOT clear an unrelated PlayerControl error"
    );
    player.hide().unwrap();
}
