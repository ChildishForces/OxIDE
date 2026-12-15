use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rustls::{ClientConfig, ClientConnection, ServerConfig, ServerConnection};

use crate::frame::{FrameReader, decode, encode};
use crate::msg::{Scopes, ToMac, ToPhone};
use crate::tls::*;

pub(crate) fn key() -> Arc<dyn P256Key> {
    Arc::new(SoftwareKey::generate())
}

pub(crate) fn pin(key: &Arc<dyn P256Key>) -> [u8; 32] {
    fingerprint(&spki(&key.point()))
}

/// One connection over loopback: the handshake, then the phone's Hello
/// and the Mac's Welcome as frames, so each side learns whether the other
/// accepted it.
pub(crate) fn connect(
    server: ServerConfig,
    client: ClientConfig,
) -> (Result<Peer, String>, Result<Peer, String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mac = std::thread::spawn(move || -> Result<Peer, String> {
        let (mut tcp, _) = listener.accept().map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut conn = ServerConnection::new(Arc::new(server)).map_err(|e| e.to_string())?;
        while conn.is_handshaking() {
            conn.complete_io(&mut tcp).map_err(|e| e.to_string())?;
        }
        let peer = peer(&conn).map_err(|e| e.to_string())?;
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        let hello: ToMac = decode(&read_frame(&mut tls)?).map_err(|e| e.to_string())?;
        assert!(matches!(hello, ToMac::Hello { .. }));
        let welcome = ToPhone::Welcome {
            protocol: crate::PROTOCOL,
            mac: "The Mac".into(),
            scopes: Scopes::DEFAULT,
        };
        tls.write_all(&encode(&welcome).unwrap())
            .map_err(|e| e.to_string())?;
        tls.flush().map_err(|e| e.to_string())?;
        Ok(peer)
    });
    let phone = (|| -> Result<Peer, String> {
        let mut tcp = TcpStream::connect(addr).map_err(|e| e.to_string())?;
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut conn =
            ClientConnection::new(Arc::new(client), server_name()).map_err(|e| e.to_string())?;
        while conn.is_handshaking() {
            conn.complete_io(&mut tcp).map_err(|e| e.to_string())?;
        }
        let peer = peer(&conn).map_err(|e| e.to_string())?;
        let mut tls = rustls::Stream::new(&mut conn, &mut tcp);
        let hello = ToMac::Hello {
            min: crate::PROTOCOL,
            max: crate::PROTOCOL,
        };
        tls.write_all(&encode(&hello).unwrap())
            .map_err(|e| e.to_string())?;
        let welcome: ToPhone = decode(&read_frame(&mut tls)?).map_err(|e| e.to_string())?;
        assert!(
            matches!(welcome, ToPhone::Welcome { protocol, .. } if protocol == crate::PROTOCOL)
        );
        Ok(peer)
    })();
    (phone, mac.join().unwrap())
}

fn read_frame(r: &mut impl Read) -> Result<Vec<u8>, String> {
    let mut reader = FrameReader::new();
    let mut buf = [0u8; 4096];
    loop {
        if let Some(f) = reader.next_frame().map_err(|e| e.to_string())? {
            return Ok(f);
        }
        let n = r.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("closed".into());
        }
        reader.push(&buf[..n]).map_err(|e| e.to_string())?;
    }
}

fn run(
    mac: &Arc<dyn P256Key>,
    phones: Option<Vec<[u8; 32]>>,
    phone: &Arc<dyn P256Key>,
    mac_pin: [u8; 32],
) -> (Result<Peer, String>, Result<Peer, String>) {
    connect(
        server_config(mac.clone(), phones).unwrap(),
        client_config(phone.clone(), mac_pin).unwrap(),
    )
}

#[test]
fn pinned_keys_connect_and_agree() {
    let (mac, phone) = (key(), key());
    let (p, m) = run(&mac, Some(vec![pin(&phone)]), &phone, pin(&mac));
    let (p, m) = (p.unwrap(), m.unwrap());
    assert_eq!(p.key, spki(&mac.point()));
    assert_eq!(p.fingerprint, pin(&mac));
    assert_eq!(m.fingerprint, pin(&phone));
    assert_eq!(p.proof_exporter, m.proof_exporter);
    assert_eq!(p.code, m.code);
    assert!(p.code < 1_000_000);
}

#[test]
fn one_pin_among_several() {
    let (mac, phone) = (key(), key());
    let (p, m) = run(
        &mac,
        Some(vec![pin(&key()), pin(&phone), pin(&key())]),
        &phone,
        pin(&mac),
    );
    assert!(p.is_ok() && m.is_ok());
}

#[test]
fn another_mac_is_refused() {
    let (mac, phone, impostor) = (key(), key(), key());
    let (p, m) = run(&impostor, Some(vec![pin(&phone)]), &phone, pin(&mac));
    assert!(p.unwrap_err().contains("ApplicationVerificationFailure"));
    assert!(m.is_err());
}

#[test]
fn an_unpaired_phone_is_refused() {
    let (mac, phone, stranger) = (key(), key(), key());
    let (p, m) = run(&mac, Some(vec![pin(&phone)]), &stranger, pin(&mac));
    assert!(m.unwrap_err().contains("ApplicationVerificationFailure"));
    assert!(p.is_err(), "the stranger got a Welcome");
}

#[test]
fn no_pins_refuse_everyone() {
    let (mac, phone) = (key(), key());
    let (p, m) = run(&mac, Some(vec![]), &phone, pin(&mac));
    assert!(p.is_err() && m.is_err());
}

#[test]
fn pairing_accepts_any_key_it_can_prove() {
    let (mac, phone) = (key(), key());
    let (p, m) = run(&mac, None, &phone, pin(&mac));
    assert_eq!(m.unwrap().key, spki(&phone.point()));
    assert!(p.is_ok());
}

#[test]
fn a_phone_without_a_key_is_refused() {
    let (mac, phone) = (key(), key());
    let client = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned::new(Some(vec![pin(&mac)]))))
        .with_no_client_auth();
    let (p, m) = connect(server_config(mac, Some(vec![pin(&phone)])).unwrap(), client);
    assert!(p.is_err() && m.is_err());
}

#[test]
fn tls_1_2_is_refused() {
    // Matching pins throughout, so only the version can be what's refused.
    let (mac, phone) = (key(), key());
    let tls12: &[&rustls::SupportedProtocolVersion] = &[&rustls::version::TLS12];
    let version = |e: &str| e.contains("ProtocolVersion") || e.contains("protocol version");
    // The control: the same keys over TLS 1.3 connect.
    let (p, m) = connect(
        server_config(mac.clone(), Some(vec![pin(&phone)])).unwrap(),
        client_config(phone.clone(), pin(&mac)).unwrap(),
    );
    assert!(p.is_ok() && m.is_ok(), "{p:?} {m:?}");
    // A phone offering only TLS 1.2 is refused for its version.
    let client = client_config_with(phone.clone(), pin(&mac), tls12).unwrap();
    let (p, m) = connect(
        server_config(mac.clone(), Some(vec![pin(&phone)])).unwrap(),
        client,
    );
    let (p, m) = (p.unwrap_err(), m.unwrap_err());
    assert!(version(&p) || version(&m), "phone: {p}; Mac: {m}");
    // And the phone refuses a Mac offering only TLS 1.2.
    let server = server_config_with(mac.clone(), Some(vec![pin(&phone)]), tls12).unwrap();
    let (p, m) = connect(server, client_config(phone, pin(&mac)).unwrap());
    let (p, m) = (p.unwrap_err(), m.unwrap_err());
    assert!(version(&p) || version(&m), "phone: {p}; Mac: {m}");
}

#[test]
fn every_connection_is_a_full_handshake() {
    #[derive(Debug)]
    struct Counting(SoftwareKey, AtomicUsize);
    impl P256Key for Counting {
        fn point(&self) -> [u8; 65] {
            self.0.point()
        }
        fn sign(&self, m: &[u8]) -> Result<Vec<u8>, String> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.sign(m)
        }
    }
    let mac = key();
    let counting = Arc::new(Counting(SoftwareKey::generate(), AtomicUsize::new(0)));
    let phone: Arc<dyn P256Key> = counting.clone();
    // The same configs each time, as an app reconnecting would keep them.
    let server = server_config(mac.clone(), Some(vec![pin(&phone)])).unwrap();
    let client = client_config(phone.clone(), pin(&mac)).unwrap();
    for _ in 0..3 {
        let (p, m) = connect(server.clone(), client.clone());
        assert!(p.is_ok() && m.is_ok());
    }
    assert_eq!(counting.1.load(Ordering::SeqCst), 3, "a connection resumed");
}

#[test]
fn keys_are_p256_and_checked() {
    let k = SoftwareKey::generate();
    let der = spki(&k.point());
    assert_eq!(der.len(), 91);
    assert_eq!(point_of(&der).unwrap(), &k.point()[..]);
    let mut bad = der.clone();
    bad[20] ^= 1; // the curve's OID
    assert!(point_of(&bad).is_err());
    assert!(point_of(&der[..90]).is_err());
    let back = SoftwareKey::from_pkcs8(k.pkcs8()).unwrap();
    assert_eq!(back.point(), k.point());
    assert!(SoftwareKey::from_pkcs8(b"not a key").is_err());
}
