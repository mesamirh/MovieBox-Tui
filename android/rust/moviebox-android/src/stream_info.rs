//! "Stream info": the structure of a stream as the provider actually serves it, for diagnosing
//! playback problems such as a stream whose length looks wrong or that stops early.
//!
//! For DASH it fetches the manifest exactly as playback does (same headers) and summarises it:
//! static or live, total length, every period with its length, qualities and segment layout,
//! and which CDN hostnames are involved. It never returns or logs cookies, signatures, query
//! strings or full URLs — only hostnames, durations and counts.
use std::collections::BTreeSet;
use std::time::Duration;

use moviebox_tui::providers::{PlaybackSource, ResolutionIntent};
use quick_xml::events::Event;

use crate::core::{MovieBoxCore, is_http_url};
use crate::dash::parse_iso_duration;
use crate::error::CoreError;
use crate::runtime::run;
use crate::samples::{declared_secs, is_sample, runtime_secs};
use crate::types::StreamFormat;

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_MANIFEST_BYTES: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct StreamInfo {
    pub format: StreamFormat,
    /// Human-readable lines for the Stream info screen and bug reports.
    pub lines: Vec<String>,
    /// Total length the stream declares, when it declares one.
    pub total_secs: Option<f64>,
    /// DASH periods (0 for other formats).
    pub periods: u32,
    /// Only a short sample of the title (MovieBox's 15-minute HD samples).
    pub sample: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct PeriodSummary {
    pub id: Option<String>,
    pub start_secs: Option<f64>,
    pub duration_secs: Option<f64>,
    pub video_heights: BTreeSet<u32>,
    /// Video representations that declare no height.
    pub video_without_height: u32,
    pub video_sets: u32,
    pub audio_sets: u32,
    pub text_sets: u32,
    pub segment_secs: Option<f64>,
    pub timeline_secs: f64,
    pub timeline_segments: u64,
    pub open_ended_timeline: bool,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct DashSummary {
    pub dynamic: bool,
    pub presentation_secs: Option<f64>,
    pub time_shift_secs: Option<f64>,
    pub periods: Vec<PeriodSummary>,
    pub manifest_host: Option<String>,
    pub other_hosts: BTreeSet<String>,
}

impl DashSummary {
    /// The declared total: `mediaPresentationDuration`, else the sum of period lengths, else the
    /// sum of the segment timelines.
    pub fn total_secs(&self) -> Option<f64> {
        if let Some(total) = self.presentation_secs.filter(|t| *t > 0.0) {
            return Some(total);
        }
        let periods: f64 = self.periods.iter().filter_map(|p| p.duration_secs).sum();
        if periods > 0.0 {
            return Some(periods);
        }
        let timeline: f64 = self.periods.iter().map(|p| p.timeline_secs).sum();
        (timeline > 0.0).then_some(timeline)
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "Manifest: DASH, {}{}",
            if self.dynamic {
                "dynamic (live-style)"
            } else {
                "static"
            },
            self.time_shift_secs
                .map(|t| format!(", rewind window {}", clock(t)))
                .unwrap_or_default()
        )];
        lines.push(match self.total_secs() {
            Some(total) => format!("Length: {}", clock(total)),
            None => "Length: not declared".to_string(),
        });
        lines.push(format!("Periods: {}", self.periods.len()));
        for (index, period) in self.periods.iter().enumerate() {
            let mut parts = Vec::new();
            if let Some(start) = period.start_secs {
                parts.push(format!("starts {}", clock(start)));
            }
            match period.duration_secs {
                Some(d) => parts.push(format!("lasts {}", clock(d))),
                None if period.timeline_secs > 0.0 => {
                    parts.push(format!("segments cover {}", clock(period.timeline_secs)))
                }
                None => {}
            }
            if !period.video_heights.is_empty() || period.video_without_height > 0 {
                let mut heights: Vec<String> = period
                    .video_heights
                    .iter()
                    .rev()
                    .map(|h| format!("{h}p"))
                    .collect();
                if period.video_without_height > 0 {
                    heights.push(format!("{}× no size", period.video_without_height));
                }
                parts.push(format!("video {}", heights.join("/")));
            } else if period.video_sets > 0 {
                parts.push(format!("video ×{}", period.video_sets));
            }
            if period.audio_sets > 0 {
                parts.push(format!("audio ×{}", period.audio_sets));
            }
            if period.text_sets > 0 {
                parts.push(format!("text ×{}", period.text_sets));
            }
            if let Some(seg) = period.segment_secs {
                parts.push(format!("{seg:.1} s segments"));
            }
            if period.timeline_segments > 0 {
                parts.push(format!(
                    "timeline {} segments{}",
                    period.timeline_segments,
                    if period.open_ended_timeline {
                        " (open-ended)"
                    } else {
                        ""
                    }
                ));
            }
            let id = period
                .id
                .as_deref()
                .map(|id| format!(" \"{id}\""))
                .unwrap_or_default();
            lines.push(format!("• Period {}{id}: {}", index + 1, parts.join(", ")));
        }
        lines.push(match (&self.manifest_host, self.other_hosts.is_empty()) {
            (Some(host), true) => format!("Servers: {host} only"),
            (Some(host), false) => format!(
                "Servers: {host} (manifest) + {}",
                self.other_hosts
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            (None, _) => "Servers: unknown".to_string(),
        });
        lines
    }
}

/// `H:MM:SS` (or `M:SS` under an hour).
pub(crate) fn clock(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub(crate) fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
}

fn attr(tag: &quick_xml::events::BytesStart<'_>, name: &[u8]) -> Option<String> {
    tag.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

/// Structural summary of a DASH manifest fetched from `manifest_url`.
pub(crate) fn summarize_dash_manifest(
    xml: &str,
    manifest_url: &str,
) -> Result<DashSummary, CoreError> {
    let manifest_host = host_of(manifest_url);
    let mut summary = DashSummary {
        manifest_host: manifest_host.clone(),
        ..Default::default()
    };
    let note_host = |url: &str, summary: &mut DashSummary| {
        if let Some(host) = host_of(url)
            && Some(&host) != manifest_host.as_ref()
        {
            summary.other_hosts.insert(host);
        }
    };
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut adaptation_kind: Option<&'static str> = None;
    // Each `SegmentTimeline` describes one track (a whole adaptation set, or one quality when
    // every representation has its own): keep the longest instead of adding tracks together.
    let (mut set_secs, mut set_segments, mut set_open) = (0.0f64, 0u64, false);
    let mut timescale = 1u64;
    let mut in_base_url = false;
    loop {
        let event = reader.read_event().map_err(|e| CoreError::Parsing {
            detail: format!("Invalid DASH manifest ({e})."),
        })?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.local_name();
                match name.as_ref() {
                    b"MPD" => {
                        summary.dynamic = attr(tag, b"type").is_some_and(|t| t == "dynamic");
                        summary.presentation_secs = attr(tag, b"mediaPresentationDuration")
                            .and_then(|d| parse_iso_duration(&d));
                        summary.time_shift_secs =
                            attr(tag, b"timeShiftBufferDepth").and_then(|d| parse_iso_duration(&d));
                    }
                    b"Period" => summary.periods.push(PeriodSummary {
                        id: attr(tag, b"id"),
                        start_secs: attr(tag, b"start").and_then(|d| parse_iso_duration(&d)),
                        duration_secs: attr(tag, b"duration").and_then(|d| parse_iso_duration(&d)),
                        ..Default::default()
                    }),
                    b"AdaptationSet" => {
                        let content = attr(tag, b"contentType")
                            .or_else(|| attr(tag, b"mimeType"))
                            .unwrap_or_default()
                            .to_ascii_lowercase();
                        adaptation_kind = Some(if content.contains("video") {
                            "video"
                        } else if content.contains("audio") {
                            "audio"
                        } else if content.contains("text") || content.contains("subtitle") {
                            "text"
                        } else {
                            "other"
                        });
                        if let Some(period) = summary.periods.last_mut() {
                            match adaptation_kind {
                                Some("video") => period.video_sets += 1,
                                Some("audio") => period.audio_sets += 1,
                                Some("text") => period.text_sets += 1,
                                _ => {}
                            }
                        }
                    }
                    b"Representation" => {
                        let height = attr(tag, b"height").and_then(|h| h.parse::<u32>().ok());
                        let mime = attr(tag, b"mimeType").unwrap_or_default();
                        let is_video = adaptation_kind == Some("video") || mime.contains("video");
                        if let Some(period) = summary.periods.last_mut() {
                            match height {
                                Some(h) if is_video || adaptation_kind.is_none() => {
                                    period.video_heights.insert(h);
                                }
                                None if is_video => period.video_without_height += 1,
                                _ => {}
                            }
                        }
                    }
                    b"SegmentTemplate" => {
                        timescale = attr(tag, b"timescale")
                            .and_then(|t| t.parse().ok())
                            .filter(|t: &u64| *t > 0)
                            .unwrap_or(1);
                        if let (Some(d), Some(period)) = (
                            attr(tag, b"duration").and_then(|d| d.parse::<f64>().ok()),
                            summary.periods.last_mut(),
                        ) {
                            period.segment_secs.get_or_insert(d / timescale as f64);
                        }
                        for key in [b"media".as_slice(), b"initialization".as_slice()] {
                            if let Some(url) = attr(tag, key) {
                                note_host(&url, &mut summary);
                            }
                        }
                    }
                    b"SegmentTimeline" => (set_secs, set_segments, set_open) = (0.0, 0, false),
                    b"S" => {
                        let d = attr(tag, b"d")
                            .and_then(|d| d.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        let r = attr(tag, b"r")
                            .and_then(|r| r.parse::<i64>().ok())
                            .unwrap_or(0);
                        if r < 0 {
                            set_open = true;
                            set_segments += 1;
                            set_secs += d / timescale as f64;
                        } else {
                            let count = (r + 1) as u64;
                            set_segments += count;
                            set_secs += d * count as f64 / timescale as f64;
                        }
                    }
                    b"BaseURL" => in_base_url = matches!(event, Event::Start(_)),
                    _ => {}
                }
            }
            Event::Text(text) if in_base_url => {
                if let Ok(url) = text.decode() {
                    note_host(url.trim(), &mut summary);
                }
            }
            Event::End(tag) => match tag.local_name().as_ref() {
                b"BaseURL" => in_base_url = false,
                b"SegmentTimeline" => {
                    if let Some(period) = summary.periods.last_mut()
                        && set_secs > period.timeline_secs
                    {
                        period.timeline_secs = set_secs;
                        period.timeline_segments = set_segments;
                        period.open_ended_timeline = set_open;
                    }
                }
                b"AdaptationSet" => adaptation_kind = None,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(summary)
}

pub(crate) async fn fetch_manifest(source: &PlaybackSource) -> Result<String, CoreError> {
    let client = moviebox_tui::net::http_client_builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| CoreError::internal("Could not create the HTTP client."))?;
    let mut request = client.get(&source.url);
    for (name, value) in &source.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = request
        .send()
        .await
        .map_err(|e| CoreError::from_reqwest(&e))?;
    let status = response.status();
    if !status.is_success() {
        return Err(CoreError::unavailable(format!(
            "The manifest server answered HTTP {}.",
            status.as_u16()
        )));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| CoreError::from_reqwest(&e))?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(CoreError::unavailable(
            "The manifest is unexpectedly large.",
        ));
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| CoreError::Parsing {
        detail: "The manifest is not text.".to_string(),
    })
}

#[uniffi::export]
impl MovieBoxCore {
    /// What a stream really is: for DASH, the manifest structure exactly as the provider serves
    /// it to this device. Also written to the log file so it can be shared in a bug report.
    pub async fn stream_info(&self, stream_handle: String) -> Result<StreamInfo, CoreError> {
        let stream = self.stream(&stream_handle)?;
        let service = self.service.clone();
        run(async move {
            let source = tokio::time::timeout(
                RESOLVE_TIMEOUT,
                service.resolve_playback(&stream.release, ResolutionIntent::Playback),
            )
            .await
            .map_err(|_| CoreError::network("Resolving the stream took too long."))?
            .map_err(|e| CoreError::from_provider(e, stream.provider))?;
            if !is_http_url(&source.url) {
                return Err(CoreError::unavailable(
                    "The provider returned an unusable link.",
                ));
            }
            let format = StreamFormat::detect(&source.url);
            let label = format!(
                "Stream: {}",
                stream
                    .release
                    .quality
                    .as_deref()
                    .unwrap_or("unknown quality")
            );
            let runtime_and_verdict = |total: Option<f64>, runtime: Option<f64>| {
                let mut lines = Vec::new();
                if let Some(runtime) = runtime {
                    lines.push(format!(
                        "Title runtime (MovieBox details): {}",
                        clock(runtime)
                    ));
                }
                let sample = is_sample(total, runtime);
                if sample {
                    lines.push(
                        "Verdict: MovieBox sent only a 15-minute sample of this quality. \
                         The app plays a full-length quality instead."
                            .to_string(),
                    );
                }
                (lines, sample)
            };
            let info = match format {
                StreamFormat::Dash => {
                    let xml = fetch_manifest(&source).await?;
                    let summary = summarize_dash_manifest(&xml, &source.url)?;
                    let total = summary.total_secs();
                    let runtime = runtime_secs(&service, stream.provider, &stream.subject_id).await;
                    let (verdict, sample) = runtime_and_verdict(total, runtime);
                    let mut lines = vec![label];
                    lines.extend(summary.lines());
                    lines.extend(verdict);
                    StreamInfo {
                        format,
                        lines,
                        total_secs: total,
                        periods: summary.periods.len() as u32,
                        sample,
                    }
                }
                StreamFormat::Hls => {
                    let total = declared_secs(&source).await.ok().flatten();
                    let runtime = runtime_secs(&service, stream.provider, &stream.subject_id).await;
                    let (verdict, sample) = runtime_and_verdict(total, runtime);
                    let mut lines = vec![
                        label,
                        "Format: HLS playlist".to_string(),
                        match total {
                            Some(total) => format!("Length: {}", clock(total)),
                            None => {
                                "Length: not declared (live or unreadable playlist)".to_string()
                            }
                        },
                    ];
                    if let Some(host) = host_of(&source.url) {
                        lines.push(format!("Server: {host}"));
                    }
                    lines.extend(verdict);
                    StreamInfo {
                        format,
                        lines,
                        total_secs: total,
                        periods: 0,
                        sample,
                    }
                }
                StreamFormat::Progressive => {
                    let mut lines = vec![label, "Format: plain video file".to_string()];
                    if let Some(size) = stream.release.size_bytes {
                        lines.push(format!("Size: {:.0} MB", size as f64 / 1e6));
                    }
                    if let Some(host) = host_of(&source.url) {
                        lines.push(format!("Server: {host}"));
                    }
                    StreamInfo {
                        format,
                        lines,
                        total_secs: None,
                        periods: 0,
                        sample: false,
                    }
                }
            };
            log::info!("stream info | {}", info.lines.join(" | "));
            Ok(info)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://cdn.example.com/a/b/movie.mpd";

    #[test]
    fn single_period_movie() {
        let xml = r#"<MPD type="static" mediaPresentationDuration="PT2H23M33S"><Period id="0" start="PT0S">
            <AdaptationSet contentType="video"><SegmentTemplate timescale="1000" duration="6000" media="seg-$Number$.m4s" initialization="init.m4s"/>
              <Representation id="v720" height="720"/><Representation id="v480" height="480"/></AdaptationSet>
            <AdaptationSet contentType="audio"><Representation id="a"/></AdaptationSet></Period></MPD>"#;
        let s = summarize_dash_manifest(xml, URL).unwrap();
        assert_eq!(s.total_secs(), Some(8613.0));
        assert_eq!(s.periods.len(), 1);
        assert!(s.other_hosts.is_empty());
        let lines = s.lines();
        assert!(lines.contains(&"Length: 2:23:33".to_string()));
        assert!(
            lines
                .iter()
                .any(|l| l.contains("video 720p/480p") && l.contains("6.0 s segments"))
        );
        assert!(lines.contains(&"Servers: cdn.example.com only".to_string()));
    }

    #[test]
    fn multi_period_with_another_server_is_spelled_out() {
        let xml = r#"<MPD type="static"><Period id="p1" duration="PT15M">
              <AdaptationSet mimeType="video/mp4"><BaseURL>https://cdn.example.com/x/</BaseURL><Representation height="720"/></AdaptationSet></Period>
            <Period id="ad" duration="PT30S"><AdaptationSet mimeType="video/mp4"><BaseURL>https://ads.example.net/v/</BaseURL><Representation height="1080"/></AdaptationSet></Period>
            <Period id="p2" duration="PT2H8M33S"><AdaptationSet mimeType="video/mp4"><Representation height="720"/></AdaptationSet></Period></MPD>"#;
        let s = summarize_dash_manifest(xml, URL).unwrap();
        assert_eq!(s.periods.len(), 3);
        assert_eq!(s.total_secs(), Some(900.0 + 30.0 + 7713.0));
        assert!(s.other_hosts.contains("ads.example.net"));
        let lines = s.lines();
        assert!(lines.contains(&"Periods: 3".to_string()));
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("• Period 1 \"p1\"") && l.contains("lasts 15:00"))
        );
        assert!(
            lines.contains(&"Servers: cdn.example.com (manifest) + ads.example.net".to_string())
        );
    }

    #[test]
    fn live_style_timeline_manifest() {
        let xml = r#"<MPD type="dynamic" timeShiftBufferDepth="PT15M"><Period start="PT0S"><AdaptationSet contentType="video">
            <SegmentTemplate timescale="10"><SegmentTimeline><S t="0" d="60" r="149"/></SegmentTimeline></SegmentTemplate>
            <Representation height="1080"/></AdaptationSet></Period></MPD>"#;
        let s = summarize_dash_manifest(xml, URL).unwrap();
        assert!(s.dynamic);
        assert_eq!(s.total_secs(), Some(900.0)); // 150 six-second segments
        let lines = s.lines();
        assert_eq!(
            lines[0],
            "Manifest: DASH, dynamic (live-style), rewind window 15:00"
        );
        assert!(lines.iter().any(|l| l.contains("timeline 150 segments")));
    }

    #[test]
    fn video_and_audio_timelines_are_not_added_together() {
        let xml = r#"<MPD type="static" mediaPresentationDuration="PT1H"><Period>
            <AdaptationSet contentType="video"><SegmentTemplate timescale="1"><SegmentTimeline><S d="6" r="599"/></SegmentTimeline></SegmentTemplate><Representation height="720"/><Representation width="1920"/></AdaptationSet>
            <AdaptationSet contentType="audio"><SegmentTemplate timescale="1"><SegmentTimeline><S d="6" r="599"/></SegmentTimeline></SegmentTemplate><Representation/></AdaptationSet></Period></MPD>"#;
        let s = summarize_dash_manifest(xml, URL).unwrap();
        assert_eq!(s.periods[0].timeline_secs, 3600.0);
        assert_eq!(s.periods[0].timeline_segments, 600);
        assert_eq!(s.periods[0].video_without_height, 1);
        assert!(
            s.lines().iter().any(
                |l| l.contains("video 720p/1× no size") && l.contains("segments cover 1:00:00")
            )
        );
    }

    #[test]
    fn per_quality_timelines_are_not_added_together() {
        // As MovieBox serves its 15-minute samples: every quality has its own timeline.
        let xml = r#"<MPD type="static" mediaPresentationDuration="PT15M"><Period id="0" start="PT0.0S">
            <AdaptationSet contentType="video">
              <Representation id="0" height="720"><SegmentTemplate timescale="1000"><SegmentTimeline><S d="6000" r="150"/></SegmentTimeline></SegmentTemplate></Representation>
              <Representation id="1" height="480"><SegmentTemplate timescale="1000"><SegmentTimeline><S d="6000" r="150"/></SegmentTimeline></SegmentTemplate></Representation>
            </AdaptationSet>
            <AdaptationSet contentType="audio"><Representation id="2"><SegmentTemplate timescale="1000"><SegmentTimeline><S d="6000" r="150"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet>
            </Period></MPD>"#;
        let summary = summarize_dash_manifest(xml, "https://sbcdn7.example.com/dash/x/index.mpd")
            .expect("parses");
        let period = &summary.periods[0];
        assert_eq!(period.timeline_segments, 151);
        assert_eq!(clock(period.timeline_secs), "15:06");
        assert_eq!(summary.total_secs(), Some(900.0));
        assert!(
            summary
                .lines()
                .iter()
                .any(|l| l.contains("segments cover 15:06") && l.contains("video 720p/480p"))
        );
    }

    #[test]
    fn clock_formats_short_and_long_lengths() {
        assert_eq!(clock(900.0), "15:00");
        assert_eq!(clock(8613.0), "2:23:33");
        assert_eq!(clock(59.6), "1:00");
    }
}
