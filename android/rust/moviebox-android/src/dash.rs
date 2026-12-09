//! Offline download of MPEG-DASH streams without `yt-dlp`/`ffmpeg`.
//!
//! The manifest and every segment are fetched through an in-process [`StreamRelay`], so the
//! download gets exactly the same treatment as playback: cookie forwarding, `max_height`
//! pruning and 95 KB chunked segment requests that avoid the CDN's per-request rate limit.
//! One video and (if present) one audio representation are written to track files next to
//! the destination; progress is checkpointed per segment so a paused or interrupted download
//! resumes where it stopped — even after the stream URL was re-resolved with new cookies.
//! Finished tracks are combined by [`crate::fmp4::mux_tracks`].
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use moviebox_tui::providers::PlaybackSource;
use moviebox_tui::proxy::StreamRelay;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::downloads::{DownloadControl, DownloadPhase};
use crate::error::CoreError;

const SEGMENT_PREFETCH: usize = 4;
const SEGMENT_ATTEMPTS: u32 = 4;
const MAX_MANIFEST_BYTES: usize = 10 * 1024 * 1024;

// ---------------------------------------------------------------------------------------
// Manifest model and parsing
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SegmentTimelineEntry {
    pub t: Option<u64>,
    pub d: u64,
    pub r: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SegmentTemplate {
    pub timescale: Option<u64>,
    pub duration: Option<u64>,
    pub start_number: Option<u64>,
    pub initialization: Option<String>,
    pub media: Option<String>,
    pub timeline: Vec<SegmentTimelineEntry>,
}

impl SegmentTemplate {
    /// Child template values override the parent (AdaptationSet) values.
    fn merged_over(&self, parent: &SegmentTemplate) -> SegmentTemplate {
        SegmentTemplate {
            timescale: self.timescale.or(parent.timescale),
            duration: self.duration.or(parent.duration),
            start_number: self.start_number.or(parent.start_number),
            initialization: self
                .initialization
                .clone()
                .or_else(|| parent.initialization.clone()),
            media: self.media.clone().or_else(|| parent.media.clone()),
            timeline: if self.timeline.is_empty() {
                parent.timeline.clone()
            } else {
                self.timeline.clone()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TrackKind {
    Video,
    Audio,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Representation {
    pub id: String,
    pub bandwidth: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub kind: TrackKind,
    pub lang: Option<String>,
    pub base_url: Option<String>,
    pub template: SegmentTemplate,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Manifest {
    pub duration_secs: f64,
    pub base_url: Option<String>,
    pub representations: Vec<Representation>,
}

/// Parses `PT1H2M3.5S` style durations.
pub(crate) fn parse_iso_duration(value: &str) -> Option<f64> {
    let rest = value.trim().strip_prefix('P')?;
    let (date_part, time_part) = match rest.split_once('T') {
        Some((d, t)) => (d, t),
        None => (rest, ""),
    };
    let mut total = 0.0;
    let mut number = String::new();
    for ch in date_part.chars() {
        match ch {
            '0'..='9' | '.' => number.push(ch),
            'D' => {
                total += number.parse::<f64>().ok()? * 86_400.0;
                number.clear();
            }
            'Y' | 'M' | 'W' => return None,
            _ => return None,
        }
    }
    for ch in time_part.chars() {
        match ch {
            '0'..='9' | '.' => number.push(ch),
            'H' => {
                total += number.parse::<f64>().ok()? * 3_600.0;
                number.clear();
            }
            'M' => {
                total += number.parse::<f64>().ok()? * 60.0;
                number.clear();
            }
            'S' => {
                total += number.parse::<f64>().ok()?;
                number.clear();
            }
            _ => return None,
        }
    }
    number.is_empty().then_some(total)
}

fn attr(tag: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    tag.attributes().flatten().find_map(|a| {
        (a.key.local_name().as_ref() == name)
            .then(|| a.unescape_value().ok().map(|v| v.into_owned()))
            .flatten()
    })
}

fn attr_u64(tag: &BytesStart<'_>, name: &[u8]) -> Option<u64> {
    attr(tag, name).and_then(|v| v.trim().parse().ok())
}

fn kind_from(content_type: Option<&str>, mime: Option<&str>) -> Option<TrackKind> {
    let probe = content_type.or(mime)?.to_ascii_lowercase();
    if probe.starts_with("video") {
        Some(TrackKind::Video)
    } else if probe.starts_with("audio") {
        Some(TrackKind::Audio)
    } else {
        Some(TrackKind::Other)
    }
}

fn template_from(tag: &BytesStart<'_>) -> SegmentTemplate {
    SegmentTemplate {
        timescale: attr_u64(tag, b"timescale"),
        duration: attr_u64(tag, b"duration"),
        start_number: attr_u64(tag, b"startNumber"),
        initialization: attr(tag, b"initialization"),
        media: attr(tag, b"media"),
        timeline: Vec::new(),
    }
}

/// Parses the subset of MPD that static VOD streams use: the first `Period`, its
/// AdaptationSets and Representations, `SegmentTemplate` (numbered or with a
/// `SegmentTimeline`) and `BaseURL`s.
pub(crate) fn parse_manifest(xml: &str) -> Result<Manifest, CoreError> {
    #[derive(Default)]
    struct AdaptationCtx {
        kind: Option<TrackKind>,
        lang: Option<String>,
        template: SegmentTemplate,
        base_url: Option<String>,
    }
    struct RepCtx {
        rep: Representation,
        own_template: Option<SegmentTemplate>,
    }

    let mut reader = quick_xml::Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut duration_secs = 0.0;
    let mut mpd_base: Option<String> = None;
    let mut period_seen = 0u32;
    let mut adaptation: Option<AdaptationCtx> = None;
    let mut rep: Option<RepCtx> = None;
    let mut in_timeline_for_rep = false;
    let mut reading_base_url = false;
    let mut representations = Vec::new();

    let parse_err = |e: quick_xml::Error| CoreError::Parsing {
        detail: format!("Invalid DASH manifest ({e})."),
    };

    loop {
        let event = reader.read_event().map_err(parse_err)?;
        let (tag, is_empty) = match &event {
            Event::Start(t) => (Some(t.clone()), false),
            Event::Empty(t) => (Some(t.clone()), true),
            _ => (None, false),
        };
        if let Some(tag) = tag {
            let name = tag.local_name();
            match name.as_ref() {
                b"MPD" => {
                    duration_secs = attr(&tag, b"mediaPresentationDuration")
                        .and_then(|d| parse_iso_duration(&d))
                        .unwrap_or(0.0);
                }
                b"Period" => {
                    period_seen += 1;
                    if period_seen == 1
                        && duration_secs == 0.0
                        && let Some(d) =
                            attr(&tag, b"duration").and_then(|d| parse_iso_duration(&d))
                    {
                        duration_secs = d;
                    }
                }
                _ if period_seen > 1 => {}
                b"AdaptationSet" => {
                    adaptation = Some(AdaptationCtx {
                        kind: kind_from(
                            attr(&tag, b"contentType").as_deref(),
                            attr(&tag, b"mimeType").as_deref(),
                        ),
                        lang: attr(&tag, b"lang"),
                        ..Default::default()
                    });
                }
                b"Representation" => {
                    let parent_kind = adaptation.as_ref().and_then(|a| a.kind.clone());
                    let kind = parent_kind
                        .or_else(|| kind_from(None, attr(&tag, b"mimeType").as_deref()))
                        .unwrap_or(TrackKind::Other);
                    let ctx = RepCtx {
                        rep: Representation {
                            id: attr(&tag, b"id").unwrap_or_default(),
                            bandwidth: attr_u64(&tag, b"bandwidth").unwrap_or(0),
                            width: attr_u64(&tag, b"width").and_then(|v| u32::try_from(v).ok()),
                            height: attr_u64(&tag, b"height").and_then(|v| u32::try_from(v).ok()),
                            kind,
                            lang: attr(&tag, b"lang")
                                .or_else(|| adaptation.as_ref().and_then(|a| a.lang.clone())),
                            base_url: adaptation.as_ref().and_then(|a| a.base_url.clone()),
                            template: SegmentTemplate::default(),
                        },
                        own_template: None,
                    };
                    if is_empty {
                        let mut r = ctx.rep;
                        r.template = adaptation
                            .as_ref()
                            .map(|a| a.template.clone())
                            .unwrap_or_default();
                        representations.push(r);
                    } else {
                        rep = Some(ctx);
                    }
                }
                b"SegmentTemplate" => {
                    let template = template_from(&tag);
                    if let Some(r) = rep.as_mut() {
                        r.own_template = Some(template);
                        in_timeline_for_rep = true;
                    } else if let Some(a) = adaptation.as_mut() {
                        a.template = template;
                        in_timeline_for_rep = false;
                    }
                }
                b"S" => {
                    let entry = SegmentTimelineEntry {
                        t: attr_u64(&tag, b"t"),
                        d: attr_u64(&tag, b"d").unwrap_or(0),
                        r: attr(&tag, b"r")
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0),
                    };
                    if in_timeline_for_rep {
                        if let Some(t) = rep.as_mut().and_then(|r| r.own_template.as_mut()) {
                            t.timeline.push(entry);
                        }
                    } else if let Some(a) = adaptation.as_mut() {
                        a.template.timeline.push(entry);
                    }
                }
                b"BaseURL" if !is_empty => reading_base_url = true,
                _ => {}
            }
            continue;
        }
        match event {
            Event::Text(text) if reading_base_url => {
                let value = text
                    .decode()
                    .map(|v| v.trim().to_string())
                    .unwrap_or_default();
                if let Some(r) = rep.as_mut() {
                    r.rep.base_url = Some(value);
                } else if let Some(a) = adaptation.as_mut() {
                    a.base_url = Some(value);
                } else if mpd_base.is_none() {
                    mpd_base = Some(value);
                }
            }
            Event::End(end) => match end.local_name().as_ref() {
                b"BaseURL" => reading_base_url = false,
                b"Representation" => {
                    if let Some(ctx) = rep.take() {
                        let parent = adaptation
                            .as_ref()
                            .map(|a| a.template.clone())
                            .unwrap_or_default();
                        let mut r = ctx.rep;
                        r.template = match ctx.own_template {
                            Some(own) => own.merged_over(&parent),
                            None => parent,
                        };
                        representations.push(r);
                    }
                    in_timeline_for_rep = false;
                }
                b"AdaptationSet" => adaptation = None,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }

    if representations.is_empty() {
        return Err(CoreError::Parsing {
            detail: "The DASH manifest has no representations.".to_string(),
        });
    }
    Ok(Manifest {
        duration_secs,
        base_url: mpd_base,
        representations,
    })
}

// ---------------------------------------------------------------------------------------
// Representation selection and segment addressing
// ---------------------------------------------------------------------------------------

/// Highest video quality not above `max_height` (the lowest one if none fits).
pub(crate) fn select_video(
    manifest: &Manifest,
    max_height: Option<u64>,
) -> Option<&Representation> {
    let videos: Vec<&Representation> = manifest
        .representations
        .iter()
        .filter(|r| r.kind == TrackKind::Video)
        .collect();
    let fits = |r: &&Representation| match (max_height, r.height) {
        (Some(limit), Some(h)) => u64::from(h) <= limit,
        _ => true,
    };
    videos
        .iter()
        .copied()
        .filter(fits)
        .max_by_key(|r| (r.height.unwrap_or(0), r.bandwidth))
        .or_else(|| {
            videos
                .iter()
                .copied()
                .min_by_key(|r| r.height.unwrap_or(u32::MAX))
        })
}

/// Best audio, preferring `language` (ISO 639 prefix match) when given.
pub(crate) fn select_audio<'a>(
    manifest: &'a Manifest,
    language: Option<&str>,
) -> Option<&'a Representation> {
    let audios: Vec<&Representation> = manifest
        .representations
        .iter()
        .filter(|r| r.kind == TrackKind::Audio)
        .collect();
    if let Some(lang) = language.filter(|l| !l.is_empty()) {
        let lang = lang.to_ascii_lowercase();
        if let Some(best) = audios
            .iter()
            .copied()
            .filter(|r| {
                r.lang
                    .as_deref()
                    .is_some_and(|l| l.to_ascii_lowercase().starts_with(&lang))
            })
            .max_by_key(|r| r.bandwidth)
        {
            return Some(best);
        }
    }
    audios.into_iter().max_by_key(|r| r.bandwidth)
}

/// Expands `$RepresentationID$`, `$Number$`, `$Number%05d$`, `$Time$`, `$Bandwidth$`, `$$`.
pub(crate) fn expand_template(
    template: &str,
    rep: &Representation,
    number: u64,
    time: u64,
) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('$') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('$') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let token = &after[..end];
        if token.is_empty() {
            out.push('$');
        } else {
            let (ident, format) = match token.split_once('%') {
                Some((i, f)) => (i, Some(f)),
                None => (token, None),
            };
            let value: Option<String> = match ident {
                "RepresentationID" => Some(rep.id.clone()),
                "Number" => Some(number.to_string()),
                "Time" => Some(time.to_string()),
                "Bandwidth" => Some(rep.bandwidth.to_string()),
                _ => None,
            };
            match value {
                Some(v) => {
                    let width = format
                        .and_then(|f| {
                            f.trim_start_matches('0')
                                .trim_end_matches('d')
                                .parse::<usize>()
                                .ok()
                        })
                        .unwrap_or(0);
                    if format.is_some_and(|f| f.starts_with('0')) {
                        out.push_str(&format!("{v:0>width$}"));
                    } else {
                        out.push_str(&format!("{v:>width$}"));
                    }
                }
                None => {
                    out.push('$');
                    out.push_str(token);
                    out.push('$');
                }
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Absolute URLs of the init segment and every media segment of `rep`.
pub(crate) fn segment_urls(
    manifest: &Manifest,
    rep: &Representation,
    manifest_url: &str,
) -> Result<(String, Vec<String>), CoreError> {
    let bad = |detail: &str| CoreError::Parsing {
        detail: detail.to_string(),
    };
    let mut base = url::Url::parse(manifest_url).map_err(|_| bad("Invalid manifest address."))?;
    for extra in [manifest.base_url.as_deref(), rep.base_url.as_deref()]
        .into_iter()
        .flatten()
    {
        if !extra.is_empty() {
            base = base
                .join(extra)
                .map_err(|_| bad("Invalid BaseURL in manifest."))?;
        }
    }
    let template = &rep.template;
    let init = template
        .initialization
        .as_deref()
        .ok_or_else(|| bad("Unsupported DASH addressing (no initialization template)."))?;
    let media = template
        .media
        .as_deref()
        .ok_or_else(|| bad("Unsupported DASH addressing (no media template)."))?;
    let timescale = template.timescale.unwrap_or(1).max(1);
    let start_number = template.start_number.unwrap_or(1);
    let resolve = |path: String| {
        base.join(&path)
            .map(|u| u.to_string())
            .map_err(|_| bad("Invalid segment address in manifest."))
    };

    let mut media_urls = Vec::new();
    if !template.timeline.is_empty() {
        let period_end = (manifest.duration_secs * timescale as f64).round() as u64;
        let mut time = 0u64;
        let mut number = start_number;
        for (index, entry) in template.timeline.iter().enumerate() {
            if let Some(t) = entry.t {
                time = t;
            }
            if entry.d == 0 {
                return Err(bad("Invalid segment timeline."));
            }
            let repeats = if entry.r >= 0 {
                entry.r as u64 + 1
            } else {
                let next_start = template
                    .timeline
                    .get(index + 1)
                    .and_then(|n| n.t)
                    .unwrap_or(period_end);
                next_start.saturating_sub(time).div_ceil(entry.d)
            };
            for _ in 0..repeats {
                media_urls.push(resolve(expand_template(media, rep, number, time))?);
                time += entry.d;
                number += 1;
                if media_urls.len() > 200_000 {
                    return Err(bad("The manifest describes too many segments."));
                }
            }
        }
    } else {
        let duration = template
            .duration
            .filter(|d| *d > 0)
            .ok_or_else(|| bad("Unsupported DASH addressing (no segment duration)."))?;
        if manifest.duration_secs <= 0.0 {
            return Err(bad("The manifest has no duration."));
        }
        let count = ((manifest.duration_secs * timescale as f64) / duration as f64).ceil() as u64;
        if count == 0 || count > 200_000 {
            return Err(bad("The manifest describes an invalid number of segments."));
        }
        for i in 0..count {
            media_urls.push(resolve(expand_template(
                media,
                rep,
                start_number + i,
                i * duration,
            ))?);
        }
    }
    let init_url = resolve(expand_template(init, rep, start_number, 0))?;
    Ok((init_url, media_urls))
}

// ---------------------------------------------------------------------------------------
// Download
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct TrackProgress {
    representation_id: String,
    segment_count: usize,
    /// Number of media segments fully written (the init segment is written first).
    segments_done: usize,
    init_done: bool,
    bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct DashState {
    version: u32,
    video: TrackProgress,
    audio: Option<TrackProgress>,
}

pub(crate) enum DashOutcome {
    Completed { bytes: u64 },
    Paused,
}

/// Working directory used while a DASH download is in progress.
pub(crate) fn work_dir_for(destination: &Path) -> PathBuf {
    let mut name = destination
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".dash");
    destination.with_file_name(name)
}

struct TrackJob {
    file: PathBuf,
    init_url: String,
    media_urls: Vec<String>,
    estimate_bytes: u64,
}

pub(crate) async fn download_dash(
    source: &PlaybackSource,
    destination: &Path,
    audio_language: Option<&str>,
    control: &DownloadControl,
) -> Result<DashOutcome, CoreError> {
    let relay = StreamRelay::start(&source.url, source.headers.clone(), None, source.max_height)
        .await
        .map_err(|e| {
            CoreError::internal(format!("Could not start the stream relay ({}).", e.kind()))
        })?;
    let manifest_url = relay.local_url(&source.url);
    let client = crate::downloads::loopback_client()?;

    let xml = fetch_text(&client, &manifest_url).await?;
    let manifest = parse_manifest(&xml)?;
    let video = select_video(&manifest, source.max_height)
        .ok_or_else(|| CoreError::unavailable("The stream has no video track."))?
        .clone();
    let audio = select_audio(&manifest, audio_language).cloned();

    let work = work_dir_for(destination);
    tokio::fs::create_dir_all(&work)
        .await
        .map_err(|e| CoreError::from_io("Cannot create the download folder", &e))?;
    let state_path = work.join("state.json");

    let (v_init, v_media) = segment_urls(&manifest, &video, &manifest_url)?;
    let mut jobs = vec![TrackJob {
        file: work.join("video.m4s"),
        init_url: v_init,
        estimate_bytes: (video.bandwidth as f64 / 8.0 * manifest.duration_secs) as u64,
        media_urls: v_media,
    }];
    if let Some(audio) = &audio {
        let (a_init, a_media) = segment_urls(&manifest, audio, &manifest_url)?;
        jobs.push(TrackJob {
            file: work.join("audio.m4s"),
            init_url: a_init,
            estimate_bytes: (audio.bandwidth as f64 / 8.0 * manifest.duration_secs) as u64,
            media_urls: a_media,
        });
    }

    let fresh = DashState {
        version: 1,
        video: TrackProgress {
            representation_id: video.id.clone(),
            segment_count: jobs[0].media_urls.len(),
            ..Default::default()
        },
        audio: audio.as_ref().map(|a| TrackProgress {
            representation_id: a.id.clone(),
            segment_count: jobs[1].media_urls.len(),
            ..Default::default()
        }),
    };
    let mut state = load_state(&state_path)
        .filter(|saved| same_layout(saved, &fresh))
        .unwrap_or(fresh);

    let estimate_total: u64 = jobs.iter().map(|j| j.estimate_bytes).sum();
    control.set_phase(DownloadPhase::Downloading);
    let started = std::time::Instant::now();
    let bytes_at_start = state.video.bytes + state.audio.as_ref().map_or(0, |a| a.bytes);

    for (index, job) in jobs.iter().enumerate() {
        let progress_bytes =
            |state: &DashState| state.video.bytes + state.audio.as_ref().map_or(0, |a| a.bytes);
        // Truncate any partially written segment from an interrupted run.
        {
            let track = if index == 0 {
                &state.video
            } else {
                state.audio.as_ref().unwrap_or(&state.video)
            };
            truncate_to(&job.file, track.bytes).await?;
        }
        if !track_mut(&mut state, index).init_done {
            let bytes = fetch_bytes(&client, &job.init_url).await?;
            append(&job.file, &bytes).await?;
            let track = track_mut(&mut state, index);
            track.init_done = true;
            track.bytes += bytes.len() as u64;
            save_state(&state_path, &state).await;
        }
        let done = track_mut(&mut state, index).segments_done;
        let last = job.media_urls.len().saturating_sub(1);
        let pending: Vec<(usize, String)> = job
            .media_urls
            .iter()
            .cloned()
            .enumerate()
            .skip(done)
            .collect();
        let mut fetches = futures::stream::iter(pending.into_iter().map(|(position, url)| {
            let client = client.clone();
            async move {
                match fetch_bytes(&client, &url).await {
                    // Duration-based addressing rounds the segment count up, so one track can
                    // end a segment earlier than the other (MovieBox: video 700 segments,
                    // audio 701 for a 3500.3 s manifest). Only the final segment may be absent.
                    Err(CoreError::NotFound { .. }) if position == last && position > 0 => {
                        Ok(Vec::new())
                    }
                    other => other,
                }
            }
        }))
        .buffered(SEGMENT_PREFETCH);

        while let Some(result) = fetches.next().await {
            let bytes = result?;
            if !bytes.is_empty() {
                append(&job.file, &bytes).await?;
            }
            let track = track_mut(&mut state, index);
            track.segments_done += 1;
            track.bytes += bytes.len() as u64;
            save_state(&state_path, &state).await;

            let downloaded = progress_bytes(&state);
            let done_segments: usize =
                state.video.segments_done + state.audio.as_ref().map_or(0, |a| a.segments_done);
            let all_segments: usize =
                state.video.segment_count + state.audio.as_ref().map_or(0, |a| a.segment_count);
            let projected = if done_segments >= 3 {
                (downloaded as f64 / done_segments as f64 * all_segments as f64) as u64
            } else {
                estimate_total
            };
            let elapsed = started.elapsed().as_secs_f64().max(0.5);
            control.report(
                downloaded,
                Some(projected.max(downloaded)),
                (downloaded - bytes_at_start) as f64 / elapsed,
            );
            if control.pause_requested() {
                return Ok(DashOutcome::Paused);
            }
        }
    }

    control.set_phase(DownloadPhase::Merging);
    let video_file = jobs[0].file.clone();
    let audio_file = jobs.get(1).map(|j| j.file.clone());
    let output = destination.to_path_buf();
    let written = tokio::task::spawn_blocking(move || {
        crate::fmp4::mux_tracks(&video_file, audio_file.as_deref(), &output)
    })
    .await
    .map_err(|_| CoreError::internal("The merge step failed."))?
    .map_err(|e| CoreError::Parsing {
        detail: format!("Could not assemble the video file ({e})."),
    })?;
    let _ = tokio::fs::remove_dir_all(&work).await;
    drop(relay);
    Ok(DashOutcome::Completed { bytes: written })
}

fn track_mut(state: &mut DashState, index: usize) -> &mut TrackProgress {
    if index == 0 {
        &mut state.video
    } else {
        state.audio.get_or_insert_with(TrackProgress::default)
    }
}

fn same_layout(saved: &DashState, fresh: &DashState) -> bool {
    let same = |a: &TrackProgress, b: &TrackProgress| {
        a.representation_id == b.representation_id && a.segment_count == b.segment_count
    };
    saved.version == fresh.version
        && same(&saved.video, &fresh.video)
        && match (&saved.audio, &fresh.audio) {
            (Some(a), Some(b)) => same(a, b),
            (None, None) => true,
            _ => false,
        }
}

fn load_state(path: &Path) -> Option<DashState> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

async fn save_state(path: &Path, state: &DashState) {
    if let Ok(json) = serde_json::to_vec(state) {
        let _ = moviebox_tui::cache::atomic_write_file_async(path, &json).await;
    }
}

async fn truncate_to(path: &Path, len: u64) -> Result<(), CoreError> {
    match tokio::fs::OpenOptions::new().write(true).open(path).await {
        Ok(file) => file
            .set_len(len)
            .await
            .map_err(|e| CoreError::from_io("Cannot resume the download", &e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && len == 0 => Ok(()),
        Err(e) => Err(CoreError::from_io("Cannot resume the download", &e)),
    }
}

async fn append(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await
        .map_err(|e| CoreError::from_io("Cannot write the download", &e))?;
    file.write_all(bytes)
        .await
        .map_err(|e| CoreError::from_io("Cannot write the download", &e))?;
    file.flush()
        .await
        .map_err(|e| CoreError::from_io("Cannot write the download", &e))
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, CoreError> {
    let bytes = fetch_bytes(client, url).await?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(CoreError::Parsing {
            detail: "The DASH manifest is too large.".to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, CoreError> {
    let mut last_error = CoreError::network("The download was interrupted.");
    for attempt in 0..SEGMENT_ATTEMPTS {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(750 * 2u64.pow(attempt - 1))).await;
        }
        match client.get(url).send().await {
            Ok(response) if response.status().is_success() => match response.bytes().await {
                Ok(bytes) => return Ok(bytes.to_vec()),
                Err(e) => last_error = CoreError::from_reqwest(&e),
            },
            Ok(response) => {
                let status = response.status().as_u16();
                last_error = match status {
                    401 | 403 | 410 => CoreError::unavailable(format!(
                        "The stream link expired (HTTP {status}). Retry to refresh it."
                    )),
                    404 => CoreError::not_found("A part of the stream is missing on the server."),
                    429 => CoreError::RateLimited {
                        detail: "The server is rate limiting downloads.".to_string(),
                        retry_after_secs: None,
                    },
                    _ => CoreError::unavailable(format!("The server returned HTTP {status}.")),
                };
                if matches!(status, 401 | 403 | 404 | 410) {
                    break;
                }
            }
            Err(e) => last_error = CoreError::from_reqwest(&e),
        }
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIEBOX_LIKE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT15M" maxSegmentDuration="PT5.0S">
 <Period id="0" start="PT0.0S">
  <AdaptationSet id="0" contentType="video" maxHeight="1080">
   <Representation id="0" mimeType="video/mp4" codecs="hev1.1.6.L120.90" bandwidth="787210" width="1920" height="1080">
    <SegmentTemplate timescale="1000000" duration="5000000" initialization="init-stream$RepresentationID$.m4s" media="chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"></SegmentTemplate>
   </Representation>
   <Representation id="1" mimeType="video/mp4" bandwidth="433677" width="1280" height="720">
    <SegmentTemplate timescale="1000000" duration="5000000" initialization="init-stream$RepresentationID$.m4s" media="chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"/>
   </Representation>
   <Representation id="2" mimeType="video/mp4" bandwidth="254429" width="854" height="480">
    <SegmentTemplate timescale="1000000" duration="5000000" initialization="init-stream$RepresentationID$.m4s" media="chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"/>
   </Representation>
  </AdaptationSet>
  <AdaptationSet id="1" contentType="audio" lang="hin">
   <Representation id="3" mimeType="audio/mp4" codecs="mp4a.40.2" bandwidth="128000" audioSamplingRate="48000">
    <SegmentTemplate timescale="1000000" duration="5000000" initialization="init-stream$RepresentationID$.m4s" media="chunk-stream$RepresentationID$-$Number%05d$.m4s" startNumber="1"/>
   </Representation>
  </AdaptationSet>
 </Period>
</MPD>"#;

    #[test]
    fn parses_iso_durations() {
        assert_eq!(parse_iso_duration("PT15M"), Some(900.0));
        assert_eq!(parse_iso_duration("PT1H2M3.5S"), Some(3723.5));
        assert_eq!(parse_iso_duration("P1DT1S"), Some(86_401.0));
        assert_eq!(parse_iso_duration("15M"), None);
        assert_eq!(parse_iso_duration("P1Y"), None);
    }

    #[test]
    fn parses_moviebox_style_manifest_and_selects_tracks() {
        let manifest = parse_manifest(MOVIEBOX_LIKE).unwrap();
        assert_eq!(manifest.duration_secs, 900.0);
        assert_eq!(manifest.representations.len(), 4);
        assert_eq!(select_video(&manifest, Some(720)).unwrap().id, "1");
        assert_eq!(select_video(&manifest, None).unwrap().id, "0");
        assert_eq!(
            select_video(&manifest, Some(240)).unwrap().id,
            "2",
            "falls back to the lowest"
        );
        let audio = select_audio(&manifest, Some("hi")).unwrap();
        assert_eq!(audio.id, "3");
        assert_eq!(audio.lang.as_deref(), Some("hin"));
    }

    #[test]
    fn numbered_template_addresses_every_segment() {
        let manifest = parse_manifest(MOVIEBOX_LIKE).unwrap();
        let video = select_video(&manifest, Some(1080)).unwrap();
        let (init, media) = segment_urls(
            &manifest,
            video,
            "http://127.0.0.1:4000/https/cdn.example/dash/abc/index.mpd",
        )
        .unwrap();
        assert_eq!(
            init,
            "http://127.0.0.1:4000/https/cdn.example/dash/abc/init-stream0.m4s"
        );
        assert_eq!(media.len(), 180);
        assert_eq!(
            media[0],
            "http://127.0.0.1:4000/https/cdn.example/dash/abc/chunk-stream0-00001.m4s"
        );
        assert_eq!(
            media[179],
            "http://127.0.0.1:4000/https/cdn.example/dash/abc/chunk-stream0-00180.m4s"
        );
    }

    #[test]
    fn timeline_templates_expand_repeats_and_times() {
        let xml = r#"<MPD mediaPresentationDuration="PT10S"><Period><BaseURL>media/</BaseURL>
          <AdaptationSet mimeType="video/mp4">
            <SegmentTemplate timescale="1000" initialization="$RepresentationID$/init.mp4" media="$RepresentationID$/$Time$.m4s">
              <SegmentTimeline><S t="0" d="4000" r="1"/><S d="2000"/></SegmentTimeline>
            </SegmentTemplate>
            <Representation id="v1" bandwidth="100" height="360"/>
          </AdaptationSet></Period></MPD>"#;
        let manifest = parse_manifest(xml).unwrap();
        let rep = &manifest.representations[0];
        let (init, media) = segment_urls(&manifest, rep, "http://h/x/index.mpd").unwrap();
        assert_eq!(init, "http://h/x/media/v1/init.mp4");
        assert_eq!(
            media,
            vec![
                "http://h/x/media/v1/0.m4s",
                "http://h/x/media/v1/4000.m4s",
                "http://h/x/media/v1/8000.m4s"
            ]
        );
    }

    #[test]
    fn negative_repeat_fills_the_period() {
        let xml = r#"<MPD mediaPresentationDuration="PT9S"><Period><AdaptationSet contentType="audio">
            <Representation id="a" bandwidth="1"><SegmentTemplate timescale="1" initialization="i" media="$Number$">
              <SegmentTimeline><S t="0" d="2" r="-1"/></SegmentTimeline></SegmentTemplate></Representation>
          </AdaptationSet></Period></MPD>"#;
        let manifest = parse_manifest(xml).unwrap();
        let (_, media) =
            segment_urls(&manifest, &manifest.representations[0], "http://h/m.mpd").unwrap();
        assert_eq!(media.len(), 5);
    }

    #[test]
    fn template_expansion_handles_formats_and_escapes() {
        let rep = Representation {
            id: "7".into(),
            bandwidth: 999,
            width: None,
            height: None,
            kind: TrackKind::Video,
            lang: None,
            base_url: None,
            template: SegmentTemplate::default(),
        };
        assert_eq!(expand_template("a$Number%05d$b", &rep, 42, 0), "a00042b");
        assert_eq!(
            expand_template("$RepresentationID$_$Bandwidth$_$Time$", &rep, 1, 77),
            "7_999_77"
        );
        assert_eq!(expand_template("cost$$", &rep, 1, 0), "cost$");
        assert_eq!(expand_template("$Unknown$", &rep, 1, 0), "$Unknown$");
    }

    #[test]
    fn rejects_unusable_manifests() {
        assert!(parse_manifest("<MPD></MPD>").is_err());
        assert!(parse_manifest("not xml at all <<<").is_err());
        let no_template = r#"<MPD mediaPresentationDuration="PT9S"><Period><AdaptationSet contentType="video">
            <Representation id="v" bandwidth="1" height="1"/></AdaptationSet></Period></MPD>"#;
        let manifest = parse_manifest(no_template).unwrap();
        assert!(segment_urls(&manifest, &manifest.representations[0], "http://h/m.mpd").is_err());
    }

    #[test]
    fn resume_state_requires_identical_layout() {
        let base = DashState {
            version: 1,
            video: TrackProgress {
                representation_id: "0".into(),
                segment_count: 180,
                ..Default::default()
            },
            audio: None,
        };
        let mut other = base.clone();
        assert!(same_layout(&base, &other));
        other.video.representation_id = "1".into();
        assert!(!same_layout(&base, &other));
        let with_audio = DashState {
            audio: Some(TrackProgress::default()),
            ..base.clone()
        };
        assert!(!same_layout(&base, &with_audio));
    }

    #[test]
    fn work_dir_sits_next_to_the_destination() {
        let dir = work_dir_for(Path::new("/x/Movies/Title/Title.mp4"));
        assert_eq!(dir, PathBuf::from("/x/Movies/Title/Title.mp4.dash"));
    }
}
