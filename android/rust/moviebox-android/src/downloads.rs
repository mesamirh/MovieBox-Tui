//! Downloads for the Android app.
//!
//! A download is described by *what* to fetch (provider, title, episode, preferred release),
//! not by a URL: every run re-lists the streams and re-resolves the chosen release, so a
//! download survives process death and expired signed URLs. Progressive files use upstream's
//! `download::download` unchanged (HTTP ranges, multi-segment, `.part` resume); DASH streams
//! use [`crate::dash`]. Kotlin drives a [`DownloadControl`] to pause and to poll progress.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use moviebox_tui::download::{DownloadOutcome, resolve_media_target, safe_file_stem};
use moviebox_tui::providers::{PlaybackSource, ProviderKind, Release, ResolutionIntent};

use crate::core::{MovieBoxCore, is_http_url};
use crate::dash::{DashOutcome, download_dash, work_dir_for};
use crate::error::CoreError;
use crate::runtime::run;
use crate::samples::source_is_sample;
use crate::types::{MediaKind, ProviderId, StreamFormat};

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DownloadPhase {
    Queued,
    Resolving,
    Downloading,
    /// Combining DASH audio and video into one file.
    Merging,
    Finished,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DownloadSnapshot {
    pub phase: DownloadPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub bytes_per_second: f64,
}

/// Shared between a running download and the app: pause requests in, progress out.
#[derive(uniffi::Object)]
pub struct DownloadControl {
    pause: Arc<AtomicBool>,
    snapshot: Mutex<DownloadSnapshot>,
}

#[uniffi::export]
impl DownloadControl {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(DownloadControl {
            pause: Arc::new(AtomicBool::new(false)),
            snapshot: Mutex::new(DownloadSnapshot {
                phase: DownloadPhase::Queued,
                downloaded_bytes: 0,
                total_bytes: None,
                bytes_per_second: 0.0,
            }),
        })
    }

    /// Asks the running download to stop at the next safe point, keeping partial data.
    pub fn request_pause(&self) {
        self.pause.store(true, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> DownloadSnapshot {
        self.snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }
}

impl DownloadControl {
    pub(crate) fn pause_requested(&self) -> bool {
        self.pause.load(Ordering::Relaxed)
    }

    pub(crate) fn pause_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.pause)
    }

    pub(crate) fn set_phase(&self, phase: DownloadPhase) {
        if let Ok(mut s) = self.snapshot.lock() {
            s.phase = phase;
        }
    }

    pub(crate) fn report(&self, downloaded: u64, total: Option<u64>, bytes_per_second: f64) {
        if let Ok(mut s) = self.snapshot.lock() {
            s.downloaded_bytes = downloaded;
            s.total_bytes = total;
            s.bytes_per_second = bytes_per_second;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DownloadRequest {
    pub provider: ProviderId,
    pub id: String,
    pub title: String,
    pub kind: MediaKind,
    /// `0` for movies.
    pub season: u32,
    /// `0` for movies.
    pub episode: u32,
    /// The release filename chosen when the download was queued; matched first.
    pub release_filename: Option<String>,
    /// Used when that exact release is gone: the best quality not above this height.
    pub preferred_height: Option<u32>,
    /// Base folder; files go to `Movies/<title>/` or `Series/<title>/Season N/` below it.
    pub output_dir: String,
    /// Fetch a subtitle in this ISO 639-1 language next to the video, when available.
    pub subtitle_language: Option<String>,
    pub sibling_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DownloadResult {
    /// `false` when the download stopped because of a pause request.
    pub completed: bool,
    pub file_path: String,
    pub subtitle_path: Option<String>,
    pub bytes: u64,
    pub release_filename: String,
    pub quality_label: Option<String>,
    /// Why another quality than the requested one was downloaded (15-minute samples), if so.
    pub note: Option<String>,
}

pub(crate) fn loopback_client() -> Result<reqwest::Client, CoreError> {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(90))
        .build()
        .map_err(|_| CoreError::internal("Could not create the download client."))
}

/// Same client shape the TUI uses for downloads: the release's headers become default
/// headers and the `User-Agent` comes from the release when present.
fn client_with_headers(
    headers: &[(String, String)],
    fallback_user_agent: &str,
) -> Result<reqwest::Client, CoreError> {
    let mut builder = moviebox_tui::net::http_client_builder_base()
        .connect_timeout(Duration::from_secs(15))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(32);
    let mut map = reqwest::header::HeaderMap::new();
    let mut has_user_agent = false;
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("user-agent") {
            has_user_agent = true;
            builder = builder.user_agent(value.as_str());
        } else if let (Ok(n), Ok(v)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            reqwest::header::HeaderValue::from_str(value),
        ) {
            map.insert(n, v);
        }
    }
    if !has_user_agent {
        builder = builder.user_agent(fallback_user_agent);
    }
    builder
        .default_headers(map)
        .build()
        .map_err(|_| CoreError::internal("Could not create the download client."))
}

/// Download candidates, preferred first: the exact filename chosen when the download was
/// queued, then qualities not above `preferred_height` (best first), then the rest (best first).
pub(crate) fn release_order<'a>(
    releases: &'a [Release],
    filename: Option<&str>,
    preferred_height: Option<u32>,
) -> Vec<&'a Release> {
    let exact = filename
        .filter(|n| !n.is_empty())
        .and_then(|name| releases.iter().find(|r| r.filename == name));
    let height = |r: &Release| {
        if r.is_multi_resolution() {
            1080
        } else {
            r.resolution_u64()
        }
    };
    let key = |r: &Release| (height(r), r.size_bytes.unwrap_or(0));
    // Reversed first so that, among equal keys, the last listed comes first (as `max_by_key`).
    let mut rest: Vec<&Release> = releases
        .iter()
        .rev()
        .filter(|r| !r.mirrors.is_empty())
        .filter(|r| exact.is_none_or(|e| !std::ptr::eq(*r, e)))
        .collect();
    rest.sort_by(|a, b| {
        let within =
            |r: &Release| preferred_height.is_none_or(|limit| height(r) <= u64::from(limit));
        within(b).cmp(&within(a)).then_with(|| key(b).cmp(&key(a)))
    });
    exact.into_iter().chain(rest).collect()
}

/// "720p is only a 15-minute sample from MovieBox, so 480p was downloaded."
fn sample_note(skipped: &[String], downloaded: Option<&str>) -> Option<String> {
    let (last, others) = skipped.split_last()?;
    let names = if others.is_empty() {
        last.clone()
    } else {
        format!("{} and {last}", others.join(", "))
    };
    let (verb, noun) = if others.is_empty() {
        ("is", "a 15-minute sample")
    } else {
        ("are", "15-minute samples")
    };
    Some(format!(
        "{names} {verb} only {noun} from MovieBox, so {} was downloaded.",
        downloaded.unwrap_or("another quality")
    ))
}

/// File extension for a progressive download, from the URL path or the release filename.
pub(crate) fn media_extension(url: &str, filename: &str) -> &'static str {
    const KNOWN: [&str; 8] = ["mkv", "mp4", "m4v", "webm", "avi", "ts", "mov", "mpg"];
    let pick = |text: &str| {
        let clean = text
            .split(['?', '#'])
            .next()
            .unwrap_or(text)
            .to_ascii_lowercase();
        let ext = clean.rsplit('.').next().unwrap_or("").to_string();
        KNOWN.iter().copied().find(|k| *k == ext)
    };
    pick(url).or_else(|| pick(filename)).unwrap_or("mp4")
}

pub(crate) fn destination_for(
    request: &DownloadRequest,
    extension: &str,
) -> Result<PathBuf, CoreError> {
    let base = Path::new(&request.output_dir);
    if request.output_dir.trim().is_empty() || !base.is_absolute() {
        return Err(CoreError::invalid(
            "The download folder must be an absolute path.",
        ));
    }
    let safe_title = safe_file_stem(&request.title);
    let (dir, stem) = resolve_media_target(
        base,
        &safe_title,
        request.kind == MediaKind::Series,
        request.season as usize,
        request.episode as usize,
    );
    Ok(dir.join(format!("{stem}.{extension}")))
}

#[uniffi::export]
impl MovieBoxCore {
    /// Runs (or resumes) a download until it completes, is paused through `control`, or
    /// fails. Cancelling the calling coroutine stops it too; partial files are kept so a
    /// later call resumes. Use [`MovieBoxCore::discard_partial_download`] to drop them.
    pub async fn download(
        &self,
        request: DownloadRequest,
        control: Arc<DownloadControl>,
    ) -> Result<DownloadResult, CoreError> {
        if request.id.trim().is_empty() {
            return Err(CoreError::invalid("Invalid title id."));
        }
        let service = self.service.clone();
        run(async move {
            control.set_phase(DownloadPhase::Resolving);
            let kind = request.provider.kind();
            let (season, episode) = (request.season as usize, request.episode as usize);
            let releases = tokio::time::timeout(
                RESOLVE_TIMEOUT,
                service.episode_streams_typed(kind, &request.id, season, episode),
            )
            .await
            .map_err(|_| CoreError::network("Listing streams took too long."))?
            .map_err(|e| CoreError::from_provider(e, kind))?;
            let candidates = release_order(
                &releases,
                request.release_filename.as_deref(),
                request.preferred_height,
            );
            if candidates.is_empty() {
                return Err(CoreError::not_found("No downloadable stream was found."));
            }
            // MovieBox serves some HD (DASH/HLS) streams as 15-minute samples: skip those for
            // the next quality, and say so.
            let mut runtime = None;
            let mut skipped = Vec::new();
            let mut first_sample = None;
            let mut picked = None;
            for candidate in candidates {
                let source = tokio::time::timeout(
                    RESOLVE_TIMEOUT,
                    service.resolve_playback(candidate, ResolutionIntent::Download),
                )
                .await
                .map_err(|_| CoreError::network("Resolving the download link took too long."))?
                .map_err(|e| CoreError::from_provider(e, kind))?;
                if !is_http_url(&source.url) {
                    return Err(CoreError::unavailable(
                        "The provider returned an unusable link.",
                    ));
                }
                if StreamFormat::detect(&source.url) != StreamFormat::Progressive
                    && source_is_sample(&service, kind, &request.id, &source, &mut runtime).await
                {
                    skipped.push(
                        candidate
                            .quality
                            .clone()
                            .unwrap_or_else(|| "HD".to_string()),
                    );
                    first_sample.get_or_insert((candidate.clone(), source));
                    continue;
                }
                picked = Some((candidate.clone(), source));
                break;
            }
            let (release, source, note) = match picked {
                Some((release, source)) => {
                    let note = sample_note(&skipped, release.quality.as_deref());
                    (release, source, note)
                }
                None => {
                    let (release, source) = first_sample
                        .ok_or_else(|| CoreError::not_found("No downloadable stream was found."))?;
                    let note = Some(
                        "MovieBox only offers a 15-minute sample of this title, so the download \
                         is 15 minutes long."
                            .to_string(),
                    );
                    (release, source, note)
                }
            };
            if let Some(note) = &note {
                log::info!("download | {note}");
            }

            let format = StreamFormat::detect(&source.url);
            let extension = if format == StreamFormat::Dash {
                "mp4"
            } else {
                media_extension(&source.url, &release.filename)
            };
            let destination = destination_for(&request, extension)?;
            if let Some(parent) = destination.parent() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|e| CoreError::from_io("Cannot create the download folder", &e))?;
            }

            let quality_label = release.quality.clone();
            let (completed, bytes) = match format {
                StreamFormat::Dash => {
                    match download_dash(&source, &destination, None, &control).await? {
                        DashOutcome::Completed { bytes } => (true, bytes),
                        DashOutcome::Paused => (false, control.snapshot().downloaded_bytes),
                    }
                }
                StreamFormat::Hls => {
                    return Err(CoreError::unavailable(
                        "HLS streams cannot be downloaded yet. Pick another stream.",
                    ));
                }
                StreamFormat::Progressive => {
                    download_progressive(&service, &source, &destination, &control).await?
                }
            };

            let subtitle_path = if completed {
                fetch_download_subtitle(&service, &request, &release, &source, &destination).await
            } else {
                None
            };
            if completed {
                control.set_phase(DownloadPhase::Finished);
            }
            Ok(DownloadResult {
                completed,
                file_path: destination.to_string_lossy().into_owned(),
                subtitle_path,
                bytes,
                release_filename: release.filename.clone(),
                quality_label,
                note,
            })
        })
        .await
    }

    /// Deletes the partial data of a download (`.part`, resume metadata, DASH work folder).
    /// Completed files are left alone.
    pub fn discard_partial_download(&self, file_path: String) {
        discard_partial(Path::new(&file_path));
    }

    /// Like [`MovieBoxCore::discard_partial_download`] for a request whose stream (and so
    /// file extension) may not have been resolved yet: removes partial artifacts of every
    /// extension for the request's target name.
    pub fn discard_partial_for(&self, request: DownloadRequest) {
        if let Ok(probe) = destination_for(&request, "probe") {
            discard_partial_for_stem(&probe);
        }
    }
}

pub(crate) fn discard_partial(path: &Path) {
    for suffix in ["part", "part.json"] {
        let mut name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        name.push(format!(".{suffix}"));
        let _ = std::fs::remove_file(path.with_file_name(name));
    }
    let _ = std::fs::remove_dir_all(work_dir_for(path));
    let _ = std::fs::remove_file(path.with_extension("mux.part"));
}

fn discard_partial_for_stem(probe: &Path) {
    let (Some(dir), Some(stem)) = (
        probe.parent(),
        probe.file_stem().map(|s| s.to_string_lossy().into_owned()),
    ) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&format!("{stem}.")) else {
            continue;
        };
        let partial =
            rest.ends_with(".part") || rest.ends_with(".part.json") || rest.ends_with(".mux.part");
        if partial {
            let _ = std::fs::remove_file(entry.path());
        } else if rest.ends_with(".dash") && entry.path().is_dir() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

async fn download_progressive(
    service: &moviebox_tui::service::MovieBoxService,
    source: &PlaybackSource,
    destination: &Path,
    control: &DownloadControl,
) -> Result<(bool, u64), CoreError> {
    let client = client_with_headers(&source.headers, service.client.user_agent())?;
    control.set_phase(DownloadPhase::Downloading);
    let outcome = moviebox_tui::download::download(
        &client,
        &source.url,
        destination,
        control.pause_flag(),
        |progress| {
            control.report(
                progress.downloaded,
                progress.total,
                progress.bytes_per_second,
            )
        },
    )
    .await
    .map_err(|e| match e {
        moviebox_tui::download::DownloadError::File(io) => {
            CoreError::from_io("Cannot write the download", &io)
        }
        moviebox_tui::download::DownloadError::Paused => CoreError::Cancelled {
            detail: "Download paused.".to_string(),
        },
        other => CoreError::network(other.user_message()),
    })?;
    Ok(match outcome {
        DownloadOutcome::Completed { bytes } => (true, bytes),
        DownloadOutcome::Paused { bytes } => (false, bytes),
    })
}

async fn fetch_download_subtitle(
    service: &moviebox_tui::service::MovieBoxService,
    request: &DownloadRequest,
    release: &Release,
    source: &PlaybackSource,
    destination: &Path,
) -> Option<String> {
    let language = request
        .subtitle_language
        .as_deref()
        .filter(|l| !l.is_empty())?;
    if release.provider != ProviderKind::MovieBox {
        return None;
    }
    let resource_id = release.resource_id.as_deref().filter(|r| !r.is_empty())?;
    let options = tokio::time::timeout(
        Duration::from_secs(15),
        service.get_ext_captions(
            &request.id,
            resource_id,
            &request.sibling_ids,
            request.season as usize,
            request.episode as usize,
        ),
    )
    .await
    .ok()?
    .ok()?;
    let chosen = options.into_iter().find(|o| {
        let label = moviebox_tui::tui::text::sanitize_language_label(&o.name);
        moviebox_tui::providers::moviebox::title::language_to_code(&label) == Some(language)
    })?;
    let fetched = service
        .download_subtitle_file(&chosen.url, &source.headers, None)
        .await
        .ok()?;
    let extension = moviebox_tui::service::subtitle_extension_from_url(&chosen.url);
    let target = destination.with_extension(format!("{language}.{extension}"));
    tokio::fs::copy(&fetched, &target).await.ok()?;
    let _ = tokio::fs::remove_file(&fetched).await;
    Some(target.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use moviebox_tui::providers::SourceMirror;

    fn release(name: &str, quality: &str, size: u64) -> Release {
        Release {
            provider: ProviderKind::MovieBox,
            filename: name.into(),
            quality: Some(quality.into()),
            codec: None,
            language: None,
            size_bytes: Some(size),
            season: None,
            episode: None,
            mirrors: vec![SourceMirror {
                label: "cdn".into(),
                resolver_url: format!("https://cdn.example/{name}"),
                headers: vec![],
                direct_file: true,
            }],
            resource_id: None,
        }
    }

    fn names(order: Vec<&Release>) -> Vec<&str> {
        order.into_iter().map(|r| r.filename.as_str()).collect()
    }

    #[test]
    fn release_order_prefers_exact_name_then_height() {
        let releases = vec![
            release("a-1080.mp4", "1080p", 900),
            release("b-720.mp4", "720p", 500),
            release("c-480.mp4", "480p", 200),
        ];
        assert_eq!(
            names(release_order(&releases, Some("c-480.mp4"), Some(1080))),
            ["c-480.mp4", "a-1080.mp4", "b-720.mp4"]
        );
        assert_eq!(
            names(release_order(&releases, Some("gone.mp4"), Some(720))),
            ["b-720.mp4", "c-480.mp4", "a-1080.mp4"]
        );
        assert_eq!(
            names(release_order(&releases, None, Some(360))),
            ["a-1080.mp4", "b-720.mp4", "c-480.mp4"]
        );
        assert_eq!(
            names(release_order(&releases, None, None)),
            ["a-1080.mp4", "b-720.mp4", "c-480.mp4"]
        );
        assert!(release_order(&[], None, None).is_empty());
    }

    #[test]
    fn release_order_breaks_ties_like_before() {
        // Equal height and size: the later listing wins, as `max_by_key` picked it.
        let releases = vec![
            release("first-720.mp4", "720p", 500),
            release("second-720.mp4", "720p", 500),
            release("big-720.mp4", "720p", 800),
        ];
        assert_eq!(
            names(release_order(&releases, None, Some(1080))),
            ["big-720.mp4", "second-720.mp4", "first-720.mp4"]
        );
    }

    #[test]
    fn sample_notes_name_what_was_skipped() {
        assert_eq!(sample_note(&[], Some("480p")), None);
        assert_eq!(
            sample_note(&["720p".into()], Some("480p")).as_deref(),
            Some("720p is only a 15-minute sample from MovieBox, so 480p was downloaded.")
        );
        assert_eq!(
            sample_note(&["1080p".into(), "720p".into()], None).as_deref(),
            Some(
                "1080p and 720p are only 15-minute samples from MovieBox, so another quality \
                 was downloaded."
            )
        );
    }

    #[test]
    fn media_extension_from_url_or_filename() {
        assert_eq!(media_extension("https://x/y/movie.MKV?sig=1", "a"), "mkv");
        assert_eq!(
            media_extension("https://x/download?id=1", "Film.2020.webm"),
            "webm"
        );
        assert_eq!(media_extension("https://x/stream", "noext"), "mp4");
    }

    #[test]
    fn destinations_follow_upstream_layout() {
        let request = DownloadRequest {
            provider: ProviderId::MovieBox,
            id: "1".into(),
            title: "Show: Name?".into(),
            kind: MediaKind::Series,
            season: 2,
            episode: 5,
            release_filename: None,
            preferred_height: None,
            output_dir: "/storage/MovieBox".into(),
            subtitle_language: None,
            sibling_ids: vec![],
        };
        let path = destination_for(&request, "mkv").unwrap();
        assert_eq!(
            path,
            PathBuf::from("/storage/MovieBox/Series/Show_ Name/Season 2/Show_ Name - S02E05.mkv")
        );
        let movie = DownloadRequest {
            kind: MediaKind::Movie,
            title: "Movie".into(),
            ..request.clone()
        };
        assert_eq!(
            destination_for(&movie, "mp4").unwrap(),
            PathBuf::from("/storage/MovieBox/Movies/Movie/Movie.mp4")
        );
        let relative = DownloadRequest {
            output_dir: "relative".into(),
            ..request
        };
        assert!(destination_for(&relative, "mp4").is_err());
    }

    #[test]
    fn discard_removes_partial_artifacts_only() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Movie.mp4");
        std::fs::write(dir.path().join("Movie.mp4.part"), b"x").unwrap();
        std::fs::write(dir.path().join("Movie.mp4.part.json"), b"{}").unwrap();
        std::fs::create_dir_all(dir.path().join("Movie.mp4.dash")).unwrap();
        std::fs::write(dir.path().join("Movie.mp4.dash/video.m4s"), b"x").unwrap();
        std::fs::write(&file, b"complete").unwrap();
        discard_partial(&file);
        assert!(file.exists());
        assert!(!dir.path().join("Movie.mp4.part").exists());
        assert!(!dir.path().join("Movie.mp4.part.json").exists());
        assert!(!dir.path().join("Movie.mp4.dash").exists());
    }

    #[test]
    fn discard_for_stem_handles_any_extension() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "Movie.mkv.part",
            "Movie.mkv.part.json",
            "Movie.mp4.mux.part",
            "Movie.mkv",
            "Other.mkv.part",
        ] {
            std::fs::write(dir.path().join(name), b"x").unwrap();
        }
        std::fs::create_dir_all(dir.path().join("Movie.mp4.dash")).unwrap();
        discard_partial_for_stem(&dir.path().join("Movie.probe"));
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec!["Movie.mkv".to_string(), "Other.mkv.part".to_string()]
        );
    }

    #[test]
    fn control_reports_progress_and_pause() {
        let control = DownloadControl::new();
        assert!(!control.pause_requested());
        control.report(10, Some(100), 5.0);
        control.set_phase(DownloadPhase::Downloading);
        let snap = control.snapshot();
        assert_eq!(
            (snap.downloaded_bytes, snap.total_bytes, snap.phase),
            (10, Some(100), DownloadPhase::Downloading)
        );
        control.request_pause();
        assert!(control.pause_requested());
    }
}
