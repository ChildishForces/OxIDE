use std::sync::Arc;

use rustls::ClientConfig;

use super::*;

fn key() -> Arc<dyn P256Key> {
    Arc::new(SoftwareKey::generate())
}

fn pin(key: &Arc<dyn P256Key>) -> [u8; 32] {
    fingerprint(&spki(&key.point()))
}

fn run(
    mac: &Arc<dyn P256Key>,
    phones: Option<Vec<[u8; 32]>>,
    phone: &Arc<dyn P256Key>,
    mac_pin: [u8; 32],
) -> (Result<Session, String>, Result<Session, String>) {
    let server = server_config(mac.clone(), phones, TLS13_ONLY).unwrap();
    let client = client_config(phone.clone(), mac_pin, TLS13_ONLY).unwrap();
    connect(Arc::new(server), Arc::new(client))
}

#[test]
fn pinned_keys_connect_both_ways() {
    let (mac, phone) = (key(), key());
    let (c, s) = run(&mac, Some(vec![pin(&phone)]), &phone, pin(&mac));
    let (c, s) = (c.unwrap(), s.unwrap());
    assert_eq!(c.peer_spki, spki(&mac.point()));
    assert_eq!(s.peer_spki, spki(&phone.point()));
    assert_eq!(c.pairing, s.pairing);
    assert_eq!(c.sas, s.sas);
    assert!(c.sas < 1_000_000);
    assert_eq!(c.version, "Some(TLSv1_3)");
}

#[test]
fn a_phone_among_several_pins_connects() {
    let (mac, phone) = (key(), key());
    let pins = vec![pin(&key()), pin(&phone), pin(&key())];
    let (c, s) = run(&mac, Some(pins), &phone, pin(&mac));
    assert!(c.is_ok() && s.is_ok());
}

#[test]
fn the_wrong_mac_is_refused() {
    let (mac, phone, impostor) = (key(), key(), key());
    // The phone pinned `mac`; `impostor` answers.
    let (c, s) = run(&impostor, Some(vec![pin(&phone)]), &phone, pin(&mac));
    assert!(c.is_err(), "the phone accepted another Mac");
    assert!(s.is_err());
}

#[test]
fn an_unknown_phone_is_refused() {
    let (mac, phone, stranger) = (key(), key(), key());
    let (c, s) = run(&mac, Some(vec![pin(&phone)]), &stranger, pin(&mac));
    assert!(s.is_err(), "the Mac accepted an unpaired phone");
    assert!(c.is_err(), "the stranger got an answer");
}

#[test]
fn no_pins_refuses_everyone() {
    let (mac, phone) = (key(), key());
    let (c, s) = run(&mac, Some(vec![]), &phone, pin(&mac));
    assert!(c.is_err() && s.is_err());
}

#[test]
fn a_phone_without_a_key_is_refused() {
    let (mac, phone) = (key(), key());
    let server = server_config(mac.clone(), Some(vec![pin(&phone)]), TLS13_ONLY).unwrap();
    let client = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(TLS13_ONLY)
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned::new(Some(vec![pin(&mac)]))))
        .with_no_client_auth();
    let (c, s) = connect(Arc::new(server), Arc::new(client));
    assert!(s.is_err() && c.is_err());
}

#[test]
fn tls_1_2_is_refused() {
    let (mac, phone) = (key(), key());
    let server = server_config(mac.clone(), Some(vec![pin(&phone)]), TLS13_ONLY).unwrap();
    let client = client_config(phone.clone(), pin(&mac), &[&rustls::version::TLS12]).unwrap();
    let (c, s) = connect(Arc::new(server), Arc::new(client));
    assert!(c.is_err() && s.is_err());
}

#[test]
fn pairing_proves_the_secret_on_this_connection_only() {
    let (mac, phone) = (key(), key());
    let secret = [7u8; 16];
    let phone_spki = spki(&phone.point());
    // Pairing: the Mac doesn't know the phone yet.
    let (c, s) = run(&mac, None, &phone, pin(&mac));
    let (c, s) = (c.unwrap(), s.unwrap());
    let proof = pairing_proof(&secret, &c.pairing, &phone_spki);
    assert!(verify_pairing_proof(
        &secret,
        &s.pairing,
        &s.peer_spki,
        &proof
    ));
    // The wrong secret, or the proof for another key, fails.
    assert!(!verify_pairing_proof(
        &[8u8; 16],
        &s.pairing,
        &s.peer_spki,
        &proof
    ));
    let other = spki(&key().point());
    assert!(!verify_pairing_proof(&secret, &s.pairing, &other, &proof));
    // Replayed on a new connection, it fails.
    let (_, s2) = run(&mac, None, &phone, pin(&mac));
    let s2 = s2.unwrap();
    assert_ne!(s.pairing, s2.pairing);
    assert!(!verify_pairing_proof(
        &secret,
        &s2.pairing,
        &s2.peer_spki,
        &proof
    ));
}

#[test]
fn spki_is_p256_and_checked() {
    let k = key();
    let der = spki(&k.point());
    assert_eq!(der.len(), 91);
    assert!(is_p256_spki(&der));
    let mut bad = der.clone();
    bad[20] ^= 1; // the curve's OID
    assert!(!is_p256_spki(&bad));
    assert!(!is_p256_spki(&der[..90]));
}

#[test]
fn every_connection_is_a_full_handshake() {
    // Resumption would skip the phone's signature (and outlive revocation).
    let (mac, phone) = (key(), key());
    let server = Arc::new(server_config(mac.clone(), Some(vec![pin(&phone)]), TLS13_ONLY).unwrap());
    let client = Arc::new(client_config(phone.clone(), pin(&mac), TLS13_ONLY).unwrap());
    for _ in 0..3 {
        let (c, s) = connect(server.clone(), client.clone());
        assert_eq!(c.unwrap().kind, "Some(Full)");
        assert_eq!(s.unwrap().kind, "Some(Full)");
    }
}

#[derive(Debug)]
struct Counting(SoftwareKey, std::sync::atomic::AtomicUsize);

impl P256Key for Counting {
    fn point(&self) -> [u8; 65] {
        self.0.point()
    }
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.0.sign(message)
    }
}

#[test]
fn the_phone_signs_every_connection() {
    let mac = key();
    let counting = Arc::new(Counting(SoftwareKey::generate(), Default::default()));
    let phone: Arc<dyn P256Key> = counting.clone();
    let server = Arc::new(server_config(mac.clone(), Some(vec![pin(&phone)]), TLS13_ONLY).unwrap());
    let client = Arc::new(client_config(phone.clone(), pin(&mac), TLS13_ONLY).unwrap());
    for _ in 0..3 {
        let (c, s) = connect(server.clone(), client.clone());
        assert!(c.is_ok() && s.is_ok());
    }
    assert_eq!(counting.1.load(std::sync::atomic::Ordering::SeqCst), 3);
}
