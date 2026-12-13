//! ADR 0026's channel, as a spike: TLS 1.3 through rustls, both sides
//! authenticated by P-256 raw public keys (RFC 7250) pinned by their
//! SHA-256, the signing done by a key rustls never sees (a Secure Enclave
//! key on macOS, [`platform`]), and the pairing secret bound to the
//! connection through the TLS exporter (RFC 5705).
//!
//! What it answers is in the README.

use std::fmt::Debug;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{AlwaysResolvesClientRawPublicKeys, ClientConfig, ClientConnection};
use rustls::crypto::{CryptoProvider, verify_tls13_signature_with_raw_key};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{AlwaysResolvesServerRawPublicKeys, ServerConfig, ServerConnection};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, SignatureAlgorithm,
    SignatureScheme, SupportedProtocolVersion,
};

pub mod platform;

/// The one signature scheme either side accepts.
pub const SCHEME: SignatureScheme = SignatureScheme::ECDSA_NISTP256_SHA256;
/// A P-256 public key's `SubjectPublicKeyInfo` before its 65-byte point:
/// `id-ecPublicKey`, `prime256v1`, an uncompressed point.
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
/// The exporter label the pairing proof is keyed by.
pub const PAIRING_LABEL: &[u8] = b"EXPORTER-oxide-companion-pairing";
/// The exporter label the code compared on both screens comes from.
pub const SAS_LABEL: &[u8] = b"EXPORTER-oxide-companion-sas";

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

/// A software P-256 key (the Mac's side in the spike; tests).
pub struct SoftwareKey {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
}

impl SoftwareKey {
    pub fn generate() -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .expect("generate a P-256 key");
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng)
            .expect("read back the key just made");
        Self { pair, rng }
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

pub const TLS13_ONLY: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];

/// The Mac's side: its key, and the phones it knows (`None` while pairing).
pub fn server_config(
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

/// The phone's side: its key, and the Mac's pinned fingerprint.
pub fn client_config(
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

/// What one side knows once the handshake and a round trip are done.
#[derive(Debug)]
pub struct Session {
    pub peer_spki: Vec<u8>,
    pub pairing: [u8; 32],
    pub sas: u32,
    pub version: String,
    pub suite: String,
    /// `Full` unless the connection was resumed.
    pub kind: String,
}

/// The code both screens show at pairing: six digits from the exporter.
pub fn sas(exporter: &[u8; 32]) -> u32 {
    u32::from_be_bytes(exporter[..4].try_into().expect("4 bytes")) % 1_000_000
}

/// The phone's proof that it scanned the QR code: HMAC-SHA256 keyed by the
/// pairing secret over this connection's exporter and the phone's key, so
/// it's useless on any other connection or for any other key.
pub fn pairing_proof(secret: &[u8; 16], exporter: &[u8; 32], phone_spki: &[u8]) -> [u8; 32] {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    let mut ctx = ring::hmac::Context::with_key(&key);
    ctx.update(exporter);
    ctx.update(phone_spki);
    ctx.sign().as_ref().try_into().expect("32 bytes")
}

/// The Mac's check of [`pairing_proof`], in constant time.
pub fn verify_pairing_proof(
    secret: &[u8; 16],
    exporter: &[u8; 32],
    phone_spki: &[u8],
    proof: &[u8],
) -> bool {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret);
    let mut msg = exporter.to_vec();
    msg.extend_from_slice(phone_spki);
    ring::hmac::verify(&key, &msg, proof).is_ok()
}

fn describe<C>(conn: &rustls::ConnectionCommon<C>) -> Result<Session, String> {
    let peer_spki = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .map(|c| c.as_ref().to_vec())
        .ok_or("no peer key")?;
    let pairing = conn
        .export_keying_material([0u8; 32], PAIRING_LABEL, None)
        .map_err(|e| e.to_string())?;
    let sas_bytes = conn
        .export_keying_material([0u8; 32], SAS_LABEL, None)
        .map_err(|e| e.to_string())?;
    Ok(Session {
        peer_spki,
        pairing,
        sas: sas(&sas_bytes),
        version: format!("{:?}", conn.protocol_version()),
        suite: format!("{:?}", conn.negotiated_cipher_suite().map(|s| s.suite())),
        kind: format!("{:?}", conn.handshake_kind()),
    })
}

/// How long either side waits for the other with a software key.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// How long either side waits when the phone's key asks for Touch ID or
/// the password: a person has to answer the prompt mid-handshake.
pub const INTERACTIVE_TIMEOUT: Duration = Duration::from_secs(120);

/// Runs one connection over loopback TCP: the handshake, then a ping the
/// server answers, so the client learns whether the server accepted it
/// (in TLS 1.3 the client finishes before the server has checked its key).
pub fn connect(
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
) -> (Result<Session, String>, Result<Session, String>) {
    connect_within(server, client, TIMEOUT)
}

/// [`connect`], with each side waiting up to `timeout` for the other.
pub fn connect_within(
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
    timeout: Duration,
) -> (Result<Session, String>, Result<Session, String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local address");
    let server_side = std::thread::spawn(move || -> Result<Session, String> {
        let (mut tcp, _) = listener.accept().map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(timeout)).ok();
        let mut conn = ServerConnection::new(server).map_err(|e| e.to_string())?;
        while conn.is_handshaking() {
            conn.complete_io(&mut tcp).map_err(|e| e.to_string())?;
        }
        let session = describe(&conn)?;
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        let mut ping = [0u8; 4];
        tls.read_exact(&mut ping).map_err(|e| e.to_string())?;
        tls.write_all(b"pong").map_err(|e| e.to_string())?;
        tls.flush().map_err(|e| e.to_string())?;
        Ok(session)
    });
    let client_side = (|| -> Result<Session, String> {
        let mut tcp = TcpStream::connect(addr).map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(timeout)).ok();
        let name = ServerName::try_from("oxide-companion").expect("a valid name");
        let mut conn = ClientConnection::new(client, name).map_err(|e| e.to_string())?;
        while conn.is_handshaking() {
            conn.complete_io(&mut tcp).map_err(|e| e.to_string())?;
        }
        let session = describe(&conn)?;
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        tls.write_all(b"ping").map_err(|e| e.to_string())?;
        let mut pong = [0u8; 4];
        tls.read_exact(&mut pong).map_err(|e| e.to_string())?;
        if &pong != b"pong" {
            return Err("bad reply".into());
        }
        Ok(session)
    })();
    let server_result = server_side.join().expect("server thread");
    (client_side, server_result)
}

#[cfg(test)]
mod tests;
