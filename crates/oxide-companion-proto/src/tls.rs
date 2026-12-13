//! The channel (ADR 0026, D-1797173010): TLS 1.3 through rustls, both
//! sides authenticated by one P-256 raw public key each (RFC 7250), pinned
//! by the SHA-256 of its `SubjectPublicKeyInfo`. The private keys stay
//! wherever they live (the phone's in the Secure Enclave): rustls only
//! asks a [`P256Key`] to sign.
//!
//! - Only TLS 1.3, only `ecdsa_secp256r1_sha256`, only raw public keys.
//! - **No session resumption**, on either side: a resumed connection skips
//!   the client's signature, so it wouldn't prove the phone's key, and a
//!   ticket would outlive a revocation.

use std::fmt::Debug;
use std::sync::Arc;

use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{AlwaysResolvesClientRawPublicKeys, ClientConfig};
use rustls::crypto::{CryptoProvider, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{AlwaysResolvesServerRawPublicKeys, ServerConfig};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{
    CertificateError, ConnectionCommon, DigitallySignedStruct, DistinguishedName, Error,
    SignatureAlgorithm, SignatureScheme, SupportedProtocolVersion,
};

use crate::pairing::{CODE_LABEL, PROOF_LABEL};

/// The one signature scheme either side accepts.
pub const SCHEME: SignatureScheme = SignatureScheme::ECDSA_NISTP256_SHA256;
/// A P-256 public key's `SubjectPublicKeyInfo` before its 65-byte point:
/// `id-ecPublicKey`, `prime256v1`, an uncompressed point.
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
/// A P-256 key that signs without handing its private half to rustls.
pub trait P256Key: Debug + Send + Sync {
    /// The public key as an uncompressed point (`04 || x || y`).
    fn point(&self) -> [u8; 65];
    /// An ECDSA signature over SHA-256 of `message`, DER-encoded (what TLS
    /// 1.3's `ecdsa_secp256r1_sha256` carries).
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String>;
}

/// The key's `SubjectPublicKeyInfo`, as a raw public key is sent.
pub fn spki(point: &[u8; 65]) -> Vec<u8> {
    let mut out = P256_SPKI_PREFIX.to_vec();
    out.extend_from_slice(point);
    out
}

/// What a device is pinned by: SHA-256 of its `SubjectPublicKeyInfo`.
pub fn fingerprint(spki: &[u8]) -> [u8; 32] {
    let d = ring::digest::digest(&ring::digest::SHA256, spki);
    d.as_ref().try_into().expect("SHA-256 is 32 bytes")
}

fn is_p256_spki(der: &[u8]) -> bool {
    der.len() == P256_SPKI_PREFIX.len() + 65
        && der[..P256_SPKI_PREFIX.len()] == P256_SPKI_PREFIX
        && der[P256_SPKI_PREFIX.len()] == 0x04
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A P-256 key in software: the Mac's channel key (kept as PKCS#8 in the
/// system's store, D-887), and tests'.
pub struct SoftwareKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
    rng: SystemRandom,
}

impl SoftwareKey {
    pub fn generate() -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .expect("generate a P-256 key");
        Self::from_pkcs8(pkcs8.as_ref()).expect("read back the key just made")
    }

    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, crate::Error> {
        let rng = SystemRandom::new();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &rng)
            .map_err(|_| crate::Error::BadKey)?;
        Ok(Self {
            pair,
            pkcs8: pkcs8.to_vec(),
            rng,
        })
    }

    /// The private key, to store. Secret: only for the system's store.
    pub fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }
}

impl Debug for SoftwareKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SoftwareKey")
    }
}

impl P256Key for SoftwareKey {
    fn point(&self) -> [u8; 65] {
        self.pair
            .public_key()
            .as_ref()
            .try_into()
            .expect("an uncompressed P-256 point")
    }

    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        self.pair
            .sign(&self.rng, message)
            .map(|s| s.as_ref().to_vec())
            .map_err(|_| "signing failed".to_string())
    }
}

/// A [`P256Key`] as rustls's signing key.
#[derive(Debug)]
struct ExternalKey(Arc<dyn P256Key>);

impl SigningKey for ExternalKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered
            .contains(&SCHEME)
            .then(|| Box::new(ExternalSigner(self.0.clone())) as Box<dyn Signer>)
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(SubjectPublicKeyInfoDer::from(spki(&self.0.point())))
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        SignatureAlgorithm::ECDSA
    }
}

#[derive(Debug)]
struct ExternalSigner(Arc<dyn P256Key>);

impl Signer for ExternalSigner {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        self.0.sign(message).map_err(Error::General)
    }

    fn scheme(&self) -> SignatureScheme {
        SCHEME
    }
}

fn certified(key: Arc<dyn P256Key>) -> Arc<CertifiedKey> {
    let der = CertificateDer::from(spki(&key.point()));
    Arc::new(CertifiedKey::new(vec![der], Arc::new(ExternalKey(key))))
}

/// The peer must present one P-256 raw public key; with pins, its
/// fingerprint must be one of them. Without pins (pairing), any P-256 key
/// passes, and the handshake still proves the peer holds it.
#[derive(Debug)]
pub struct Pinned {
    pins: Option<Vec<[u8; 32]>>,
    provider: Arc<CryptoProvider>,
}

impl Pinned {
    pub fn new(pins: Option<Vec<[u8; 32]>>) -> Self {
        Self {
            pins,
            provider: provider(),
        }
    }

    fn check(
        &self,
        end_entity: &CertificateDer<'_>,
        rest: &[CertificateDer<'_>],
    ) -> Result<(), Error> {
        if !rest.is_empty() || !is_p256_spki(end_entity.as_ref()) {
            return Err(Error::InvalidCertificate(CertificateError::BadEncoding));
        }
        match &self.pins {
            None => Ok(()),
            Some(pins) => {
                let seen = fingerprint(end_entity.as_ref());
                // Every pin compared, whatever matched first.
                let found = pins
                    .iter()
                    .fold(false, |hit, pin| constant_time_eq(pin, &seen) | hit);
                if found {
                    Ok(())
                } else {
                    Err(Error::InvalidCertificate(
                        CertificateError::ApplicationVerificationFailure,
                    ))
                }
            }
        }
    }

    fn signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        if dss.scheme != SCHEME {
            return Err(Error::InvalidCertificate(CertificateError::BadSignature));
        }
        verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(cert.as_ref()),
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.check(end_entity, intermediates)
            .map(|()| ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is refused".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SCHEME]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

impl ClientCertVerifier for Pinned {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        self.check(end_entity, intermediates)
            .map(|()| ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is refused".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SCHEME]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

const TLS13_ONLY: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];

/// The Mac's side: its key, and the phones it knows by their channel keys'
/// fingerprints (`None` while pairing: any P-256 key, which the handshake
/// still proves the phone holds). The pins are fixed for the config's
/// life: make one per accepted connection, so a revocation applies to the
/// next one.
pub fn server_config(
    key: Arc<dyn P256Key>,
    phones: Option<Vec<[u8; 32]>>,
) -> Result<ServerConfig, Error> {
    server_config_with(key, phones, TLS13_ONLY)
}

pub(crate) fn server_config_with(
    key: Arc<dyn P256Key>,
    phones: Option<Vec<[u8; 32]>>,
    versions: &[&'static SupportedProtocolVersion],
) -> Result<ServerConfig, Error> {
    let mut config = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(versions)?
        .with_client_cert_verifier(Arc::new(Pinned::new(phones)))
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(certified(
            key,
        ))));
    // No resumption: a resumed connection skips the phone's signature, so
    // it wouldn't prove the key, and a ticket would outlive a revocation.
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    Ok(config)
}

/// The phone's side: its channel key, and the Mac's pinned fingerprint
/// (from the invite).
pub fn client_config(key: Arc<dyn P256Key>, mac: [u8; 32]) -> Result<ClientConfig, Error> {
    client_config_with(key, mac, TLS13_ONLY)
}

pub(crate) fn client_config_with(
    key: Arc<dyn P256Key>,
    mac: [u8; 32],
    versions: &[&'static SupportedProtocolVersion],
) -> Result<ClientConfig, Error> {
    let mut config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(versions)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned::new(Some(vec![mac]))))
        .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(certified(
            key,
        ))));
    config.resumption = rustls::client::Resumption::disabled();
    Ok(config)
}

/// The name the phone connects to. Raw public keys carry no names, so
/// it's never checked; it's the same everywhere.
pub fn server_name() -> ServerName<'static> {
    ServerName::try_from("oxide-companion").expect("a valid name")
}

/// The point (`04 || x || y`) of a P-256 `SubjectPublicKeyInfo`.
pub fn point_of(spki: &[u8]) -> Result<&[u8], crate::Error> {
    if is_p256_spki(spki) {
        Ok(&spki[P256_SPKI_PREFIX.len()..])
    } else {
        Err(crate::Error::BadKey)
    }
}

/// What a finished handshake says about the peer and the connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    /// The peer's `SubjectPublicKeyInfo`.
    pub key: Vec<u8>,
    pub fingerprint: [u8; 32],
    /// For [`crate::pairing::proof`].
    pub proof_exporter: [u8; 32],
    /// [`crate::pairing::code`].
    pub code: u32,
}

/// Reads [`Peer`] from a connection whose handshake is done.
pub fn peer<C>(conn: &ConnectionCommon<C>) -> Result<Peer, Error> {
    if conn.is_handshaking() {
        return Err(Error::HandshakeNotComplete);
    }
    let key = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| c.as_ref().to_vec())
        .ok_or(Error::NoCertificatesPresented)?;
    let proof_exporter = conn.export_keying_material([0u8; 32], PROOF_LABEL, None)?;
    let code_exporter = conn.export_keying_material([0u8; 32], CODE_LABEL, None)?;
    Ok(Peer {
        fingerprint: fingerprint(&key),
        key,
        proof_exporter,
        code: crate::pairing::code(&code_exporter),
    })
}
