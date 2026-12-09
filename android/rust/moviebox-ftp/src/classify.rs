//! Media classification for files on FTP servers: kind by extension, movie vs. episode,
//! show title, season/episode numbers, year. Quality, codec and audio language reuse the
//! upstream BDIX heuristics (`providers::bdix::common`) so FTP and BDIX results look alike.
use moviebox_tui::providers::bdix::common::{
    detect_audio_language, detect_codec, detect_resolution,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaInfo {
    pub kind: MediaKind,
    /// Show (for episodes) or movie title derived from the file and folder names.
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub year: Option<String>,
    pub quality: Option<String>,
    pub codec: Option<String>,
    pub language: Option<String>,
}

const VIDEO: [&str; 15] = [
    "mkv", "mp4", "m4v", "avi", "webm", "ts", "m2ts", "mts", "mov", "wmv", "flv", "mpg", "mpeg",
    "3gp", "ogv",
];
const AUDIO: [&str; 10] = [
    "mp3", "aac", "flac", "m4a", "ogg", "opus", "wav", "ac3", "dts", "mka",
];
const SUBTITLE: [&str; 6] = ["srt", "vtt", "ass", "ssa", "sub", "idx"];

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn kind_of(name: &str) -> MediaKind {
    let ext = extension(name);
    if VIDEO.contains(&ext.as_str()) {
        MediaKind::Video
    } else if AUDIO.contains(&ext.as_str()) {
        MediaKind::Audio
    } else if SUBTITLE.contains(&ext.as_str()) {
        MediaKind::Subtitle
    } else {
        MediaKind::Other
    }
}

pub fn has_media_extension(name: &str) -> bool {
    kind_of(name) != MediaKind::Other
}

/// MIME type for streaming responses (players also sniff the content).
pub fn mime_type(name: &str) -> &'static str {
    match extension(name).as_str() {
        "mkv" | "mka" => "video/x-matroska",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "mov" => "video/quicktime",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mpg" | "mpeg" => "video/mpeg",
        "3gp" => "video/3gpp",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "srt" => "application/x-subrip",
        "vtt" => "text/vtt",
        "ass" | "ssa" => "text/x-ssa",
        _ => "application/octet-stream",
    }
}

fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !ext.is_empty() && ext.len() <= 5 => stem,
        _ => name,
    }
}

/// Replaces separators with spaces and collapses whitespace.
pub(crate) fn normalise_words(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Finds `S01E02`, `s1 e2`, `S01.E02` or `1x02`; returns (season, episode, byte index).
fn find_episode_marker(text: &str) -> Option<(u32, u32, usize)> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let digits_at = |mut i: usize, max: usize| -> Option<(u32, usize)> {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() && i - start < max {
            i += 1;
        }
        if i == start || (i < bytes.len() && bytes[i].is_ascii_digit()) {
            return None;
        }
        lower[start..i].parse().ok().map(|n| (n, i))
    };
    let boundary_before = |i: usize| i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
    for i in 0..bytes.len() {
        if bytes[i] == b's'
            && boundary_before(i)
            && let Some((season, mut j)) = digits_at(i + 1, 2)
        {
            while j < bytes.len() && matches!(bytes[j], b' ' | b'.' | b'_' | b'-') {
                j += 1;
            }
            if j < bytes.len()
                && bytes[j] == b'e'
                && let Some((episode, _)) = digits_at(j + 1, 3)
            {
                return Some((season, episode, i));
            }
        }
    }
    for i in 0..bytes.len() {
        if bytes[i].is_ascii_digit()
            && boundary_before(i)
            && let Some((season, j)) = digits_at(i, 2)
            && j < bytes.len()
            && bytes[j] == b'x'
            && let Some((episode, k)) = digits_at(j + 1, 3)
            && (1..=40).contains(&season)
            && k - (j + 1) >= 2
            && (k == bytes.len() || !bytes[k].is_ascii_alphanumeric())
        {
            return Some((season, episode, i));
        }
    }
    None
}

/// "Season 2" / "S02" folder names.
fn season_from_folder(folder: &str) -> Option<u32> {
    let words = normalise_words(folder).to_ascii_lowercase();
    let mut parts = words.split(' ');
    while let Some(word) = parts.next() {
        if word == "season" {
            return parts.next().and_then(|n| n.parse().ok());
        }
        if let Some(rest) = word.strip_prefix('s')
            && !rest.is_empty()
            && rest.len() <= 2
            && rest.bytes().all(|b| b.is_ascii_digit())
            && words.split(' ').count() <= 2
        {
            return rest.parse().ok();
        }
    }
    None
}

/// "Episode 3", "Ep 3", "E03" in a file name.
fn episode_from_name(name: &str) -> Option<u32> {
    let words = normalise_words(name).to_ascii_lowercase();
    let parts: Vec<&str> = words.split(' ').collect();
    for (i, word) in parts.iter().enumerate() {
        if matches!(*word, "episode" | "ep") {
            return parts.get(i + 1).and_then(|n| n.parse().ok());
        }
        if let Some(rest) = word.strip_prefix('e').or_else(|| word.strip_prefix("ep"))
            && !rest.is_empty()
            && rest.len() <= 3
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            return rest.parse().ok();
        }
    }
    None
}

fn tidy_title(raw: &str) -> String {
    let words = normalise_words(raw);
    let mut out = Vec::new();
    for word in words.split(' ') {
        let lower = word.to_ascii_lowercase();
        let is_noise = matches!(
            lower.as_str(),
            "1080p"
                | "720p"
                | "480p"
                | "2160p"
                | "4k"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
                | "hevc"
                | "webrip"
                | "web"
                | "dl"
                | "bluray"
                | "brrip"
                | "hdrip"
                | "dvdrip"
                | "hdtv"
                | "aac"
                | "dual"
                | "audio"
                | "esub"
        );
        if is_noise {
            break;
        }
        out.push(word);
    }
    out.join(" ").trim().to_string()
}

fn year_of(text: &str) -> Option<String> {
    let year = moviebox_tui::providers::models::extract_4digit_year(text);
    year.parse::<u32>()
        .ok()
        .filter(|y| (1900..=2100).contains(y))
        .map(|_| year)
}

/// Classifies `path` (full remote path, used for folder hints).
pub fn classify(path: &str) -> MediaInfo {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let name = segments.last().copied().unwrap_or(path);
    let parent = segments.len().checked_sub(2).map(|i| segments[i]);
    let grandparent = segments.len().checked_sub(3).map(|i| segments[i]);
    let file_stem = stem(name);
    let kind = kind_of(name);

    let (mut season, mut episode, mut title) = (None, None, String::new());
    if let Some((s, e, at)) = find_episode_marker(file_stem) {
        season = Some(s);
        episode = Some(e);
        title = tidy_title(&file_stem[..at]);
    } else if let Some(folder_season) = parent.and_then(season_from_folder) {
        season = Some(folder_season);
        episode = episode_from_name(file_stem);
        title = grandparent.map(tidy_title).unwrap_or_default();
    }
    if title.is_empty() {
        let source = if season.is_some() {
            parent
                .and_then(|p| season_from_folder(p).is_none().then_some(p))
                .or(grandparent)
                .unwrap_or(file_stem)
        } else {
            file_stem
        };
        title = tidy_title(source);
        if let Some(year) = year_of(&title) {
            title = title
                .split(&year)
                .next()
                .unwrap_or(&title)
                .trim()
                .to_string();
        }
    }
    if title.is_empty() {
        title = normalise_words(file_stem);
    }
    let haystack = format!("{} {}", parent.unwrap_or(""), name);
    MediaInfo {
        kind,
        title,
        season,
        episode,
        year: year_of(file_stem).or_else(|| parent.and_then(year_of)),
        quality: detect_resolution(&haystack),
        codec: detect_codec(&haystack),
        language: detect_audio_language(&haystack),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_mime_types() {
        assert_eq!(kind_of("a.MKV"), MediaKind::Video);
        assert_eq!(kind_of("a.flac"), MediaKind::Audio);
        assert_eq!(kind_of("a.srt"), MediaKind::Subtitle);
        assert_eq!(kind_of("a.iso"), MediaKind::Other);
        assert_eq!(mime_type("x.mkv"), "video/x-matroska");
        assert_eq!(mime_type("x.unknown"), "application/octet-stream");
    }

    #[test]
    fn episodes_with_sxxexx_markers() {
        let info = classify("/TV/Breaking Bad/Season 1/Breaking.Bad.S01E02.720p.HEVC.mkv");
        assert_eq!((info.season, info.episode), (Some(1), Some(2)));
        assert_eq!(info.title, "Breaking Bad");
        assert_eq!(info.quality.as_deref(), Some("720p"));
        assert_eq!(info.codec.as_deref(), Some("HEVC"));
    }

    #[test]
    fn episodes_with_nxnn_markers_but_not_resolutions() {
        let info = classify("/Shows/Friends 3x07 The One With.avi");
        assert_eq!((info.season, info.episode), (Some(3), Some(7)));
        assert_eq!(info.title, "Friends");
        let movie = classify("/Movies/Some Movie 1920x1080.mkv");
        assert_eq!(movie.season, None);
    }

    #[test]
    fn episodes_from_season_folders() {
        let info = classify("/Series/The Office/Season 2/Episode 05.mkv");
        assert_eq!((info.season, info.episode), (Some(2), Some(5)));
        assert_eq!(info.title, "The Office");
    }

    #[test]
    fn movies_with_years_and_languages() {
        let info = classify("/Movies/Hindi/Inception (2010) 1080p Hindi Dual Audio.mkv");
        assert_eq!(info.season, None);
        assert_eq!(info.title, "Inception");
        assert_eq!(info.year.as_deref(), Some("2010"));
        assert_eq!(info.quality.as_deref(), Some("1080p"));
        assert_eq!(info.language.as_deref(), Some("Hindi"));
    }

    #[test]
    fn unusual_names_do_not_panic() {
        for path in [
            "",
            "/",
            "///",
            ".mkv",
            "/a/.hidden",
            "/a/b/c.",
            "/ü/日本語 S1E1.mkv",
            "/x/S99E999999.mkv",
        ] {
            let _ = classify(path);
        }
        let info = classify("/ü/日本語 S1E1.mkv");
        assert_eq!((info.season, info.episode), (Some(1), Some(1)));
    }
}
