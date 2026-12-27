use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ProviderKind {
    #[default]
    #[serde(rename = "moviebox", alias = "movie_box")]
    MovieBox,
    #[serde(rename = "fourkhdhub", alias = "four_k_hd_hub", alias = "4khdhub")]
    FourKHdHub,
    #[serde(rename = "bdix_circleftp", alias = "bdix_circle_ftp")]
    BdixCircleFtp,
    #[serde(rename = "bdix_dhakaflix", alias = "bdix_dhaka_flix")]
    BdixDhakaFlix,
    #[serde(rename = "addons", alias = "addon")]
    Addons,
    #[serde(rename = "dramachi")]
    Dramachi,
}

impl ProviderKind {
    pub const ENABLED: [Self; 5] = [
        Self::MovieBox,
        Self::FourKHdHub,
        Self::Dramachi,
        Self::BdixCircleFtp,
        Self::BdixDhakaFlix,
    ];

    pub const fn cache_key(self) -> &'static str {
        match self {
            Self::MovieBox => "moviebox",
            Self::FourKHdHub => "fourkhdhub",
            Self::BdixCircleFtp => "bdix_circleftp",
            Self::BdixDhakaFlix => "bdix_dhakaflix",
            Self::Addons => "addons",
            Self::Dramachi => "dramachi",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::MovieBox => "MovieBox",
            Self::FourKHdHub => "4KHDHub",
            Self::BdixCircleFtp => "CircleFTP (BDIX)",
            Self::BdixDhakaFlix => "DhakaFlix (BDIX)",
            Self::Addons => "Addons",
            Self::Dramachi => "Dramachi",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "moviebox" => Some(Self::MovieBox),
            "4khdhub" | "fourkhdhub" => Some(Self::FourKHdHub),
            "bdix_circleftp" | "circleftp (bdix)" => Some(Self::BdixCircleFtp),
            "bdix_dhakaflix" | "dhakaflix (bdix)" => Some(Self::BdixDhakaFlix),
            "addons" | "addon" => Some(Self::Addons),
            "dramachi" => Some(Self::Dramachi),
            _ => None,
        }
    }

    pub const fn is_bdix(self) -> bool {
        matches!(self, Self::BdixCircleFtp | Self::BdixDhakaFlix)
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProviderMediaId {
    pub provider: ProviderKind,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestContext {
    pub provider: ProviderKind,
    pub generation: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaType {
    Movie,
    Series,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: ProviderMediaId,
    pub title: String,
    pub media_type: MediaType,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    pub season_count: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    pub season: usize,
    pub number: usize,
    pub title: Option<String>,
    pub overview: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Season {
    pub number: usize,
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioTrackOption {
    pub subject_id: String,
    pub language: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaDetails {
    pub id: ProviderMediaId,
    pub title: String,
    pub media_type: MediaType,
    pub year: Option<String>,
    pub description: Option<String>,
    pub tagline: Option<String>,
    pub imdb_rating: Option<String>,
    pub director: Option<String>,
    pub stars: Option<String>,
    pub prints: Option<String>,
    pub audios: Option<String>,
    pub poster_url: Option<String>,
    pub duration: Option<String>,
    pub genres: Vec<String>,
    #[serde(default)]
    pub has_resource: Option<bool>,
    pub seasons: Vec<Season>,
    pub dubs: Vec<AudioTrackOption>,
}

impl MediaDetails {
    pub fn is_series(&self) -> bool {
        self.media_type == MediaType::Series || !self.seasons.is_empty()
    }

    pub fn has_languages(&self) -> bool {
        self.dubs.len() > 1
            || (self.id.provider == ProviderKind::MovieBox
                && self
                    .dubs
                    .iter()
                    .any(|dub| !dub.subject_id.is_empty() && dub.subject_id != self.id.value))
    }

    pub fn cover_url(&self) -> Option<&str> {
        self.poster_url.as_deref()
    }

    pub fn sibling_ids(&self) -> Vec<String> {
        let mut ids = vec![self.id.value.clone()];
        ids.extend(self.dubs.iter().map(|dub| dub.subject_id.clone()));
        ids.retain(|s| !s.is_empty());
        ids.sort();
        ids.dedup();
        ids
    }

    pub fn from_search_result(
        item: &crate::models::SearchResult,
        preview: Option<&MediaDetails>,
    ) -> Self {
        if let Some(p) = preview.filter(|p| p.id.value == item.id && p.id.provider == item.provider)
        {
            let mut details = p.clone();
            if details.title.trim().is_empty() {
                details.title = item.title.clone();
            }
            if details.year.is_none() && !item.release_year.trim().is_empty() {
                details.year = Some(item.release_year.clone());
            }
            if details.poster_url.is_none() {
                details.poster_url = item.cover_url.clone();
            }
            details
        } else {
            MediaDetails {
                has_resource: None,
                id: ProviderMediaId {
                    provider: item.provider,
                    value: item.id.clone(),
                },
                title: item.title.clone(),
                media_type: if item.stype == 2 {
                    MediaType::Series
                } else {
                    MediaType::Movie
                },
                year: if !item.release_year.trim().is_empty() {
                    Some(item.release_year.clone())
                } else {
                    None
                },
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: item.cover_url.clone(),
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs: vec![],
            }
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionIntent {
    Playback,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMirror {
    pub label: String,
    pub resolver_url: String,
    pub headers: Vec<(String, String)>,
    pub direct_file: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleOption {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub provider: ProviderKind,
    pub filename: String,
    pub quality: Option<String>,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub size_bytes: Option<u64>,
    pub season: Option<usize>,
    pub episode: Option<usize>,
    pub mirrors: Vec<SourceMirror>,
    #[serde(default)]
    pub resource_id: Option<String>,
}
impl Release {
    pub fn is_multi_resolution(&self) -> bool {
        self.quality
            .as_deref()
            .is_some_and(|q| q.eq_ignore_ascii_case("multi") || q.eq_ignore_ascii_case("multi-res"))
    }

    pub fn resolution_u64(&self) -> u64 {
        self.quality
            .as_deref()
            .and_then(parse_resolution)
            .unwrap_or(0)
    }

    pub fn resolution_i64(&self) -> i64 {
        if self.is_multi_resolution() {
            -1
        } else {
            self.resolution_u64() as i64
        }
    }
    pub fn source_label(&self) -> &str {
        self.mirrors
            .first()
            .map(|m| m.label.as_str())
            .unwrap_or_else(|| match self.provider {
                ProviderKind::FourKHdHub => "4KHDHub",
                ProviderKind::BdixCircleFtp => "CircleFTP",
                ProviderKind::BdixDhakaFlix => "DhakaFlix",
                ProviderKind::Addons => "Addon",
                ProviderKind::Dramachi => "Dramachi",
                ProviderKind::MovieBox => "Direct",
            })
    }

    pub fn direct_url(&self) -> Option<&str> {
        self.mirrors.first().map(|m| m.resolver_url.as_str())
    }
}

pub fn parse_resolution(text: &str) -> Option<u64> {
    fn known(v: u64) -> bool {
        matches!(v, 2160 | 1440 | 1080 | 720 | 480 | 360 | 240)
    }
    fn consider(v: u64, best: &mut Option<u64>) {
        *best = Some(best.map_or(v, |b| b.max(v)));
    }
    fn boundary_after(bytes: &[u8], idx: usize) -> bool {
        match bytes.get(idx) {
            None => true,
            Some(b'p') => true,
            Some(c) => !c.is_ascii_alphanumeric(),
        }
    }

    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut best_strong: Option<u64> = None;
    let mut best_bare: Option<u64> = None;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let prev_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let Ok(val) = lower[start..i].parse::<u64>() else {
                continue;
            };
            if bytes.get(i) == Some(&b'x') && (3..=4).contains(&(i - start)) {
                let hs = i + 1;
                let mut he = hs;
                while he < bytes.len() && bytes[he].is_ascii_digit() {
                    he += 1;
                }
                if he > hs
                    && let Ok(h) = lower[hs..he].parse::<u64>()
                    && known(h)
                    && boundary_after(bytes, he)
                {
                    consider(h, &mut best_strong);
                }
            }
            if known(val) {
                if bytes.get(i) == Some(&b'p') {
                    if boundary_after(bytes, i + 1) {
                        consider(val, &mut best_strong);
                    }
                } else if prev_ok && boundary_after(bytes, i) {
                    consider(val, &mut best_bare);
                }
            }
            continue;
        }
        i += 1;
    }
    for word in lower.split(|c: char| !c.is_alphanumeric()) {
        match word {
            "4k" | "uhd" => consider(2160, &mut best_strong),
            "fhd" => consider(1080, &mut best_strong),
            "hd" => consider(720, &mut best_strong),
            "sd" => consider(480, &mut best_strong),
            _ => {}
        }
    }
    best_strong.or(best_bare)
}

pub fn absolutize_url(prefix: &str, value: &str) -> String {
    let v = value.trim();
    if crate::net::is_http_url(v) {
        v.to_string()
    } else {
        format!("{}{}", prefix, v.trim_start_matches('/'))
    }
}

pub fn resolution_label(res: u64) -> String {
    format!("{res}p")
}

pub fn parse_season_episode(text: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let len = bytes.len();

    let mut i = 0;
    while i < len {
        if (bytes[i] == b'S' || bytes[i] == b's') && i + 1 < len && bytes[i + 1].is_ascii_digit() {
            let s_start = i + 1;
            let mut s_end = s_start;
            while s_end < len && bytes[s_end].is_ascii_digit() {
                s_end += 1;
            }
            if s_end < len && (s_end - s_start) <= 3 {
                if let Ok(s_num) = text[s_start..s_end].parse::<usize>() {
                    let mut e_idx = s_end;
                    while e_idx < len
                        && (bytes[e_idx] == b'.'
                            || bytes[e_idx] == b' '
                            || bytes[e_idx] == b'_'
                            || bytes[e_idx] == b'-')
                    {
                        e_idx += 1;
                    }
                    if e_idx < len
                        && (bytes[e_idx] == b'E' || bytes[e_idx] == b'e')
                        && e_idx + 1 < len
                        && bytes[e_idx + 1].is_ascii_digit()
                    {
                        let e_start = e_idx + 1;
                        let mut e_end = e_start;
                        while e_end < len && bytes[e_end].is_ascii_digit() {
                            e_end += 1;
                        }
                        if (e_end - e_start) <= 4 {
                            if let Ok(e_num) = text[e_start..e_end].parse::<usize>() {
                                return Some((s_num, e_num));
                            }
                        }
                    }
                }
            }
        }

        if (bytes[i] == b'x' || bytes[i] == b'X')
            && i > 0
            && bytes[i - 1].is_ascii_digit()
            && i + 1 < len
            && bytes[i + 1].is_ascii_digit()
        {
            let mut s_start = i - 1;
            while s_start > 0 && bytes[s_start - 1].is_ascii_digit() {
                s_start -= 1;
            }
            if s_start == 0 || !bytes[s_start - 1].is_ascii_alphanumeric() {
                let s_str = &text[s_start..i];
                let mut e_end = i + 1;
                while e_end < len && bytes[e_end].is_ascii_digit() {
                    e_end += 1;
                }
                let e_str = &text[i + 1..e_end];
                if s_str.len() <= 3 && e_str.len() <= 4 {
                    if let (Ok(s_num), Ok(e_num)) = (s_str.parse::<usize>(), e_str.parse::<usize>())
                    {
                        if s_num > 0 && s_num < 100 && e_num > 0 && e_num < 10000 {
                            return Some((s_num, e_num));
                        }
                    }
                }
            }
        }

        i += 1;
    }

    let upper = text.to_ascii_uppercase();
    if let Some(season_pos) = upper.find("SEASON ") {
        let after_season = &upper[season_pos + 7..];
        let s_digits: String = after_season
            .chars()
            .skip_while(|c| *c == ' ')
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(s_num) = s_digits.parse::<usize>() {
            if let Some(ep_pos) = upper.find("EPISODE ") {
                let after_ep = &upper[ep_pos + 8..];
                let e_digits: String = after_ep
                    .chars()
                    .skip_while(|c| *c == ' ')
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(e_num) = e_digits.parse::<usize>() {
                    return Some((s_num, e_num));
                }
            }
        }
    }

    if let Some(ep_pos) = upper.find("EPISODE ") {
        let after = &upper[ep_pos + 8..];
        let digits: String = after
            .chars()
            .skip_while(|c| *c == ' ')
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(e_num) = digits.parse::<usize>() {
            return Some((1, e_num));
        }
    }

    None
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackSource {
    pub provider: ProviderKind,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub subtitle: Option<String>,
    pub source_label: String,
    #[serde(default)]
    pub max_height: Option<u64>,
}

impl PlaybackSource {
    pub fn bare(provider: ProviderKind, url: impl Into<String>, subtitle: Option<String>) -> Self {
        Self {
            provider,
            url: url.into(),
            headers: Vec::new(),
            subtitle,
            source_label: provider.label().to_string(),
            max_height: None,
        }
    }
}
#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderError {
    #[error("Network connection failed: {0}")]
    Network(String),
    #[error("Rate limited by provider")]
    RateLimited(Option<u64>),
    #[error("Item not found on provider")]
    NotFound,
    #[error("Failed to parse response: {0}")]
    Parsing(String),
    #[error("Provider is temporarily unavailable: {0}")]
    Unavailable(String),
}

impl ProviderError {
    pub fn user_message(&self, provider: ProviderKind) -> String {
        let label = match provider {
            ProviderKind::BdixCircleFtp => "CircleFTP",
            ProviderKind::BdixDhakaFlix => "DhakaFlix",
            _ => provider.label(),
        };

        match self {
            Self::Network(msg) => {
                if provider.is_bdix() {
                    format!("{label} unreachable: requires BDIX network.")
                } else {
                    let lower = msg.to_ascii_lowercase();
                    if lower.contains("timed out") || lower.contains("timeout") {
                        format!("{label} timed out.")
                    } else {
                        format!("Cannot reach {label}.")
                    }
                }
            }
            Self::RateLimited(secs) => match secs {
                Some(s) => format!("Rate limited. Wait {s}s."),
                None => "Rate limited. Try later.".to_string(),
            },
            Self::NotFound => "No results found.".to_string(),
            Self::Parsing(_) => format!("{label} parse error."),
            Self::Unavailable(msg) => {
                let trimmed = msg.trim();
                if let Some(status) = trimmed.strip_prefix("HTTP status ") {
                    format!("{label} error ({status}).")
                } else if trimmed.is_empty() {
                    format!("{label} unavailable.")
                } else {
                    format!("{label} unavailable: {trimmed}")
                }
            }
        }
    }
}

impl From<String> for ProviderError {
    fn from(msg: String) -> Self {
        Self::Unavailable(msg)
    }
}

impl From<&str> for ProviderError {
    fn from(msg: &str) -> Self {
        Self::Unavailable(msg.to_string())
    }
}

pub fn strip_emojis(input: &str) -> String {
    input
        .chars()
        .filter(|&c| {
            let u = c as u32;
            !((0x1F000..=0x1FAFF).contains(&u)
                || (0x2600..=0x27BF).contains(&u)
                || (0x2300..=0x23FF).contains(&u)
                || (0x2B00..=0x2BFF).contains(&u)
                || (0xFE00..=0xFE0F).contains(&u)
                || u == 0x200D)
        })
        .collect::<String>()
}

pub fn clean_stream_text(input: &str) -> String {
    let without_emojis = strip_emojis(input);
    let mut cleaned = String::new();
    let mut last_was_space = false;
    for c in without_emojis.chars() {
        if c.is_whitespace() {
            if !last_was_space && !cleaned.is_empty() {
                cleaned.push(' ');
                last_was_space = true;
            }
        } else {
            cleaned.push(c);
            last_was_space = false;
        }
    }
    cleaned.trim().to_string()
}

pub fn extract_4digit_year(raw: &str) -> String {
    raw.as_bytes()
        .windows(4)
        .find(|window| window.iter().all(u8::is_ascii_digit) && matches!(window[0], b'1' | b'2'))
        .and_then(|window| std::str::from_utf8(window).ok())
        .map(str::to_string)
        .unwrap_or_default()
}

pub fn parse_size_bytes(text: &str) -> Option<u64> {
    let parts: Vec<&str> = text.split_whitespace().collect();
    for i in 0..parts.len() {
        let clean = parts[i].trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        if let Ok(num) = clean.parse::<f64>()
            && i + 1 < parts.len()
        {
            let unit = parts[i + 1]
                .trim_matches(|c: char| !c.is_ascii_alphabetic())
                .to_ascii_uppercase();
            match unit.as_str() {
                "TB" | "TIB" | "T" => return Some((num * 1_099_511_627_776.0) as u64),
                "GB" | "GIB" | "G" => return Some((num * 1_073_741_824.0) as u64),
                "MB" | "MIB" | "M" => return Some((num * 1_048_576.0) as u64),
                "KB" | "KIB" | "K" => return Some((num * 1_024.0) as u64),
                _ => {}
            }
        }
        let upper = clean.to_ascii_uppercase();
        for (suffix, multiplier) in [
            ("TIB", 1_099_511_627_776.0),
            ("TB", 1_099_511_627_776.0),
            ("GIB", 1_073_741_824.0),
            ("GB", 1_073_741_824.0),
            ("MIB", 1_048_576.0),
            ("MB", 1_048_576.0),
            ("KIB", 1_024.0),
            ("KB", 1_024.0),
        ] {
            if let Some(num_str) = upper.strip_suffix(suffix)
                && let Ok(num) = num_str.parse::<f64>()
            {
                return Some((num * multiplier) as u64);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_release_resolution_parsing() {
        let make_release = |q: Option<&str>| Release {
            provider: ProviderKind::BdixCircleFtp,
            filename: "Test.mkv".to_string(),
            quality: q.map(|s| s.to_string()),
            codec: None,
            language: None,
            size_bytes: None,
            season: None,
            episode: None,
            mirrors: Vec::new(),
            resource_id: None,
        };

        assert_eq!(make_release(Some("4K")).resolution_u64(), 2160);
        assert_eq!(make_release(Some("4k")).resolution_u64(), 2160);
        assert_eq!(make_release(Some("2160p")).resolution_u64(), 2160);
        assert_eq!(make_release(Some("1080p")).resolution_u64(), 1080);
        assert_eq!(make_release(None).resolution_u64(), 0);
        assert_eq!(make_release(Some("HD")).resolution_u64(), 720);
        assert_eq!(parse_resolution("Fun4Kids.720p"), Some(720));
        assert_eq!(parse_resolution("Movie.480p.HDrip"), Some(480));
        assert_eq!(parse_resolution("x264 1080"), Some(1080));
        assert_eq!(parse_resolution("Movie.1920x1080.mkv"), Some(1080));
        assert_eq!(parse_resolution("Movie.1280x720.mkv"), Some(720));
        assert_eq!(parse_resolution("Movie720p.mkv"), Some(720));
        assert_eq!(parse_resolution("Movie1080p.WEB.mkv"), Some(1080));
        assert_eq!(parse_resolution("Movie.FHD.mkv"), Some(1080));
        assert_eq!(parse_resolution("Movie.SD.mkv"), Some(480));
        assert_eq!(parse_resolution("Apollo.720.2024.480p.mkv"), Some(480));
        assert_eq!(parse_resolution("Unknown.Release.Title"), None);
    }

    #[test]
    fn test_provider_error_user_message_concise() {
        let bdix_net_err = ProviderError::Network("tcp connect error: operation timed out".into());
        assert_eq!(
            bdix_net_err.user_message(ProviderKind::BdixCircleFtp),
            "CircleFTP unreachable: requires BDIX network."
        );
        assert_eq!(
            bdix_net_err.user_message(ProviderKind::BdixDhakaFlix),
            "DhakaFlix unreachable: requires BDIX network."
        );

        let timeout_err = ProviderError::Network("operation timed out".into());
        assert_eq!(
            timeout_err.user_message(ProviderKind::MovieBox),
            "MovieBox timed out."
        );

        let connect_err = ProviderError::Network("dns lookup failed".into());
        assert_eq!(
            connect_err.user_message(ProviderKind::FourKHdHub),
            "Cannot reach 4KHDHub."
        );

        let rate_limit = ProviderError::RateLimited(Some(30));
        assert_eq!(
            rate_limit.user_message(ProviderKind::MovieBox),
            "Rate limited. Wait 30s."
        );

        let not_found = ProviderError::NotFound;
        assert_eq!(
            not_found.user_message(ProviderKind::MovieBox),
            "No results found."
        );

        let http_status = ProviderError::Unavailable("HTTP status 502".into());
        assert_eq!(
            http_status.user_message(ProviderKind::FourKHdHub),
            "4KHDHub error (502)."
        );
    }

    #[test]
    fn test_parse_size_bytes_formats_and_units() {
        assert_eq!(parse_size_bytes("1.5 GB"), Some(1_610_612_736));
        assert_eq!(parse_size_bytes("2 GiB"), Some(2_147_483_648));
        assert_eq!(parse_size_bytes("450MB"), Some(471_859_200));
        assert_eq!(parse_size_bytes("512 KB"), Some(524_288));
        assert_eq!(parse_size_bytes("1 TB"), Some(1_099_511_627_776));
        assert_eq!(parse_size_bytes("💾 2.25 GB ⚡"), Some(2_415_919_104));
        assert_eq!(parse_size_bytes("No size here"), None);
        assert_eq!(parse_size_bytes(""), None);
    }

    #[test]
    fn test_has_languages_single_cross_subject_dub() {
        let make_with =
            |provider: ProviderKind, value: &str, dubs: Vec<AudioTrackOption>| MediaDetails {
                has_resource: None,
                id: ProviderMediaId {
                    provider,
                    value: value.to_string(),
                },
                title: "Test".to_string(),
                media_type: MediaType::Series,
                year: None,
                description: None,
                tagline: None,
                imdb_rating: None,
                director: None,
                stars: None,
                prints: None,
                audios: None,
                poster_url: None,
                duration: None,
                genres: vec![],
                seasons: vec![],
                dubs,
            };
        let make =
            |dubs: Vec<AudioTrackOption>| make_with(ProviderKind::MovieBox, "sub_main", dubs);
        let dub = |subject_id: &str| AudioTrackOption {
            subject_id: subject_id.to_string(),
            language: "English".to_string(),
            label: "English".to_string(),
        };
        assert!(!make(vec![]).has_languages());
        assert!(!make(vec![dub("sub_main")]).has_languages());
        assert!(!make(vec![dub("")]).has_languages());
        assert!(make(vec![dub("sub_other")]).has_languages());
        assert!(make(vec![dub("sub_main"), dub("sub_other")]).has_languages());
        assert!(
            !make_with(
                ProviderKind::Dramachi,
                "sub_main",
                vec![dub("sub_main::rip")],
            )
            .has_languages()
        );
        assert!(
            make_with(
                ProviderKind::Dramachi,
                "sub_main",
                vec![dub("sub_main::rip"), dub("sub_other::rip")],
            )
            .has_languages()
        );
    }

    #[test]
    fn test_media_details_sibling_ids_deduplicates_and_sorts() {
        let details = MediaDetails {
            has_resource: None,
            id: ProviderMediaId {
                provider: ProviderKind::MovieBox,
                value: "sub_main".to_string(),
            },
            title: "Test".to_string(),
            media_type: MediaType::Series,
            year: None,
            description: None,
            tagline: None,
            imdb_rating: None,
            director: None,
            stars: None,
            prints: None,
            audios: None,
            poster_url: None,
            duration: None,
            genres: vec![],
            seasons: vec![],
            dubs: vec![
                AudioTrackOption {
                    subject_id: "sub_hi".to_string(),
                    language: "Hindi".to_string(),
                    label: "Hindi".to_string(),
                },
                AudioTrackOption {
                    subject_id: "sub_main".to_string(),
                    language: "English".to_string(),
                    label: "English".to_string(),
                },
                AudioTrackOption {
                    subject_id: String::new(),
                    language: "Empty".to_string(),
                    label: "Empty".to_string(),
                },
            ],
        };
        assert_eq!(
            details.sibling_ids(),
            vec!["sub_hi".to_string(), "sub_main".to_string()]
        );
    }
}
