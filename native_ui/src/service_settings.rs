use crate::{native_window, ServiceSettingsWindow, WorkbenchWindow};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
use wanguan_client::{CorePipeRequest, CorePipeResponse};

pub struct ServiceSettings {
    pub window: ServiceSettingsWindow,
    pending: Cell<Option<u64>>,
    initial_provider: RefCell<String>,
    has_key: Cell<bool>,
    request: Rc<dyn Fn(CorePipeRequest) -> bool>,
    id: Rc<dyn Fn() -> u64>,
}

impl ServiceSettings {
    pub fn new(
        mode: &str,
        parent: &WorkbenchWindow,
        request: Rc<dyn Fn(CorePipeRequest) -> bool>,
        id: Rc<dyn Fn() -> u64>,
    ) -> Result<Rc<Self>, slint::PlatformError> {
        let window = ServiceSettingsWindow::new()?;
        native_window::inherit_appearance(&window, parent);
        window.set_mode(mode.into());
        window.set_loaded(mode != "subtitle");
        let this = Rc::new(Self {
            window,
            pending: Cell::new(None),
            initial_provider: RefCell::new(String::new()),
            has_key: Cell::new(false),
            request,
            id,
        });
        let weak = Rc::downgrade(&this);
        this.window.on_action(move |action| {
            if let Some(this) = weak.upgrade() {
                if let Err(error) = this.action(&action) {
                    this.window.set_status_tone("warning".into());
                    this.window.set_status(error.into());
                }
            }
        });
        let weak = Rc::downgrade(&this);
        this.window.window().on_close_requested(move || {
            if let Some(this) = weak.upgrade() {
                this.clear_secrets();
                let _ = this.window.hide();
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        if mode == "subtitle" {
            if let Err(error) = this.action("reload") {
                this.window.set_status_tone("error".into());
                this.window.set_status(error.into());
            }
        }
        Ok(this)
    }

    pub fn show(&self, owner: Option<i64>) {
        let _ = self.window.show();
        native_window::prepare_dialog(&self.window, true, true, owner);
    }

    fn clear_secrets(&self) {
        self.window.set_api_key("".into());
        self.window.set_cookie("".into());
        self.window.set_authorization("".into());
        self.window.set_identity_headers("".into());
    }

    fn action(&self, action: &str) -> Result<(), String> {
        if action == "close" {
            self.clear_secrets();
            let _ = self.window.hide();
            return Ok(());
        }
        if self.window.get_busy() {
            return Ok(());
        }
        let id = (self.id)();
        let request = if action == "reload" {
            CorePipeRequest::Subtitle {
                request_id: id,
                request: serde_json::json!({"action":"configuration"}),
            }
        } else if action == "save" && self.window.get_mode() == "subtitle" {
            let provider = self.window.get_provider();
            let key = self.window.get_api_key();
            if self.has_key.get()
                && provider.as_str() != self.initial_provider.borrow().as_str()
                && key.trim().is_empty()
                && !self.window.get_clear_key()
            {
                return Err(tr!(
                    "切换服务时，请输入对应服务的 API Key 或清除旧密钥",
                    "Enter the API key for the new service or clear the previous key."
                )
                .into());
            }
            let offset = self
                .window
                .get_offset()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && n.abs() <= 30.0)
                .ok_or(tr!(
                    "字幕偏移必须在 -30 至 30 秒之间",
                    "Subtitle offset must be between -30 and 30 seconds."
                ))?;
            CorePipeRequest::Subtitle {
                request_id: id,
                request: serde_json::json!({"action":"configure","provider":provider.as_str(),"workspace":self.window.get_workspace().trim(),"region":self.window.get_region().as_str(),"api_key":key.as_str(),"clear_key":self.window.get_clear_key(),"preferences":{"enabled":self.window.get_translation_enabled(),"source":self.window.get_source().as_str(),"target":self.window.get_target().as_str(),"offset":offset,"showSource":self.window.get_show_source(),"prefetch":self.window.get_prefetch()}}),
            }
        } else if action == "save" && self.window.get_default_cookie() {
            if !self.window.get_clear_credential() && self.window.get_cookie().trim().is_empty() {
                return Err(tr!(
                    "请输入 Cookie，或选择清除凭据",
                    "Enter a cookie or choose to clear credentials."
                )
                .into());
            }
            CorePipeRequest::SetDefaultCookie {
                request_id: id,
                cookie: if self.window.get_clear_credential() {
                    String::new()
                } else {
                    self.window.get_cookie().to_string()
                },
            }
        } else if action == "save" {
            if self.window.get_host().trim().is_empty() {
                return Err(tr!("请输入站点域名", "Enter a site domain.").into());
            }
            if !self.window.get_clear_credential()
                && self.window.get_cookie().trim().is_empty()
                && self.window.get_authorization().trim().is_empty()
                && self.window.get_identity_headers().trim().is_empty()
            {
                return Err(tr!("请输入 Cookie、Authorization 或其他身份请求头，或选择清除凭据", "Enter a cookie, Authorization, or other authentication headers, or clear credentials.").into());
            }
            let mut headers: BTreeMap<String, String> =
                if self.window.get_identity_headers().trim().is_empty()
                    || self.window.get_clear_credential()
                {
                    BTreeMap::new()
                } else {
                    serde_json::from_str(self.window.get_identity_headers().as_str()).map_err(
                        |_| {
                            tr!(
                        "其他身份请求头必须是名称和值均为字符串的 JSON 对象",
                        "Additional headers must be a JSON object with string keys and values."
                    )
                        },
                    )?
                };
            if headers.len() > 64
                || headers.iter().any(|(name, value)| {
                    name.is_empty()
                        || !name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
                        || value.chars().any(|c| c == '\r' || c == '\n' || c == '\0')
                })
            {
                return Err(tr!(
                    "身份请求头过多或含有无效名称、换行符",
                    "Too many headers, invalid header names, or line breaks."
                )
                .into());
            }
            if headers.keys().any(|name| {
                name.eq_ignore_ascii_case("cookie") || name.eq_ignore_ascii_case("authorization")
            }) {
                return Err(tr!(
                    "Cookie 和 Authorization 请填写在对应的输入框中",
                    "Use the separate Cookie and Authorization fields."
                )
                .into());
            }
            let clear = self.window.get_clear_credential();
            if !clear && !self.window.get_authorization().trim().is_empty() {
                headers.insert(
                    "Authorization".into(),
                    self.window.get_authorization().trim().to_owned(),
                );
            }
            CorePipeRequest::SetSiteRuleCredential {
                request_id: id,
                host: self.window.get_host().trim().to_owned(),
                cookie: if clear {
                    String::new()
                } else {
                    self.window.get_cookie().to_string()
                },
                request_headers: headers,
                clear,
            }
        } else {
            return Ok(());
        };
        if !(self.request)(request) {
            return Err(tr!(
                "命令队列已满，请稍后重试",
                "Too many requests. Try again shortly."
            )
            .into());
        }
        self.pending.set(Some(id));
        self.window.set_busy(true);
        self.window.set_status("".into());
        // 等 Core 确认保存成功后再清空凭据输入，避免校验失败时丢失用户粘贴的密钥或 Cookie。
        Ok(())
    }

    pub fn response(&self, response: &CorePipeResponse) -> bool {
        let id = match response {
            CorePipeResponse::Subtitle { request_id, .. }
            | CorePipeResponse::Settings { request_id, .. }
            | CorePipeResponse::Events { request_id, .. } => Some(*request_id),
            CorePipeResponse::Error { request_id, .. } => *request_id,
            _ => None,
        };
        if id.is_none() || id != self.pending.get() {
            return false;
        }
        self.pending.set(None);
        self.window.set_busy(false);
        match response {
            CorePipeResponse::Subtitle { result, .. } => {
                if let Err(message) = subtitle_result(result) {
                    self.window.set_status_tone("error".into());
                    self.window.set_status(message.into());
                    return true;
                }
                self.clear_secrets();
                self.window.set_loaded(true);
                let provider = result["provider"].as_str().unwrap_or("dashscope");
                *self.initial_provider.borrow_mut() = provider.to_owned();
                self.has_key
                    .set(result["has_key"].as_bool().unwrap_or(false));
                self.window.set_provider(provider.into());
                self.window
                    .set_workspace(result["workspace"].as_str().unwrap_or("").into());
                self.window
                    .set_region(result["region"].as_str().unwrap_or("cn-beijing").into());
                self.window.set_key_status(
                    if self.has_key.get() {
                        tr!("已保存 API Key", "API key saved")
                    } else {
                        tr!("尚未保存 API Key", "No API key saved")
                    }
                    .into(),
                );
                self.window.set_clear_key(false);
                let p = &result["preferences"];
                self.window
                    .set_source(p["source"].as_str().unwrap_or("auto").into());
                self.window
                    .set_target(p["target"].as_str().unwrap_or("zh").into());
                self.window
                    .set_offset(p["offset"].as_f64().unwrap_or(0.0).to_string().into());
                self.window
                    .set_translation_enabled(p["enabled"].as_bool().unwrap_or(false));
                self.window
                    .set_show_source(p["showSource"].as_bool().unwrap_or(true));
                self.window
                    .set_prefetch(p["prefetch"].as_bool().unwrap_or(false));
                self.window.set_status_tone("success".into());
                self.window.set_status(
                    tr!(
                        "配置已读取，密钥不会回显",
                        "Settings loaded. Secrets are hidden."
                    )
                    .into(),
                );
            }
            CorePipeResponse::Error { message, .. } => {
                self.window.set_status_tone("error".into());
                self.window.set_status(message.clone().into())
            }
            CorePipeResponse::Events { events, .. } => {
                let error = events.iter().find_map(|e| {
                    if let wanguan_client::CoreEvent::Error { message, .. } = &e.event {
                        Some(message.clone())
                    } else {
                        None
                    }
                });
                if error.is_none() {
                    self.clear_secrets();
                    self.window.set_clear_credential(false);
                }
                self.window
                    .set_status_tone(if error.is_some() { "error" } else { "success" }.into());
                self.window.set_status(
                    error
                        .unwrap_or_else(|| tr!("凭据已保存", "Credentials saved").into())
                        .into(),
                );
            }
            _ => {
                self.clear_secrets();
                self.window.set_clear_credential(false);
                self.window.set_status_tone("success".into());
                self.window
                    .set_status(tr!("凭据已保存", "Credentials saved").into())
            }
        }
        true
    }
}

fn subtitle_result(result: &serde_json::Value) -> Result<(), String> {
    if result["ok"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(result["error"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(tr!(
                "字幕配置未保存，请重试",
                "Could not save subtitle settings. Try again."
            ))
            .to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejected_subtitle_configuration_preserves_the_core_error() {
        let error =
            subtitle_result(&serde_json::json!({"ok":false,"error":"请填写有效的百炼业务空间 ID"}))
                .unwrap_err();
        assert_eq!(error, "请填写有效的百炼业务空间 ID");
        assert!(subtitle_result(&serde_json::json!({})).is_err());
        assert!(subtitle_result(&serde_json::json!({"ok":true,"has_key":true})).is_ok());
    }

    #[test]
    fn failed_save_preserves_user_typed_secrets_and_success_clears_them_and_clear_flag() {
        crate::offscreen::OffscreenPlatform::init_test();
        let parent = WorkbenchWindow::new().unwrap();
        let next_id = Cell::new(0u64);
        let id = Rc::new(move || {
            let v = next_id.get() + 1;
            next_id.set(v);
            v
        });
        let sent = Rc::new(RefCell::new(Vec::<CorePipeRequest>::new()));
        let request = {
            let sent = sent.clone();
            Rc::new(move |req: CorePipeRequest| {
                sent.borrow_mut().push(req);
                true
            })
        };

        // 1. Subtitle save rejected by Core keeps api_key intact until save succeeds.
        let subtitle =
            ServiceSettings::new("subtitle", &parent, request.clone(), id.clone()).unwrap();
        let load_id = match sent.borrow().last().unwrap() {
            CorePipeRequest::Subtitle { request_id, .. } => *request_id,
            other => panic!("unexpected initial request: {other:?}"),
        };
        subtitle.response(&CorePipeResponse::Subtitle {
            request_id: load_id,
            result: serde_json::json!({"ok": true, "provider": "dashscope", "has_key": false, "preferences": {}}),
        });
        subtitle.window.set_api_key("sk-test-secret".into());
        subtitle.window.set_offset("0".into());
        subtitle.action("save").unwrap();
        let save_id = match sent.borrow().last().unwrap() {
            CorePipeRequest::Subtitle { request_id, .. } => *request_id,
            other => panic!("unexpected save request: {other:?}"),
        };
        assert_eq!(subtitle.window.get_api_key().as_str(), "sk-test-secret");
        subtitle.response(&CorePipeResponse::Subtitle {
            request_id: save_id,
            result: serde_json::json!({"ok": false, "error": "请填写有效的百炼业务空间 ID"}),
        });
        assert_eq!(
            subtitle.window.get_api_key().as_str(),
            "sk-test-secret",
            "rejected subtitle save must not wipe user-typed API key"
        );
        subtitle.action("save").unwrap();
        let ok_id = match sent.borrow().last().unwrap() {
            CorePipeRequest::Subtitle { request_id, .. } => *request_id,
            other => panic!("unexpected retry save request: {other:?}"),
        };
        subtitle.response(&CorePipeResponse::Subtitle {
            request_id: ok_id,
            result: serde_json::json!({"ok": true, "provider": "dashscope", "has_key": true, "preferences": {}}),
        });
        assert_eq!(subtitle.window.get_api_key().as_str(), "");

        // 2. Credential save error preserves cookie/auth; success clears them and resets clear_credential.
        let creds = ServiceSettings::new("credentials", &parent, request, id).unwrap();
        creds.window.set_host("example.com".into());
        creds.window.set_cookie("sid=abc".into());
        creds.window.set_authorization("Bearer tok".into());
        creds.action("save").unwrap();
        let cred_err_id = match sent.borrow().last().unwrap() {
            CorePipeRequest::SetSiteRuleCredential { request_id, .. } => *request_id,
            other => panic!("unexpected cred request: {other:?}"),
        };
        creds.response(&CorePipeResponse::Error {
            request_id: Some(cred_err_id),
            code: "site_rule_not_found".into(),
            message: "站点规则不存在".into(),
        });
        assert_eq!(creds.window.get_cookie().as_str(), "sid=abc");
        assert_eq!(creds.window.get_authorization().as_str(), "Bearer tok");

        creds.window.set_clear_credential(true);
        creds.action("save").unwrap();
        let cred_ok_id = match sent.borrow().last().unwrap() {
            CorePipeRequest::SetSiteRuleCredential { request_id, .. } => *request_id,
            other => panic!("unexpected cred ok request: {other:?}"),
        };
        creds.response(&CorePipeResponse::Events {
            request_id: cred_ok_id,
            events: Vec::new(),
        });
        assert_eq!(creds.window.get_cookie().as_str(), "");
        assert_eq!(creds.window.get_authorization().as_str(), "");
        assert!(
            !creds.window.get_clear_credential(),
            "clear_credential must reset to false after successful credential save"
        );
    }
}
