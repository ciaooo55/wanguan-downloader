//! Confirmation commands.

use crate::*;

pub(crate) fn bind_confirm_commands(
    confirm: &ConfirmWindow,
    offer_state: &EventLoopState,
    workbench: &Rc<RefCell<Option<Rc<workbench::Workbench>>>>,
    settings_jobs: mpsc::Sender<PresenterSettingsJob>,
) {
    let pending = &offer_state.pending;
    let active_handoff = &offer_state.active_handoff;
    let presenter_settings = &offer_state.presenter_settings;
    let known_tasks = &offer_state.known_tasks;
    confirm.on_notice({
        let workbench = Rc::clone(workbench);
        move |message| {
            if let Some(window) = workbench.borrow().as_ref() {
                window.show_notice("warning", message);
            }
        }
    });
    confirm.on_command({
        let pending = Arc::clone(pending);
        let active_handoff = Arc::clone(active_handoff);
        let presenter_settings = Arc::clone(presenter_settings);
        let known_tasks = Arc::clone(known_tasks);
        let offer_state = offer_state.clone();
        let workbench = Rc::clone(workbench);
        let window = confirm.as_weak();
        move |command| {
            let command = command.to_string();
            trace(&format!("confirm command: {command}"));
            match command.as_str() {
                "accept"
                | "accept_paused"
                | "save_here"
                | "save_here_paused"
                | "rename_copy"
                | "accept_long_path"
                | "accept_paused_long_path"
                | "copy_long_path" => {
                    let copy = command == "rename_copy";
                    let start_paused = matches!(
                        command.as_str(),
                        "accept_paused" | "accept_paused_long_path" | "save_here_paused"
                    );
                    // 「另存为副本」只会在目标校验通过后出现，编辑路径或文件名会清除此操作。
                    let save_here = matches!(
                        command.as_str(),
                        "save_here" | "save_here_paused" | "copy_long_path"
                    );
                    let allow_long = save_here
                        || matches!(
                            command.as_str(),
                            "accept_long_path" | "accept_paused_long_path"
                        );
                    let Some(offer) = pending.lock().ok().and_then(|items| items.front().cloned())
                    else {
                        return;
                    };
                    let Some(item) = window.upgrade() else {
                        return;
                    };
                    if item.get_busy() {
                        return;
                    }
                    let spec_override = if item.get_has_transfer() && !item.get_is_local_payload() {
                        match item.get_transfer().task_options() {
                            Ok(spec) => Some(Box::new(spec)),
                            Err(error) => {
                                if !item.get_details_expanded() {
                                    toggle_confirm_details(&item);
                                }
                                set_confirm_issue(&item, &error, [("", ""), ("", "")]);
                                return;
                            }
                        }
                    } else {
                        None
                    };
                    let filename = item.get_filename().to_string();
                    let download_dir = item.get_download_dir().trim().to_string();
                    let category = item.get_category().to_string();
                    let remember = item.get_remember_directory() && !download_dir.is_empty();
                    let queue_id = presenter_settings
                        .lock()
                        .map(|settings| settings.queue_id_at(item.get_queue_index()))
                        .unwrap_or_else(|_| wanguan_client::DEFAULT_QUEUE_ID.to_string());
                    let taken: Vec<String> = if copy {
                        known_tasks
                            .lock()
                            .map(|tasks| {
                                tasks
                                    .tasks()
                                    .iter()
                                    .filter(|task| !is_cancelled_task(&task.status))
                                    .flat_map(|task| task_target_path_keys(task, false))
                                    .filter_map(|path| {
                                        let (dir, name) = path.rsplit_once('\\')?;
                                        (normalized_dir_key(dir)
                                            == normalized_dir_key(&download_dir))
                                        .then(|| name.to_owned())
                                    })
                                    .collect()
                            })
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    item.set_rejecting(false);
                    item.set_busy_action(
                        if start_paused {
                            "accept_paused"
                        } else {
                            "accept"
                        }
                        .into(),
                    );
                    item.set_busy(true);
                    if copy {
                        item.set_duplicate_text("".into());
                        item.set_duplicate_task_id("".into());
                    }
                    clear_confirm_issue(&item);
                    let pending = Arc::clone(&pending);
                    let active_handoff = Arc::clone(&active_handoff);
                    let presenter_settings = Arc::clone(&presenter_settings);
                    let known_tasks = Arc::clone(&known_tasks);
                    let settings_jobs = settings_jobs.clone();
                    let weak = item.as_weak();
                    thread::spawn(move || {
                        let map_issue = |issue: target_check::TargetIssue| {
                            let (text, mut actions) = issue.presentation_for(copy);
                            if start_paused {
                                for (_, cmd) in &mut actions {
                                    if *cmd == "accept_long_path" {
                                        *cmd = "accept_paused_long_path";
                                    }
                                }
                            }
                            (text, actions)
                        };
                        let retry_command = if start_paused && save_here {
                            "save_here_paused"
                        } else if copy || save_here {
                            "save_here"
                        } else if start_paused {
                            "accept_paused"
                        } else {
                            "accept"
                        };
                        let mut renamed_filename: Option<String> = None;
                        let result = (|| {
                            let filename = confirmed_filename(&filename).map_err(map_issue)?;
                            let filename = if copy {
                                let unique =
                                    target_check::unique_name(&download_dir, filename, &taken)
                                        .map_err(|error| {
                                            (error, [(tr!("选择其他位置", "Choose folder"), "browse"), ("", "")])
                                        })?;
                                renamed_filename = Some(unique.clone());
                                unique
                            } else {
                                filename.to_owned()
                            };
                            target_check::check_target(&download_dir, &filename, allow_long)
                                .map_err(map_issue)?;
                            let retry = |error: String| {
                                (
                                    tr_format!("未能开始下载：{error}", "Could not start download: {error}"),
                                    [(tr!("重试", "Retry"), retry_command), (tr!("选择其他位置", "Choose folder"), "browse")],
                                )
                            };
                            let has_options = spec_override.is_some();
                            let (events, core_pid) = CoreIpcClient::connect()
                                .and_then(|mut client| {
                                    let core_pid =
                                        Some(client.server_pid()).filter(|pid| *pid != 0);
                                    let events = client.command(CoreCommand::AcceptHandoff {
                                        handoff_id: offer.handoff_id.clone(),
                                        filename,
                                        download_dir: download_dir.clone(),
                                        allow_duplicate: copy || save_here,
                                        trusted_ui: true,
                                        start_paused,
                                        queue_id,
                                        spec_override,
                                    })?;
                                    Ok((events, core_pid))
                                })
                                .map_err(retry)?;
                            if let Some(message) =
                                events.iter().find_map(|event| match &event.event {
                                    CoreEvent::DuplicateOffered {
                                        action, message, ..
                                    } if has_options || action == "save_as" => {
                                        Some(message.clone())
                                    }
                                    _ => None,
                                })
                            {
                                let confirm = if start_paused {
                                    "save_here_paused"
                                } else {
                                    "save_here"
                                };
                                return Err((message, [(tr!("另存为副本", "Save a copy"), confirm), ("", "")]));
                            }
                            for envelope in &events {
                                update_known_tasks_for_core(
                                    &known_tasks,
                                    envelope.sequence,
                                    &envelope.event,
                                    core_pid,
                                );
                            }
                            core_feedback::command_result(events).map_err(retry)?;
                            if !download_dir.is_empty() {
                                if let Ok(mut settings) = presenter_settings.lock() {
                                    settings.record_recent_dir(&download_dir);
                                }
                            }
                            if remember
                                && settings_jobs
                                    .send(PresenterSettingsJob::RememberDirectory {
                                        category,
                                        directory: download_dir,
                                    })
                                    .is_err()
                            {
                                let _ = weak.upgrade_in_event_loop(|item| {
                                    item.invoke_open_workbench(true, "".into());
                                    item.invoke_notice(tr!("下载已提交，但无法保存分类目录", "Download submitted. Could not save the category folder.").into());
                                });
                            }
                            Ok(())
                        })();
                        // Core 的终态事件按 ID 移除队列项。处理较晚的失败时不能改到下一个确认窗。
                        if let Err((text, actions)) = result {
                            let _ = weak.upgrade_in_event_loop(move |item| {
                                let current = active_handoff.lock().ok().is_some_and(|id| {
                                    id.as_deref() == Some(offer.handoff_id.as_str())
                                });
                                if current
                                    && pending.lock().ok().is_some_and(|items| {
                                        items.front().is_some_and(|entry| {
                                            entry.handoff_id == offer.handoff_id
                                        })
                                    })
                                {
                                    if let Some(renamed) = renamed_filename {
                                        item.set_filename(renamed.into());
                                        sync_confirm_save_preview(&item);
                                        item.set_duplicate_text("".into());
                                        item.set_duplicate_task_id("".into());
                                    }
                                    item.set_busy(false);
                                    item.set_busy_action("".into());
                                    set_confirm_issue(&item, &text, actions);
                                }
                            });
                        }
                    });
                }
                "reject" => {
                    let Some(item) = window.upgrade() else { return };
                    if item.get_busy() {
                        return;
                    }
                    let Some(offer) = pending.lock().ok().and_then(|items| items.front().cloned())
                    else {
                        return;
                    };
                    let suppress_site_kind = item.get_suppress_site_kind();
                    item.set_rejecting(true);
                    item.set_busy_action("reject".into());
                    item.set_busy(true);
                    clear_confirm_issue(&item);
                    let weak = item.as_weak();
                    let active_handoff = Arc::clone(&active_handoff);
                    thread::spawn(move || {
                        let handoff_id = offer.handoff_id;
                        let result = CoreIpcClient::connect().and_then(|mut client| {
                            client
                                .command(CoreCommand::RejectHandoff {
                                    handoff_id: handoff_id.clone(),
                                    suppress_site_kind,
                                })
                                .and_then(core_feedback::command_result)
                        });
                        if let Err(error) = result {
                            let _ =
                                weak.upgrade_in_event_loop(move |item| {
                                    if active_handoff.lock().ok().is_some_and(|id| {
                                        id.as_deref() == Some(handoff_id.as_str())
                                    }) {
                                        item.set_busy(false);
                                        item.set_busy_action("".into());
                                        set_confirm_issue(
                                            &item,
                                            &tr_format!("取消未送达主程序：{error}", "Could not send cancellation to the app: {error}"),
                                            [(tr!("重试取消", "Retry cancel"), "reject"), ("", "")],
                                        );
                                    }
                                });
                        }
                    });
                }
                "browse" => {
                    let Some(item) = window.upgrade() else {
                        return;
                    };
                    let Some(handoff_id) = active_handoff.lock().ok().and_then(|id| id.clone())
                    else {
                        return;
                    };
                    let picked = file_dialogs::folder(
                        native_window::hwnd(item.window()),
                        item.get_download_dir().as_str(),
                    );
                    // The modal picker pumps events, including resolution of the displayed offer.
                    if !active_handoff
                        .lock()
                        .ok()
                        .is_some_and(|id| id.as_ref() == Some(&handoff_id))
                    {
                        return;
                    }
                    match picked {
                        Ok(Some(path)) => {
                            offer_state
                                .confirm_dir_overridden
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                            item.set_download_dir(path.clone().into());
                            if let Ok(mut settings) = presenter_settings.lock() {
                                settings.record_recent_dir(&path);
                                sync_confirm_selectors(&item, &settings, &path, None);
                            }
                            refresh_confirm_target(&item, &offer_state);
                        }
                        Ok(None) => {}
                        Err(error) => set_confirm_issue(&item, &error, [("", ""), ("", "")]),
                    }
                    return;
                }
                "recent_dir" | "dir_edited" | "default_dir" => {
                    if let Some(item) = window.upgrade() {
                        offer_state
                            .confirm_dir_overridden
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                        if command == "dir_edited" {
                            sync_recent_dir_index(&item, &item.get_download_dir());
                        } else if command == "default_dir" {
                            if let Ok(settings) = presenter_settings.lock() {
                                let dir = if settings.download_dir.trim().is_empty()
                                    || normalized_dir_key(&settings.download_dir)
                                        == normalized_dir_key(&item.get_download_dir())
                                {
                                    wanguan_client::default_v7_download_dir()
                                        .to_string_lossy()
                                        .into_owned()
                                } else {
                                    settings.download_dir.clone()
                                };
                                item.set_download_dir(dir.clone().into());
                                sync_confirm_selectors(&item, &settings, &dir, None);
                            }
                        }
                        refresh_confirm_target(&item, &offer_state);
                    }
                    return;
                }
                "more" => {
                    if let Some(item) = window.upgrade() {
                        toggle_confirm_details(&item);
                    }
                    return;
                }
                "filename_edited" | "fix_name" | "shorten" => {
                    let Some(item) = window.upgrade() else {
                        return;
                    };
                    if command == "fix_name" {
                        item.set_filename(target_check::fix_name(&item.get_filename()).into());
                    } else if command == "shorten" {
                        let Some(short) = target_check::shorten_to_fit(
                            &item.get_download_dir(),
                            &item.get_filename(),
                        ) else {
                            set_confirm_issue(
                                &item,
                                tr!("目录太长，无法保留文件类型。请选择较短的保存位置。", "The path is too long to keep the file extension. Choose a shorter folder path."),
                                [(tr!("选择其他位置", "Choose folder"), "browse"), ("", "")],
                            );
                            return;
                        };
                        item.set_filename(short.into());
                    }
                    let Some(offer) = pending.lock().ok().and_then(|items| items.front().cloned())
                    else {
                        return;
                    };
                    if let Ok(settings) = presenter_settings.lock() {
                        sync_confirm_filename_category(
                            &item,
                            &settings,
                            &offer,
                            offer_state
                                .confirm_dir_overridden
                                .load(std::sync::atomic::Ordering::Relaxed),
                        );
                    }
                    refresh_confirm_target(&item, &offer_state);
                    return;
                }
                "open_existing" => {
                    if let Some(item) = window.upgrade() {
                        item.invoke_open_workbench(true, "".into());
                        let dup_id = item.get_duplicate_task_id().to_string();
                        if !dup_id.is_empty() {
                            let current = workbench.borrow().clone();
                            if let Some(wb) = current.as_ref() {
                                wb.window
                                    .invoke_action(format!("focus_task:{dup_id}").into());
                            }
                        }
                    }
                    return;
                }
                "open_editor" => {
                    let Some(item) = window.upgrade() else {
                        return;
                    };
                    if item.get_busy() {
                        return;
                    }
                    if workbench
                        .borrow()
                        .as_ref()
                        .is_some_and(|wb| wb.activate_existing_editor())
                    {
                        item.invoke_notice(tr!("已有下载正在编辑，请先完成或关闭后再编辑此任务", "Finish or close the other download editor before editing this task.").into());
                        return;
                    }
                    let Some(taken) = take_offer_for_workbench_editor(
                        &item,
                        &pending,
                        &active_handoff,
                        &presenter_settings,
                    ) else {
                        return;
                    };
                    match taken {
                        Some((offer, filename, download_dir, queue_id, remember_category)) => {
                            item.invoke_open_workbench(true, "".into());
                            let current = workbench.borrow().clone();
                            let opened_in_workbench = if let Some(wb) = current.as_ref() {
                                wb.open_editor_from_offer(
                                    &offer,
                                    &filename,
                                    &download_dir,
                                    &queue_id,
                                    remember_category,
                                    item.get_transfer(),
                                )
                            } else {
                                false
                            };
                            if !offer.handoff_id.is_empty() {
                                let handoff_id = offer.handoff_id;
                                let presenter = if opened_in_workbench {
                                    format!("workbench:{}", presenter_id())
                                } else {
                                    presenter_id().into()
                                };
                                let _ = offer_state.offer_worker.send(
                                    OfferPresentJob::TransferToWorkbench {
                                        handoff_id,
                                        ok: opened_in_workbench,
                                        presenter_id: presenter,
                                    },
                                );
                            }
                            show_next_offer(&window, &offer_state);
                        }
                        None => {
                            item.invoke_open_workbench(true, "".into());
                        }
                    }
                    return;
                }
                "sync_height" => {
                    if let Some(item) = window.upgrade() {
                        sync_confirm_window_height(&item);
                    }
                    return;
                }
                _ if command.starts_with("category:") => {
                    let category = command.trim_start_matches("category:");
                    if let (Some(item), Ok(settings)) =
                        (window.upgrade(), presenter_settings.lock())
                    {
                        if item.get_category().as_str() == category {
                            return;
                        }
                        offer_state
                            .confirm_dir_overridden
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                        item.set_category_overridden(true);
                        item.set_category(category.into());
                        let dir = settings.directory_for(category);
                        item.set_download_dir(dir.clone().into());
                        sync_confirm_selectors(&item, &settings, &dir, None);
                        // 判重时会重新读取设置，先释放分类目录的锁。
                        drop(settings);
                        refresh_confirm_target(&item, &offer_state);
                    }
                    return;
                }
                _ => return,
            }
            show_next_offer(&window, &offer_state);
        }
    });
    confirm.window().on_close_requested({
        let weak = confirm.as_weak();
        move || {
            if let Some(item) = weak.upgrade() {
                if !item.get_busy() {
                    item.invoke_command("reject".into());
                }
            }
            slint::CloseRequestResponse::KeepWindowShown
        }
    });
}
