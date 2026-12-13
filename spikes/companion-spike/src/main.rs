//! Measures ADR 0026's channel with a real Secure Enclave key (macOS):
//! `cargo run --release -p companion-spike [-- --presence]`.
//! `--presence` makes the phone's key need Touch ID (or the password) for
//! every signature, and runs one handshake with it.

#[cfg(target_os = "macos")]
use std::sync::Arc;
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
use companion_spike::*;

#[cfg(target_os = "macos")]
fn stats(mut v: Vec<Duration>) -> String {
    v.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    format!(
        "median {:.2} ms, p95 {:.2} ms, max {:.2} ms (n={})",
        ms(v[v.len() / 2]),
        ms(v[v.len() * 95 / 100]),
        ms(v[v.len() - 1]),
        v.len()
    )
}

/// `n` connections from `phone` to `mac`, each side waiting up to
/// `timeout` for the other ([`INTERACTIVE_TIMEOUT`] when the phone's key
/// asks a person for Touch ID).
#[cfg(target_os = "macos")]
fn handshakes(
    mac: &Arc<dyn P256Key>,
    phone: &Arc<dyn P256Key>,
    n: usize,
    timeout: Duration,
) -> Vec<Duration> {
    let server = Arc::new(server_config(mac.clone(), Some(vec![fp(phone)]), TLS13_ONLY).unwrap());
    let client = Arc::new(client_config(phone.clone(), fp(mac), TLS13_ONLY).unwrap());
    (0..n)
        .map(|_| {
            let t = Instant::now();
            let (c, s) = connect_within(server.clone(), client.clone(), timeout);
            c.expect("phone side");
            s.expect("Mac side");
            t.elapsed()
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn fp(k: &Arc<dyn P256Key>) -> [u8; 32] {
    fingerprint(&spki(&k.point()))
}

#[cfg(target_os = "macos")]
fn signs(k: &dyn P256Key, n: usize) -> Vec<Duration> {
    (0..n)
        .map(|i| {
            let t = Instant::now();
            k.sign(&i.to_le_bytes()).expect("sign");
            t.elapsed()
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn main() {
    let presence = std::env::args().any(|a| a == "--presence");
    let mac: Arc<dyn P256Key> = Arc::new(SoftwareKey::generate());

    let t = Instant::now();
    let enclave = match platform::EnclaveKey::generate(presence) {
        Ok(k) => k,
        Err(e) => {
            println!("Secure Enclave key: FAILED: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "Secure Enclave key made in {:.1} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    println!(
        "  private key exportable: {}",
        platform::exportable(&enclave)
    );
    let phone: Arc<dyn P256Key> = Arc::new(enclave);

    if presence {
        println!("One handshake; macOS will ask for Touch ID or your password…");
        println!(
            "  {}",
            stats(handshakes(&mac, &phone, 1, INTERACTIVE_TIMEOUT))
        );
        return;
    }

    let software: Arc<dyn P256Key> = Arc::new(SoftwareKey::generate());
    println!("Signing (ECDSA P-256, SHA-256):");
    println!("  Secure Enclave: {}", stats(signs(phone.as_ref(), 200)));
    println!(
        "  software (ring): {}",
        stats(signs(software.as_ref(), 200))
    );

    // Warm up, then measure whole connections over loopback TCP.
    handshakes(&mac, &software, 5, TIMEOUT);
    println!("Connection (TCP connect, TLS 1.3 handshake, one round trip), loopback:");
    println!(
        "  phone key in the Secure Enclave: {}",
        stats(handshakes(&mac, &phone, 200, TIMEOUT))
    );
    println!(
        "  phone key in software:           {}",
        stats(handshakes(&mac, &software, 200, TIMEOUT))
    );

    let server = Arc::new(server_config(mac.clone(), Some(vec![fp(&phone)]), TLS13_ONLY).unwrap());
    let client = Arc::new(client_config(phone.clone(), fp(&mac), TLS13_ONLY).unwrap());
    let (c, s) = connect(server, client);
    let (c, s) = (c.unwrap(), s.unwrap());
    println!(
        "Negotiated: {} {}, handshake {}",
        c.version, c.suite, c.kind
    );
    println!(
        "  peer keys are raw SPKIs ({} and {} bytes); exporters equal: {}; code on both screens: {:06} / {:06}",
        c.peer_spki.len(),
        s.peer_spki.len(),
        c.pairing == s.pairing,
        c.sas,
        s.sas
    );

    println!("Refusals:");
    let stranger: Arc<dyn P256Key> = Arc::new(SoftwareKey::generate());
    let refuse = |what: &str,
                  srv: Arc<dyn P256Key>,
                  pins: Vec<[u8; 32]>,
                  cli: Arc<dyn P256Key>,
                  mac_pin: [u8; 32]| {
        let server = Arc::new(server_config(srv, Some(pins), TLS13_ONLY).unwrap());
        let client = Arc::new(client_config(cli, mac_pin, TLS13_ONLY).unwrap());
        let (c, s) = connect(server, client);
        println!(
            "  {what}:\n    phone: {:?}\n    Mac:   {:?}",
            c.err(),
            s.err()
        );
    };
    refuse(
        "a Mac the phone didn't pin",
        stranger.clone(),
        vec![fp(&phone)],
        phone.clone(),
        fp(&mac),
    );
    refuse(
        "a phone the Mac didn't pair",
        mac.clone(),
        vec![fp(&software)],
        phone.clone(),
        fp(&mac),
    );
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("The Secure Enclave measurements run on macOS only.");
}
