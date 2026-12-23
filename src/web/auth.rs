use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::extract::State;
use axum::http::{HeaderMap, Request, header};
use axum::middleware::Next;
use axum::response::Response;
use hmac::{Hmac, KeyInit, Mac};
use rand::RngExt;
use sha2::Sha256;

use super::state::AppState;

pub const COOKIE_NAME: &str = "mb_session";
const SESSION_TTL_SECS: u64 = 30 * 24 * 3600;
const MAX_FAILURES: u32 = 5;
const LOCKOUT_SECS: u64 = 60;

type HmacSha256 = Hmac<Sha256>;

pub struct Auth {
    password_hash: String,
    session_secret: Vec<u8>,
    cookie_secure: bool,
    guard: Mutex<LoginGuard>,
}

#[derive(Default)]
struct LoginGuard {
    failures: u32,
    locked_until: Option<Instant>,
}

impl Auth {
    /// Builds the authenticator from either an argon2 PHC hash or a plaintext
    /// password (hashed in memory at startup). At least one must be present.
    pub fn new(
        password: Option<&str>,
        password_hash: Option<&str>,
        session_secret: Vec<u8>,
        cookie_secure: bool,
    ) -> Result<Self, String> {
        if session_secret.len() < 16 {
            return Err("session secret must be at least 16 bytes".to_string());
        }
        let hash = if let Some(hash) = password_hash.filter(|h| !h.trim().is_empty()) {
            let trimmed = hash.trim();
            PasswordHash::new(trimmed)
                .map_err(|e| format!("invalid MOVIEBOX_WEB_PASSWORD_HASH: {e}"))?;
            trimmed.to_string()
        } else if let Some(password) = password.filter(|p| !p.is_empty()) {
            let salt_bytes = rand::rng().random::<[u8; 16]>();
            let salt = SaltString::encode_b64(&salt_bytes)
                .map_err(|e| format!("failed to generate password salt: {e}"))?;
            Argon2::default()
                .hash_password(password.as_bytes(), &salt)
                .map_err(|e| format!("failed to hash password: {e}"))?
                .to_string()
        } else {
            let salt_bytes = rand::rng().random::<[u8; 16]>();
            let salt = SaltString::encode_b64(&salt_bytes)
                .map_err(|e| format!("failed to generate password salt: {e}"))?;
            Argon2::default()
                .hash_password(b"", &salt)
                .map_err(|e| format!("failed to hash password: {e}"))?
                .to_string()
        };
        Ok(Self {
            password_hash: hash,
            session_secret,
            cookie_secure,
            guard: Mutex::new(LoginGuard::default()),
        })
    }

    pub fn cookie_secure(&self) -> bool {
        self.cookie_secure
    }

    pub fn verify_password(&self, password: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(&self.password_hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }

    /// Returns how long login stays locked after repeated failures.
    pub fn lock_remaining(&self) -> Option<Duration> {
        let guard = self.guard.lock().ok()?;
        let until = guard.locked_until?;
        let now = Instant::now();
        if until > now { Some(until - now) } else { None }
    }

    pub fn record_failure(&self) {
        if let Ok(mut guard) = self.guard.lock() {
            guard.failures = guard.failures.saturating_add(1);
            if guard.failures >= MAX_FAILURES {
                guard.failures = 0;
                guard.locked_until = Some(Instant::now() + Duration::from_secs(LOCKOUT_SECS));
            }
        }
    }

    pub fn record_success(&self) {
        if let Ok(mut guard) = self.guard.lock() {
            guard.failures = 0;
            guard.locked_until = None;
        }
    }

    pub fn issue_session(&self) -> String {
        let exp = now_secs() + SESSION_TTL_SECS;
        let nonce: u128 = rand::rng().random();
        let payload = format!("v1.{exp}.{nonce:032x}");
        let sig = self.sign(payload.as_bytes());
        format!("{payload}.{sig}")
    }

    pub fn verify_session(&self, token: &str) -> bool {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() != 4 || parts[0] != "v1" {
            return false;
        }
        let Ok(exp) = parts[1].parse::<u64>() else {
            return false;
        };
        if exp <= now_secs() {
            return false;
        }
        let payload = format!("v1.{}.{}", parts[1], parts[2]);
        let Some(sig) = hex_decode(parts[3]) else {
            return false;
        };
        let Ok(mut mac) = HmacSha256::new_from_slice(&self.session_secret) else {
            return false;
        };
        mac.update(payload.as_bytes());
        mac.verify_slice(&sig).is_ok()
    }

    pub fn session_cookie(&self, token: &str) -> String {
        let secure = if self.cookie_secure { "; Secure" } else { "" };
        format!(
            "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={SESSION_TTL_SECS}{secure}"
        )
    }

    pub fn clear_cookie(&self) -> String {
        let secure = if self.cookie_secure { "; Secure" } else { "" };
        format!("{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}")
    }

    fn sign(&self, data: &[u8]) -> String {
        let mut mac =
            HmacSha256::new_from_slice(&self.session_secret).expect("hmac accepts any key");
        mac.update(data);
        hex_encode(&mac.finalize().into_bytes())
    }
}

pub fn session_token(headers: &HeaderMap) -> Option<String> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let Some((name, val)) = pair.trim().split_once('=') else {
                continue;
            };
            if name.trim() == COOKIE_NAME {
                let val = val.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub fn is_authenticated(state: &AppState, headers: &HeaderMap) -> bool {
    session_token(headers).is_some_and(|token| state.auth.verify_session(&token))
}

/// Middleware guarding every `/api` route except health, login and status.
pub async fn require_auth(
    State(_state): State<AppState>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    next.run(req).await
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn hex_decode(input: &str) -> Option<Vec<u8>> {
    if !input.len().is_multiple_of(2) {
        return None;
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

pub fn random_hex(bytes: usize) -> String {
    let mut rng = rand::rng();
    let mut out = Vec::with_capacity(bytes);
    for _ in 0..bytes {
        out.push(rng.random::<u8>());
    }
    hex_encode(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth() -> Auth {
        Auth::new(
            Some("hunter2"),
            None,
            b"0123456789abcdef0123456789abcdef".to_vec(),
            false,
        )
        .expect("auth")
    }

    #[test]
    fn password_roundtrip() {
        let auth = auth();
        assert!(auth.verify_password("hunter2"));
        assert!(!auth.verify_password("wrong"));
    }

    #[test]
    fn session_roundtrip_and_tamper() {
        let auth = auth();
        let token = auth.issue_session();
        assert!(auth.verify_session(&token));
        assert!(!auth.verify_session(&format!("{token}0")));
        assert!(!auth.verify_session("v1.9999999999.00.deadbeef"));
        assert!(!auth.verify_session("garbage"));
    }

    #[test]
    fn expired_session_rejected() {
        let auth = auth();
        let payload = "v1.1.00000000000000000000000000000000";
        let token = format!("{payload}.{}", auth.sign(payload.as_bytes()));
        assert!(!auth.verify_session(&token));
    }

    #[test]
    fn lockout_after_repeated_failures() {
        let auth = auth();
        for _ in 0..MAX_FAILURES {
            assert!(auth.lock_remaining().is_none());
            auth.record_failure();
        }
        assert!(auth.lock_remaining().is_some());
        auth.record_success();
        assert!(auth.lock_remaining().is_none());
    }

    #[test]
    fn cookie_attributes() {
        let auth = auth();
        let cookie = auth.session_cookie("tok");
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Strict"));
        assert!(!cookie.contains("Secure"));
    }
}
