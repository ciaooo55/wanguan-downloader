//! Settings runtime.

use crate::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PresenterRuntimeSettings {
    pub(crate) show_progress: bool,
    pub(crate) show_complete: bool,
    pub(crate) open_folder_on_complete: bool,
    pub(crate) sound_enabled: bool,
    pub(crate) dark: bool,
    pub(crate) english: bool,
    pub(crate) theme_mode: theme::ThemeMode,
    pub(crate) reduce_motion: bool,
    pub(crate) workbench_visible: bool,
}

impl PresenterRuntimeSettings {
    pub(crate) fn from_response(response: Option<&CorePipeResponse>) -> Self {
        match response {
            Some(CorePipeResponse::Settings {
                progress_window_enabled,
                complete_popup_enabled,
                open_folder_on_complete,
                completion_sound_enabled,
                reduce_motion,
                ..
            }) => Self {
                show_progress: *progress_window_enabled,
                show_complete: *complete_popup_enabled,
                open_folder_on_complete: *open_folder_on_complete,
                sound_enabled: *completion_sound_enabled,
                english: language::english_for(response),
                dark: theme::ThemeMode::from_response(response).is_dark(),
                theme_mode: theme::ThemeMode::from_response(response),
                reduce_motion: *reduce_motion || os_reduce_motion(),
                workbench_visible: false,
            },
            _ => Self {
                english: language::english_for(response),
                dark: theme::ThemeMode::System.is_dark(),
                reduce_motion: os_reduce_motion(),
                ..Self::default()
            },
        }
    }
}

pub(crate) fn apply_runtime_settings(
    confirm: &ConfirmWindow,
    progress: &ProgressWindow,
    complete: &CompleteWindow,
    settings: PresenterRuntimeSettings,
) {
    language::apply(settings.english);
    confirm.set_window_title(tr!("确认下载", "Confirm download").into());
    complete.set_window_title(tr!("下载完成", "Download complete").into());
    native_window::apply_appearance(confirm, settings.dark, settings.reduce_motion);
    native_window::apply_appearance(progress, settings.dark, settings.reduce_motion);
    native_window::apply_appearance(complete, settings.dark, settings.reduce_motion);
}

/// Speed limit on/off toggle behind the workbench status-bar pill.
pub(crate) fn toggle_hud_speed_limit(
    current_enabled: bool,
    current_kib: u64,
) -> (
    bool,
    u64,
    std::collections::BTreeMap<String, serde_json::Value>,
) {
    let next_enabled = !(current_enabled && current_kib > 0);
    let mut values = std::collections::BTreeMap::new();
    values.insert(
        "download_speed_limit_enabled".into(),
        serde_json::Value::Bool(next_enabled),
    );
    let effective_kib = if next_enabled && current_kib == 0 {
        values.insert(
            "download_speed_limit_kib".into(),
            serde_json::Value::from(1024u64),
        );
        1024
    } else {
        current_kib
    };
    (next_enabled, effective_kib, values)
}

pub(crate) fn runtime_settings_for_workbench(
    base: PresenterRuntimeSettings,
    workbench: Option<&Rc<workbench::Workbench>>,
) -> PresenterRuntimeSettings {
    PresenterRuntimeSettings {
        workbench_visible: workbench.is_some_and(|w| {
            let window = w.window.window();
            window.is_visible() && !window.is_minimized()
        }),
        ..base
    }
}

pub(crate) fn resync_progress_hud(
    hud: &ProgressHud,
    runtime_settings: PresenterRuntimeSettings,
    workbench: Option<&Rc<workbench::Workbench>>,
    tasks: &[TaskSnapshot],
    fallback_dir: &str,
) {
    hud.show_selected(
        runtime_settings_for_workbench(runtime_settings, workbench),
        fallback_dir,
        |active, _| active.reconcile(tasks),
    );
}

pub(crate) fn handle_settings_response(
    response: &CorePipeResponse,
    presenter_settings: &Mutex<PresenterSettings>,
    runtime_settings: &RefCell<PresenterRuntimeSettings>,
    confirm: Option<&ConfirmWindow>,
) -> Option<PresenterRuntimeSettings> {
    let mut settings = presenter_settings.lock().ok()?;
    // 队列优先级变化时，同一个下标可能已经对应另一条队列。
    let selection = confirm.map(|item| (item, settings.queue_id_at(item.get_queue_index())));
    let next =
        update_presenter_settings(response, &mut settings, &mut runtime_settings.borrow_mut())?;
    if let Some((item, id)) = selection {
        sync_confirm_selectors(item, &settings, &item.get_download_dir(), Some(&id));
    }
    Some(next)
}
