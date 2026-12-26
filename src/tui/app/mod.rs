use std::future::Future;

use tokio::sync::mpsc;

use crate::providers::models::RequestContext;
use crate::tui::{action::Action, state::AppState, theme::Theme};

mod addons;
mod download;
mod favorites;
mod keyboard;
mod mode;
mod mouse;
mod navigation;
mod playback;
mod requests;
mod run;
mod search;
mod system;

#[derive(Default)]
pub struct RequestTaskHandles {
    pub search: Option<tokio::task::JoinHandle<()>>,
    pub details: Option<tokio::task::JoinHandle<()>>,
    pub streams: Option<tokio::task::JoinHandle<()>>,
    pub suggest: Option<tokio::task::JoinHandle<()>>,
    pub homepage: Option<tokio::task::JoinHandle<()>>,
    pub download: Option<tokio::task::JoinHandle<()>>,
    pub episode_prefetch: Option<tokio::task::JoinHandle<()>>,
    pub playback_resolve: Option<tokio::task::JoinHandle<()>>,
    pub preview: Option<tokio::task::JoinHandle<()>>,
}

macro_rules! task_slot_methods {
    ($(($field:ident, $cancel:ident, $spawn:ident)),+ $(,)?) => {
        $(
            pub fn $cancel(&mut self) {
                if let Some(h) = self.$field.take() {
                    h.abort();
                }
            }

            pub fn $spawn<F>(&mut self, future: F)
            where
                F: Future<Output = ()> + Send + 'static,
            {
                self.$cancel();
                self.$field = Some(tokio::spawn(future));
            }
        )+
    };
}

impl RequestTaskHandles {
    task_slot_methods!(
        (search, cancel_search, spawn_search),
        (details, cancel_details, spawn_details),
        (streams, cancel_streams, spawn_streams),
        (suggest, cancel_suggest, spawn_suggest),
        (homepage, cancel_homepage, spawn_homepage),
        (download, cancel_download, spawn_download),
        (
            episode_prefetch,
            cancel_episode_prefetch,
            spawn_episode_prefetch
        ),
        (
            playback_resolve,
            cancel_playback_resolve,
            spawn_playback_resolve
        ),
        (preview, cancel_preview, spawn_preview),
    );

    pub fn cancel_all_but_download(&mut self) {
        self.cancel_search();
        self.cancel_details();
        self.cancel_streams();
        self.cancel_suggest();
        self.cancel_homepage();
        self.cancel_episode_prefetch();
        self.cancel_playback_resolve();
        self.cancel_preview();
    }

    pub fn cancel_all(&mut self) {
        self.cancel_search();
        self.cancel_details();
        self.cancel_streams();
        self.cancel_suggest();
        self.cancel_homepage();
        self.cancel_download();
        self.cancel_episode_prefetch();
        self.cancel_playback_resolve();
        self.cancel_preview();
    }
}

#[derive(Default)]
struct PersistSlot {
    lock: std::sync::Arc<std::sync::Mutex<()>>,
    task: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl PersistSlot {
    fn schedule<F>(&self, work: F)
    where
        F: FnOnce() + Send + 'static,
    {
        if tokio::runtime::Handle::try_current().is_err() {
            let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            work();
            return;
        }
        let lock = std::sync::Arc::clone(&self.lock);
        let previous = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        let handle = tokio::spawn(async move {
            if let Some(prev) = previous {
                let _ = prev.await;
            }
            let _ = tokio::task::spawn_blocking(move || {
                let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                work();
            })
            .await;
        });
        if let Ok(mut guard) = self.task.lock() {
            *guard = Some(handle);
        }
    }

    async fn flush(&self) {
        let handle = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(h) = handle {
            let _ = h.await;
        }
    }
}

pub struct App {
    state: AppState,
    theme: Theme,
    service: std::sync::Arc<crate::service::MovieBoxService>,
    action_sender: mpsc::UnboundedSender<Action>,
    action_receiver: mpsc::UnboundedReceiver<Action>,
    request_tasks: RequestTaskHandles,
    config_persist: PersistSlot,
    history_persist: PersistSlot,
    favorites_persist: PersistSlot,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    pub fn new() -> Self {
        Self::with_service(std::sync::Arc::new(crate::service::MovieBoxService::new()))
    }

    pub fn with_service(service: std::sync::Arc<crate::service::MovieBoxService>) -> Self {
        let (action_sender, action_receiver) = mpsc::unbounded_channel();
        let mut state = AppState::default();

        let config = crate::tui::config::load();
        state.auto_update = config.auto_update;
        state.last_update_check = config.last_update_check;
        state.moviebox_enabled = config.moviebox_enabled;
        state.fourkhdhub_enabled = config.fourkhdhub_enabled;
        state.dramachi_enabled = config.dramachi_enabled;
        state.bdix_circleftp_enabled = config.bdix_circleftp_enabled;
        state.bdix_dhakaflix_enabled = config.bdix_dhakaflix_enabled;
        state.bdix_probed = config.bdix_probed;
        state.streaming_enabled = config.streaming_enabled;
        state.tv_enabled = config.tv_enabled;
        state.addons_enabled = config.addons_enabled;
        if !state.streaming_enabled && !state.tv_enabled {
            state.streaming_enabled = true;
        }
        let provider_was_sanitized = !state.provider_enabled(config.active_provider)
            && config.active_provider != crate::providers::models::ProviderKind::Addons;
        state.active_provider = if provider_was_sanitized {
            state
                .available_providers()
                .into_iter()
                .next()
                .unwrap_or(crate::providers::models::ProviderKind::MovieBox)
        } else {
            config.active_provider
        };

        match config.active_mode.as_str() {
            "tv" if state.tv_enabled => {
                state.set_mode(crate::tui::state::AppMode::Tv);
            }
            _ => {
                if state.streaming_enabled {
                    state.set_mode(crate::tui::state::AppMode::Streaming);
                } else if state.tv_enabled {
                    state.set_mode(crate::tui::state::AppMode::Tv);
                } else {
                    state.set_mode(crate::tui::state::AppMode::Streaming);
                }
            }
        }
        if !state.addons_enabled
            && state.active_provider == crate::providers::models::ProviderKind::Addons
        {
            state.active_provider = crate::providers::models::ProviderKind::MovieBox;
        }
        state.active_theme_kind = config.active_theme;
        state.default_player = config.default_player;
        state.vlc_path = config.vlc_path;
        state.mpv_path = config.mpv_path;
        state.iina_path = config.iina_path;
        state.download_dir = config.download_dir.map(std::path::PathBuf::from);
        state.installed_addons = crate::config::load_addons();

        let env_theme = std::env::var("MOVIEBOX_THEME")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let config_theme = if state.active_theme_kind.is_empty() {
            None
        } else {
            Some(state.active_theme_kind.clone())
        };
        let theme = match env_theme.or(config_theme) {
            Some(explicit) => {
                state.theme_is_auto = false;
                let theme_kind = crate::tui::theme::ThemeKind::parse(&explicit);
                state.active_theme_kind = theme_kind.as_str().to_string();
                crate::tui::theme::Theme::from_kind(theme_kind)
            }
            None => {
                state.theme_is_auto = true;
                state.active_theme_kind.clear();
                crate::tui::theme::Theme::detect()
            }
        };

        if !service.has_provider(crate::providers::ProviderKind::FourKHdHub) {
            log::warn!("4KHDHub client unavailable; provider will be disabled");
        }

        let mut app = Self {
            theme,
            state,
            service,
            action_sender,
            action_receiver,
            request_tasks: RequestTaskHandles::default(),
            config_persist: PersistSlot::default(),
            history_persist: PersistSlot::default(),
            favorites_persist: PersistSlot::default(),
        };
        if app.state.is_tv_mode {
            app.load_tv_playlists_from_config();
            app.reload_tv_playlists();
        }
        if provider_was_sanitized {
            app.persist_config();
        }
        app
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    fn request_context(&self) -> RequestContext {
        RequestContext {
            provider: self.state.active_provider,
            generation: self.state.provider_generation,
        }
    }

    fn context_is_current(&self, context: RequestContext) -> bool {
        context.provider == self.state.active_provider
            && context.generation == self.state.provider_generation
    }

    fn subject_is_current_or_sibling(&self, subject_id: &str) -> bool {
        if self.state.active_subject_id.as_deref() == Some(subject_id) {
            return true;
        }
        self.state.is_waiting_for_download_stream
            && self
                .state
                .selected_details
                .as_ref()
                .is_some_and(|d| d.sibling_ids().iter().any(|s| s == subject_id))
    }

    fn details_context_is_current(&self, context: RequestContext, subject_id: &str) -> bool {
        context.generation == self.state.provider_generation
            && (context.provider == self.state.active_provider
                || context.provider == self.provider_for_subject(subject_id))
    }

    fn persist_config(&self) {
        crate::player::clear_cached_player_executables();
        let active_mode = match self.state.mode() {
            crate::tui::state::AppMode::Tv => "tv",
            crate::tui::state::AppMode::Streaming => "streaming",
        };
        let config = crate::tui::config::Config {
            auto_update: self.state.auto_update,
            last_update_check: self.state.last_update_check,
            active_mode: active_mode.to_string(),
            active_provider: self.state.active_provider,
            active_theme: self.state.active_theme_kind.clone(),
            moviebox_enabled: self.state.moviebox_enabled,
            fourkhdhub_enabled: self.state.fourkhdhub_enabled,
            dramachi_enabled: self.state.dramachi_enabled,
            bdix_circleftp_enabled: self.state.bdix_circleftp_enabled,
            bdix_dhakaflix_enabled: self.state.bdix_dhakaflix_enabled,
            bdix_probed: self.state.bdix_probed,
            streaming_enabled: self.state.streaming_enabled,
            tv_enabled: self.state.tv_enabled,
            addons_enabled: self.state.addons_enabled,
            default_player: self.state.default_player.clone(),
            download_dir: self
                .state
                .download_dir
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            vlc_path: self.state.vlc_path.clone(),
            mpv_path: self.state.mpv_path.clone(),
            iina_path: self.state.iina_path.clone(),
        };
        self.config_persist.schedule(move || {
            crate::tui::config::save(&config);
        });
    }

    fn persist_history(&self) {
        let history = self.state.history.clone();
        self.history_persist.schedule(move || {
            history.save();
        });
    }

    fn persist_favorites(&self) {
        let favorites = self.state.favorites.clone();
        self.favorites_persist.schedule(move || {
            favorites.save();
        });
    }

    pub(super) async fn flush_all_persists(&self) {
        tokio::join!(
            self.config_persist.flush(),
            self.history_persist.flush(),
            self.favorites_persist.flush(),
        );
    }

    fn save_installed_addons(&self) {
        crate::config::save_addons(&self.state.installed_addons);
    }

    fn load_installed_addons_from_config(&mut self) {
        self.state.installed_addons = crate::config::load_addons();
    }

    fn save_tv_playlists(&self) {
        crate::config::save_tv_playlists(&self.state.tv_playlists);
    }

    fn load_tv_playlists_from_config(&mut self) {
        self.state.tv_playlists = crate::config::load_tv_playlists();
    }

    fn reload_tv_playlists(&mut self) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        self.state.tv_generation += 1;
        let generation = self.state.tv_generation;
        let playlists = self.state.tv_playlists.clone();
        let sender = self.action_sender.clone();
        handle.spawn(async move {
            let parser = crate::providers::tv::M3UParser::new();
            let futs = playlists.iter().map(|source| {
                let parser = &parser;
                async move {
                    let res = parser
                        .fetch_playlist(source)
                        .await
                        .map_err(|e| e.to_string());
                    (source, res)
                }
            });
            let results = futures::future::join_all(futs).await;
            let mut all_channels = Vec::new();
            let mut failed = 0usize;
            for (source, res) in results {
                match res {
                    Ok(channels) => all_channels.extend(channels),
                    Err(error) => {
                        failed += 1;
                        let safe_source = crate::logging::sanitize_url(source);
                        log::warn!("tv playlist failed ({safe_source}): {error}");
                    }
                }
            }
            const MAX_TOTAL_CHANNELS: usize = 100_000;
            if all_channels.len() > MAX_TOTAL_CHANNELS {
                log::warn!("tv playlists exceeded {MAX_TOTAL_CHANNELS} total channels; truncating");
                all_channels.truncate(MAX_TOTAL_CHANNELS);
            }
            sender
                .send(Action::TvChannelsLoaded(all_channels, failed, generation))
                .ok();
        });
    }

    fn tv_manager_activate(&mut self) {
        use crate::tui::state::TvManagerRow;
        let Some(row) = self
            .state
            .tv_manager_rows()
            .get(self.state.tv_manager_selected)
            .copied()
        else {
            return;
        };
        match row {
            TvManagerRow::Playlist(index) => {
                self.action_sender
                    .send(Action::TvPlaylistRemove(index))
                    .ok();
            }
            TvManagerRow::AddPlaylist => {
                self.action_sender.send(Action::TvInputToggle(false)).ok();
            }
        }
    }

    fn addon_manager_activate(&mut self) {
        use crate::tui::state::AddonManagerRow;
        let Some(row) = self
            .state
            .addon_manager_rows()
            .get(self.state.addon_manager_selected)
            .copied()
        else {
            return;
        };
        match row {
            AddonManagerRow::Addon(index) => {
                self.action_sender
                    .send(Action::AddonToggleEnabled(index))
                    .ok();
            }
            AddonManagerRow::AddUrl => {
                self.action_sender.send(Action::AddonInputToggle(true)).ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PersistSlot;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn test_persist_slot_chains_and_flushes_in_order() {
        let slot = PersistSlot::default();
        let log = Arc::new(Mutex::new(Vec::new()));

        for idx in 1..=3 {
            let log_clone = Arc::clone(&log);
            slot.schedule(move || {
                if idx == 1 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                log_clone.lock().unwrap().push(idx);
            });
        }

        slot.flush().await;
        assert_eq!(*log.lock().unwrap(), vec![1, 2, 3]);
    }
}
