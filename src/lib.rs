pub mod cache;
pub mod config;
pub mod download;
pub mod favorites;
pub mod history;
pub mod logging;
pub mod models;
mod net;
pub mod player;
pub mod providers;
pub mod proxy;
pub mod service;
#[cfg(feature = "tui")]
pub mod tui;
#[cfg(not(feature = "tui"))]
pub mod tui {
    #[path = "text.rs"]
    pub mod text;
}
pub mod updater;
pub mod web;
