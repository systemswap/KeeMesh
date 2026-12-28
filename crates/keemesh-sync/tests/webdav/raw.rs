//! A client that is as simple as possible, for what the target never asks: about the
//! encryption, about the ways to sign in, and for folders. It is only used with a
//! server that shows exactly the right certificate, and shares nothing with the code
//! that is tested.

use std::{
    io::{ErrorKind, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use sha2::Digest as _;

/// The longest answer that is read.
const LIMIT: u64 = 4 << 20;

pub(crate) struct Raw {
    /// The host with the port.
    authority: String,
    host: String,
    encryption: Option<Arc<ClientConfig>>,
}

/// What the server has said.
#[derive(Debug, Default)]
pub(crate) struct Reply {
    pub(crate) status: u16,
    /// All lines after the first one.
    pub(crate) headers: Vec<(String, String)>,
    /// The version of the encryption.
    pub(crate) encryption: Option<String>,
}

impl Reply {
    /// The ways to sign in that the server offers.
    pub(crate) fn schemes(&self) -> Vec<String> {
        let headers = self.headers.iter();
        let offers = headers.filter(|(name, _)| name.eq_ignore_ascii_case("www-authenticate"));
        let schemes = offers.map(|(_, value)| value.split(' ').next().unwrap().to_owned());
        schemes.collect()
    }
}

/// Accepts only the certificate with this checksum.
#[derive(Debug)]
struct Pinned {
    checksum: [u8; 32],
    provider: CryptoProvider,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if sha2::Sha256::digest(certificate)[..] == self.checksum {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(Error::General("another certificate".to_owned()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        let algorithms = &self.provider.signature_verification_algorithms;
        algorithms.supported_schemes()
    }
}

impl Raw {
    /// `authority` is the host, and the port if it is not the usual one. With a
    /// checksum, the connection is encrypted.
    pub(crate) fn new(authority: &str, checksum: Option<[u8; 32]>) -> Self {
        let has_port = authority.rsplit(']').next().unwrap().contains(':');
        let usual = if checksum.is_some() { 443 } else { 80 };
        let (host, port) = if has_port {
            let (host, port) = authority.rsplit_once(':').unwrap();
            (host, port.parse().expect("NOT RUN: the port is no number"))
        } else {
            (authority, usual)
        };
        let encryption = checksum.map(|checksum| {
            let provider = aws_lc_rs::default_provider();
            let config = ClientConfig::builder_with_provider(Arc::new(provider.clone()));
            let config = config.with_safe_default_protocol_versions().unwrap();
            let verifier = Arc::new(Pinned { checksum, provider });
            let config = config
                .dangerous()
                .with_custom_certificate_verifier(verifier);
            Arc::new(config.with_no_client_auth())
        });
        Self {
            authority: format!("{host}:{port}"),
            host: host.trim_matches(['[', ']']).to_owned(),
            encryption,
        }
    }

    /// Sends one request without content. No error shows the login.
    pub(crate) fn ask(
        &self,
        method: &str,
        path: &str,
        depth: &str,
        login: Option<&(String, String)>,
    ) -> Reply {
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nDepth: {depth}\r\n",
            self.authority
        );
        if let Some((user, password)) = login {
            let both = BASE64_STANDARD.encode(format!("{user}:{password}"));
            request += &format!("Authorization: Basic {both}\r\n");
        }
        request += "Content-Length: 0\r\n\r\n";

        let stream = TcpStream::connect(&self.authority).expect("there is no connection");
        let limit = Some(Duration::from_secs(60));
        stream.set_read_timeout(limit).unwrap();
        stream.set_write_timeout(limit).unwrap();
        let mut reply = Reply::default();
        let answer = match &self.encryption {
            None => exchange(stream, &request),
            Some(config) => {
                let host = ServerName::try_from(self.host.clone()).unwrap();
                let client = ClientConnection::new(Arc::clone(config), host).unwrap();
                let mut stream = StreamOwned::new(client, stream);
                let answer = exchange(&mut stream, &request);
                let version = stream.conn.protocol_version();
                reply.encryption = version.map(|version| format!("{version:?}"));
                answer
            }
        };
        let answer = String::from_utf8_lossy(&answer);
        let head = answer.split("\r\n\r\n").next().unwrap();
        let mut lines = head.split("\r\n");
        let status = lines.next().unwrap().split(' ').nth(1);
        let status = status.and_then(|status| status.parse().ok());
        reply.status = status.expect("this is no answer");
        let headers = lines.filter_map(|line| line.split_once(':'));
        let headers = headers.map(|(name, value)| (name.to_owned(), value.trim().to_owned()));
        reply.headers = headers.collect();
        reply
    }
}

fn exchange(mut stream: impl Read + Write, request: &str) -> Vec<u8> {
    let sent = stream.write_all(request.as_bytes());
    sent.and_then(|()| stream.flush())
        .expect("the request cannot be sent");
    let mut answer = Vec::new();
    match stream.take(LIMIT).read_to_end(&mut answer) {
        Ok(_) => {}
        // Some servers do not end the encryption, only the connection.
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => {}
        Err(error) => panic!("the answer cannot be read: {:?}", error.kind()),
    }
    answer
}
