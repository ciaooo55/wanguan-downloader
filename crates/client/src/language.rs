//! The presenter and Windows tray run in separate processes but share one preference.
pub fn uses_english(choice: &str) -> bool {
    static LOCALE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let locale = LOCALE.get_or_init(|| sys_locale::get_locale().unwrap_or_default());
    resolve(choice, locale)
}

fn resolve(choice: &str, locale: &str) -> bool {
    match choice {
        "en" => true,
        "zh-CN" => false,
        _ => !locale
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .eq_ignore_ascii_case("zh"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_language_overrides_the_system_ui_language() {
        for locale in ["zh", "zh-CN", "zh_Hans_CN", "zh-Hant-TW"] {
            assert!(!resolve("system", locale));
            assert!(resolve("en", locale));
        }
        for locale in ["en-GB", "fr-FR", ""] {
            assert!(resolve("system", locale));
            assert!(!resolve("zh-CN", locale));
        }
    }
}
