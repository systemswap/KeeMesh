//! Makes certificates for the test servers.

use std::{
    net::IpAddr,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use ::aws_lc_rs::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair},
};
use keemesh_core::model::Time;
use keemesh_sync::tls::CertificateFingerprint;
use rustls::{
    ServerConfig,
    crypto::aws_lc_rs,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
    version::{TLS12, TLS13},
};

const DAY: i64 = 24 * 60 * 60;

/// A private key and a certificate for it.
pub(crate) struct Identity {
    key: Arc<EcdsaKeyPair>,
    pub(crate) certificate: CertificateDer<'static>,
}

/// What goes into a certificate.
#[derive(Clone)]
pub(crate) struct Text {
    pub(crate) name: &'static str,
    pub(crate) organisation: &'static str,
    /// The addresses of the server.
    pub(crate) addresses: Vec<IpAddr>,
    /// From when and until when it is valid, in days from now.
    pub(crate) days: (i64, i64),
    pub(crate) is_authority: bool,
    pub(crate) serial: u8,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            name: "nas",
            organisation: "Example",
            addresses: vec![[127, 0, 0, 1].into()],
            days: (-1, 365),
            is_authority: false,
            serial: 1,
        }
    }
}

impl Identity {
    /// A certificate that the server has issued itself.
    pub(crate) fn alone(text: &Text) -> Self {
        let key = Arc::new(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap());
        Self::with_key(text, key)
    }

    fn with_key(text: &Text, key: Arc<EcdsaKeyPair>) -> Self {
        let certificate = certificate(text, &key, text, &key);
        Self { key, certificate }
    }

    /// Another certificate for the same key.
    pub(crate) fn renewed(&self, text: &Text) -> Self {
        Self::with_key(text, Arc::clone(&self.key))
    }

    /// A certificate from this authority. `own` is the text of its own one.
    pub(crate) fn issue(&self, own: &Text, text: &Text) -> Self {
        let key = Arc::new(EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap());
        Self {
            certificate: certificate(text, &key, own, &self.key),
            key,
        }
    }

    /// The certificate of this one with the key of another one.
    pub(crate) fn with_key_of(&self, other: &Self) -> Self {
        Self {
            key: Arc::clone(&other.key),
            certificate: self.certificate.clone(),
        }
    }

    /// Computed here and not by the code that is tested.
    pub(crate) fn fingerprint(&self) -> CertificateFingerprint {
        let sum = ::aws_lc_rs::digest::digest(&::aws_lc_rs::digest::SHA256, &self.certificate);
        let text: String = sum
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        CertificateFingerprint::parse(&text).unwrap()
    }

    /// The certificate as a text file, as systems keep them.
    pub(crate) fn pem(&self) -> String {
        use base64::{Engine, prelude::BASE64_STANDARD};
        let text = BASE64_STANDARD.encode(&self.certificate);
        let lines: Vec<&str> = text
            .as_bytes()
            .chunks(64)
            .map(|line| str::from_utf8(line).unwrap())
            .collect();
        let lines = lines.join("\n");
        format!("-----BEGIN CERTIFICATE-----\n{lines}\n-----END CERTIFICATE-----\n")
    }

    /// The settings of a server that shows this certificate.
    pub(crate) fn server(&self, version: Version) -> Arc<ServerConfig> {
        let provider = Arc::new(aws_lc_rs::default_provider());
        let key = self.key.to_pkcs8v1().unwrap().as_ref().to_vec();
        let key = PrivatePkcs8KeyDer::from(key).into();
        let key = provider.key_provider.load_private_key(key).unwrap();
        // This does not check whether the key and the certificate belong
        // together.
        let shown = CertifiedKey::new(vec![self.certificate.clone()], key);
        let versions = match version {
            Version::Tls12 => [&TLS12],
            Version::Tls13 => [&TLS13],
        };
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&versions)
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(Always(Arc::new(shown))));
        Arc::new(config)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    Tls12,
    Tls13,
}

#[derive(Debug)]
struct Always(Arc<CertifiedKey>);

impl ResolvesServerCert for Always {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

/// RFC 5280, section 4.1.
fn certificate(
    text: &Text,
    key: &EcdsaKeyPair,
    issuer: &Text,
    issuer_key: &EcdsaKeyPair,
) -> CertificateDer<'static> {
    // ecdsa-with-SHA256
    let algorithm = der(6, [0x2A, 0x86, 0x48, 0xCE, 0x3D, 4, 3, 2]);
    let algorithm = list(0x30, &[algorithm]);
    let name = |text: &Text| {
        let part = |number: u8, text: &str| {
            let part = [der(6, [0x55, 4, number]), der(0x0C, text)];
            list(0x31, &[list(0x30, &part)])
        };
        list(0x30, &[part(10, text.organisation), part(3, text.name)])
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = i64::try_from(now.as_secs()).unwrap();
    let time = |days: i64| {
        let time = Time::from_unix(now + days * DAY).unwrap().calendar();
        let text = format!(
            "{:04}{:02}{:02}{:02}{:02}{:02}Z",
            time.year, time.month, time.day, time.hour, time.minute, time.second
        );
        der(0x18, text)
    };
    let extension = |number: u8, value: Vec<u8>| {
        let parts = [der(6, [0x55, 0x1D, number]), der(4, value)];
        list(0x30, &parts)
    };
    let extensions = if text.is_authority {
        extension(19, list(0x30, &[der(1, [0xFF])]))
    } else {
        let addresses = text.addresses.iter().map(|address| match address {
            IpAddr::V4(address) => der(0x87, address.octets()),
            IpAddr::V6(address) => der(0x87, address.octets()),
        });
        extension(17, list(0x30, &addresses.collect::<Vec<_>>()))
    };
    // id-ecPublicKey, prime256v1
    let kind = [
        der(6, [0x2A, 0x86, 0x48, 0xCE, 0x3D, 2, 1]),
        der(6, [0x2A, 0x86, 0x48, 0xCE, 0x3D, 3, 1, 7]),
    ];
    let public = [&[0], key.public_key().as_ref()].concat();
    let content = list(
        0x30,
        &[
            list(0xA0, &[der(2, [2])]),
            der(2, [text.serial]),
            algorithm.clone(),
            name(issuer),
            list(0x30, &[time(text.days.0), time(text.days.1)]),
            name(text),
            list(0x30, &[list(0x30, &kind), der(3, public)]),
            list(0xA3, &[list(0x30, &[extensions])]),
        ],
    );
    let signature = issuer_key.sign(&SystemRandom::new(), &content).unwrap();
    let signature = der(3, [&[0], signature.as_ref()].concat());
    list(0x30, &[content, algorithm, signature]).into()
}

/// One element of DER.
fn der(tag: u8, content: impl AsRef<[u8]>) -> Vec<u8> {
    let content = content.as_ref();
    let length = content.len().to_be_bytes();
    let length = &length[length.iter().position(|byte| *byte > 0).unwrap_or(7)..];
    let mut element = vec![tag];
    if content.len() >= 0x80 {
        element.push(0x80 | u8::try_from(length.len()).unwrap());
    }
    element.extend_from_slice(length);
    element.extend_from_slice(content);
    element
}

/// An element that is made of others.
fn list(tag: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    der(tag, parts.concat())
}
