pub mod client;

pub use client::{DhakaFlixClient, DhakaFlixError};

use crate::providers::models::ProviderKind;

crate::providers::delegate_provider!(
    client::DhakaFlixClient,
    ProviderKind::BdixDhakaFlix,
    search: search(query) with [query, page],
    details: with [id],
    streams: streams(id, Some(season), Some(episode)) with [id, season, episode]
);
