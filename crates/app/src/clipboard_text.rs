/// Copy text from a user action. The callback also reports clipboard failures.
pub fn copy(text: String, on_done: impl FnOnce(bool) + 'static) {
    #[cfg(all(
        feature = "native",
        any(target_os = "linux", target_os = "macos", windows)
    ))]
    on_done(blitz_shell::clipboard::set_text(text).is_ok());

    #[cfg(not(all(
        feature = "native",
        any(target_os = "linux", target_os = "macos", windows)
    )))]
    {
        use dioxus::prelude::*;

        let text = serde_json::to_string(&text).expect("text is a string");
        let eval = document::eval(&format!(
            "try {{ await navigator.clipboard.writeText({text}); return true; }} catch {{ return false; }}"
        ));
        spawn(async move {
            on_done(eval.join::<bool>().await.unwrap_or(false));
        });
    }
}
