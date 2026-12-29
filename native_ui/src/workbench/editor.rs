//! Editor.

use super::*;

pub(super) fn hide_task_editor(editor: &TaskEditorWindow) {
    editor.set_cookie("".into());
    editor.set_transfer(Default::default());
    if editor.get_mode().as_str() == "curl" {
        editor.set_url("".into());
    }
    #[cfg(windows)]
    {
        const DESTROY_ON_HIDE: &str = "SLINT_DESTROY_WINDOW_ON_HIDE";
        if std::env::var_os(DESTROY_ON_HIDE).is_none() {
            // 新建窗口会被重建；先卸载旧 HWND 的 AccessKit，再释放界面根组件。
            std::env::set_var(DESTROY_ON_HIDE, "1");
            let result = editor.hide();
            std::env::remove_var(DESTROY_ON_HIDE);
            let _ = result;
            return;
        }
    }
    let _ = editor.hide();
}

impl Workbench {
    pub(super) fn visible_editor(&self) -> Option<TaskEditorWindow> {
        self.editor
            .borrow()
            .as_ref()
            .filter(|editor| editor.window().is_visible())
            .map(ComponentHandle::clone_strong)
    }

    pub(crate) fn activate_existing_editor(&self) -> bool {
        let Some(editor) = self.visible_editor() else {
            return false;
        };
        if self.window.window().is_visible() && !self.window.window().is_minimized() {
            native_window::activate(editor.window());
        } else {
            let _ = self.show();
        }
        true
    }

    pub(super) fn reject_pending_editor_handoff(&self) {
        self.editor_remember_category.borrow_mut().take();
        if let Some(offer) = self.editor_handoff.borrow_mut().take() {
            if offer.handoff_id.is_empty() {
                return;
            }
            if let Some(entry) = self
                .editor_submissions
                .borrow_mut()
                .get_mut(&self.editor_id.get())
            {
                entry.abandoned_handoff = Some(offer.handoff_id);
            } else {
                self.send(CoreCommand::RejectHandoff {
                    handoff_id: offer.handoff_id,
                    suppress_site_kind: false,
                });
            }
        }
    }

    /// mode：`new`（单条）、`batch`（批量添加）、`curl`（导入 cURL），与 TaskEditorWindow.mode 一致。
    /// 把探测结果分到“清晰度”和“音轨”两个下拉；音轨不占清晰度选项。
    pub(super) fn set_probed_variants(
        &self,
        editor: &TaskEditorWindow,
        variants: &[StreamVariant],
    ) {
        let (audio, video): (Vec<_>, Vec<_>) = variants
            .iter()
            .cloned()
            .partition(|variant| variant.kind == "audio");
        editor.set_variants(ModelRc::new(VecModel::from(
            video
                .iter()
                .map(|variant| variant.label.clone().into())
                .collect::<Vec<slint::SharedString>>(),
        )));
        editor.set_variant_index(0);
        *self.editor_variants.borrow_mut() = video;

        let audio: Vec<_> = audio
            .into_iter()
            .filter(|track| !track.name.trim().is_empty())
            .collect();
        let mut labels: Vec<slint::SharedString> = Vec::new();
        let mut names: Vec<slint::SharedString> = Vec::new();
        if !audio.is_empty() {
            labels.push(tr!("自动选择", "Auto").into());
            names.push("".into());
            for track in &audio {
                labels.push(track.label.clone().into());
                names.push(track.name.trim().into());
            }
            let current = editor.get_preferred_audio();
            let current = current.trim();
            let index = names
                .iter()
                .position(|name| name.eq_ignore_ascii_case(current))
                .unwrap_or_else(|| {
                    // 手输的语言代码（如 en）不在音轨名里，保留为一个选项。
                    labels.push(current.into());
                    names.push(current.into());
                    names.len() - 1
                });
            editor.set_audio_index(index as i32);
        } else {
            editor.set_audio_index(0);
        }
        editor.set_audio_labels(ModelRc::new(VecModel::from(labels)));
        editor.set_audio_names(ModelRc::new(VecModel::from(names)));
    }

    pub(super) fn open_editor(self: &Rc<Self>, mode: &str) {
        self.open_editor_with_prefill(mode, mode == "new");
    }

    pub(super) fn open_editor_with_prefill(
        self: &Rc<Self>,
        mode: &str,
        allow_passive_clipboard: bool,
    ) -> Option<TaskEditorWindow> {
        if self.settings_response.borrow().is_none() {
            self.request(CorePipeRequest::LoadSettings {
                request_id: self.id(),
            });
        }
        if self.activate_existing_editor() {
            return None;
        }
        self.reject_pending_editor_handoff();
        let Ok(editor) = TaskEditorWindow::new() else {
            self.show_notice(
                "error",
                tr!(
                    "无法创建下载编辑窗口",
                    "Could not open the download editor."
                ),
            );
            return None;
        };
        native_window::inherit_appearance(&editor, &self.window);
        editor.set_mode(
            match mode {
                "batch" | "curl" => mode,
                _ => "new",
            }
            .into(),
        );
        if let Some(CorePipeResponse::Settings { download_dir, .. }) =
            self.settings_response.borrow().as_ref()
        {
            editor.set_default_dir(download_dir.clone().into());
        }
        #[cfg(not(test))]
        if allow_passive_clipboard {
            if let Ok(wanguan_client::file_transfer::ClipboardContent::Text(text)) =
                wanguan_client::file_transfer::read_clipboard()
            {
                apply_passive_clipboard_prefill(&editor, &text);
            }
        }
        #[cfg(test)]
        let _ = allow_passive_clipboard;
        self.sync_editor_queues(&editor, None);
        update_batch_preview(&editor);
        let has_advanced = editor.get_has_advanced_values();
        editor.set_advanced_expanded(has_advanced);
        self.editor_id.set(self.id());
        self.editor_variants.borrow_mut().clear();
        let weak = Rc::downgrade(self);
        editor.on_action(move |action| {
            if let Some(this) = weak.upgrade() {
                this.editor_action(action.as_str());
            }
        });
        let weak = Rc::downgrade(self);
        let editor_weak_url = editor.as_weak();
        let previous_url = RefCell::new(editor.get_url().to_string());
        editor.on_url_edited(move |url| {
            let (Some(this), Some(editor)) = (weak.upgrade(), editor_weak_url.upgrade()) else {
                return;
            };
            editor.set_result("".into());
            if editor.get_mode() == "batch" {
                update_batch_preview(&editor);
                return;
            }
            let old_url = previous_url.replace(url.to_string());
            let handoff = this.editor_handoff.borrow();
            let previous = if old_url.is_empty() {
                handoff.as_ref().map_or("", |offer| offer.url.as_str())
            } else {
                old_url.as_str()
            };
            if editor.get_mode() == "new"
                && !previous.is_empty()
                && !same_http_origin(previous, &url)
            {
                let mut options = editor.get_transfer();
                let mut removed = false;
                let safe: Vec<_> = options
                    .headers
                    .lines()
                    .filter(|line| {
                        let private = line.split_once(':').is_some_and(|(name, _)| {
                            wanguan_client::request_validation::sensitive_header_name(name)
                        });
                        removed |= private;
                        !private
                    })
                    .collect();
                if removed || !editor.get_cookie().is_empty() || !editor.get_body_path().is_empty()
                {
                    options.headers = safe.join("\n").into();
                    editor.set_transfer(options);
                    editor.set_cookie("".into());
                    editor.set_body_path("".into());
                    editor.set_result_tone("warning".into());
                    editor
                        .set_result(tr!("下载来源已变更，已清除敏感请求头、Cookie 和请求正文。", "The download source changed. Sensitive headers, cookies and the request body have been cleared.").into());
                }
            }
            if editor.get_suggested_filename() {
                editor.set_filename("".into());
                editor.set_suggested_filename(false);
            }
            if !editor.get_manual_kind() {
                editor.set_kind(EDITOR_KINDS[0].0.into());
            }
            this.set_probed_variants(&editor, &[]);
        });
        let weak = Rc::downgrade(self);
        editor.on_queue_selected(move |index| {
            if let Some(this) = weak.upgrade() {
                let queue_id =
                    crate::queue_editor::queue_id_at(&this.editor_queues.borrow(), index);
                if let Some(editor) = this.editor.borrow().as_ref() {
                    editor.set_queue_id(queue_id.into());
                }
            }
        });
        let weak = Rc::downgrade(self);
        let editor_weak = editor.as_weak();
        editor.window().on_close_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.reject_pending_editor_handoff();
            }
            if let Some(editor) = editor_weak.upgrade() {
                hide_task_editor(&editor);
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        if let Err(error) = editor.show() {
            self.show_notice(
                "error",
                tr_format!(
                    "无法显示下载编辑窗口：{error}",
                    "Could not show the download editor: {error}"
                ),
            );
            return None;
        }
        native_window::prepare_dialog(
            &editor,
            true,
            true,
            native_window::hwnd(self.window.window()),
        );
        editor.invoke_focus_url();
        *self.editor.borrow_mut() = Some(editor.clone_strong());
        Some(editor)
    }

    pub(super) fn editor_action(&self, action: &str) {
        if action == "folder" || action == "body_file" {
            let (owner, current_dir) = {
                let editor = self.editor.borrow();
                let Some(editor) = editor.as_ref() else {
                    return;
                };
                (
                    native_window::hwnd(editor.window()),
                    if editor.get_download_dir().trim().is_empty() {
                        editor.get_default_dir()
                    } else {
                        editor.get_download_dir()
                    },
                )
            };
            if action == "folder" {
                let picked = file_dialogs::folder(owner, current_dir.as_str());
                let editor = self.editor.borrow();
                let Some(editor) = editor.as_ref() else {
                    return;
                };
                match picked {
                    Ok(Some(path)) => editor.set_download_dir(path.into()),
                    Err(error) => {
                        editor.set_result_tone("error".into());
                        editor.set_result(error.into());
                    }
                    _ => {}
                }
            } else {
                let picked = file_dialogs::files(owner, file_dialogs::FileDialog::RequestBody);
                let editor = self.editor.borrow();
                let Some(editor) = editor.as_ref() else {
                    return;
                };
                match picked {
                    Ok(paths) => {
                        if let Some(path) = paths.first() {
                            editor.set_body_path(path.clone().into());
                        }
                    }
                    Err(error) => {
                        editor.set_result_tone("error".into());
                        editor.set_result(error.into());
                    }
                }
            }
            return;
        }
        let editor = self.editor.borrow();
        let Some(editor) = editor.as_ref() else {
            return;
        };
        if editor.get_busy() && matches!(action, "probe" | "create") {
            return;
        }
        match action {
            "close" => {
                self.reject_pending_editor_handoff();
                hide_task_editor(editor);
            }
            "probe" | "create" => {
                let result = editor_spec(
                    editor,
                    &self.editor_variants.borrow(),
                    self.editor_handoff.borrow().as_ref(),
                );
                let spec = match result {
                    Ok(spec) => spec,
                    Err(error) => {
                        if error.advanced {
                            editor.set_advanced_expanded(true);
                        }
                        editor.set_result_tone("warning".into());
                        editor.set_result(error.message.into());
                        return;
                    }
                };
                let request_id = self.editor_id.get();
                let submitted = if action == "probe" {
                    let probe_url = if editor.get_mode().as_str() == "curl" {
                        let Some(extracted) = extract_curl_probe_url(&spec.url) else {
                            editor.set_result_tone("warning".into());
                            editor.set_result(
                                tr!(
                                    "未能从 cURL 命令中识别出有效链接",
                                    "No valid URL found in the cURL command."
                                )
                                .into(),
                            );
                            return;
                        };
                        extracted
                    } else {
                        spec.url.clone()
                    };
                    let probe_spec = TaskSpec {
                        url: probe_url.clone(),
                        ..spec
                    };
                    let request = CorePipeRequest::Command {
                        request_id,
                        command: CoreCommand::ProbeUrl {
                            url: probe_url,
                            spec: Some(probe_spec),
                        },
                    };
                    self.enqueue(
                        &self.editor_commands.borrow(),
                        WorkbenchJob::Request(Box::new(request)),
                    )
                } else {
                    let handoff_id = self
                        .editor_handoff
                        .borrow()
                        .as_ref()
                        .map(|offer| offer.handoff_id.clone())
                        .filter(|id| !id.is_empty());
                    let mode = editor.get_mode().to_string();
                    let mut submission = EditorSubmission::default();
                    let mut commands = Vec::new();
                    if matches!(mode.as_str(), "batch" | "curl") {
                        if let Some(id) = &handoff_id {
                            commands.push(CoreCommand::RejectHandoff {
                                handoff_id: id.clone(),
                                suppress_site_kind: false,
                            });
                        }
                    }
                    match mode.as_str() {
                        "curl" => {
                            commands.push(CoreCommand::ImportCurl {
                                command: editor.get_url().to_string(),
                                options: spec,
                            });
                        }
                        "batch" => {
                            let raw_url = editor.get_url().to_string();
                            let expansion = crate::wildcard::expand_batch(
                                &raw_url,
                                crate::wildcard::MAX_BATCH_URLS,
                            );
                            if expansion.urls.is_empty() {
                                editor.set_result_tone("warning".into());
                                editor.set_result(
                                    tr!("请输入下载地址", "Enter a download URL.").into(),
                                );
                                return;
                            }
                            if expansion.truncated {
                                let (warning, _, _) = expansion.preview_status();
                                editor.set_result_tone("warning".into());
                                editor.set_result(warning.into());
                                return;
                            }
                            let has_private_data = !spec.body_path.is_empty()
                                || spec.headers.keys().any(|name| {
                                    wanguan_client::request_validation::sensitive_header_name(name)
                                });
                            if has_private_data
                                && expansion.urls[1..]
                                    .iter()
                                    .any(|url| !same_http_origin(&expansion.urls[0], url))
                            {
                                editor.set_result_tone("warning".into());
                                editor.set_result(tr!("含凭据或请求正文的任务请按同一协议、主机和端口分批添加，本次未创建任务。", "Group requests with credentials or a request body by protocol, host and port. No tasks were added.").into());
                                return;
                            }
                            submission.batch = Some(SubmittedBatch {
                                raw_url,
                                urls: expansion.urls.clone(),
                            });
                            commands.extend(expansion.urls.into_iter().map(|url| {
                                CoreCommand::CreateTask {
                                    spec: TaskSpec {
                                        url,
                                        ..spec.clone()
                                    },
                                }
                            }));
                        }
                        _ => {
                            if !spec.download_dir.is_empty() {
                                submission.remember_dir =
                                    self.editor_remember_category.borrow().as_ref().map(
                                        |category| (category.clone(), spec.download_dir.clone()),
                                    );
                            }
                            commands.push(if let Some(handoff_id) = handoff_id {
                                CoreCommand::AcceptHandoff {
                                    handoff_id,
                                    filename: spec.filename.clone(),
                                    download_dir: spec.download_dir.clone(),
                                    allow_duplicate: spec.allow_duplicate,
                                    trusted_ui: true,
                                    start_paused: spec.start_paused,
                                    queue_id: spec.queue_id.clone(),
                                    spec_override: Some(Box::new(spec)),
                                }
                            } else {
                                CoreCommand::CreateTask { spec }
                            });
                        }
                    };
                    let ok = self.enqueue(
                        &self.editor_commands.borrow(),
                        WorkbenchJob::Batch(request_id, commands),
                    );
                    if ok {
                        self.editor_submissions
                            .borrow_mut()
                            .insert(request_id, submission);
                        if matches!(mode.as_str(), "curl" | "batch") {
                            self.editor_remember_category.borrow_mut().take();
                            self.editor_handoff.borrow_mut().take();
                        }
                    }
                    ok
                };
                editor.set_busy(submitted);
                if !submitted {
                    editor.set_result_tone("error".into());
                    editor.set_result(self.window.get_notice());
                }
            }
            _ => {}
        }
    }
}

pub(super) fn http_origin(raw: &str) -> Option<(String, String, u16)> {
    let authority = wanguan_client::url_authority::parse_url_authority(raw)?;
    let default_port = match authority.scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let host = authority.bracketed_host();
    Some((
        authority.scheme,
        host,
        authority.port.unwrap_or(default_port),
    ))
}

pub(super) fn same_http_origin(left: &str, right: &str) -> bool {
    match (http_origin(left), http_origin(right)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

impl crate::TransferOptions {
    pub(crate) fn task_options(&self) -> Result<TaskSpec, String> {
        let mut headers = std::collections::BTreeMap::new();
        for line in self.headers.lines().filter(|line| !line.trim().is_empty()) {
            let (name, value) = line.split_once(':').ok_or(tr!(
                "请求头应为 Name: Value",
                "Use Name: Value for request headers."
            ))?;
            if name.trim().is_empty() {
                return Err(tr!("请求头名称不能为空", "Header names cannot be empty.").into());
            }
            headers.insert(name.trim().to_owned(), value.trim().to_owned());
        }
        Ok(TaskSpec {
            headers,
            speed_limit_kib: self.speed_limit.max(0) as u32,
            proxy: self.proxy.trim().into(),
            scheduled_start_at: self.start_at.trim().into(),
            scheduled_stop_at: self.stop_at.trim().into(),
            ..Default::default()
        })
    }
}

pub(super) fn editor_spec(
    editor: &TaskEditorWindow,
    variants: &[StreamVariant],
    handoff: Option<&wanguan_client::ResourceOffer>,
) -> Result<TaskSpec, EditorValidationError> {
    let url = editor.get_url().trim().to_owned();
    if url.is_empty() {
        return Err(EditorValidationError {
            message: tr!("请输入下载地址", "Enter a download URL.").into(),
            advanced: false,
        });
    }
    let kind = editor_kind(editor.get_kind().as_str());
    let force_file = editor.get_manual_kind() && kind == Some(ResourceKind::File);
    let mut transfer =
        editor
            .get_transfer()
            .task_options()
            .map_err(|message| EditorValidationError {
                message,
                advanced: true,
            })?;
    if !editor.get_cookie().trim().is_empty() {
        transfer
            .headers
            .insert("Cookie".into(), editor.get_cookie().trim().to_owned());
    }
    let probed_variant = variants
        .get(editor.get_variant_index().max(0) as usize)
        .filter(|value| value.kind != "handoff");
    let mut spec = TaskSpec {
        url,
        resource_kind: kind.unwrap_or(ResourceKind::File),
        force_file,
        filename: editor.get_filename().trim().into(),
        download_dir: editor.get_download_dir().trim().into(),
        request_method: editor.get_method().into(),
        body_path: editor.get_body_path().trim().into(),
        concurrency: editor.get_concurrency().max(0) as u32,
        checksum: (!editor.get_checksum().trim().is_empty())
            .then(|| editor.get_checksum().trim().into()),
        mirrors: editor
            .get_mirrors()
            .split('|')
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_owned)
            .collect(),
        preferred_bandwidth: probed_variant.map_or(0, |value| value.bandwidth),
        preferred_height: probed_variant.map_or(0, |value| value.height),
        preferred_variant_id: probed_variant
            .map(|value| value.name.trim().to_owned())
            .unwrap_or_default(),
        preferred_audio: editor.get_preferred_audio().into(),
        queue_id: {
            let raw = editor.get_queue_id();
            let queue_id = raw.trim();
            if queue_id.is_empty() {
                wanguan_client::DEFAULT_QUEUE_ID.into()
            } else {
                queue_id.into()
            }
        },
        allow_duplicate: editor.get_allow_duplicate(),
        start_paused: editor.get_start_paused(),
        ..transfer
    };
    if editor.get_mode().as_str() == "new" {
        if let Some(offer) = handoff {
            spec.source_page_url = offer.source_page_url.clone();
            if same_http_origin(&spec.url, &offer.url) {
                spec.credential_ref = offer.credential_ref.clone();
                spec.replay_context_ref = offer.replay_context_ref.clone();
            }
            if spec.url.trim() == offer.url.trim() {
                spec.audio_url = offer.audio_url.clone();
                spec.mime_type = offer.mime_type.clone();
                spec.resource_key = offer.resource_key.clone();
                spec.expected_size = if offer.local_source_path.is_some() {
                    Some(offer.size)
                } else {
                    (offer.audio_url.trim().is_empty() && offer.size > 0).then_some(offer.size)
                };
                match probed_variant {
                    None => {
                        spec.preferred_variant_id = offer.preferred_variant_id.clone();
                        spec.preferred_height = offer.preferred_height;
                        spec.preferred_bandwidth = offer.preferred_bandwidth;
                    }
                    Some(probed) => {
                        if spec.preferred_variant_id.is_empty()
                            && probed.height == offer.preferred_height
                            && probed.bandwidth == offer.preferred_bandwidth
                        {
                            spec.preferred_variant_id = offer.preferred_variant_id.clone();
                        }
                    }
                }
            }
        }
    }
    Ok(spec)
}

#[test]
fn remembered_folder_follows_successful_submission_not_the_current_editor() {
    crate::offscreen::OffscreenPlatform::init_test();
    let wb = Workbench::new(Vec::new(), 1, false, true, true).unwrap();
    let (commands, _requests) = mpsc::sync_channel(16);
    let (jobs, submissions) = mpsc::sync_channel(16);
    let (settings, saved) = mpsc::channel();
    *wb.commands.borrow_mut() = commands;
    *wb.editor_commands.borrow_mut() = jobs;
    *wb.editor_settings.borrow_mut() = Some(settings);

    let mut offer = wanguan_client::ResourceOffer {
        handoff_id: "handoff-1".into(),
        url: "https://example.test/video.mp4".into(),
        ..Default::default()
    };
    wb.open_editor_from_offer(
        &offer,
        "video.mp4",
        "D:/Old",
        "default",
        Some("media".into()),
        Default::default(),
    );
    wb.editor
        .borrow()
        .as_ref()
        .unwrap()
        .set_download_dir("D:/Chosen".into());
    wb.editor_action("create");
    let WorkbenchJob::Batch(first, _) = submissions.try_recv().unwrap() else {
        panic!()
    };
    let resolved = EventEnvelope {
        sequence: 2,
        event: CoreEvent::HandoffResolved {
            handoff_id: offer.handoff_id.clone(),
            task_id: Some("task-1".into()),
        },
    };
    wb.apply(&resolved);
    assert!(saved.try_recv().is_err());

    offer.handoff_id.clear();
    wb.open_editor_from_offer(
        &offer,
        "next.mp4",
        "E:/Next",
        "default",
        Some("other".into()),
        Default::default(),
    );
    wb.editor_action("create");
    let WorkbenchJob::Batch(second, _) = submissions.try_recv().unwrap() else {
        panic!()
    };
    wb.response(CorePipeResponse::Events {
        request_id: first,
        events: vec![resolved],
    });
    assert!(matches!(
        saved.try_recv().unwrap(),
        crate::PresenterSettingsJob::RememberDirectory { category, directory }
            if category == "media" && directory == "D:/Chosen"
    ));
    wb.response(CorePipeResponse::Error {
        request_id: Some(second),
        code: "invalid_path".into(),
        message: tr!("保存位置不可用", "Save location unavailable").into(),
    });
    assert!(saved.try_recv().is_err());
    assert!(wb.editor_submissions.borrow().is_empty());
    wb.editor_action("close");
    wb.window.hide().unwrap();
}
