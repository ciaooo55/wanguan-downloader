//! Responses.

use super::*;

fn parse_batch_item_index(message: &str) -> Option<usize> {
    // A batch may finish after the user switches languages.
    let (digits, _) = message
        .strip_prefix("第 ")
        .and_then(|s| s.split_once(" 项"))
        .or_else(|| {
            message
                .strip_prefix("Item ")
                .and_then(|s| s.split_once(": "))
        })?;
    if !digits.bytes().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok().filter(|&n| n >= 1)
}

fn retain_uncreated_batch_urls(
    editor: &TaskEditorWindow,
    submitted: &SubmittedBatch,
    events: &[EventEnvelope],
    created: usize,
) {
    if created == 0
        || submitted.urls.len() <= 1
        || editor.get_mode().as_str() != "batch"
        || editor.get_url().as_str() != submitted.raw_url
    {
        return;
    }
    let total = submitted.urls.len();
    let mut keep = vec![false; total];
    for envelope in events {
        match &envelope.event {
            CoreEvent::Error { code, message } if code == "ui_connection" => {
                if let Some(start) = parse_batch_item_index(message) {
                    for slot in keep.iter_mut().skip(start.saturating_sub(1)) {
                        *slot = true;
                    }
                } else {
                    return;
                }
            }
            CoreEvent::Error { message, .. } | CoreEvent::DuplicateOffered { message, .. } => {
                if let Some(item) = parse_batch_item_index(message) {
                    if let Some(slot) = keep.get_mut(item - 1) {
                        *slot = true;
                    }
                } else {
                    return;
                }
            }
            _ => {}
        }
    }
    let kept: Vec<&str> = submitted
        .urls
        .iter()
        .zip(keep.iter())
        .filter_map(|(url, &retain)| retain.then_some(url.as_str()))
        .collect();
    // 仅当未创建项数量与已创建项严格互补时回写，避免误删任何未确认创建的地址。
    if !kept.is_empty() && kept.len() < total && total - kept.len() == created {
        editor.set_url(kept.join("\n").into());
        update_batch_preview(editor);
    }
}

fn show_editor_issues(editor: &TaskEditorWindow, events: &[EventEnvelope], created: usize) {
    let mut failures = Vec::new();
    let mut duplicates = Vec::new();
    for envelope in events {
        match &envelope.event {
            CoreEvent::Error { code, message } if code == "ui_connection" => {
                // A missing receipt makes retrying the entire batch unsafe.
                editor.set_result_tone("error".into());
                editor.set_result(if created > 0 {
                    tr_format!(
                        "已新增 {created} 项。{message}。请先核对任务列表再重试",
                        "Added: {created}. {message}. Check your task list before retrying."
                    )
                    .into()
                } else {
                    message.clone().into()
                });
                return;
            }
            CoreEvent::Error { message, .. } => failures.push(message.as_str()),
            CoreEvent::DuplicateOffered { message, .. } => duplicates.push(message.as_str()),
            _ => {}
        }
    }
    if failures.is_empty() && duplicates.is_empty() {
        return;
    }
    editor.set_result_tone(
        if failures.is_empty() {
            "warning"
        } else {
            "error"
        }
        .into(),
    );
    if editor.get_mode() == "batch" {
        let summary = tr_format!(
            "新增 {created} 项，失败 {} 项，已有 {} 项",
            "Added: {created}. Failed: {}. Duplicates: {}",
            failures.len(),
            duplicates.len()
        );
        let details = failures
            .into_iter()
            .chain(duplicates)
            .take(3)
            .collect::<Vec<_>>();
        editor.set_result(
            tr_format!(
                "{summary}。{}",
                "{summary}. {}",
                details.join(tr!("；", "; "))
            )
            .into(),
        );
    } else if let Some(message) = failures.first() {
        editor.set_result((*message).into());
        if editor.window().is_visible() {
            editor.set_advanced_expanded(true);
        }
    } else {
        editor.set_result(
            tr_format!(
                "{}。如需再次添加，请勾选“允许重复下载”",
                "{}. To add it again, select “Allow duplicates”.",
                duplicates[0]
            )
            .into(),
        );
    }
}

impl Workbench {
    fn finish_editor_submission(
        &self,
        id: u64,
        accepted: bool,
        events: &[EventEnvelope],
    ) -> Option<SubmittedBatch> {
        let submitted = self.editor_submissions.borrow_mut().remove(&id)?;
        if !accepted {
            if let Some(handoff_id) = submitted.abandoned_handoff {
                self.send(CoreCommand::RejectHandoff {
                    handoff_id,
                    suppress_site_kind: false,
                });
            }
            return submitted.batch;
        }

        // 交接事件可能先于命令回执到达，只记住这次提交的目录。
        let (category, directory) = submitted.remember_dir?;
        if events.iter().any(|event| {
            matches!(
                event.event,
                CoreEvent::TaskCreated { .. }
                    | CoreEvent::HandoffResolved {
                        task_id: Some(_),
                        ..
                    }
            )
        }) {
            let job = crate::PresenterSettingsJob::RememberDirectory {
                category,
                directory,
            };
            if !self
                .editor_settings
                .borrow()
                .as_ref()
                .is_some_and(|tx| tx.send(job).is_ok())
            {
                self.show_notice(
                    "warning",
                    tr!(
                        "下载已提交，但无法保存分类目录",
                        "Download submitted. Could not save category folders."
                    ),
                );
            }
        }
        None
    }

    pub(super) fn response(self: &Rc<Self>, response: CorePipeResponse) {
        if let Some(id) = response.request_id() {
            self.outstanding.borrow_mut().remove(&id);
            let pending = self
                .browser_refresh
                .borrow_mut()
                .take_if(|(request, _, _)| *request == id);
            if let Some((_, task_id, url)) = pending {
                if matches!(&response, CorePipeResponse::Events { events, .. }
                    if !events.iter().any(|event| matches!(event.event, CoreEvent::Error { .. })))
                {
                    self.browser_refresh_ready(task_id, url);
                }
            }
        }
        let mut sub_handled = false;
        if let Some(media) = self.media.borrow().as_ref() {
            sub_handled |= media.response(&response);
        }
        if let Some(system) = self.system.borrow().as_ref() {
            sub_handled |= system.response(&response);
        }
        if let Some(service) = self.service_settings.borrow().as_ref() {
            sub_handled |= service.response(&response);
        }
        if let Some(cast) = self.cast.borrow().as_ref() {
            sub_handled |= cast.response(&response);
        }
        match response {
            CorePipeResponse::Events { request_id, events } => {
                let has_connection_error = events.iter().any(|envelope| {
                    matches!(
                        &envelope.event,
                        CoreEvent::Error { code, .. } if code == "ui_connection"
                    )
                });
                self.set_engine_online(!has_connection_error);
                for event in &events {
                    self.apply(event);
                }
                let accepted_handoff = events.iter().any(|event| {
                    matches!(
                        event.event,
                        CoreEvent::TaskCreated { .. }
                            | CoreEvent::TaskUpdated { .. }
                            | CoreEvent::HandoffResolved { .. }
                    )
                }) && !events.iter().any(|event| {
                    matches!(
                        event.event,
                        CoreEvent::Error { .. } | CoreEvent::DuplicateOffered { .. }
                    )
                });
                let submitted_batch =
                    self.finish_editor_submission(request_id, accepted_handoff, &events);
                if request_id == self.editor_id.get() {
                    if let Some(editor) = self.editor.borrow().as_ref() {
                        editor.set_busy(false);
                        let mut created = 0;
                        let mut hidden = 0;
                        for event in &events {
                            match &event.event {
                                CoreEvent::ProbeResult {
                                    resource_kind,
                                    label,
                                    variants,
                                    ..
                                } => {
                                    editor.set_result_tone("info".into());
                                    editor.set_result(label.clone().into());
                                    if !editor.get_manual_kind() {
                                        editor.set_kind(kind_label(*resource_kind).into());
                                    }
                                    let compatible = editor_kind(editor.get_kind().as_str())
                                        == Some(*resource_kind);
                                    self.set_probed_variants(
                                        editor,
                                        if compatible { variants } else { &[] },
                                    );
                                }
                                CoreEvent::TaskCreated { snapshot } => {
                                    created += 1;
                                    let state = self.state.borrow();
                                    if state.tasks.contains_key(&snapshot.task_id)
                                        && !state.is_visible(&snapshot.task_id)
                                    {
                                        hidden += 1;
                                    }
                                }
                                _ => {}
                            }
                        }
                        if accepted_handoff {
                            self.editor_handoff.borrow_mut().take();
                            self.editor_remember_category.borrow_mut().take();
                            super::editor::hide_task_editor(editor);
                            if hidden > 0 {
                                self.show_notice(
                                    "success",
                                    tr_format!(
                                        "已新增 {created} 项，当前筛选隐藏了 {hidden} 项",
                                        "Added: {created}. Hidden by this filter: {hidden}."
                                    ),
                                );
                                self.window.set_notice_show_all(true);
                            } else if created > 1 {
                                self.show_notice(
                                    "success",
                                    tr_format!(
                                        "已新增 {created} 个下载任务",
                                        "Downloads added: {created}"
                                    ),
                                );
                            }
                        } else {
                            if let Some(submitted) = submitted_batch.as_ref() {
                                retain_uncreated_batch_urls(editor, submitted, &events, created);
                            }
                            show_editor_issues(editor, &events, created);
                        }
                    }
                }
                if let Some(path) = self.exports.borrow_mut().remove(&request_id) {
                    if let Some(data) = events.iter().find_map(|event| {
                        if let CoreEvent::TaskExport { data, .. } = &event.event {
                            Some(data)
                        } else {
                            None
                        }
                    }) {
                        match file_dialogs::write_export(&path, data) {
                            Ok(()) => self.show_notice(
                                "success",
                                tr_format!("已导出：{}", "Exported to {}", path.display()),
                            ),
                            Err(error) => self.show_notice(
                                "error",
                                tr_format!("导出失败：{error}", "Export failed: {error}"),
                            ),
                        }
                    }
                }
                let details_request = self.details_requests.borrow_mut().remove(&request_id);
                let mut details_error: Option<String> = None;
                let mut details_toast: Option<(&'static str, String)> = None;
                let mut log_loaded = false;
                for event in events {
                    match event.event {
                        CoreEvent::TaskLog { task_id, lines } => {
                            if let Some((id, window)) = self.details.borrow().as_ref() {
                                if *id == task_id {
                                    self.details_full_log.set(true);
                                    window.set_logs(lines.join("\n").into());
                                    log_loaded = true;
                                }
                            }
                        }
                        CoreEvent::Error { message, .. } if details_error.is_none() => {
                            details_error = Some(message);
                        }
                        CoreEvent::Toast { level, message } => {
                            details_toast = Some((level.as_str(), message));
                        }
                        _ => {}
                    }
                }
                if let Some(pending) = details_request {
                    if let Some((id, window)) = self.details.borrow().as_ref() {
                        if *id == pending.task_id() {
                            if let Some(error) = details_error {
                                window.set_footer_tone("error".into());
                                window.set_footer_status(error.into());
                            } else {
                                if let DetailsPendingRequest::RefreshUrl {
                                    ref submitted_cookie,
                                    ..
                                } = pending
                                {
                                    if !submitted_cookie.is_empty()
                                        && window.get_cookie().as_str() == submitted_cookie
                                    {
                                        window.set_cookie("".into());
                                    }
                                }
                                if let Some((tone, message)) = details_toast {
                                    window.set_footer_tone(tone.into());
                                    window.set_footer_status(message.into());
                                } else {
                                    let fallback = match pending {
                                        DetailsPendingRequest::GetLogs { .. } if log_loaded => {
                                            Some(tr!("任务日志已刷新", "Task log refreshed"))
                                        }
                                        DetailsPendingRequest::RefreshUrl { .. } => Some(tr!(
                                            "已更新请求信息并尝试续传",
                                            "Request updated. Attempting to resume."
                                        )),
                                        DetailsPendingRequest::SpeedLimit { .. } => {
                                            Some(tr!("任务限速已更新", "Task speed limit updated"))
                                        }
                                        DetailsPendingRequest::SaveProfile { .. } => {
                                            Some(tr!("站点下载规则已保存", "Site rules saved"))
                                        }
                                        _ => None,
                                    };
                                    if let Some(status) = fallback {
                                        window.set_footer_tone("success".into());
                                        window.set_footer_status(status.into());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            response @ CorePipeResponse::Settings { request_id, .. } => {
                self.set_engine_online(true);
                let english = crate::language::english_for(Some(&response));
                let mut refresh_rows = self
                    .settings_response
                    .borrow()
                    .as_ref()
                    .is_none_or(|previous| crate::language::english_for(Some(previous)) != english);
                *self.settings_response.borrow_mut() = Some(response.clone());
                if refresh_rows || crate::language::is_english() != english {
                    crate::language::apply(english);
                    if let Some(system) = self.system.borrow().as_ref() {
                        system.sync_language();
                    }
                    self.render_columns();
                    refresh_rows = true;
                }
                if let CorePipeResponse::Settings {
                    task_sort,
                    reduce_motion,
                    speed_limit_enabled,
                    speed_limit_kib,
                    default_concurrency,
                    ..
                } = &response
                {
                    let concurrency = (*default_concurrency).clamp(1, u32::MAX as u64) as u32;
                    self.default_concurrency.set(concurrency);
                    let speed_toggle_settled = {
                        let mut pending_toggle = self.speed_limit_toggle.borrow_mut();
                        match &mut *pending_toggle {
                            Some((_, latest_id, _, _)) if *latest_id == request_id => {
                                *pending_toggle = None;
                                true
                            }
                            Some((first_id, latest_id, base_enabled, base_kib))
                                if request_id >= *first_id && request_id < *latest_id =>
                            {
                                *base_enabled = *speed_limit_enabled;
                                *base_kib = *speed_limit_kib;
                                false
                            }
                            Some(_) => false,
                            None => true,
                        }
                    };
                    self.apply_appearance(
                        crate::theme::ThemeMode::from_response(Some(&response)).is_dark(),
                        *reduce_motion || wanguan_client::os_reduce_motion(),
                    );
                    if speed_toggle_settled {
                        self.sync_speed_limit_pill(*speed_limit_enabled, *speed_limit_kib);
                    }
                    let mut state = self.state.borrow_mut();
                    let queue_removed = state.filter.strip_prefix("queue:").is_some_and(|id| {
                        !self.queue_profiles().iter().any(|profile| profile.id == id)
                    });
                    if queue_removed {
                        state.filter = "all".into();
                    }
                    let sort_stale = request_id < self.pending_sort_min_id.get();
                    let apply_persisted_sort = if sort_stale {
                        false
                    } else {
                        let external_sort_changed =
                            *self.last_persisted_sort.borrow() != *task_sort;
                        *self.last_persisted_sort.borrow_mut() = task_sort.clone();
                        if state.sort.starts_with("eta:") && !external_sort_changed {
                            false
                        } else {
                            state.sort != *task_sort
                        }
                    };
                    if queue_removed || apply_persisted_sort {
                        if apply_persisted_sort {
                            state.sort.clone_from(task_sort);
                        }
                        state.rebuild();
                        refresh_rows = true;
                    }
                }
                let completed_queue_save = {
                    let mut pending = self.queue_save.borrow_mut();
                    if pending
                        .as_ref()
                        .is_some_and(|save| save.request_id == request_id)
                    {
                        pending.take()
                    } else {
                        None
                    }
                };
                if let Some(save) = completed_queue_save {
                    if let Some(editor) = self.queues.borrow_mut().as_mut() {
                        if let CorePipeResponse::Settings { queue_profiles, .. } = &response {
                            editor.receive_saved_profiles(queue_profiles.clone());
                        }
                        editor.window.set_busy(false);
                        editor.window.set_status_tone("success".into());
                        editor
                            .window
                            .set_status(tr!("队列已保存", "Queues saved").into());
                    }
                    if let Some((task_ids, queue_id)) = save.assignment {
                        self.send(CoreCommand::AssignQueue { task_ids, queue_id });
                    }
                }
                let settings_saved = self.settings_save_id.get() == Some(request_id);
                if settings_saved {
                    self.settings_save_id.set(None);
                    if let Some(editor) = self.settings.borrow_mut().as_mut() {
                        editor.receive_settings(&response, true);
                        editor.window.set_busy(false);
                        editor.window.set_status_tone("success".into());
                        editor
                            .window
                            .set_status(tr!("设置已保存", "Settings saved").into());
                    }
                } else if let Some(editor) = self.settings.borrow_mut().as_mut() {
                    editor.receive_settings(&response, false);
                    sync_settings_edit_status(editor);
                }
                if let Some(editor) = self.editor.borrow().as_ref() {
                    self.sync_editor_queues(editor, None);
                    if let CorePipeResponse::Settings { download_dir, .. } = &response {
                        editor.set_default_dir(download_dir.clone().into());
                    }
                }
                if refresh_rows {
                    self.render();
                } else {
                    self.render_status();
                }
                if let Some((_, group)) =
                    self.settings_open.get().filter(|(id, _)| *id == request_id)
                {
                    self.settings_open.set(None);
                    self.open_settings(&response, group);
                }
                if self.queues_open_id.get() == Some(request_id) {
                    self.queues_open_id.set(None);
                    self.open_queues();
                }
            }
            CorePipeResponse::Snapshot {
                tasks,
                latest_sequence,
                browser_connected,
                ..
            } => {
                self.set_engine_online(true);
                self.set_browser_connected(browser_connected);
                self.merge_snapshot(tasks, latest_sequence);
            }
            CorePipeResponse::Error {
                request_id,
                code,
                message,
            } => {
                if code == "ui_connection" {
                    self.set_engine_online(false);
                }
                if let Some((_, _, rollback_enabled, rollback_kib)) = {
                    let mut pending_toggle = self.speed_limit_toggle.borrow_mut();
                    if pending_toggle
                        .as_ref()
                        .is_some_and(|(_, latest_id, _, _)| Some(*latest_id) == request_id)
                    {
                        pending_toggle.take()
                    } else {
                        None
                    }
                } {
                    self.sync_speed_limit_pill(rollback_enabled, rollback_kib);
                }
                if !sub_handled || code == "ui_connection" {
                    self.show_notice("error", message.clone());
                }
                let details_request = request_id
                    .and_then(|req_id| self.details_requests.borrow_mut().remove(&req_id));
                if let Some(req_id) = request_id {
                    self.finish_editor_submission(req_id, false, &[]);
                    self.exports.borrow_mut().remove(&req_id);
                }
                if request_id == Some(self.editor_id.get()) {
                    if let Some(editor) = self.editor.borrow().as_ref() {
                        editor.set_busy(false);
                        editor.set_result_tone("error".into());
                        editor.set_result(message.clone().into());
                        if editor.window().is_visible() {
                            editor.set_advanced_expanded(true);
                        }
                    }
                }
                if request_id.is_some() && request_id == self.settings_open.get().map(|(id, _)| id)
                {
                    self.settings_open.set(None);
                }
                if request_id.is_some() && request_id == self.queues_open_id.get() {
                    self.queues_open_id.set(None);
                }
                if request_id.is_some() && request_id == self.settings_save_id.get() {
                    self.settings_save_id.set(None);
                    if let Some(settings) = self.settings.borrow().as_ref() {
                        settings.window.set_busy(false);
                        settings.window.set_status_tone("error".into());
                        settings.window.set_status(message.clone().into());
                    }
                }
                if self
                    .queue_save
                    .borrow()
                    .as_ref()
                    .is_some_and(|save| Some(save.request_id) == request_id)
                {
                    self.queue_save.borrow_mut().take();
                    if let Some(editor) = self.queues.borrow().as_ref() {
                        editor.window.set_busy(false);
                        editor.window.set_status_tone("error".into());
                        editor.window.set_status(self.window.get_notice());
                    }
                }
                if let Some(pending) = details_request {
                    if let Some((id, window)) = self.details.borrow().as_ref() {
                        if *id == pending.task_id() && window.window().is_visible() {
                            window.set_footer_tone("error".into());
                            window.set_footer_status(message.into());
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
