use moviebox_tui::logging::sanitize_url;
use moviebox_tui::providers::tv::parse_m3u_content;
use moviebox_tui::tui::text::{truncate_width, width};
use moviebox_tui::tui::theme::ThemeKind;
use proptest::prelude::*;

const M3U_TOKENS: &[&str] = &[
    "#EXTM3U",
    "#EXTINF:-1 tvg-id=\"ch1\" group-title=\"News\",Channel One",
    "#EXTINF:0,Plain Name",
    "#EXTVLCOPT:http-user-agent=TestAgent",
    "#EXTVLCOPT:http-referrer=https://ref.example.com/",
    "https://example.com/stream.m3u8",
    "http://example.com/other.m3u8",
    "rtmp://not-http.example.com/live",
    "",
    "garbage line",
    "#EXT-X-STREAM-INF:BANDWIDTH=2500000",
];

proptest! {
    #[test]
    fn prop_parse_m3u_never_panics_and_urls_are_http(
        parts in prop::collection::vec(prop::sample::select(M3U_TOKENS), 0..300)
    ) {
        let content = parts.join("\n");
        let channels = parse_m3u_content(&content);
        prop_assert!(channels.len() <= 100_000);
        for ch in channels {
            prop_assert!(ch.stream_url.starts_with("http://") || ch.stream_url.starts_with("https://"), "non-http url kept: {}", ch.stream_url);
            prop_assert!(!ch.stream_url.contains(char::is_whitespace));
        }
    }

    #[test]
    fn prop_parse_m3u_arbitrary_text_never_panics(s in any::<String>()) {
        let _ = parse_m3u_content(&s);
    }

    #[test]
    fn prop_sanitize_url_never_leaks_secret_token(
        secret in "[A-Za-z0-9]{12}",
    ) {
        prop_assume!(secret != "example" && !secret.contains("example"));
        let raw = format!("https://user:{secret}@example.com/watch/{secret}?token={secret}#frag");
        let out = sanitize_url(&raw);
        prop_assert!(!out.contains(&secret), "leaked secret in {out}");
        prop_assert!(!out.contains('?') && !out.contains('#') && !out.contains("/watch"));
        prop_assert_eq!(out.as_str(), "https://example.com");
    }

    #[test]
    fn prop_truncate_width_respects_max(
        s in any::<String>(),
        max_width in 0usize..80,
    ) {
        let out = truncate_width(&s, max_width);
        prop_assert!(width(&out) <= max_width, "width {} > max {} for input {s:?} -> {out:?}", width(&out), max_width);
    }

    #[test]
    fn prop_theme_kind_parse_roundtrips(s in any::<String>()) {
        let kind = ThemeKind::parse(&s);
        prop_assert_eq!(ThemeKind::parse(kind.as_str()), kind);
    }

    #[test]
    fn prop_md5_hex_shape_and_determinism(s in any::<String>()) {
        let a = moviebox_tui::cache::md5_hex(&s);
        let b = moviebox_tui::cache::md5_hex(&s);
        prop_assert_eq!(a.as_str(), b.as_str());
        prop_assert_eq!(a.len(), 32);
        prop_assert!(a.chars().all(|c| c.is_ascii_hexdigit()), "not hex: {a}");
    }
}

#[test]
fn available_themes_list() {
    assert_eq!(
        moviebox_tui::tui::theme::AVAILABLE_THEMES,
        [
            "Mocha",
            "Latte",
            "Macchiato",
            "Frappe",
            "Nord",
            "TokyoNight",
            "Dracula",
            "Gruvbox",
            "RosePine",
            "HighContrast",
        ]
    );
}
