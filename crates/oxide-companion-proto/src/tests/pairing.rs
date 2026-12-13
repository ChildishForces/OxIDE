use std::net::SocketAddr;

use crate::Error;
use crate::pairing::*;
use crate::tls::{client_config, server_config, spki};

use super::channel::{connect, key, pin};

fn addrs() -> Vec<SocketAddr> {
    vec![
        "192.168.1.20:64400".parse().unwrap(),
        "[fd7a:115c::1]:64400".parse().unwrap(),
    ]
}

#[test]
fn an_invite_round_trips_and_fits_a_qr_code() {
    let inv = Invite::new([7; 32], addrs(), 1_000).unwrap();
    assert_eq!(inv.expires, 1_000 + VALIDITY_SECS);
    let text = inv.to_text();
    assert!(text.starts_with(PREFIX));
    assert!(text.len() < 200, "{} bytes", text.len());
    assert_eq!(Invite::parse(&text).unwrap(), inv);
    // Fresh secrets.
    assert_ne!(
        Invite::new([7; 32], addrs(), 1_000).unwrap().secret,
        inv.secret
    );
}

#[test]
fn anything_else_isnt_an_invite() {
    let good = Invite::new([7; 32], addrs(), 1_000).unwrap().to_text();
    let k = good
        .split('&')
        .find(|p| p.starts_with("k="))
        .unwrap()
        .to_string();
    let s = good
        .split('&')
        .find(|p| p.starts_with("s="))
        .unwrap()
        .to_string();
    let base = format!("{PREFIX}v=1&{k}&{s}&e=1120");
    assert!(Invite::parse(&format!("{base}&a=10.0.0.1:1")).is_ok());
    let cases = [
        String::new(),
        "https://example.com/?v=1".into(),
        base.clone(),                       // no address
        format!("{base}&a=10.0.0.1:1&x=1"), // unknown field
        format!("{base}&a=10.0.0.1:1&e=5"), // repeated
        format!("{base}&a=10.0.0.1"),       // no port
        format!("{base}&a=host.local:1"),   // names aren't addresses
        format!("{base}&a=10.0.0.1:1&").replace("v=1", "v=2"),
        format!("{base}&a=10.0.0.1:1").replace("e=1120", "e=-5"),
        format!("{base}&a=10.0.0.1:1").replace("e=1120", "e="),
        format!("{base}&a=10.0.0.1:1").replace("e=1120", "e=99999999999999999999999"),
        format!("{base}&a=10.0.0.1:1").replace(&k, "k=AAAA"),
        format!("{base}&a=10.0.0.1:1").replace(&s, &format!("{s}AA")),
        format!("{base}&a=10.0.0.1:1&v"),
        format!("{base}{}", "&a=10.0.0.1:1".repeat(MAX_ADDRS + 1)),
        format!("{base}&a=10.0.0.1:1{}", " ".repeat(MAX_INVITE)),
    ];
    for c in cases {
        assert!(
            matches!(Invite::parse(&c), Err(Error::BadInvite(_))),
            "accepted {c:?}"
        );
    }
    assert!(Invite::new([0; 32], vec![], 0).is_err());
}

#[test]
fn expiry_allows_for_clocks_but_not_long_invites() {
    let inv = Invite::new([7; 32], addrs(), 1_000).unwrap();
    assert!(inv.check_time(1_000).is_ok());
    // The phone's clock a little ahead or behind.
    assert!(
        inv.check_time(1_000 + VALIDITY_SECS + CLOCK_SKEW_SECS - 1)
            .is_ok()
    );
    assert!(inv.check_time(1_000 - CLOCK_SKEW_SECS).is_ok());
    assert_eq!(
        inv.check_time(1_000 + VALIDITY_SECS + CLOCK_SKEW_SECS),
        Err(Error::Expired)
    );
    // An invite claiming to last a day is refused.
    let long = Invite {
        expires: 1_000 + 86_400,
        ..inv
    };
    assert_eq!(long.check_time(1_000), Err(Error::Expired));
}

#[test]
fn the_proof_binds_the_secret_the_connection_and_both_keys() {
    let (mac, phone, act) = (key(), key(), key());
    let inv = Invite::new(pin(&mac), addrs(), 0).unwrap();
    let act_spki = spki(&act.point());
    let (p, m) = connect(
        server_config(mac.clone(), None).unwrap(),
        client_config(phone.clone(), inv.mac).unwrap(),
    );
    let (p, m) = (p.unwrap(), m.unwrap());
    let channel = spki(&phone.point());
    let proof = proof(&inv.secret, &p.proof_exporter, &channel, &act_spki);
    assert!(verify_proof(
        &inv.secret,
        &m.proof_exporter,
        &m.key,
        &act_spki,
        &proof
    ));
    // The wrong secret, another channel key, another act key: refused.
    assert!(!verify_proof(
        &[0; 16],
        &m.proof_exporter,
        &m.key,
        &act_spki,
        &proof
    ));
    let other = spki(&key().point());
    assert!(!verify_proof(
        &inv.secret,
        &m.proof_exporter,
        &other,
        &act_spki,
        &proof
    ));
    assert!(!verify_proof(
        &inv.secret,
        &m.proof_exporter,
        &m.key,
        &other,
        &proof
    ));
    // Replayed on another connection: refused.
    let (_, m2) = connect(
        server_config(mac, None).unwrap(),
        client_config(phone, inv.mac).unwrap(),
    );
    let m2 = m2.unwrap();
    assert_ne!(m2.proof_exporter, m.proof_exporter);
    assert!(!verify_proof(
        &inv.secret,
        &m2.proof_exporter,
        &m2.key,
        &act_spki,
        &proof
    ));
    // The keys' boundary is part of what's signed.
    let mut joined = channel.clone();
    joined.extend_from_slice(&act_spki);
    let shifted = proof_with(&inv.secret, &p.proof_exporter, &joined, &[]);
    assert_ne!(shifted, proof);
}

fn proof_with(secret: &[u8; 16], exporter: &[u8; 32], a: &[u8], b: &[u8]) -> [u8; 32] {
    proof(secret, exporter, a, b)
}

#[test]
fn codes_are_six_digits() {
    assert_eq!(format_code(42), "000 042");
    assert_eq!(format_code(123_456), "123 456");
    assert!(code(&[0xff; 32]) < 1_000_000);
    assert_ne!(code(&[1; 32]), code(&[2; 32]));
}
