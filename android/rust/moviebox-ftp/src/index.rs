//! Search over an FTP server's media files.
//!
//! FTP has no search command, so the server is crawled once — breadth-first from the
//! configured start folder, bounded by depth, directory count, file count and a time
//! budget — and the resulting index of media files is cached on disk (keyed by host, port,
//! user and start folder; never the password). Searches then run locally. A crawl only ever
//! touches the single server the user configured.
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::classify::{MediaKind, kind_of, normalise_words};
use crate::session::{FtpSession, RemoteEntry};

const INDEX_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy)]
pub struct CrawlLimits {
    pub max_depth: usize,
    pub max_dirs: usize,
    pub max_files: usize,
    pub time_budget: Duration,
}

impl Default for CrawlLimits {
    fn default() -> Self {
        CrawlLimits {
            max_depth: 6,
            max_dirs: 3_000,
            max_files: 100_000,
            time_budget: Duration::from_secs(45),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedFile {
    pub path: String,
    pub size: Option<u64>,
    pub modified_secs: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FtpIndex {
    pub version: u32,
    pub key: String,
    pub built_at_secs: u64,
    /// The crawl stopped at a limit; some folders were not visited.
    pub partial: bool,
    pub scanned_dirs: u32,
    pub files: Vec<IndexedFile>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Crawls from `root` collecting video and audio files.
pub async fn build_index(
    session: &mut FtpSession,
    key: &str,
    root: &str,
    limits: CrawlLimits,
) -> FtpIndex {
    let started = Instant::now();
    let mut queue: VecDeque<(String, usize)> = VecDeque::from([(root.to_string(), 0)]);
    let mut seen_dirs = std::collections::HashSet::new();
    let mut files = Vec::new();
    let mut scanned = 0u32;
    let mut partial = false;

    while let Some((dir, depth)) = queue.pop_front() {
        if started.elapsed() > limits.time_budget
            || scanned as usize >= limits.max_dirs
            || files.len() >= limits.max_files
        {
            partial = true;
            break;
        }
        if !seen_dirs.insert(dir.clone()) {
            continue;
        }
        let entries: Vec<RemoteEntry> = match session.list(&dir).await {
            Ok(entries) => entries,
            Err(error) => {
                log::debug!("ftp index: skipping a folder ({error})");
                continue;
            }
        };
        scanned += 1;
        for entry in entries {
            if entry.is_dir {
                if entry.name.starts_with('.') {
                    continue;
                }
                if depth < limits.max_depth {
                    queue.push_back((entry.path, depth + 1));
                } else {
                    partial = true;
                }
            } else if matches!(kind_of(&entry.name), MediaKind::Video | MediaKind::Audio) {
                files.push(IndexedFile {
                    path: entry.path,
                    size: entry.size,
                    modified_secs: entry.modified_secs,
                });
                if files.len() >= limits.max_files {
                    partial = true;
                    break;
                }
            }
        }
    }
    if !queue.is_empty() {
        partial = true;
    }
    FtpIndex {
        version: INDEX_VERSION,
        key: key.to_string(),
        built_at_secs: now_secs(),
        partial,
        scanned_dirs: scanned,
        files,
    }
}

pub fn index_path(cache_dir: &Path, key: &str) -> PathBuf {
    cache_dir
        .join("ftp_index")
        .join(format!("{}.json", moviebox_tui::cache::md5_hex(key)))
}

pub fn load_cached(cache_dir: &Path, key: &str, max_age: Duration) -> Option<FtpIndex> {
    let text = std::fs::read_to_string(index_path(cache_dir, key)).ok()?;
    let index: FtpIndex = serde_json::from_str(&text).ok()?;
    (index.version == INDEX_VERSION
        && index.key == key
        && now_secs().saturating_sub(index.built_at_secs) <= max_age.as_secs())
    .then_some(index)
}

pub fn save(cache_dir: &Path, index: &FtpIndex) -> std::io::Result<()> {
    let path = index_path(cache_dir, &index.key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec(index).map_err(std::io::Error::other)?;
    moviebox_tui::cache::atomic_write_file(&path, &json)
}

/// Case- and punctuation-insensitive search: every query word must appear in the path;
/// matches in the file name rank above matches only in folder names.
pub fn search<'a>(index: &'a FtpIndex, query: &str, limit: usize) -> Vec<&'a IndexedFile> {
    let words: Vec<String> = normalise_words(query)
        .to_lowercase()
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u32, &IndexedFile)> = index
        .files
        .iter()
        .filter_map(|file| {
            let name = file.path.rsplit('/').next().unwrap_or(&file.path);
            let name_norm = format!(" {} ", normalise_words(name).to_lowercase());
            let path_norm = format!(" {} ", normalise_words(&file.path).to_lowercase());
            let mut score = 0u32;
            for word in &words {
                if name_norm.contains(&format!(" {word} ")) {
                    score += 4;
                } else if name_norm.contains(word.as_str()) {
                    score += 3;
                } else if path_norm.contains(word.as_str()) {
                    score += 1;
                } else {
                    return None;
                }
            }
            Some((score, file))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| crate::session::natural_cmp(&a.1.path, &b.1.path))
    });
    scored.into_iter().take(limit).map(|(_, f)| f).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(paths: &[&str]) -> FtpIndex {
        FtpIndex {
            version: INDEX_VERSION,
            key: "k".into(),
            built_at_secs: now_secs(),
            partial: false,
            scanned_dirs: 1,
            files: paths
                .iter()
                .map(|p| IndexedFile {
                    path: p.to_string(),
                    size: Some(1),
                    modified_secs: None,
                })
                .collect(),
        }
    }

    #[test]
    fn search_requires_every_word_and_ranks_file_names_first() {
        let idx = index(&[
            "/Movies/Inception (2010)/movie.mkv",
            "/Movies/Inception.2010.1080p.mkv",
            "/Movies/Interstellar.2014.mkv",
        ]);
        let hits: Vec<&str> = search(&idx, "inception 2010", 10)
            .iter()
            .map(|f| f.path.as_str())
            .collect();
        assert_eq!(
            hits,
            vec![
                "/Movies/Inception.2010.1080p.mkv",
                "/Movies/Inception (2010)/movie.mkv"
            ]
        );
        assert!(search(&idx, "inception 1999", 10).is_empty());
        assert!(search(&idx, "  ", 10).is_empty());
        assert_eq!(search(&idx, "mkv", 2).len(), 2);
    }

    #[test]
    fn cached_index_round_trip_and_expiry() {
        let dir = tempfile::tempdir().unwrap();
        let idx = index(&["/a.mkv"]);
        save(dir.path(), &idx).unwrap();
        assert_eq!(
            load_cached(dir.path(), "k", Duration::from_secs(60)),
            Some(idx.clone())
        );
        assert!(load_cached(dir.path(), "other", Duration::from_secs(60)).is_none());
        let mut old = idx;
        old.built_at_secs = 0;
        save(dir.path(), &old).unwrap();
        assert!(load_cached(dir.path(), "k", Duration::from_secs(60)).is_none());
    }
}
