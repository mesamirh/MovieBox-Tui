fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

pub fn uses_basic_ui() -> bool {
    let term = env("TERM");
    if term == "dumb" || term == "linux" {
        return true;
    }
    matches!(
        crate::tui::theme::ColorSupport::current(),
        crate::tui::theme::ColorSupport::Basic | crate::tui::theme::ColorSupport::NoColor
    )
}
pub fn parse_forced_image_protocol() -> Option<Option<&'static str>> {
    let raw = std::env::var("MOVIEBOX_IMAGE_PROTOCOL").ok()?;
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("false")
    {
        return Some(None);
    }
    if trimmed.eq_ignore_ascii_case("kitty") {
        return Some(Some("kitty"));
    }
    if trimmed.eq_ignore_ascii_case("sixel") {
        return Some(Some("sixel"));
    }
    if trimmed.eq_ignore_ascii_case("iterm2") {
        return Some(Some("iterm2"));
    }
    None
}

pub fn should_query_images() -> bool {
    if std::env::var("MOVIEBOX_NO_IMAGE").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return false;
    }
    match parse_forced_image_protocol() {
        Some(None) => return false,
        Some(Some(_)) => return true,
        None => {}
    }
    if std::env::var_os("TMUX").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    let term_for_mux = env("TERM");
    if term_for_mux.starts_with("screen") || term_for_mux.starts_with("tmux") {
        return false;
    }
    if std::env::var("TERM_PROGRAM").is_ok_and(|v| v == "Apple_Terminal") {
        return false;
    }
    let term = env("TERM");
    if term == "dumb"
        || term == "linux"
        || term == "cygwin"
        || term.starts_with("vt")
        || term.starts_with("cons")
    {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        let is_modern_terminal = std::env::var("WT_SESSION").is_ok()
            || std::env::var("TERM_PROGRAM").is_ok()
            || std::env::var("ALACRITTY_LOG").is_ok()
            || std::env::var("ALACRITTY_SOCKET").is_ok()
            || std::env::var("WEZTERM_EXECUTABLE").is_ok()
            || std::env::var("GHOSTTY_RESOURCES_DIR").is_ok()
            || term.contains("alacritty")
            || term.contains("kitty")
            || term.contains("ghostty");
        if !is_modern_terminal {
            return false;
        }
    }
    true
}

pub fn background_is_light() -> bool {
    if let Ok(value) = std::env::var("COLORFGBG")
        && let Some(background) = value
            .split([';', ':'])
            .next_back()
            .and_then(|value| value.parse::<u8>().ok())
    {
        return matches!(background, 7 | 10..=15);
    }

    std::env::var("TERM_BACKGROUND")
        .or_else(|_| std::env::var("BACKGROUND"))
        .is_ok_and(|value| value.eq_ignore_ascii_case("light"))
}

pub fn set_window_title(title: &str) -> std::io::Result<()> {
    crossterm::execute!(std::io::stdout(), crossterm::terminal::SetTitle(title))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_should_query_images_guards() {
        unsafe {
            std::env::set_var("MOVIEBOX_NO_IMAGE", "1");
            assert!(!should_query_images());
            std::env::remove_var("MOVIEBOX_NO_IMAGE");

            std::env::set_var("MOVIEBOX_IMAGE_PROTOCOL", "none");
            assert!(!should_query_images());
            std::env::remove_var("MOVIEBOX_IMAGE_PROTOCOL");

            std::env::set_var("TERM_PROGRAM", "Apple_Terminal");
            assert!(!should_query_images());
            std::env::remove_var("TERM_PROGRAM");

            std::env::set_var("TERM", "dumb");
            assert!(!should_query_images());
            std::env::remove_var("TERM");
            std::env::set_var("MOVIEBOX_IMAGE_PROTOCOL", "kitty");
            assert!(should_query_images());
            std::env::remove_var("MOVIEBOX_IMAGE_PROTOCOL");
            let saved_vars = [
                "GHOSTTY_RESOURCES_DIR",
                "KITTY_WINDOW_ID",
                "WEZTERM_EXECUTABLE",
                "ITERM_SESSION_ID",
                "ALACRITTY_LOG",
                "ALACRITTY_WINDOW_ID",
                "ALACRITTY_SOCKET",
                "KONSOLE_VERSION",
                "WT_SESSION",
                "TERM_PROGRAM",
            ]
            .map(|k| (k, std::env::var(k).ok()));

            for (k, _) in &saved_vars {
                std::env::remove_var(k);
            }

            std::env::set_var("TMUX", "/tmp/tmux-1000/default,12345,0");
            assert!(!should_query_images());

            std::env::set_var("GHOSTTY_RESOURCES_DIR", "/usr/share/ghostty");
            assert!(!should_query_images());
            std::env::remove_var("GHOSTTY_RESOURCES_DIR");
            std::env::set_var("TERM", "screen-256color");
            assert!(!should_query_images());
            std::env::remove_var("TERM");

            std::env::set_var("MOVIEBOX_IMAGE_PROTOCOL", "kitty");
            assert!(should_query_images());
            std::env::remove_var("MOVIEBOX_IMAGE_PROTOCOL");
            std::env::remove_var("TMUX");

            for (k, val) in saved_vars {
                if let Some(v) = val {
                    std::env::set_var(k, v);
                }
            }
        }
    }
}
