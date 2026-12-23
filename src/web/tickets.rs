use std::collections::HashMap;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::providers::models::{PlaybackSource, ProviderKind};

use super::auth::random_hex;

const MAX_TICKETS: usize = 16;
const TICKET_TTL: Duration = Duration::from_secs(4 * 3600);

/// A live stream-proxy sidecar bound to one resolved playback source.
///
/// The browser only ever sees the opaque ticket id. Upstream URL, auth headers
/// and cookies stay inside the sidecar process.
pub struct Ticket {
    pub id: String,
    pub provider: ProviderKind,
    pub title: String,
    pub subtitle_url: Option<String>,
    pub port: u16,
    pub token: String,
    pub created_at: Instant,
    child: Mutex<Child>,
}

impl Ticket {
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.kill();
    }
}

pub struct TicketStore {
    tickets: Mutex<HashMap<String, Arc<Ticket>>>,
}

impl Default for TicketStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TicketStore {
    pub fn new() -> Self {
        Self {
            tickets: Mutex::new(HashMap::new()),
        }
    }

    /// Spawns a sidecar for `source` and registers it under a fresh ticket id.
    /// Blocking: call from `spawn_blocking`.
    pub fn create(
        &self,
        source: &PlaybackSource,
        title: String,
    ) -> Result<Arc<Ticket>, String> {
        let subtitle = source.subtitle.clone();
        let (url, child) = crate::proxy::spawn_sidecar(
            &source.url,
            &source.headers,
            subtitle.as_deref(),
            source.max_height,
        )?;
        let parsed = match url::Url::parse(&url) {
            Ok(parsed) => parsed,
            Err(err) => {
                let mut child = child;
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("sidecar returned invalid url: {err}"));
            }
        };
        let Some(port) = parsed.port() else {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err("sidecar url has no port".to_string());
        };
        let token = parsed
            .path_segments()
            .and_then(|mut segments| segments.next())
            .unwrap_or_default()
            .to_string();
        if token.is_empty() {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err("sidecar url has no token".to_string());
        }

        let id = random_hex(16);
        let ticket = Arc::new(Ticket {
            id: id.clone(),
            provider: source.provider,
            title,
            subtitle_url: subtitle,
            port,
            token,
            created_at: Instant::now(),
            child: Mutex::new(child),
        });

        let mut map = match self.tickets.lock() {
            Ok(map) => map,
            Err(poisoned) => poisoned.into_inner(),
        };
        map.retain(|_, existing| existing.created_at.elapsed() < TICKET_TTL);
        while map.len() >= MAX_TICKETS {
            let Some(oldest) = map
                .iter()
                .min_by_key(|(_, t)| t.created_at)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            map.remove(&oldest);
        }
        map.insert(id, ticket.clone());
        Ok(ticket)
    }

    pub fn get(&self, id: &str) -> Option<Arc<Ticket>> {
        let map = match self.tickets.lock() {
            Ok(map) => map,
            Err(poisoned) => poisoned.into_inner(),
        };
        map.get(id).cloned()
    }

    pub fn remove(&self, id: &str) -> bool {
        let removed = {
            let mut map = match self.tickets.lock() {
                Ok(map) => map,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.remove(id)
        };
        if let Some(ticket) = removed {
            ticket.kill();
            true
        } else {
            false
        }
    }

    pub fn clear(&self) {
        let drained: Vec<Arc<Ticket>> = {
            let mut map = match self.tickets.lock() {
                Ok(map) => map,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.drain().map(|(_, ticket)| ticket).collect()
        };
        for ticket in drained {
            ticket.kill();
        }
    }

    pub fn len(&self) -> usize {
        self.tickets.lock().map(|map| map.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for TicketStore {
    fn drop(&mut self) {
        self.clear();
    }
}
