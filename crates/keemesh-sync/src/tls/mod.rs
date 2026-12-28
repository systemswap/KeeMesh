//! Encrypted connections, and which certificate a server has to have.
//!
//! There are two ways to accept a certificate, and no third one:
//!
//! * [`Trust::Authorities`]: the normal check. An authority that the system
//!   trusts has issued it for the name of the server, and it is valid today
//!   (NET-12).
//! * [`Trust::Exactly`]: it is the one certificate that the user has confirmed
//!   (NET-13). Name, issuer and validity do not matter then: a server at home
//!   often has a certificate that it has made itself.
//!
//! In both cases the server has to sign the handshake with the private key that
//! belongs to the certificate (NET-13a). A certificate is public, so showing it
//! proves nothing.
//!
//! Nothing is sent through a connection before all this is proven. Sessions are
//! not resumed, because a resumed one shows no certificate.

mod certificate;
mod der;
mod verifier;

use std::{io, sync::Arc};

pub use certificate::{Certificate, CertificateFingerprint, Party};
use rustls::{
    ClientConfig, ConfigBuilder, RootCertStore, WantsVerifier,
    client::Resumption,
    crypto::{CryptoProvider, aws_lc_rs},
    pki_types::ServerName,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::{TlsConnector, client::TlsStream};

use self::verifier::{Exactly, Onlooker};
use crate::target::{Result, TargetError};

/// Which certificate a server has to have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// One that passes the normal check: an authority that the system trusts has
    /// issued it for this server, and it is valid (NET-12).
    Authorities,
    /// Exactly this one, whatever it says about itself (NET-13).
    Exactly(CertificateFingerprint),
}

/// Makes encrypted connections to servers with the right certificate.
#[derive(Clone)]
pub(crate) struct Encryption(TlsConnector);

impl Encryption {
    pub(crate) fn new(trust: Trust) -> Result<Self> {
        let provider = Arc::new(aws_lc_rs::default_provider());
        let builder = builder(&provider)?;
        let config = match trust {
            Trust::Authorities => builder.with_root_certificates(authorities()),
            Trust::Exactly(fingerprint) => builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(Exactly::new(fingerprint, &provider))),
        };
        Ok(Self(connector(config.with_no_client_auth())))
    }

    /// Signs in to nothing and sends nothing but the handshake. When this
    /// returns, the server has the right certificate and the key for it.
    ///
    /// # Errors
    ///
    /// * [`TargetError::Certificate`],
    /// * [`TargetError::Refused`] if the server does not speak TLS, or only a
    ///   version that is too old,
    /// * [`TargetError::NotReachable`] if the connection ends.
    pub(crate) async fn begin<S>(
        &self,
        server: ServerName<'static>,
        stream: S,
    ) -> Result<TlsStream<S>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let handshake = self.0.connect(server, stream).await;
        handshake.map_err(|error| failure(&error))
    }
}

/// Asks a server for its certificate and ends the connection (NET-13).
///
/// The server has to have the key for it as well. Otherwise the user would
/// confirm a certificate with which no connection is ever possible, or the one of
/// another server.
///
/// # Errors
///
/// Those of [`Encryption::begin`]. The certificate itself is no reason for one,
/// as long as it can be read.
pub(crate) async fn look_at_certificate<S>(
    server: ServerName<'static>,
    stream: S,
) -> Result<Certificate>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let provider = Arc::new(aws_lc_rs::default_provider());
    let onlooker = Arc::new(Onlooker::new(authorities(), &provider));
    let config = builder(&provider)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::<Onlooker>::clone(&onlooker))
        .with_no_client_auth();
    // This connection accepts every certificate. It ends here, and nothing
    // leaves this function through which something could be sent.
    let handshake = connector(config).connect(server, stream).await;
    handshake.map_err(|error| failure(&error)).map(drop)?;
    onlooker.seen().ok_or(TargetError::Certificate)
}

fn builder(provider: &Arc<CryptoProvider>) -> Result<ConfigBuilder<ClientConfig, WantsVerifier>> {
    ClientConfig::builder_with_provider(Arc::clone(provider))
        .with_safe_default_protocol_versions()
        .map_err(|_| TargetError::Refused)
}

fn connector(mut config: ClientConfig) -> TlsConnector {
    config.resumption = Resumption::disabled();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    TlsConnector::from(Arc::new(config))
}

/// The certificates of the authorities that the system trusts. If there are none,
/// no certificate passes the normal check.
fn authorities() -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    store
}

/// What an error of a connection means. Errors of TLS come wrapped in those of
/// the system.
pub(crate) fn failure(error: &io::Error) -> TargetError {
    let inner = error.get_ref();
    match inner.and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        Some(rustls::Error::InvalidCertificate(_) | rustls::Error::NoCertificatesPresented) => {
            TargetError::Certificate
        }
        Some(_) => TargetError::Refused,
        None => TargetError::NotReachable,
    }
}
