//! Structured errors exposed to Kotlin as `CoreException` subclasses.
//!
//! Every variant carries a short, user-presentable `detail`. Messages never contain
//! header values, cookies or signed query strings.
use moviebox_tui::providers::{ProviderError, ProviderKind};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    /// The provider or a CDN could not be reached.
    #[error("{detail}")]
    Network { detail: String },
    /// The provider asked us to slow down.
    #[error("{detail}")]
    RateLimited {
        detail: String,
        retry_after_secs: Option<u64>,
    },
    /// The title, episode, stream or file does not exist (any more).
    #[error("{detail}")]
    NotFound { detail: String },
    /// The provider answered with something we could not understand.
    #[error("{detail}")]
    Parsing { detail: String },
    /// The provider is temporarily unavailable or refused the request.
    #[error("{detail}")]
    Unavailable { detail: String },
    /// The caller passed an invalid argument (empty query, bad URL, ...).
    #[error("{detail}")]
    InvalidInput { detail: String },
    /// Reading or writing local storage failed.
    #[error("{detail}")]
    Storage { detail: String },
    /// A server rejected the user name or password.
    #[error("{detail}")]
    AuthenticationFailed { detail: String },
    /// A TLS server presented a certificate that is not trusted. `sha256` is its fingerprint,
    /// which the user may choose to pin for self-signed servers.
    #[error("{detail}")]
    UntrustedCertificate {
        detail: String,
        sha256: Option<String>,
    },
    /// The operation was cancelled or paused.
    #[error("{detail}")]
    Cancelled { detail: String },
    /// A bug: a panic or an unexpected internal state.
    #[error("{detail}")]
    Internal { detail: String },
}

impl CoreError {
    pub(crate) fn invalid(detail: impl Into<String>) -> Self {
        Self::InvalidInput {
            detail: detail.into(),
        }
    }

    pub(crate) fn not_found(detail: impl Into<String>) -> Self {
        Self::NotFound {
            detail: detail.into(),
        }
    }

    pub(crate) fn unavailable(detail: impl Into<String>) -> Self {
        Self::Unavailable {
            detail: detail.into(),
        }
    }

    pub(crate) fn storage(detail: impl Into<String>) -> Self {
        Self::Storage {
            detail: detail.into(),
        }
    }

    pub(crate) fn internal(detail: impl Into<String>) -> Self {
        Self::Internal {
            detail: detail.into(),
        }
    }

    pub(crate) fn network(detail: impl Into<String>) -> Self {
        Self::Network {
            detail: detail.into(),
        }
    }

    /// Maps a provider error using upstream's concise user-facing wording.
    pub(crate) fn from_provider(error: ProviderError, provider: ProviderKind) -> Self {
        let detail = error.user_message(provider);
        match error {
            ProviderError::Network(_) => Self::Network { detail },
            ProviderError::RateLimited(secs) => Self::RateLimited {
                detail,
                retry_after_secs: secs,
            },
            ProviderError::NotFound => Self::NotFound { detail },
            ProviderError::Parsing(_) => Self::Parsing { detail },
            ProviderError::Unavailable(_) => Self::Unavailable { detail },
        }
    }

    pub(crate) fn from_reqwest(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::network("The server timed out.")
        } else if error.is_connect() {
            Self::network("Cannot reach the server.")
        } else if let Some(status) = error.status() {
            Self::unavailable(format!("Server returned HTTP {}.", status.as_u16()))
        } else {
            Self::network("The connection was interrupted.")
        }
    }

    pub(crate) fn from_io(context: &str, error: &std::io::Error) -> Self {
        Self::storage(format!("{context}: {}", error.kind()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_errors_keep_upstream_wording_and_kind() {
        let err = CoreError::from_provider(
            ProviderError::Network("operation timed out".into()),
            ProviderKind::MovieBox,
        );
        assert_eq!(
            err,
            CoreError::Network {
                detail: "MovieBox timed out.".into()
            }
        );

        let err =
            CoreError::from_provider(ProviderError::RateLimited(Some(30)), ProviderKind::MovieBox);
        assert!(matches!(
            err,
            CoreError::RateLimited {
                retry_after_secs: Some(30),
                ..
            }
        ));

        let err = CoreError::from_provider(ProviderError::NotFound, ProviderKind::Dramachi);
        assert_eq!(err.to_string(), "No results found.");
    }
}
