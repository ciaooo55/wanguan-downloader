//! Slint owns static translations. Worker threads use the same selection for dynamic text.
#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};
use wanguan_client::CorePipeResponse;

#[cfg(not(test))]
static ENGLISH: AtomicBool = AtomicBool::new(false);

// Each offscreen test runs a separate UI and may switch languages independently.
#[cfg(test)]
thread_local! { static ENGLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub(crate) fn is_english() -> bool {
    #[cfg(test)]
    return ENGLISH.get();
    #[cfg(not(test))]
    ENGLISH.load(Ordering::Relaxed)
}

pub(crate) fn english_for(response: Option<&CorePipeResponse>) -> bool {
    let choice = match response {
        Some(CorePipeResponse::Settings { ui_language, .. }) => ui_language.as_str(),
        _ => "system",
    };
    #[cfg(test)]
    if choice == "system" || choice.is_empty() {
        return false;
    }
    wanguan_client::language::uses_english(choice)
}

// Slint registers its bundled translations when the first window is created.
pub(crate) fn apply(english: bool) {
    slint::select_bundled_translation(if english { "en" } else { "" })
        .expect("bundled Wanguan translations");
    #[cfg(not(test))]
    ENGLISH.store(english, Ordering::Relaxed);
    #[cfg(test)]
    ENGLISH.set(english);
}

macro_rules! tr {
    ($zh:expr, $en:expr $(,)?) => {
        if $crate::language::is_english() {
            $en
        } else {
            $zh
        }
    };
}

macro_rules! tr_format {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::language::is_english() {
            format!($en $(, $arg)*)
        } else {
            format!($zh $(, $arg)*)
        }
    };
}
