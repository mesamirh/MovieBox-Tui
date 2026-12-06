//! TLS for explicit FTPS with optional certificate pinning.
//!
//! Without a pin the server certificate is verified normally (webpki roots + host name).
//! Many home and ISP servers use self-signed certificates; instead of disabling verification,
//! a failed verification reports the certificate's SHA-256 so the user can choose to trust
//! that exact certificate. A pinned connection accepts only a leaf certificate with that
//! digest (and still verifies handshake signatures).
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

/// Receives the SHA-256 of the certificate the server presented.
pub(crate) type SeenCertificate = Arc<Mutex<Option<String>>>;

pub(crate) fn is_sha256_hex(value: &str) -> bool {
    let clean = value.replace(':', "");
    clean.len() == 64 && clean.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn normalise_fingerprint(value: &str) -> String {
    value.replace(':', "").to_ascii_lowercase()
}

pub(crate) fn fingerprint(cert: &CertificateDer<'_>) -> String {
    Sha256::digest(cert.as_ref())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug)]
pub(crate) struct PinningVerifier {
    provider: Arc<CryptoProvider>,
    webpki: Option<Arc<rustls::client::WebPkiServerVerifier>>,
    pinned: Option<String>,
    /// Fingerprint of the last certificate presented (reported when verification fails).
    pub seen: SeenCertificate,
}

impl ServerCertVerifier for PinningVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let digest = fingerprint(end_entity);
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(digest.clone());
        }
        match (&self.pinned, &self.webpki) {
            (Some(pinned), _) => {
                if *pinned == digest {
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::InvalidCertificate(
                        rustls::CertificateError::ApplicationVerificationFailure,
                    ))
                }
            }
            (None, Some(webpki)) => webpki.verify_server_cert(
                end_entity,
                intermediates,
                server_name,
                ocsp_response,
                now,
            ),
            (None, None) => Err(rustls::Error::General("no certificate verifier".into())),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Builds a TLS connector; the returned slot receives the presented certificate digest.
pub(crate) fn connector(
    pinned: Option<&str>,
) -> Result<(tokio_rustls::TlsConnector, SeenCertificate), String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let webpki = rustls::client::WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::clone(&provider),
    )
    .build()
    .map_err(|e| e.to_string())?;
    let seen = Arc::new(Mutex::new(None));
    let verifier = PinningVerifier {
        provider: Arc::clone(&provider),
        webpki: Some(webpki),
        pinned: pinned.map(normalise_fingerprint),
        seen: Arc::clone(&seen),
    };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok((tokio_rustls::TlsConnector::from(Arc::new(config)), seen))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_helpers() {
        let hex = "AB".repeat(32);
        assert!(is_sha256_hex(&hex));
        let colon = (0..32).map(|_| "ab").collect::<Vec<_>>().join(":");
        assert!(is_sha256_hex(&colon));
        assert_eq!(normalise_fingerprint(&colon), "ab".repeat(32));
        assert!(!is_sha256_hex("abcd"));
        assert_eq!(
            fingerprint(&CertificateDer::from(b"abc".to_vec())),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn connector_builds_with_and_without_pin() {
        assert!(connector(None).is_ok());
        assert!(connector(Some(&"00".repeat(32))).is_ok());
    }
}
