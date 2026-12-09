//! Short samples. For some titles MovieBox answers the HD (DASH) streams with a manifest that
//! holds only the first 15 minutes, while the lower qualities (plain files) are full length.
//! The manifest itself says so (`mediaPresentationDuration="PT15M"`), so the player would show a
//! 15:00 total and stop there. HLS playlists are measured the same way (their `#EXTINF` total).
//! Playback and downloads use this check to prefer a full-length stream and to say why; nothing
//! here changes what is requested from the provider.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use moviebox_tui::providers::{PlaybackSource, ProviderKind, ResolutionIntent};
use moviebox_tui::service::MovieBoxService;

use crate::core::{MovieBoxCore, cached_details, is_http_url};
use crate::error::CoreError;
use crate::registry::RegisteredStream;
use crate::runtime::run;
use crate::stream_info::{fetch_manifest, host_of, summarize_dash_manifest};
use crate::types::StreamFormat;

/// MovieBox's samples last exactly this long.
const SAMPLE_SECS: f64 = 15.0 * 60.0;
/// Longest declared length still treated as a possible sample.
const SAMPLE_MAX_SECS: f64 = 15.5 * 60.0;
/// A known runtime must be at least this much longer than the stream.
const RUNTIME_MARGIN_SECS: f64 = 5.0 * 60.0;
/// Titles shorter than this are never treated as cut.
const MIN_RUNTIME_SECS: f64 = 20.0 * 60.0;
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);

/// Whether a stream that declares `declared` seconds is only a sample of a title that runs
/// `runtime` seconds. Without a known runtime only MovieBox's exact 15:00 counts.
pub(crate) fn is_sample(declared: Option<f64>, runtime: Option<f64>) -> bool {
    let Some(declared) = declared.filter(|d| *d > 0.0) else {
        return false;
    };
    if declared > SAMPLE_MAX_SECS {
        return false;
    }
    match runtime.filter(|r| *r > 0.0) {
        Some(runtime) => runtime >= declared + RUNTIME_MARGIN_SECS && runtime >= MIN_RUNTIME_SECS,
        None => (declared - SAMPLE_SECS).abs() <= 10.0,
    }
}

/// A runtime as the provider writes it ("143m", "2h 23m", "1h", "95 min", "1:23:45", "83:12")
/// in seconds. A bare number is minutes.
pub(crate) fn parse_runtime(text: &str) -> Option<f64> {
    let text = text.trim().to_ascii_lowercase();
    if text.is_empty() {
        return None;
    }
    if text.contains(':') {
        let parts: Vec<f64> = text
            .split(':')
            .map(|p| p.trim().parse::<f64>().ok())
            .collect::<Option<_>>()?;
        let secs = match parts.as_slice() {
            [m, s] => m * 60.0 + s,
            [h, m, s] => h * 3600.0 + m * 60.0 + s,
            _ => return None,
        };
        return (secs > 0.0).then_some(secs);
    }
    if let Ok(minutes) = text.parse::<f64>() {
        return (minutes > 0.0).then_some(minutes * 60.0);
    }
    let mut secs = 0.0;
    let mut number = String::new();
    let mut seen_unit = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() || c == '.' {
            number.push(c);
            continue;
        }
        if c.is_whitespace() {
            continue;
        }
        let mut unit = String::from(c);
        while let Some(&next) = chars.peek() {
            if next.is_ascii_alphabetic() {
                unit.push(next);
                chars.next();
            } else {
                break;
            }
        }
        let value: f64 = number.parse().ok()?;
        number.clear();
        secs += value
            * match unit.as_str() {
                "h" | "hr" | "hrs" | "hour" | "hours" => 3600.0,
                "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
                "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
                _ => return None,
            };
        seen_unit = true;
    }
    if !number.is_empty() || !seen_unit {
        return None;
    }
    (secs > 0.0).then_some(secs)
}

/// The title's runtime from its (cached) details; `None` when unknown or not answered quickly.
pub(crate) async fn runtime_secs(
    service: &MovieBoxService,
    kind: ProviderKind,
    id: &str,
) -> Option<f64> {
    let details = tokio::time::timeout(CHECK_TIMEOUT, cached_details(service, kind, id, false))
        .await
        .ok()?
        .ok()?;
    details.duration.as_deref().and_then(parse_runtime)
}

/// The length a stream declares: a DASH manifest's, or a complete HLS playlist's segment
/// total. `None` for plain files, live playlists and lengths that are not declared.
pub(crate) async fn declared_secs(source: &PlaybackSource) -> Result<Option<f64>, CoreError> {
    if !is_http_url(&source.url) {
        return Ok(None);
    }
    match StreamFormat::detect(&source.url) {
        StreamFormat::Dash => {
            let xml = fetch_manifest(source).await?;
            Ok(summarize_dash_manifest(&xml, &source.url)?.total_secs())
        }
        StreamFormat::Hls => hls_declared_secs(source).await,
        StreamFormat::Progressive => Ok(None),
    }
}

/// An HLS stream's length: the playlist itself when it lists segments, else its first variant.
/// The source's headers go only to the playlist's own host.
async fn hls_declared_secs(source: &PlaybackSource) -> Result<Option<f64>, CoreError> {
    let text = fetch_manifest(source).await?;
    if let Some(secs) = hls_media_secs(&text) {
        return Ok(Some(secs));
    }
    let Some(variant) = hls_first_variant(&text, &source.url) else {
        return Ok(None);
    };
    let headers = if host_of(&variant) == host_of(&source.url) {
        source.headers.clone()
    } else {
        Vec::new()
    };
    let variant = PlaybackSource {
        url: variant,
        headers,
        ..source.clone()
    };
    Ok(hls_media_secs(&fetch_manifest(&variant).await?))
}

/// Sum of a media playlist's `#EXTINF` durations, when the playlist is complete
/// (`#EXT-X-ENDLIST`); a live or master playlist declares no length.
pub(crate) fn hls_media_secs(playlist: &str) -> Option<f64> {
    if !playlist.lines().any(|l| l.trim() == "#EXT-X-ENDLIST") {
        return None;
    }
    let total: f64 = playlist
        .lines()
        .filter_map(|l| l.trim().strip_prefix("#EXTINF:"))
        .filter_map(|rest| rest.split(',').next()?.trim().parse::<f64>().ok())
        .sum();
    (total > 0.0).then_some(total)
}

/// The first variant of a master playlist, resolved against the playlist's address.
pub(crate) fn hls_first_variant(master: &str, base: &str) -> Option<String> {
    let mut lines = master.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if line.starts_with("#EXT-X-STREAM-INF") {
            let uri = lines.find(|l| !l.is_empty() && !l.starts_with('#'))?;
            return url::Url::parse(base)
                .ok()?
                .join(uri)
                .ok()
                .map(|u| u.to_string());
        }
    }
    None
}

/// Bounded [`declared_secs`]: a failed or slow check counts as "not declared".
async fn declared_secs_quick(source: &PlaybackSource) -> Option<f64> {
    tokio::time::timeout(CHECK_TIMEOUT, declared_secs(source))
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
}

/// Whether `source` (a stream of the title `kind`/`id`) is only a short sample. The title
/// runtime is looked up only when the manifest is short, at most once per `runtime` slot.
pub(crate) async fn source_is_sample(
    service: &MovieBoxService,
    kind: ProviderKind,
    id: &str,
    source: &PlaybackSource,
    runtime: &mut Option<Option<f64>>,
) -> bool {
    let Some(declared) = declared_secs_quick(source).await else {
        return false;
    };
    if declared > SAMPLE_MAX_SECS {
        return false;
    }
    if runtime.is_none() {
        *runtime = Some(runtime_secs(service, kind, id).await);
    }
    is_sample(Some(declared), runtime.flatten())
}

/// Sample handles among `streams`. DASH manifests are fetched in parallel, once per address;
/// the title runtime is looked up only when a manifest is short. Plain files and streams that
/// cannot be checked count as full length.
async fn samples_among(
    service: MovieBoxService,
    streams: Vec<(String, Arc<RegisteredStream>)>,
) -> Vec<String> {
    let mut candidates = Vec::new();
    let mut sources: HashMap<String, PlaybackSource> = HashMap::new();
    for (handle, stream) in &streams {
        let Ok(source) = service
            .resolve_playback(&stream.release, ResolutionIntent::Playback)
            .await
        else {
            continue;
        };
        if !is_http_url(&source.url)
            || StreamFormat::detect(&source.url) == StreamFormat::Progressive
        {
            continue;
        }
        candidates.push((handle.clone(), stream.clone(), source.url.clone()));
        sources.entry(source.url.clone()).or_insert(source);
    }
    let declared: HashMap<String, Option<f64>> =
        futures::future::join_all(sources.into_iter().map(|(url, source)| async move {
            let secs = declared_secs_quick(&source).await;
            (url, secs)
        }))
        .await
        .into_iter()
        .collect();
    let short: Vec<_> = candidates
        .into_iter()
        .filter_map(|(handle, stream, url)| {
            let secs = declared.get(&url).copied().flatten()?;
            (secs > 0.0 && secs <= SAMPLE_MAX_SECS).then_some((handle, stream, secs))
        })
        .collect();
    let mut runtimes: HashMap<(ProviderKind, String), Option<f64>> = HashMap::new();
    let mut samples = Vec::new();
    for (handle, stream, secs) in short {
        let key = (stream.provider, stream.subject_id.clone());
        let runtime = match runtimes.get(&key) {
            Some(known) => *known,
            None => {
                let looked_up = runtime_secs(&service, stream.provider, &stream.subject_id).await;
                runtimes.insert(key, looked_up);
                looked_up
            }
        };
        if is_sample(Some(secs), runtime) {
            samples.push(handle);
        }
    }
    if !samples.is_empty() {
        log::info!(
            "samples | {} of {} checked streams hold only a short sample",
            samples.len(),
            streams.len()
        );
    }
    samples
}

#[uniffi::export]
impl MovieBoxCore {
    /// Which of these streams are only a short sample of their title (MovieBox serves some HD
    /// streams as 15-minute samples). Returns their handles; unknown handles, plain files and
    /// streams that cannot be checked count as full length.
    pub async fn find_samples(&self, stream_handles: Vec<String>) -> Vec<String> {
        let streams: Vec<(String, Arc<RegisteredStream>)> = stream_handles
            .into_iter()
            .filter_map(|handle| self.stream(&handle).ok().map(|stream| (handle, stream)))
            .collect();
        if streams.is_empty() {
            return Vec::new();
        }
        let service = self.service.clone();
        run(async move { Ok(samples_among(service, streams).await) })
            .await
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: f64 = 60.0;

    #[test]
    fn fifteen_minutes_of_a_long_title_is_a_sample() {
        assert!(is_sample(Some(15.0 * MIN), Some(143.0 * MIN)));
        assert!(is_sample(Some(15.0 * MIN), Some(25.0 * MIN)));
        assert!(is_sample(Some(14.0 * MIN), Some(45.0 * MIN)));
    }

    #[test]
    fn full_length_and_short_titles_are_not_samples() {
        // The whole movie.
        assert!(!is_sample(Some(143.5 * MIN), Some(143.0 * MIN)));
        // A 15-minute short whose runtime says so (also rounded).
        assert!(!is_sample(Some(15.0 * MIN), Some(15.0 * MIN)));
        assert!(!is_sample(Some(15.3 * MIN), Some(16.0 * MIN)));
        // Short titles are never "cut".
        assert!(!is_sample(Some(10.0 * MIN), Some(18.0 * MIN)));
        // Longer than any sample.
        assert!(!is_sample(Some(16.0 * MIN), Some(143.0 * MIN)));
        // Nothing declared (plain files).
        assert!(!is_sample(None, Some(143.0 * MIN)));
        assert!(!is_sample(Some(0.0), Some(143.0 * MIN)));
    }

    #[test]
    fn without_a_runtime_only_exactly_fifteen_minutes_counts() {
        assert!(is_sample(Some(900.0), None));
        assert!(is_sample(Some(903.0), None));
        assert!(is_sample(Some(906.0), None));
        assert!(!is_sample(Some(14.0 * MIN), None));
        assert!(!is_sample(Some(912.0), None));
        // A zero runtime means "unknown".
        assert!(is_sample(Some(900.0), Some(0.0)));
    }

    #[test]
    fn parses_provider_runtimes() {
        assert_eq!(parse_runtime("143m"), Some(143.0 * MIN));
        assert_eq!(parse_runtime(" 2h 23m "), Some(143.0 * MIN));
        assert_eq!(parse_runtime("2h23m"), Some(143.0 * MIN));
        assert_eq!(parse_runtime("1h"), Some(60.0 * MIN));
        assert_eq!(parse_runtime("95 min"), Some(95.0 * MIN));
        assert_eq!(parse_runtime("1 hr 5 mins"), Some(65.0 * MIN));
        assert_eq!(parse_runtime("1:23:45"), Some(5025.0));
        assert_eq!(parse_runtime("83:12"), Some(4992.0));
        assert_eq!(parse_runtime("143"), Some(143.0 * MIN));
        assert_eq!(parse_runtime("0m"), None);
        assert_eq!(parse_runtime(""), None);
        assert_eq!(parse_runtime("soon"), None);
        assert_eq!(parse_runtime("12x"), None);
        assert_eq!(parse_runtime("2h 30"), None);
    }

    #[test]
    fn hls_lengths_come_from_complete_playlists() {
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.000,\nseg1.ts\n#EXTINF:6.0,\nseg2.ts\n#EXTINF:3.5,title\nseg3.ts\n#EXT-X-ENDLIST\n";
        assert_eq!(hls_media_secs(media), Some(15.5));
        // Live (no end tag) and master playlists declare no length.
        assert_eq!(hls_media_secs("#EXTM3U\n#EXTINF:6,\nseg1.ts\n"), None);
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=1280x720\n\n720/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=400000\n480/index.m3u8\n";
        assert_eq!(hls_media_secs(master), None);
        assert_eq!(
            hls_first_variant(master, "https://cdn.example.com/hls/abc/master.m3u8?t=1").as_deref(),
            Some("https://cdn.example.com/hls/abc/720/index.m3u8")
        );
        assert_eq!(
            hls_first_variant(
                "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nhttps://other.example.net/v.m3u8\n",
                "https://cdn.example.com/m.m3u8"
            )
            .as_deref(),
            Some("https://other.example.net/v.m3u8")
        );
        assert_eq!(
            hls_first_variant(media, "https://cdn.example.com/m.m3u8"),
            None
        );
        // A 15-minute HLS sample of a long title.
        let sample: String = std::iter::once("#EXTM3U\n".to_string())
            .chain((0..151).map(|i| format!("#EXTINF:6.000,\ns{i}.ts\n")))
            .chain(std::iter::once("#EXT-X-ENDLIST\n".to_string()))
            .collect();
        assert!(is_sample(hls_media_secs(&sample), Some(155.0 * MIN)));
        assert!(is_sample(hls_media_secs(&sample), None));
    }

    #[test]
    fn a_moviebox_sample_manifest_is_recognised() {
        let xml = r#"<MPD type="static" mediaPresentationDuration="PT15M"><Period id="0" start="PT0.0S">
            <AdaptationSet contentType="video">
              <Representation id="0" height="720"><SegmentTemplate timescale="1000"><SegmentTimeline><S d="6000" r="150"/></SegmentTimeline></SegmentTemplate></Representation>
              <Representation id="1" height="480"><SegmentTemplate timescale="1000"><SegmentTimeline><S d="6000" r="150"/></SegmentTimeline></SegmentTemplate></Representation>
            </AdaptationSet></Period></MPD>"#;
        let summary = summarize_dash_manifest(xml, "https://cdn.example.com/dash/x/index.mpd")
            .expect("parses");
        assert_eq!(summary.total_secs(), Some(900.0));
        assert!(is_sample(summary.total_secs(), Some(143.0 * MIN)));
        assert!(is_sample(summary.total_secs(), None));
    }
}
