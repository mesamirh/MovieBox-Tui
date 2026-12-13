pub mod client;
pub mod models;

#[cfg(test)]
mod tests;

pub use client::{DramachiClient, DramachiError};

use super::models::ProviderKind;

crate::providers::delegate_provider!(
    DramachiClient,
    ProviderKind::Dramachi,
    search: search(query, page) with [query, page],
    details: with [id],
    streams: episode_streams(id, season, episode) with [id, season, episode]
);
