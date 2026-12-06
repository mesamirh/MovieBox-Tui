//! Version information that crosses the FFI boundary.
//!
//! Three independent version lines exist (see `docs/android/versioning.md`):
//! - the **upstream** MovieBox-Tui crate version and commit this build was made from,
//! - the **adapter** (`moviebox-android` crate) version,
//! - the **Android-facing API** version, which follows semantic versioning: MAJOR changes
//!   when an exported type or function changes incompatibly, MINOR when one is added.

/// Semantic version of the Android-facing API exported by this crate.
pub const API_VERSION: &str = "1.0.0";

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreVersionInfo {
    /// Android-facing API version (semver).
    pub api_version: String,
    /// Version of the `moviebox-android` adapter crate.
    pub adapter_version: String,
    /// Version of the upstream `moviebox-tui` crate compiled into this library.
    pub upstream_version: String,
    /// Upstream commit recorded in `android/upstream-version.json` at build time.
    pub upstream_commit: String,
}

/// Returns the version provenance of the native library.
#[uniffi::export]
pub fn core_version_info() -> CoreVersionInfo {
    CoreVersionInfo {
        api_version: API_VERSION.to_string(),
        adapter_version: env!("CARGO_PKG_VERSION").to_string(),
        upstream_version: env!("MOVIEBOX_UPSTREAM_VERSION").to_string(),
        upstream_commit: env!("MOVIEBOX_UPSTREAM_COMMIT").to_string(),
    }
}
