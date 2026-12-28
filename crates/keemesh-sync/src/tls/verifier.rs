//! How the certificate of a server is checked if the normal check is not enough.

use std::sync::{Arc, Mutex, PoisonError};

use rustls::{
    CertificateError, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{
        CryptoProvider, WebPkiSupportedAlgorithms, verify_tls12_signature, verify_tls13_signature,
    },
    pki_types::{CertificateDer, ServerName, UnixTime},
};

use super::{Certificate, CertificateFingerprint};

/// Whether the server has the key for the certificate that it shows. Every
/// verifier here asks this, and none can leave it out.
#[derive(Debug)]
struct Signatures(WebPkiSupportedAlgorithms);

impl Signatures {
    fn new(provider: &CryptoProvider) -> Self {
        Self(provider.signature_verification_algorithms)
    }
}

/// The parts of [`ServerCertVerifier`] that check the signature of the
/// handshake, the same for both verifiers.
macro_rules! check_signatures {
    () => {
        fn verify_tls12_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            verify_tls12_signature(message, certificate, signature, &self.signatures.0)
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            certificate: &CertificateDer<'_>,
            signature: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, Error> {
            verify_tls13_signature(message, certificate, signature, &self.signatures.0)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.signatures.0.supported_schemes()
        }
    };
}

/// Accepts one certificate and no other one (NET-13, NET-13a).
#[derive(Debug)]
pub(super) struct Exactly {
    fingerprint: CertificateFingerprint,
    signatures: Signatures,
}

impl Exactly {
    pub(super) fn new(fingerprint: CertificateFingerprint, provider: &CryptoProvider) -> Self {
        Self {
            fingerprint,
            signatures: Signatures::new(provider),
        }
    }
}

impl ServerCertVerifier for Exactly {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if CertificateFingerprint::of(certificate) == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(CertificateError::ApplicationVerificationFailure.into())
        }
    }

    check_signatures!();
}

/// Accepts every certificate and remembers it, to show it to the user.
///
/// Only [`super::look_at_certificate`] uses it, which sends nothing.
#[derive(Debug)]
pub(super) struct Onlooker {
    /// The normal check. `None` if the system trusts nobody.
    normal: Option<Arc<WebPkiServerVerifier>>,
    seen: Mutex<Option<Certificate>>,
    signatures: Signatures,
}

impl Onlooker {
    pub(super) fn new(authorities: RootCertStore, provider: &Arc<CryptoProvider>) -> Self {
        let normal = WebPkiServerVerifier::builder_with_provider(
            Arc::new(authorities),
            Arc::clone(provider),
        );
        Self {
            normal: normal.build().ok(),
            seen: Mutex::new(None),
            signatures: Signatures::new(provider),
        }
    }

    /// The certificate that the server has shown.
    pub(super) fn seen(&self) -> Option<Certificate> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

impl ServerCertVerifier for Onlooker {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let is_trusted = self.normal.as_ref().is_some_and(|normal| {
            normal
                .verify_server_cert(certificate, intermediates, server, ocsp_response, now)
                .is_ok()
        });
        let certificate = Certificate::read(certificate, is_trusted);
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(certificate);
        Ok(ServerCertVerified::assertion())
    }

    check_signatures!();
}
