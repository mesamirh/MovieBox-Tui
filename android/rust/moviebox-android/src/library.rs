//! Favorites and watch history, backed by upstream's `FavoritesManager` and
//! `HistoryManager` (`favorites.json` / `history.json`).
//!
//! The identity, de-duplication, resume and completion rules are upstream business logic;
//! this module only adapts types. Completion follows the desktop tracker: a title counts as
//! watched once playback reaches 90 % of its duration or the player reports the end.
use moviebox_tui::favorites::FavoriteItem;
use moviebox_tui::history::WatchHistoryItem;
use moviebox_tui::providers::ProviderKind;

use crate::core::{MovieBoxCore, unix_now};
use crate::types::{MediaCard, MediaKind, ProviderId, to_u32};

const COMPLETION_RATIO: f64 = 0.90;
const MIN_RESUME_SECS: u64 = 30;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FavoriteEntry {
    pub provider: Option<ProviderId>,
    pub provider_key: String,
    pub id: String,
    pub title: String,
    pub kind: MediaKind,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    pub added_at_secs: u64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct HistoryEntry {
    pub provider: Option<ProviderId>,
    pub provider_key: String,
    pub id: String,
    pub title: String,
    pub kind: MediaKind,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    pub season: u32,
    pub episode: u32,
    pub updated_at_secs: u64,
    pub position_secs: u64,
    pub duration_secs: Option<u64>,
    pub completed: bool,
    /// Matches upstream's "continue watching" rule (≥ 30 s watched, < 90 %, not finished).
    pub in_progress: bool,
    pub progress_percent: Option<f32>,
    pub stream_filename: Option<String>,
}

/// What is being watched; sent with every progress report.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WatchTarget {
    pub provider: ProviderId,
    pub id: String,
    pub title: String,
    pub kind: MediaKind,
    pub year: Option<String>,
    pub poster_url: Option<String>,
    /// `0` for movies.
    pub season: u32,
    /// `0` for movies.
    pub episode: u32,
    pub stream_filename: Option<String>,
}

impl WatchTarget {
    fn to_history_item(&self) -> WatchHistoryItem {
        let cleaned = moviebox_tui::providers::moviebox::clean_moviebox_title(&self.title);
        let title = if cleaned.trim().is_empty() {
            self.title.clone()
        } else {
            cleaned.to_string()
        };
        WatchHistoryItem {
            provider: self.provider.kind().cache_key().to_string(),
            subject_id: self.id.clone(),
            title,
            cover_url: self.poster_url.clone(),
            stype: self.kind.stype(),
            release_year: self.year.clone().unwrap_or_default(),
            season: self.season as usize,
            episode: self.episode as usize,
            timestamp: unix_now(),
            duration_seconds: None,
            progress_seconds: 0,
            completed: false,
            stream_filename: self.stream_filename.clone(),
        }
    }
}

fn history_entry(item: &WatchHistoryItem) -> HistoryEntry {
    HistoryEntry {
        provider: ProviderKind::parse(&item.provider).map(ProviderId::from_kind),
        provider_key: item.provider.clone(),
        id: item.subject_id.clone(),
        title: item.title.clone(),
        kind: MediaKind::from_stype(item.stype),
        year: Some(item.release_year.clone()).filter(|y| !y.trim().is_empty()),
        poster_url: item.cover_url.clone(),
        season: to_u32(item.season),
        episode: to_u32(item.episode),
        updated_at_secs: item.timestamp,
        position_secs: item.progress_seconds,
        duration_secs: item.duration_seconds,
        completed: item.completed,
        in_progress: item.is_in_progress(),
        progress_percent: item.progress_percentage(),
        stream_filename: item.stream_filename.clone(),
    }
}

fn favorite_entry(item: &FavoriteItem) -> FavoriteEntry {
    FavoriteEntry {
        provider: ProviderKind::parse(&item.provider).map(ProviderId::from_kind),
        provider_key: item.provider.clone(),
        id: item.subject_id.clone(),
        title: item.title.clone(),
        kind: MediaKind::from_stype(item.stype),
        year: Some(item.release_year.clone()).filter(|y| !y.trim().is_empty()),
        poster_url: item.cover_url.clone(),
        added_at_secs: item.added_at,
    }
}

fn favorite_item(card: &MediaCard) -> FavoriteItem {
    let cleaned = moviebox_tui::providers::moviebox::clean_moviebox_title(&card.title);
    FavoriteItem {
        provider: card.provider.kind().cache_key().to_string(),
        subject_id: card.id.clone(),
        title: if cleaned.trim().is_empty() {
            card.title.clone()
        } else {
            cleaned.to_string()
        },
        cover_url: card.poster_url.clone(),
        stype: card.kind.stype(),
        release_year: card.year.clone().unwrap_or_default(),
        added_at: unix_now(),
    }
}

fn is_completed(position_secs: u64, duration_secs: Option<u64>, finished: bool) -> bool {
    finished
        || duration_secs
            .filter(|&d| d > 0)
            .is_some_and(|d| position_secs as f64 >= COMPLETION_RATIO * d as f64)
}

#[uniffi::export]
impl MovieBoxCore {
    /// Favorites, most recently added first.
    pub fn favorites(&self) -> Vec<FavoriteEntry> {
        let favorites = self.favorites.lock().unwrap_or_else(|p| p.into_inner());
        let mut entries: Vec<FavoriteEntry> = favorites.items.iter().map(favorite_entry).collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.added_at_secs));
        entries
    }

    pub fn is_favorite(&self, card: MediaCard) -> bool {
        let item = favorite_item(&card);
        let favorites = self.favorites.lock().unwrap_or_else(|p| p.into_inner());
        favorites.is_favorite(&item.identity())
    }

    /// Adds or removes a favorite and returns the new state.
    pub fn set_favorite(&self, card: MediaCard, favorite: bool) -> bool {
        let item = favorite_item(&card);
        let mut favorites = self.favorites.lock().unwrap_or_else(|p| p.into_inner());
        if favorites.is_favorite(&item.identity()) == favorite {
            return favorite;
        }
        favorites.toggle(item)
    }

    pub fn clear_favorites(&self) {
        self.favorites
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    /// One entry per title (the latest episode watched), most recent first.
    pub fn watch_history(&self) -> Vec<HistoryEntry> {
        let history = self.history.lock().unwrap_or_else(|p| p.into_inner());
        let mut entries: Vec<HistoryEntry> = history.recent.iter().map(history_entry).collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.updated_at_secs));
        entries
    }

    /// Titles to resume, most recent first (upstream's continue-watching rule).
    pub fn continue_watching(&self, limit: u32) -> Vec<HistoryEntry> {
        let mut entries: Vec<HistoryEntry> = self
            .watch_history()
            .into_iter()
            .filter(|e| e.in_progress)
            .collect();
        entries.truncate(limit.max(1) as usize);
        entries
    }

    /// Where to resume `target`, if it was left part-way through.
    ///
    /// Prefers the entry for exactly this title (provider + id + kind, and season/episode for
    /// series). Only when there is none does it fall back to a same-name entry (e.g. another
    /// language variant of the title), and then to the most recently watched one. Upstream's
    /// `get_item` returns the *oldest* entry whose cleaned title matches, which can resume an
    /// old position after a newer one was saved under a different id.
    pub fn resume_position(&self, target: WatchTarget) -> Option<u64> {
        let history = self.history.lock().unwrap_or_else(|p| p.into_inner());
        let item = resume_candidate(&history.recent, &target)?;
        let finished = is_completed(item.progress_seconds, item.duration_seconds, item.completed);
        (!finished && item.progress_seconds >= MIN_RESUME_SECS).then_some(item.progress_seconds)
    }

    /// Records that playback started at `position_secs`.
    pub fn record_playback_start(&self, target: WatchTarget, position_secs: u64) {
        let item = target.to_history_item();
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .record_start(&item, position_secs);
    }

    /// Records progress; returns `true` once the title counts as watched.
    pub fn record_playback_progress(
        &self,
        target: WatchTarget,
        position_secs: u64,
        duration_secs: Option<u64>,
        finished: bool,
    ) -> bool {
        let duration_secs = duration_secs.filter(|&d| d > 0);
        let completed = is_completed(position_secs, duration_secs, finished);
        let item = target.to_history_item();
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .update_progress(item, position_secs, duration_secs, completed);
        completed
    }

    pub fn is_watched(&self, provider: ProviderId, id: String, season: u32, episode: u32) -> bool {
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_watched(
                provider.kind().cache_key(),
                &id,
                season as usize,
                episode as usize,
            )
    }

    pub fn remove_history_entry(
        &self,
        provider_key: String,
        id: String,
        season: u32,
        episode: u32,
    ) {
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&provider_key, &id, season as usize, episode as usize);
    }

    pub fn clear_history(&self) {
        self.history
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }
}

/// The history entry to resume `target` from; see [`MovieBoxCore::resume_position`].
fn resume_candidate<'a>(
    recent: &'a [WatchHistoryItem],
    target: &WatchTarget,
) -> Option<&'a WatchHistoryItem> {
    let provider = target.provider.kind();
    let stype = target.kind.stype();
    let same_spot = |i: &WatchHistoryItem| {
        i.stype == stype
            && (stype == 1
                || (i.season == target.season as usize && i.episode == target.episode as usize))
    };
    let exact = recent
        .iter()
        .filter(|i| ProviderKind::parse(&i.provider) == Some(provider) && i.subject_id == target.id)
        .filter(|i| same_spot(i))
        .max_by_key(|i| i.timestamp);
    exact.or_else(|| {
        let wanted = moviebox_tui::providers::moviebox::clean_moviebox_title(&target.title);
        if wanted.trim().is_empty() {
            return None;
        }
        recent
            .iter()
            .filter(|i| ProviderKind::parse(&i.provider) == Some(provider))
            .filter(|i| same_spot(i))
            .filter(|i| {
                moviebox_tui::providers::moviebox::clean_moviebox_title(&i.title)
                    .eq_ignore_ascii_case(wanted)
            })
            .max_by_key(|i| i.timestamp)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Continue watching" across three sessions: leave at 30 min, resume, leave at 50 min,
    /// resume again — the second resume must start at 50 min, not 30.
    #[test]
    fn resume_follows_the_latest_progress_across_sessions() {
        let dir = tempfile::tempdir().unwrap().keep();
        let core = crate::core::MovieBoxCore::new(crate::core::CoreConfig {
            config_dir: dir.join("c").to_string_lossy().into(),
            data_dir: dir.join("d").to_string_lossy().into(),
            cache_dir: dir.join("k").to_string_lossy().into(),
            file_logging: false,
        })
        .unwrap();
        let target = |season: u32, episode: u32, file: Option<&str>| WatchTarget {
            provider: ProviderId::MovieBox,
            id: format!("resume-test-{season}"),
            title: "Resume Test".into(),
            kind: if season == 0 {
                MediaKind::Movie
            } else {
                MediaKind::Series
            },
            year: Some("2024".into()),
            poster_url: None,
            season,
            episode,
            stream_filename: file.map(str::to_string),
        };
        for (season, episode) in [(0, 0), (1, 2)] {
            // Session 1: starts at 0, leaves at 30 min (the stream file is known by then).
            core.record_playback_start(target(season, episode, None), 0);
            core.record_playback_progress(
                target(season, episode, Some("a.mp4")),
                1_800,
                Some(7_200),
                false,
            );
            assert_eq!(
                core.resume_position(target(season, episode, None)),
                Some(1_800)
            );
            // Session 2: resumes at 30 min, skips to 50 min, leaves.
            core.record_playback_start(target(season, episode, None), 1_800);
            core.record_playback_progress(
                target(season, episode, Some("a.mp4")),
                1_810,
                Some(7_200),
                false,
            );
            core.record_playback_progress(
                target(season, episode, Some("a.mp4")),
                3_000,
                Some(7_200),
                false,
            );
            assert_eq!(
                core.resume_position(target(season, episode, None)),
                Some(3_000),
                "s{season}e{episode}"
            );
            // A stale save arriving late must not move it back.
            core.record_playback_progress(
                target(season, episode, Some("a.mp4")),
                1_820,
                Some(7_200),
                false,
            );
            assert_eq!(
                core.resume_position(target(season, episode, None)),
                Some(3_000)
            );
        }
    }

    #[test]
    fn resume_prefers_this_title_then_the_newest_same_name_entry() {
        let item =
            |id: &str, title: &str, stype: i64, progress: u64, timestamp: u64| WatchHistoryItem {
                provider: "moviebox".into(),
                subject_id: id.into(),
                title: title.into(),
                cover_url: None,
                stype,
                release_year: "2024".into(),
                season: 0,
                episode: 0,
                timestamp,
                duration_seconds: Some(7_200),
                progress_seconds: progress,
                completed: false,
                stream_filename: None,
            };
        let target = |id: &str| WatchTarget {
            provider: ProviderId::MovieBox,
            id: id.into(),
            title: "Dune".into(),
            kind: MediaKind::Movie,
            year: None,
            poster_url: None,
            season: 0,
            episode: 0,
            stream_filename: None,
        };
        // An older entry for the Hindi variant comes first in the list, as upstream stores it.
        let recent = vec![
            item("hindi", "Dune [Hindi]", 1, 1_800, 100),
            item("original", "Dune", 1, 3_000, 200),
            item("show", "Dune", 2, 900, 300),
        ];
        assert_eq!(
            resume_candidate(&recent, &target("original"))
                .unwrap()
                .progress_seconds,
            3_000
        );
        assert_eq!(
            resume_candidate(&recent, &target("hindi"))
                .unwrap()
                .progress_seconds,
            1_800
        );
        // No entry for this id: the newest same-name *movie* wins, never the series.
        assert_eq!(
            resume_candidate(&recent, &target("unknown"))
                .unwrap()
                .progress_seconds,
            3_000
        );
    }

    #[test]
    fn completion_follows_the_ninety_percent_rule() {
        assert!(!is_completed(89, Some(100), false));
        assert!(is_completed(90, Some(100), false));
        assert!(is_completed(10, None, true));
        assert!(!is_completed(500, None, false));
        assert!(!is_completed(500, Some(0), false));
    }

    #[test]
    fn watch_target_cleans_titles_and_maps_kind() {
        let target = WatchTarget {
            provider: ProviderId::MovieBox,
            id: "42".into(),
            title: "Some Show".into(),
            kind: MediaKind::Series,
            year: Some("2020".into()),
            poster_url: None,
            season: 1,
            episode: 3,
            stream_filename: Some("file.mp4".into()),
        };
        let item = target.to_history_item();
        assert_eq!(item.provider, "moviebox");
        assert_eq!(item.stype, 2);
        assert_eq!((item.season, item.episode), (1, 3));
        assert_eq!(item.release_year, "2020");
        assert_eq!(item.stream_filename.as_deref(), Some("file.mp4"));
    }
}
