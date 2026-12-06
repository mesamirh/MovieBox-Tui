//! In-memory registry that maps opaque stream handles to provider releases.
//!
//! Releases contain signed URLs, cookies and other request headers. Kotlin only ever sees
//! a handle; playback, subtitles and downloads look the release up here. Handles are not
//! persisted: after process death the UI simply lists streams again (signed URLs expire
//! anyway).
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use moviebox_tui::providers::{ProviderKind, Release};

const CAPACITY: usize = 512;

#[derive(Debug, Clone)]
pub(crate) struct RegisteredStream {
    pub provider: ProviderKind,
    pub subject_id: String,
    pub title: String,
    pub season: usize,
    pub episode: usize,
    pub sibling_ids: Vec<String>,
    pub release: Release,
}

pub(crate) struct ReleaseRegistry {
    entries: Mutex<lru::LruCache<String, Arc<RegisteredStream>>>,
    counter: AtomicU64,
    nonce: u64,
}

impl ReleaseRegistry {
    pub(crate) fn new() -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ u64::from(std::process::id());
        ReleaseRegistry {
            entries: Mutex::new(lru::LruCache::new(
                NonZeroUsize::new(CAPACITY).unwrap_or(NonZeroUsize::MIN),
            )),
            counter: AtomicU64::new(1),
            nonce,
        }
    }

    pub(crate) fn insert(&self, stream: RegisteredStream) -> String {
        let id = self.counter.fetch_add(1, Ordering::Relaxed);
        let handle = format!("s{:x}-{id:x}", self.nonce & 0xffff_ffff);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.put(handle.clone(), Arc::new(stream));
        handle
    }

    pub(crate) fn get(&self, handle: &str) -> Option<Arc<RegisteredStream>> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        entries.get(handle).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(name: &str) -> RegisteredStream {
        RegisteredStream {
            provider: ProviderKind::MovieBox,
            subject_id: "1".into(),
            title: name.into(),
            season: 0,
            episode: 0,
            sibling_ids: vec![],
            release: Release {
                provider: ProviderKind::MovieBox,
                filename: name.into(),
                quality: None,
                codec: None,
                language: None,
                size_bytes: None,
                season: None,
                episode: None,
                mirrors: vec![],
                resource_id: None,
            },
        }
    }

    #[test]
    fn handles_are_unique_and_resolvable() {
        let registry = ReleaseRegistry::new();
        let a = registry.insert(stream("a"));
        let b = registry.insert(stream("b"));
        assert_ne!(a, b);
        assert_eq!(registry.get(&a).unwrap().title, "a");
        assert_eq!(registry.get(&b).unwrap().title, "b");
        assert!(registry.get("unknown").is_none());
    }

    #[test]
    fn oldest_handles_are_evicted() {
        let registry = ReleaseRegistry::new();
        let first = registry.insert(stream("first"));
        for i in 0..CAPACITY {
            registry.insert(stream(&i.to_string()));
        }
        assert!(registry.get(&first).is_none());
    }
}
