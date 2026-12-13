mod client;
mod hubcloud;
pub mod parser;

pub use client::{FourKHdHubClient, FourKHdHubError};

use crate::providers::models::{ProviderError, ProviderKind};

impl From<FourKHdHubError> for ProviderError {
    fn from(err: FourKHdHubError) -> Self {
        match err {
            FourKHdHubError::Network(e) => ProviderError::Network(e.to_string()),
            FourKHdHubError::InvalidUrl(u) => ProviderError::Parsing(format!("Invalid URL: {u}")),
            FourKHdHubError::Parse(p) => ProviderError::Parsing(p),
            FourKHdHubError::NoPlayableMirror(msg) => ProviderError::Unavailable(msg),
        }
    }
}

crate::providers::delegate_provider!(
    FourKHdHubClient,
    ProviderKind::FourKHdHub,
    search: search(query) with [query, page],
    details: with [id],
    streams: releases(id, season, episode) with [id, season, episode]
);
