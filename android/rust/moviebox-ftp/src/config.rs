//! Server configuration. Passwords live only in memory: they are supplied by the app for
//! each operation (decrypted from Android Keystore-protected storage), never written by
//! this crate, and redacted from `Debug` output and logs.
use std::fmt;
use std::time::Duration;

use crate::error::FtpSourceError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ServerEncoding {
    #[default]
    Utf8,
    /// ISO-8859-1, for legacy servers that send non-UTF-8 file names.
    Latin1,
}

#[derive(Clone, PartialEq, Eq)]
pub struct FtpConfig {
    pub host: String,
    pub port: u16,
    /// `None` means anonymous login.
    pub username: Option<String>,
    pub password: Option<String>,
    /// Explicit FTPS (`AUTH TLS`) for the control and data connections.
    pub tls: bool,
    /// SHA-256 (hex) of a certificate the user chose to trust (self-signed servers).
    pub pinned_cert_sha256: Option<String>,
    /// Directory browsing and indexing start from (e.g. `/Movies`).
    pub root_dir: String,
    pub encoding: ServerEncoding,
    pub connect_timeout: Duration,
}

impl fmt::Debug for FtpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("tls", &self.tls)
            .field("pinned_cert_sha256", &self.pinned_cert_sha256)
            .field("root_dir", &self.root_dir)
            .field("encoding", &self.encoding)
            .finish()
    }
}

impl FtpConfig {
    pub fn anonymous(host: impl Into<String>, port: u16) -> Self {
        FtpConfig {
            host: host.into(),
            port,
            username: None,
            password: None,
            tls: false,
            pinned_cert_sha256: None,
            root_dir: "/".to_string(),
            encoding: ServerEncoding::Utf8,
            connect_timeout: Duration::from_secs(10),
        }
    }

    /// Rejects values that could smuggle FTP commands (CR/LF) or are otherwise unusable.
    pub fn validate(&self) -> Result<(), FtpSourceError> {
        let bad = |what: &str| Err(FtpSourceError::InvalidConfig(what.to_string()));
        let host = self.host.trim();
        if host.is_empty() || host.len() > 253 {
            return bad("enter the server address");
        }
        if host.contains("://")
            || host.contains('/')
            || host.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return bad("enter only the host name or IP address, without ftp:// or a path");
        }
        if self.port == 0 {
            return bad("the port must be between 1 and 65535");
        }
        for value in [
            self.username.as_deref(),
            self.password.as_deref(),
            Some(self.root_dir.as_str()),
        ]
        .into_iter()
        .flatten()
        {
            if value.contains('\r') || value.contains('\n') || value.contains('\0') {
                return bad("names and passwords cannot contain line breaks");
            }
        }
        if !self.root_dir.starts_with('/') {
            return bad("the start folder must begin with /");
        }
        if let Some(pin) = &self.pinned_cert_sha256
            && !crate::tls::is_sha256_hex(pin)
        {
            return bad("the trusted certificate fingerprint is invalid");
        }
        Ok(())
    }

    /// Identifies the server and account for caches (never includes the password).
    pub fn cache_key(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.host.trim().to_ascii_lowercase(),
            self.port,
            self.username.as_deref().unwrap_or("anonymous"),
            self.tls,
            self.root_dir
        )
    }

    pub(crate) fn login_user(&self) -> &str {
        self.username
            .as_deref()
            .filter(|u| !u.is_empty())
            .unwrap_or("anonymous")
    }

    pub(crate) fn login_password(&self) -> &str {
        match (
            self.username.as_deref().filter(|u| !u.is_empty()),
            self.password.as_deref(),
        ) {
            (Some(_), Some(password)) => password,
            (Some(_), None) => "",
            // RFC 1635: anonymous logins conventionally send an e-mail-like token.
            (None, _) => "anonymous@",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_never_contains_secrets() {
        let mut config = FtpConfig::anonymous("ftp.example.lan", 21);
        config.username = Some("alice".into());
        config.password = Some("hunter2".into());
        let printed = format!("{config:?}");
        assert!(!printed.contains("hunter2"));
        assert!(!printed.contains("alice"));
        assert!(!config.cache_key().contains("hunter2"));
    }

    #[test]
    fn validation_blocks_command_injection_and_bad_hosts() {
        let mut config = FtpConfig::anonymous("10.0.0.5", 21);
        assert!(config.validate().is_ok());
        config.password = Some("pw\r\nDELE /x".into());
        config.username = Some("u".into());
        assert!(config.validate().is_err());
        for host in ["", "ftp://x", "x/y", "a b"] {
            let c = FtpConfig::anonymous(host, 21);
            assert!(c.validate().is_err(), "{host} should be rejected");
        }
        let mut relative = FtpConfig::anonymous("x", 21);
        relative.root_dir = "Movies".into();
        assert!(relative.validate().is_err());
    }

    #[test]
    fn anonymous_and_named_logins() {
        let anon = FtpConfig::anonymous("x", 21);
        assert_eq!(
            (anon.login_user(), anon.login_password()),
            ("anonymous", "anonymous@")
        );
        let mut named = anon.clone();
        named.username = Some("bob".into());
        named.password = Some("pw".into());
        assert_eq!((named.login_user(), named.login_password()), ("bob", "pw"));
    }
}
