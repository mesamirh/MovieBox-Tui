#[derive(Debug, thiserror::Error)]
pub enum BdixError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("parse error: {0}")]
    Parse(String),
}

pub fn build_bdix_client(user_agent: Option<&str>) -> reqwest::Client {
    crate::net::build_http_client(|| {
        let mut builder =
            crate::net::http_client_builder().timeout(std::time::Duration::from_secs(5));
        if let Some(ua) = user_agent {
            builder = builder.user_agent(ua);
        }
        builder
    })
}

pub fn detect_audio_language(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if lower.contains("hindi") {
        Some("Hindi".to_string())
    } else if lower.contains("bengali") || lower.contains("bangla") {
        Some("Bengali".to_string())
    } else if lower.contains("tamil") {
        Some("Tamil".to_string())
    } else if lower.contains("telugu") {
        Some("Telugu".to_string())
    } else if lower.contains("malayalam") {
        Some("Malayalam".to_string())
    } else if lower.contains("korean") {
        Some("Korean".to_string())
    } else if lower.contains("dual") {
        Some("Dual Audio".to_string())
    } else if lower.contains("multi") {
        Some("Multi Audio".to_string())
    } else if lower.contains("english") {
        Some("English".to_string())
    } else {
        None
    }
}

pub fn detect_resolution(text: &str) -> Option<String> {
    crate::providers::models::parse_resolution(text).map(crate::providers::models::resolution_label)
}

pub fn detect_codec(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if lower.contains("x265")
        || lower.contains("h265")
        || lower.contains("h.265")
        || lower.contains("hevc")
    {
        Some("HEVC".to_string())
    } else if lower.contains("x264") || lower.contains("h264") || lower.contains("h.264") {
        Some("x264".to_string())
    } else if lower.contains("av1") {
        Some("AV1".to_string())
    } else if lower.contains("remux") {
        Some("REMUX".to_string())
    } else {
        None
    }
}
