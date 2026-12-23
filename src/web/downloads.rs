use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncBufReadExt;
use tokio::sync::broadcast;

use crate::providers::models::{PlaybackSource, ProviderKind, ResolutionIntent};

use super::auth::{now_secs, random_hex};
use super::error::ApiError;
use super::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JobState {
    Resolving,
    Downloading,
    Paused,
    Completed,
    Failed { message: String },
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobView {
    pub id: String,
    pub title: String,
    pub provider: ProviderKind,
    pub filename: String,
    pub state: JobState,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: Option<f64>,
    pub speed_bps: f64,
    pub created_at: u64,
    pub error: Option<String>,
    pub subtitle: Option<String>,
    pub can_pause: bool,
    pub can_resume: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DownloadRequest {
    pub provider: ProviderKind,
    pub id: String,
    #[serde(default)]
    pub season: usize,
    #[serde(default)]
    pub episode: usize,
    #[serde(default)]
    pub release_index: usize,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub is_series: bool,
    #[serde(default)]
    pub subtitle: Option<String>,
}

#[derive(Clone)]
struct ResumeInfo {
    source: PlaybackSource,
    destination: PathBuf,
    is_dash: bool,
}

struct Job {
    view: JobView,
    path: Option<PathBuf>,
    cancel: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    resume: Option<ResumeInfo>,
    child: Option<tokio::process::Child>,
    active: bool,
}

impl Job {
    fn set_state(&mut self, state: JobState) {
        let running = matches!(state, JobState::Downloading);
        self.active = matches!(state, JobState::Resolving | JobState::Downloading);
        self.view.can_pause = running;
        self.view.can_resume = matches!(state, JobState::Paused);
        self.view.state = state;
    }

    fn fail(&mut self, message: String) {
        self.view.error = Some(message.clone());
        self.set_state(JobState::Failed { message });
    }
}

pub struct DownloadManager {
    jobs: Mutex<HashMap<String, Arc<Mutex<Job>>>>,
    events: broadcast::Sender<String>,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadManager {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(128);
        Self {
            jobs: Mutex::new(HashMap::new()),
            events,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.events.subscribe()
    }

    fn emit(&self, kind: &str, id: &str) {
        let payload = serde_json::json!({ "type": kind, "id": id }).to_string();
        let _ = self.events.send(payload);
    }

    fn job(&self, id: &str) -> Option<Arc<Mutex<Job>>> {
        let map = match self.jobs.lock() {
            Ok(map) => map,
            Err(poisoned) => poisoned.into_inner(),
        };
        map.get(id).cloned()
    }

    fn view_of(job: &Arc<Mutex<Job>>) -> JobView {
        match job.lock() {
            Ok(job) => job.view.clone(),
            Err(poisoned) => poisoned.into_inner().view.clone(),
        }
    }

    pub fn list(&self) -> Vec<JobView> {
        let jobs: Vec<Arc<Mutex<Job>>> = {
            let map = match self.jobs.lock() {
                Ok(map) => map,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.values().cloned().collect()
        };
        let mut views: Vec<JobView> = jobs.iter().map(Self::view_of).collect();
        views.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        views
    }

    pub fn view(&self, id: &str) -> Option<JobView> {
        self.job(id).map(|job| Self::view_of(&job))
    }

    pub fn start(
        self: &Arc<Self>,
        state: &AppState,
        req: DownloadRequest,
    ) -> Result<JobView, ApiError> {
        if req.id.trim().is_empty() {
            return Err(ApiError::bad_request("id is required"));
        }
        let id = random_hex(12);
        let title = req
            .title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| "download".to_string());
        let view = JobView {
            id: id.clone(),
            title,
            provider: req.provider,
            filename: String::new(),
            state: JobState::Resolving,
            downloaded: 0,
            total: None,
            percent: None,
            speed_bps: 0.0,
            created_at: now_secs(),
            error: None,
            subtitle: req.subtitle.clone(),
            can_pause: false,
            can_resume: false,
        };
        let job = Arc::new(Mutex::new(Job {
            view: view.clone(),
            path: None,
            cancel: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
            resume: None,
            child: None,
            active: true,
        }));
        {
            let mut map = match self.jobs.lock() {
                Ok(map) => map,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.insert(id.clone(), job.clone());
        }
        self.emit("created", &id);
        self.spawn_job(state.clone(), job, Some(req));
        Ok(view)
    }

    fn spawn_job(
        self: &Arc<Self>,
        state: AppState,
        job: Arc<Mutex<Job>>,
        request: Option<DownloadRequest>,
    ) {
        let manager = Arc::clone(self);
        tokio::spawn(async move {
            let id = {
                let j = match job.lock() {
                    Ok(j) => j,
                    Err(poisoned) => poisoned.into_inner(),
                };
                j.view.id.clone()
            };
            if let Err(err) = manager.run_job(&state, &job, request).await {
                let mut j = match job.lock() {
                    Ok(j) => j,
                    Err(poisoned) => poisoned.into_inner(),
                };
                if j.cancelled.load(Ordering::SeqCst) {
                    j.set_state(JobState::Cancelled);
                } else {
                    j.fail(err.message);
                }
            }
            manager.emit("updated", &id);
        });
    }

    async fn run_job(
        self: &Arc<Self>,
        state: &AppState,
        job: &Arc<Mutex<Job>>,
        request: Option<DownloadRequest>,
    ) -> Result<(), ApiError> {
        let (cancel, cancelled) = {
            let j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            (j.cancel.clone(), j.cancelled.clone())
        };

        let (source, destination, is_dash) = if let Some(req) = request {
            let source = super::api::resolve_source(
                &state.service,
                req.provider,
                &req.id,
                req.season,
                req.episode,
                req.release_index,
                ResolutionIntent::Download,
            )
            .await?;

            let base_dir = state.download_dir();
            tokio::fs::create_dir_all(&base_dir)
                .await
                .map_err(|e| ApiError::internal(format!("failed to create download dir: {e}")))?;

            let title = {
                let j = match job.lock() {
                    Ok(j) => j,
                    Err(poisoned) => poisoned.into_inner(),
                };
                j.view.title.clone()
            };
            let cleaned = crate::providers::moviebox::clean_moviebox_title(&title);
            let display_title = if cleaned.trim().is_empty() {
                title.as_str()
            } else {
                cleaned
            };
            let safe_title = crate::download::safe_file_stem(display_title);
            let is_series = req.is_series || req.season > 0;
            let (target_dir, base_name) = crate::download::resolve_media_target(
                &base_dir,
                &safe_title,
                is_series,
                req.season,
                req.episode,
            );
            let is_dash = crate::player::is_dash_url(&source.url);
            let extension: String = if is_dash {
                "mkv".to_string()
            } else {
                extension_from_url(&source.url)
            };
            let destination = target_dir.join(format!("{base_name}.{extension}"));
            if let Some(parent) = destination.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(|e| {
                    ApiError::internal(format!("failed to create download dir: {e}"))
                })?;
            }
            if tokio::fs::metadata(&destination)
                .await
                .is_ok_and(|meta| meta.len() > 0)
            {
                return Err(ApiError::conflict(
                    "file already exists in download directory",
                ));
            }

            let filename = destination
                .strip_prefix(&base_dir)
                .unwrap_or(&destination)
                .to_string_lossy()
                .replace('\\', "/");
            {
                let mut j = match job.lock() {
                    Ok(j) => j,
                    Err(poisoned) => poisoned.into_inner(),
                };
                j.path = Some(destination.clone());
                j.view.filename = filename;
                j.resume = Some(ResumeInfo {
                    source: source.clone(),
                    destination: destination.clone(),
                    is_dash,
                });
                j.set_state(JobState::Downloading);
            }
            self.emit("updated", &id_of(job).as_str());
            (source, destination, is_dash)
        } else {
            let info = {
                let mut j = match job.lock() {
                    Ok(j) => j,
                    Err(poisoned) => poisoned.into_inner(),
                };
                j.cancel.store(false, Ordering::SeqCst);
                j.cancelled.store(false, Ordering::SeqCst);
                j.set_state(JobState::Downloading);
                j.resume.clone()
            };
            let Some(info) = info else {
                return Err(ApiError::bad_request("nothing to resume"));
            };
            self.emit("updated", &id_of(job));
            (info.source, info.destination, info.is_dash)
        };

        if is_dash {
            self.run_ytdlp(state, job, &source, &destination, &cancel, &cancelled)
                .await
        } else {
            self.run_http(state, job, &source, &destination, &cancel, &cancelled)
                .await
        }
    }

    async fn run_http(
        self: &Arc<Self>,
        state: &AppState,
        job: &Arc<Mutex<Job>>,
        source: &PlaybackSource,
        destination: &Path,
        cancel: &Arc<AtomicBool>,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<(), ApiError> {
        let client = build_download_client(&source.headers, state);
        let job_cb = job.clone();
        let manager_cb = Arc::clone(self);
        let id = id_of(job);
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        let report = move |progress: crate::download::DownloadProgress| {
            if let Ok(mut j) = job_cb.lock() {
                j.view.downloaded = progress.downloaded;
                j.view.total = progress.total;
                j.view.speed_bps = progress.bytes_per_second;
                j.view.percent = progress
                    .total
                    .filter(|total| *total > 0)
                    .map(|total| (progress.downloaded as f64 / total as f64 * 100.0).min(100.0));
            }
            if last_emit.elapsed() >= Duration::from_millis(250) {
                last_emit = Instant::now();
                manager_cb.emit("progress", &id);
            }
        };

        let outcome =
            crate::download::download(&client, &source.url, destination, cancel.clone(), report)
                .await;

        let cleanup = {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            match outcome {
                Ok(crate::download::DownloadOutcome::Completed { bytes }) => {
                    j.view.downloaded = bytes;
                    j.view.total = Some(bytes);
                    j.view.percent = Some(100.0);
                    j.view.speed_bps = 0.0;
                    j.set_state(JobState::Completed);
                    false
                }
                Ok(crate::download::DownloadOutcome::Paused { bytes }) => {
                    j.view.downloaded = bytes;
                    j.view.speed_bps = 0.0;
                    if cancelled.load(Ordering::SeqCst) {
                        j.set_state(JobState::Cancelled);
                        true
                    } else {
                        j.set_state(JobState::Paused);
                        false
                    }
                }
                Err(err) => {
                    j.view.speed_bps = 0.0;
                    if cancelled.load(Ordering::SeqCst) {
                        j.set_state(JobState::Cancelled);
                        true
                    } else {
                        j.fail(err.user_message());
                        false
                    }
                }
            }
        };
        if cleanup {
            cleanup_partials(destination).await;
        }
        Ok(())
    }

    async fn run_ytdlp(
        self: &Arc<Self>,
        _state: &AppState,
        job: &Arc<Mutex<Job>>,
        source: &PlaybackSource,
        destination: &Path,
        cancel: &Arc<AtomicBool>,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<(), ApiError> {
        let Some(ytdlp) = crate::player::find_in_path("yt-dlp") else {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            j.fail("yt-dlp is not installed on the server (needed for DASH downloads)".to_string());
            return Ok(());
        };

        let mut cmd = tokio::process::Command::new(ytdlp);
        for (k, v) in &source.headers {
            let Some((clean_k, clean_v)) = crate::player::sanitize_header_pair(k, v, false) else {
                continue;
            };
            if clean_k.eq_ignore_ascii_case("user-agent") {
                cmd.arg("--user-agent").arg(clean_v);
            } else {
                cmd.arg("--add-header").arg(format!("{clean_k}: {clean_v}"));
            }
        }
        cmd.arg("-f")
            .arg(crate::player::ytdlp_format_selector(source.max_height))
            .arg("--newline")
            .arg("--part")
            .arg("--concurrent-fragments")
            .arg("32")
            .arg("--http-chunk-size")
            .arg("95K")
            .arg("--fragment-retries")
            .arg("10")
            .arg("--retries")
            .arg("5")
            .arg("--socket-timeout")
            .arg("30")
            .arg("-o")
            .arg(destination)
            .arg("--force-overwrites")
            .arg("--")
            .arg(&source.url)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(crate::player::CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                let mut j = match job.lock() {
                    Ok(j) => j,
                    Err(poisoned) => poisoned.into_inner(),
                };
                j.fail(format!("yt-dlp launch failed ({})", err.kind()));
                return Ok(());
            }
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            j.child = Some(child);
        }

        let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
        if let Some(stderr) = stderr {
            let tail = Arc::clone(&stderr_tail);
            tokio::spawn(async move {
                let mut lines = tokio::io::BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Ok(mut buf) = tail.lock() {
                        if buf.len() >= 20 {
                            buf.remove(0);
                        }
                        buf.push(line);
                    }
                }
            });
        }

        let id = id_of(job);
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        if let Some(stdout) = stdout {
            let mut lines = tokio::io::BufReader::new(stdout).lines();
            loop {
                if cancel.load(Ordering::SeqCst) {
                    let mut j = match job.lock() {
                        Ok(j) => j,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if let Some(child) = j.child.as_mut() {
                        let _ = child.start_kill();
                    }
                    break;
                }
                match tokio::time::timeout(Duration::from_millis(400), lines.next_line()).await {
                    Ok(Ok(Some(line))) => {
                        if let Some(percent) = parse_ytdlp_percent(&line) {
                            if let Ok(mut j) = job.lock() {
                                j.view.percent = Some(percent);
                            }
                            if last_emit.elapsed() >= Duration::from_millis(250) {
                                last_emit = Instant::now();
                                self.emit("progress", &id);
                            }
                        }
                    }
                    Ok(Ok(None)) => break,
                    Ok(Err(_)) => break,
                    Err(_) => continue,
                }
            }
        }

        let child = {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            j.child.take()
        };
        let status = match child {
            Some(mut child) => child.wait().await.ok(),
            None => None,
        };

        let completed_size = if status.is_some_and(|s| s.success()) {
            Some(
                tokio::fs::metadata(destination)
                    .await
                    .map(|m| m.len())
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        let detail = if completed_size.is_none() {
            stderr_tail
                .lock()
                .ok()
                .and_then(|buf| buf.iter().rev().find(|l| !l.trim().is_empty()).cloned())
                .unwrap_or_else(|| "yt-dlp exited with an error".to_string())
        } else {
            String::new()
        };

        let cleanup = {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            j.view.speed_bps = 0.0;
            if cancelled.load(Ordering::SeqCst) {
                j.set_state(JobState::Cancelled);
                true
            } else if cancel.load(Ordering::SeqCst) {
                j.set_state(JobState::Paused);
                false
            } else {
                match completed_size {
                    Some(size) => {
                        j.view.downloaded = size;
                        j.view.total = Some(size);
                        j.view.percent = Some(100.0);
                        j.set_state(JobState::Completed);
                    }
                    None => j.fail(detail),
                }
                false
            }
        };
        if cleanup {
            cleanup_partials(destination).await;
        }
        Ok(())
    }

    pub fn pause(&self, id: &str) -> Result<JobView, ApiError> {
        let job = self
            .job(id)
            .ok_or_else(|| ApiError::not_found("download not found"))?;
        {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            if !j.active {
                return Err(ApiError::conflict("download is not running"));
            }
            j.cancel.store(true, Ordering::SeqCst);
            if let Some(child) = j.child.as_mut() {
                let _ = child.start_kill();
            }
        }
        self.emit("updated", id);
        Ok(Self::view_of(&job))
    }

    pub fn resume(self: &Arc<Self>, state: &AppState, id: &str) -> Result<JobView, ApiError> {
        let job = self
            .job(id)
            .ok_or_else(|| ApiError::not_found("download not found"))?;
        {
            let j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            if !matches!(j.view.state, JobState::Paused) {
                return Err(ApiError::conflict("download is not paused"));
            }
        }
        self.spawn_job(state.clone(), job.clone(), None);
        Ok(Self::view_of(&job))
    }

    pub async fn cancel(&self, id: &str) -> Result<JobView, ApiError> {
        let job = self
            .job(id)
            .ok_or_else(|| ApiError::not_found("download not found"))?;
        let path = {
            let mut j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            if j.active {
                j.cancelled.store(true, Ordering::SeqCst);
                j.cancel.store(true, Ordering::SeqCst);
                if let Some(child) = j.child.as_mut() {
                    let _ = child.start_kill();
                }
                None
            } else if matches!(j.view.state, JobState::Paused) {
                j.set_state(JobState::Cancelled);
                j.path.clone()
            } else {
                return Err(ApiError::conflict(
                    "download cannot be cancelled in its current state",
                ));
            }
        };
        if let Some(path) = path {
            cleanup_partials(&path).await;
        }
        self.emit("updated", id);
        Ok(Self::view_of(&job))
    }

    pub async fn remove(&self, id: &str, delete_file: bool) -> Result<(), ApiError> {
        let job = self
            .job(id)
            .ok_or_else(|| ApiError::not_found("download not found"))?;
        let path = {
            let j = match job.lock() {
                Ok(j) => j,
                Err(poisoned) => poisoned.into_inner(),
            };
            if j.active {
                return Err(ApiError::conflict("stop the download before removing it"));
            }
            j.path.clone()
        };
        {
            let mut map = match self.jobs.lock() {
                Ok(map) => map,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.remove(id);
        }
        if delete_file && let Some(path) = path {
            cleanup_partials(&path).await;
        }
        self.emit("removed", id);
        Ok(())
    }

    pub fn file(&self, id: &str) -> Option<(PathBuf, String)> {
        let job = self.job(id)?;
        let j = match job.lock() {
            Ok(j) => j,
            Err(poisoned) => poisoned.into_inner(),
        };
        if !matches!(j.view.state, JobState::Completed) {
            return None;
        }
        let path = j.path.clone()?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some((path, name))
    }
}

fn id_of(job: &Arc<Mutex<Job>>) -> String {
    match job.lock() {
        Ok(j) => j.view.id.clone(),
        Err(poisoned) => poisoned.into_inner().view.id.clone(),
    }
}

fn extension_from_url(url: &str) -> String {
    url.split('?')
        .next()
        .and_then(|path| path.rsplit('.').next())
        .filter(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "mkv" | "webm" | "ts"
            )
        })
        .unwrap_or("mp4")
        .to_ascii_lowercase()
}

fn parse_ytdlp_percent(line: &str) -> Option<f64> {
    let rest = line.split("[download]").nth(1)?;
    let token = rest.split_whitespace().next()?;
    let value = token.strip_suffix('%')?;
    value.parse::<f64>().ok()
}

fn build_download_client(headers: &[(String, String)], state: &AppState) -> reqwest::Client {
    let mut builder = crate::net::http_client_builder_base()
        .connect_timeout(Duration::from_secs(15))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(32);
    let mut has_custom_ua = false;
    let mut header_map = reqwest::header::HeaderMap::new();
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("user-agent") {
            has_custom_ua = true;
            builder = builder.user_agent(v);
        } else if let (Ok(name), Ok(val)) = (
            reqwest::header::HeaderName::from_bytes(k.as_bytes()),
            reqwest::header::HeaderValue::from_str(v),
        ) {
            header_map.insert(name, val);
        }
    }
    if !has_custom_ua {
        builder = builder.user_agent(state.service.user_agent());
    }
    builder
        .default_headers(header_map)
        .build()
        .unwrap_or_else(|_| state.service.http_client().clone())
}

/// Removes the destination plus every partial sidecar file (`*.part`, `*.part.lock`, yt-dlp fragments).
async fn cleanup_partials(destination: &Path) {
    let _ = tokio::fs::remove_file(destination).await;
    let mut sidecars = vec![
        sidecar(destination, "part"),
        sidecar(destination, "part.lock"),
        sidecar(destination, "ytdl"),
    ];
    if let (Some(parent), Some(name)) = (destination.parent(), destination.file_name()) {
        let prefix = format!("{}.", name.to_string_lossy());
        if let Ok(mut entries) = tokio::fs::read_dir(parent).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let file_name = entry.file_name().to_string_lossy().into_owned();
                if file_name.starts_with(&prefix) && file_name != name.to_string_lossy() {
                    sidecars.push(entry.path());
                }
            }
        }
    }
    for path in sidecars {
        let _ = tokio::fs::remove_file(path).await;
    }
}

fn sidecar(destination: &Path, suffix: &str) -> PathBuf {
    let mut name = destination.as_os_str().to_os_string();
    name.push(".");
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ytdlp_progress_lines() {
        assert_eq!(
            parse_ytdlp_percent("[download]  42.5% of 100.00MiB at 1.00MiB/s"),
            Some(42.5)
        );
        assert_eq!(parse_ytdlp_percent("[download] Destination: out.mkv"), None);
        assert_eq!(parse_ytdlp_percent("noise"), None);
    }

    #[test]
    fn extension_from_url_handles_query_and_fallback() {
        assert_eq!(extension_from_url("https://x/a/b.MP4?token=1"), "mp4");
        assert_eq!(extension_from_url("https://x/a/b.mpd"), "mp4");
        assert_eq!(extension_from_url("https://x/a/b.webm"), "webm");
    }
}
