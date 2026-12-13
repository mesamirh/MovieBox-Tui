pub mod client;
pub mod parser;

pub use client::{CircleFtpClient, CircleFtpError};

use crate::providers::models::{ProviderError, ProviderKind};

impl From<CircleFtpError> for ProviderError {
    fn from(err: CircleFtpError) -> Self {
        match err {
            CircleFtpError::Network(e) => ProviderError::Network(e.to_string()),
            CircleFtpError::Parse(p) => ProviderError::Parsing(p),
        }
    }
}

crate::providers::delegate_provider!(
    client::CircleFtpClient,
    ProviderKind::BdixCircleFtp,
    search: search(query) with [query, page],
    details: with [id],
    streams: releases(id, Some(season), Some(episode)) with [id, season, episode]
);
