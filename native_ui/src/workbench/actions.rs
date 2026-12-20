//! Actions.

use super::*;

impl Workbench {
    pub(super) fn action(self: &Rc<Self>, action: &str) {
        match action {
            "paste" => self.paste(),
            "toggle_speed_limit" => {
                let current_enabled = self.window.get_speed_limit_enabled();
                let current_kib = self.window.get_speed_limit_kib().max(0) as u64;
                let (next_enabled, effective_kib, values) =
                    crate::presenter::toggle_hud_speed_limit(current_enabled, current_kib);
                let request_id = self.id();
                if self.request(CorePipeRequest::StoreSettings { request_id, values }) {
                    let (first_id, base_enabled, base_kib) = self
                        .speed_limit_toggle
                        .borrow()
                        .map(|(first, _, enabled, kib)| (first, enabled, kib))
                        .unwrap_or((request_id, current_enabled, current_kib));
                    *self.speed_limit_toggle.borrow_mut() =
                        Some((first_id, request_id, base_enabled, base_kib));
                    self.sync_speed_limit_pill(next_enabled, effective_kib);
                }
            }
            "inspector_open_folder" => {
                // 检视抽屉只展示一项，不能回退到多选中的其他可打开任务。
                let state = self.state.borrow();
                if let Some(task) = selected_task_for(&state, "details")
                    .filter(|task| task_action_allowed(task, "open_folder"))
                {
                    self.send(CoreCommand::OpenCompleted {
                        task_id: task.task_id.clone(),
                        folder: true,
                    });
                }
            }
            "task:copy_url" => {
                let state = self.state.borrow();
                let selected = state.selected_tasks();
                let urls: Vec<_> = selected
                    .iter()
                    .filter(|task| task_action_allowed(task, "copy_url"))
                    .map(|task| task.url.trim())
                    .collect();
                if urls.is_empty() {
                    self.show_notice(
                        "warning",
                        tr!(
                            "所选任务没有可复制的下载链接",
                            "No download links to copy from the selected tasks."
                        ),
                    );
                    return;
                }
                let joined = urls.join("\n");
                let skipped = selected.len() - urls.len();
                match file_dialogs::write_clipboard_text(&joined) {
                    Ok(()) => self.show_notice(
                        "success",
                        if skipped > 0 {
                            tr_format!(
                                "已复制 {} 条链接，已跳过 {skipped} 项",
                                "Links copied: {}. Skipped: {skipped}.",
                                urls.len()
                            )
                        } else if urls.len() == 1 {
                            tr!("已复制下载链接", "Download link copied").into()
                        } else {
                            tr_format!(
                                "已复制 {} 条下载链接",
                                "Copied {} download links",
                                urls.len()
                            )
                        },
                    ),
                    Err(error) => self.show_notice("error", error),
                }
            }
            "task:refresh_browser" => {
                let target = {
                    let state = self.state.borrow();
                    selected_task_for(&state, "refresh_browser")
                        .map(|task| (task.task_id.clone(), task.source_page_url.trim().to_owned()))
                };
                let Some((task_id, source_page_url)) = target else {
                    self.show_notice(
                        "warning",
                        tr!(
                            "请选择失败或已暂停的 HTTP/HLS/DASH 任务",
                            "Select a failed or paused HTTP, HLS, or DASH download."
                        ),
                    );
                    return;
                };
                let request_id = self.id();
                if self.request(CorePipeRequest::Command {
                    request_id,
                    command: CoreCommand::ArmTaskRefresh {
                        task_id: task_id.clone(),
                    },
                }) {
                    *self.browser_refresh.borrow_mut() =
                        Some((request_id, task_id, source_page_url));
                }
            }
            "task:copy_file" => {
                let task_ids = task_action_ids(&self.state.borrow(), "copy_file");
                if task_ids.is_empty() {
                    self.show_notice(
                        "warning",
                        tr!("请选择已下载的文件", "Select a downloaded file."),
                    );
                } else {
                    self.send(CoreCommand::CopyTaskFiles { task_ids });
                }
            }
            "sort:queue" => {
                self.state.borrow_mut().sort = "queue:asc".into();
                self.state.borrow_mut().rebuild();
                self.render();
                self.send(CoreCommand::SetSetting {
                    key: "task_sort".into(),
                    value: "queue:asc".into(),
                });
            }
            // task:* 来自任务行（只对选中任务）；tool:* 来自工具菜单（没选中媒体任务时也打开窗口）。
            "task:cast" | "tool:cast" | "task:push_tvbox" | "tool:tvbox" => {
                let tvbox = matches!(action, "task:push_tvbox" | "tool:tvbox");
                let task = selected_task_for(
                    &self.state.borrow(),
                    if tvbox { "push_tvbox" } else { "cast" },
                )
                .map(|task| {
                    (
                        task.task_id.clone(),
                        crate::task_display_name(task).to_owned(),
                    )
                });
                if task.is_none() && action.starts_with("task:") {
                    return;
                }
                if let Some(cast) = self.cast.borrow().as_ref() {
                    cast.show(
                        if tvbox { "tvbox" } else { "cast" },
                        task.as_ref()
                            .map(|(id, title)| (id.as_str(), title.as_str())),
                    );
                }
            }
            "delete" | "delete_files" => {
                let files = action == "delete_files";
                let action = if files { "delete_files" } else { "delete" };
                let ids: Vec<_> = {
                    let state = self.state.borrow();
                    state
                        .visible
                        .iter()
                        .filter(|id| {
                            state.selected.contains(*id)
                                && task_action_allowed(&state.tasks[*id], action)
                        })
                        .cloned()
                        .collect()
                };
                if ids.is_empty() {
                    self.show_notice(
                        "warning",
                        tr!("请选择可删除的任务", "Select a task you can delete."),
                    );
                    return;
                }
                let message = tr_format!(
                    "将处理 {} 个任务。\n{}",
                    "Selected tasks: {}\n{}",
                    ids.len(),
                    if files {
                        tr!("将删除任务记录、过程文件和下载成品。成品已更改或无法确认归属时，将保留文件和任务记录。", "This deletes task records, temporary files and downloads. If a file has changed or cannot be linked to its task, both the file and record will be kept.")
                    } else {
                        tr!("只移除任务和过程文件，已完成文件会保留。", "Only task records and temporary files will be removed. Completed files will be kept.")
                    }
                );
                if let Some(system) = self.system.borrow().as_ref() {
                    let weak = Rc::downgrade(self);
                    let command_action = action.to_owned();
                    let label = if files {
                        tr!("删除任务和文件", "Delete tasks and files")
                    } else {
                        tr!("删除任务", "Delete tasks")
                    };
                    system.confirm(
                        if files { "delete_files" } else { "delete" },
                        label,
                        message,
                        label,
                        true,
                        Box::new(move || {
                            if let Some(this) = weak.upgrade() {
                                this.job(WorkbenchJob::Batch(
                                    this.id(),
                                    ids.into_iter()
                                        .map(|task_id| CoreCommand::TaskAction {
                                            task_id,
                                            action: command_action.clone(),
                                        })
                                        .collect(),
                                ));
                            }
                        }),
                    );
                }
            }
            "task:play" => {
                let task_id = selected_task_for(&self.state.borrow(), "play")
                    .map(|task| task.task_id.clone());
                if let Some(task_id) = task_id {
                    self.send(CoreCommand::PlayTask { task_id });
                }
            }
            action if action.starts_with("task:") => {
                let action = &action[5..];
                let ids = task_action_ids(&self.state.borrow(), action);
                if !ids.is_empty() {
                    let commands = ids
                        .into_iter()
                        .map(|task_id| CoreCommand::TaskAction {
                            task_id,
                            action: action.into(),
                        })
                        .collect();
                    self.job(WorkbenchJob::Batch(self.id(), commands));
                }
            }
            "theme" | "theme:light" | "theme:dark" => {
                let mode = action
                    .strip_prefix("theme:")
                    .map(crate::theme::ThemeMode::from_values)
                    .unwrap_or_else(|| {
                        crate::theme::ThemeMode::from_response(
                            self.settings_response.borrow().as_ref(),
                        )
                        .next()
                    });
                self.send(CoreCommand::SetSetting {
                    key: "theme_mode".into(),
                    value: mode.code().into(),
                });
            }
            // start/pause/cancel 只作用于选中任务（批量条、右键、空格）；*_all 来自「⋯」菜单，作用于全部任务。
            "start" | "pause" | "cancel" | "start_all" | "pause_all" => {
                let state = self.state.borrow();
                let (targets, action) = match action.strip_suffix("_all") {
                    Some(action) => (state.all_tasks(), action),
                    None => (state.selected_tasks(), action),
                };
                let mut commands = Vec::new();
                for task in targets {
                    let actions = &task.available_actions;
                    let target = match action {
                        "pause" => "pause",
                        "cancel" => "cancel",
                        _ => match task_start_action(task) {
                            Some(action) => action,
                            None => continue,
                        },
                    };
                    if actions.iter().any(|action| action == target) {
                        commands.push(CoreCommand::TaskAction {
                            task_id: task.task_id.clone(),
                            action: target.into(),
                        });
                    }
                }
                drop(state);
                if !commands.is_empty() {
                    self.job(WorkbenchJob::Batch(self.id(), commands));
                }
            }
            "clear_completed" => {
                let ids: HashSet<_> = self.state.borrow().visible_completed().cloned().collect();
                if ids.is_empty() {
                    return;
                }
                if let Some(system) = self.system.borrow().as_ref() {
                    let weak = Rc::downgrade(self);
                    system.confirm(
                        "clear_completed",
                        tr!("清除已完成记录？", "Clear completed tasks?"),
                        tr_format!("将移除当前列表的 {} 条已完成记录和对应的过程文件，保留下载成品。\n筛选之外的任务不受影响。", "Completed tasks to remove from this list: {}. Their temporary files will be deleted. Downloaded files will be kept.\nTasks outside the current filter are unaffected.", ids.len()),
                        tr!("清除记录", "Clear records"),
                        true,
                        Box::new(move || {
                            if let Some(this) = weak.upgrade() {
                                // The filter or task status may change while confirmation is open.
                                let task_ids: Vec<_> = this.state.borrow().visible_completed()
                                    .filter(|id| ids.contains(*id)).cloned().collect();
                                if !task_ids.is_empty() {
                                    this.send(CoreCommand::ClearCompletedTasks { task_ids });
                                }
                            }
                        }),
                    );
                }
            }
            "new" => self.open_editor("new"),
            "new:batch" => self.open_editor("batch"),
            "new:curl" => self.open_editor("curl"),
            "queues" => self.open_queues(),
            "details" => self.open_details(),
            "system:updates" => {
                if let Some(system) = self.system.borrow().as_ref() {
                    system.show_and_check_updates();
                }
            }
            "system:browser" | "system:notices" | "system:about" => {
                if let Some(system) = self.system.borrow().as_ref() {
                    system.show(&action["system:".len()..]);
                }
            }
            "power:cancel" => {
                self.window.set_power_action_pending(false);
                self.send(CoreCommand::CancelPowerAction);
            }
            "reset_filter" => {
                let mut state = self.state.borrow_mut();
                state.filter = "all".into();
                state.query.clear();
                state.rebuild();
                drop(state);
                self.window.set_query("".into());
                if self.window.get_notice_show_all() {
                    self.clear_notice();
                }
                self.render();
            }
            action if action.starts_with("focus_task:") => {
                let target_id = &action[11..];
                let needs_reset = {
                    let state = self.state.borrow();
                    if !state.tasks.contains_key(target_id) {
                        self.show_notice(
                            "warning",
                            tr!(
                                "找不到该任务，请刷新列表",
                                "Task not found. Refresh the list."
                            ),
                        );
                        return;
                    }
                    !state.is_visible(target_id)
                };
                if needs_reset {
                    self.action("reset_filter");
                }
                self.state.borrow_mut().select(target_id, false, false);
                self.render_selection();
                let _ = self.show();
                self.open_details();
            }
            "settings" | "tool:web" => {
                let group = if action == "tool:web" {
                    SettingsGroup::Web
                } else {
                    SettingsGroup::General
                };
                let request_id = self.id();
                if self.request(CorePipeRequest::LoadSettings { request_id }) {
                    self.settings_open.set(Some((request_id, group)));
                } else {
                    self.settings_open.set(None);
                }
            }
            "refresh" => {
                self.job(WorkbenchJob::Snapshot(self.id()));
            }
            "import" => {
                match file_dialogs::files(
                    native_window::hwnd(self.window.window()),
                    file_dialogs::FileDialog::ImportTasks,
                ) {
                    Ok(paths) if !paths.is_empty() => self.send(CoreCommand::ImportPaths { paths }),
                    Err(error) => self.show_notice("error", error),
                    _ => {}
                }
            }
            "export" => {
                let task_ids = {
                    let state = self.state.borrow();
                    if state.tasks.is_empty() {
                        self.show_notice("info", tr!("没有可导出的任务", "No tasks to export"));
                        return;
                    }
                    state.selected.iter().cloned().collect()
                };
                match file_dialogs::files(
                    native_window::hwnd(self.window.window()),
                    file_dialogs::FileDialog::ExportTasks,
                ) {
                    Ok(paths) if !paths.is_empty() => {
                        let id = self.id();
                        let path = PathBuf::from(&paths[0]);
                        let format = path
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .unwrap_or_default()
                            .to_owned();
                        if self.request(CorePipeRequest::Command {
                            request_id: id,
                            command: CoreCommand::ExportTasks { task_ids, format },
                        }) {
                            self.exports.borrow_mut().insert(id, path);
                        }
                    }
                    Err(error) => self.show_notice("error", error),
                    _ => {}
                }
            }
            // Every Slint action id is wired above (`wiring_tests.rs` checks the list).
            other => wanguan_client::record_runtime_log(
                "ui_unknown_action",
                serde_json::json!({ "window": "workbench", "action": other }),
            ),
        }
    }

    pub(super) fn browser_refresh_ready(self: &Rc<Self>, task_id: String, source_page_url: String) {
        if !source_page_url.is_empty() && file_dialogs::is_safe_web_url(&source_page_url) {
            match file_dialogs::open(&source_page_url) {
                Ok(()) => self.show_notice(
                    "info",
                    tr!("已在浏览器打开来源页面，请重新点击下载链接以自动刷新地址并续传", "Source page opened in your browser. Click the download link again to refresh the URL and resume."),
                ),
                Err(error) => {
                    self.show_notice(
                        "warning",
                        tr_format!("已开启刷新监听，但未能打开来源页面（{error}），可在详情中手动更新地址", "Listening for a new URL. Could not open the source page ({error}). You can update the URL in Details."
                        ),
                    );
                    self.open_task_details(task_id);
                }
            }
        } else {
            self.open_task_details(task_id);
            self.show_notice(
                "info",
                tr!("已开启浏览器刷新监听；未记录来源页面，可在详情中手动更新下载地址", "Listening for a new URL. No source page was saved. You can update the URL in Details."),
            );
        }
    }

    pub(super) fn paste(self: &Rc<Self>) {
        use wanguan_client::file_transfer::{read_clipboard, ClipboardContent};
        match read_clipboard() {
            Ok(ClipboardContent::Files(paths)) if !paths.is_empty() => {
                self.send(CoreCommand::ImportPaths { paths })
            }
            Ok(ClipboardContent::Text(text)) if !text.trim().is_empty() => {
                let action = if matches!(text.split_whitespace().next(), Some("curl" | "curl.exe"))
                {
                    "curl"
                } else if text.lines().filter(|line| !line.trim().is_empty()).count() > 1 {
                    "batch"
                } else {
                    "new"
                };
                if let Some(editor) = self.open_editor_with_prefill(action, false) {
                    editor.set_url(text.trim().into());
                    update_batch_preview(&editor);
                }
            }
            Ok(_) => self.show_notice(
                "info",
                tr!(
                    "剪贴板中没有链接或可导入的文件",
                    "No links or importable files on the clipboard"
                ),
            ),
            Err(error) => self.show_notice("error", error),
        }
    }
}
