use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use crate::config::Config;
use crate::favorites::FavoritesManager;
use crate::history::HistoryManager;
use crate::service::MovieBoxService;

use super::auth::Auth;
use super::downloads::DownloadManager;
use super::tickets::TicketStore;

#[derive(Clone)]
pub struct AppState {
    pub service: Arc<MovieBoxService>,
    pub config: Arc<RwLock<Config>>,
    pub auth: Arc<Auth>,
    pub tickets: Arc<TicketStore>,
    pub downloads: Arc<DownloadManager>,
    pub history: Arc<Mutex<HistoryManager>>,
    pub favorites: Arc<Mutex<FavoritesManager>>,
    pub data_dir: PathBuf,
    /// Plain HTTP client used to talk to local stream-proxy sidecars.
    pub stream_client: reqwest::Client,
}

impl AppState {
    pub fn config_snapshot(&self) -> Config {
        self.config
            .read()
            .map(|cfg| cfg.clone())
            .unwrap_or_default()
    }

    /// Applies a mutation to the shared config and persists it to disk.
    pub fn update_config<F: FnOnce(&mut Config)>(&self, mutate: F) -> Config {
        let updated = {
            let mut guard = match self.config.write() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            mutate(&mut guard);
            guard.clone()
        };
        crate::config::save(&updated);
        updated
    }

    /// Directory where web downloads are written. Defaults to `<data_dir>/downloads`.
    pub fn download_dir(&self) -> PathBuf {
        let cfg = self.config_snapshot();
        cfg.download_dir
            .as_deref()
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .unwrap_or_else(|| self.data_dir.join("downloads"))
    }
}
