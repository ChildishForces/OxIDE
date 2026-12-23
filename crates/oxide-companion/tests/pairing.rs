//! Pairing and the channel: who the Mac talks to (ADR 0026, milestone 2).

mod common;

use std::time::Duration;

use common::*;
use oxide_companion::proto::msg::{ByeReason, Scopes, ToMac, ToPhone};
use oxide_companion::{Event, Limits, PairingClosed, ProjectScope};

#[test]
fn a_phone_that_proves_the_secret_pairs_after_approve_with_the_same_code_on_both_screens() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let id = p.device_id();
    mac.expect("paired", |e| {
        (*e == Event::Paired { device: id }).then_some(())
    });
    let d = mac.device(id);
    assert_eq!(d.name, "Test Phone");
    assert_eq!(d.scopes, Scopes::DEFAULT);
    // The pairing connection carries on as the device's.
    p.send(&ToMac::Ping { n: 7 }).unwrap();
    assert_eq!(p.recv().unwrap(), ToPhone::Pong { n: 7 });
}

#[test]
fn a_paired_phone_reconnects_with_its_scopes() {
    let mac = Mac::start(quick());
    let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    drop(p.stream);
    let mut q = Phone::connect(
        mac.addr(),
        mac.c.fingerprint(),
        p.channel.clone(),
        p.act.clone(),
    )
    .unwrap();
    assert_eq!(
        q.hello().unwrap(),
        ToPhone::Welcome {
            protocol: oxide_companion::proto::PROTOCOL,
            mac: "Test Mac".into(),
            scopes: Scopes::DEFAULT
        }
    );
}

#[test]
fn a_key_the_mac_doesnt_know_is_refused() {
    let mac = Mac::start(quick());
    let (c, a) = new_keys();
    // TLS 1.3: the phone's side may finish before the Mac checks its key;
    // nothing of the protocol comes back either way.
    match Phone::connect(mac.addr(), mac.c.fingerprint(), c, a) {
        Err(_) => {}
        Ok(mut p) => assert!(p.hello().is_err()),
    }
}

#[test]
fn a_mac_whose_key_isnt_the_pinned_one_is_refused_by_the_phone() {
    let mac = Mac::start(quick());
    let (c, a) = new_keys();
    let wrong = [7u8; 32];
    assert!(Phone::connect(mac.addr(), wrong, c, a).is_err());
}

#[test]
fn a_pairing_secret_serves_once() {
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap();
    // Two phones connect while the window is open; the first proves it.
    let (c1, a1) = new_keys();
    let mut first = Phone::connect(invite.addrs[0], invite.mac, c1, a1).unwrap();
    let (c2, a2) = new_keys();
    let mut second = Phone::connect(invite.addrs[0], invite.mac, c2, a2).unwrap();
    first.hello().unwrap();
    second.hello().unwrap();
    let m = first.pair_msg(&invite.secret, "First");
    first.send(&m).unwrap();
    mac.expect("request", |e| {
        matches!(e, Event::PairingRequest { .. }).then_some(())
    });
    // The second's proof of the same secret is too late.
    let m = second.pair_msg(&invite.secret, "Second");
    let _ = second.send(&m);
    assert!(matches!(
        second.recv(),
        Ok(ToPhone::Bye {
            reason: ByeReason::PairingRefused
        }) | Err(_)
    ));
    assert_eq!(
        mac.c
            .take_events()
            .iter()
            .filter(|e| matches!(e, Event::PairingRequest { .. }))
            .count(),
        0
    );
}

#[test]
fn a_replayed_invite_after_pairing_is_refused() {
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap();
    let (c, a) = new_keys();
    let _p = pair_with(&mac, &invite, c, a, Scopes::DEFAULT, ProjectScope::All);
    // The window closed with Approve: the same QR code gets nowhere.
    let (c, a) = new_keys();
    match Phone::connect(invite.addrs[0], invite.mac, c, a) {
        Err(_) => {}
        Ok(mut p) => {
            let r = p.hello();
            assert!(r.is_err(), "got {r:?}");
        }
    }
}

#[test]
fn an_expired_invite_is_refused() {
    let mac = Mac::start(Limits {
        pairing_window: Duration::from_millis(200),
        ..quick()
    });
    let invite = mac.c.start_pairing().unwrap();
    mac.expect("expired", |e| {
        (*e == Event::PairingClosed {
            why: PairingClosed::Expired,
        })
        .then_some(())
    });
    let (c, a) = new_keys();
    match Phone::connect(invite.addrs[0], invite.mac, c, a) {
        Err(_) => {}
        Ok(mut p) => assert!(p.hello().is_err()),
    }
}

#[test]
fn three_wrong_proofs_close_the_window() {
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap();
    for _ in 0..3 {
        let (c, a) = new_keys();
        let mut p = Phone::connect(invite.addrs[0], invite.mac, c, a).unwrap();
        p.hello().unwrap();
        let m = p.pair_msg(&[0u8; 16], "Guess");
        p.send(&m).unwrap();
        assert_eq!(
            p.recv().unwrap(),
            ToPhone::Bye {
                reason: ByeReason::PairingRefused
            }
        );
    }
    mac.expect("too many", |e| {
        (*e == Event::PairingClosed {
            why: PairingClosed::TooManyAttempts,
        })
        .then_some(())
    });
    // Even the right secret is refused now.
    let (c, a) = new_keys();
    match Phone::connect(invite.addrs[0], invite.mac, c, a) {
        Err(_) => {}
        Ok(mut p) => assert!(p.hello().is_err()),
    }
}

#[test]
fn a_pairing_connection_carries_nothing_but_pairing() {
    let mac = Mac::start(quick());
    mac.c.set_sessions(vec![summary("p", "s", "Secret work")]);
    let invite = mac.c.start_pairing().unwrap();
    let (c, a) = new_keys();
    let mut p = Phone::connect(invite.addrs[0], invite.mac, c, a).unwrap();
    p.hello().unwrap();
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::ProtocolError
        }
    );
}

#[test]
fn a_proven_phone_waits_for_approve_and_gets_nothing_before_it() {
    let mac = Mac::start(quick());
    mac.c.set_sessions(vec![summary("p", "s", "Secret work")]);
    let invite = mac.c.start_pairing().unwrap();
    let (c, a) = new_keys();
    let mut p = Phone::connect(invite.addrs[0], invite.mac, c, a).unwrap();
    p.hello().unwrap();
    let m = p.pair_msg(&invite.secret, "Phone");
    p.send(&m).unwrap();
    let pairing = mac.expect("request", |e| match e {
        Event::PairingRequest { pairing, .. } => Some(*pairing),
        _ => None,
    });
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::ProtocolError
        }
    );
    // It left: approving now pairs nothing.
    mac.expect("left", |e| {
        (*e == Event::PairingClosed {
            why: PairingClosed::PhoneLeft,
        })
        .then_some(())
    });
    assert!(
        mac.c
            .approve_pairing(pairing, Scopes::DEFAULT, ProjectScope::All)
            .is_err()
    );
    assert!(mac.c.devices().is_empty());
}

#[test]
fn refusing_or_closing_the_dialog_ends_the_pairing_connection() {
    let mac = Mac::start(quick());
    let invite = mac.c.start_pairing().unwrap();
    let (c, a) = new_keys();
    let mut p = Phone::connect(invite.addrs[0], invite.mac, c, a).unwrap();
    p.hello().unwrap();
    let m = p.pair_msg(&invite.secret, "Phone");
    p.send(&m).unwrap();
    let pairing = mac.expect("request", |e| match e {
        Event::PairingRequest { pairing, .. } => Some(*pairing),
        _ => None,
    });
    mac.c.refuse_pairing(pairing);
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::PairingRefused
        }
    );
    assert!(mac.c.devices().is_empty());

    let invite = mac.c.start_pairing().unwrap();
    let (c, a) = new_keys();
    let mut p = Phone::connect(invite.addrs[0], invite.mac, c, a).unwrap();
    p.hello().unwrap();
    mac.c.cancel_pairing();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::PairingRefused
        }
    );
}

#[test]
fn a_hello_for_another_version_is_told_the_macs() {
    let mac = Mac::start(quick());
    let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let mut q = Phone::connect(mac.addr(), p.mac, p.channel.clone(), p.act.clone()).unwrap();
    q.send(&ToMac::Hello {
        min: oxide_companion::proto::PROTOCOL + 1,
        max: oxide_companion::proto::PROTOCOL + 2,
    })
    .unwrap();
    // Its version and nothing of what the phone may do, then the end.
    assert!(matches!(
        q.recv().unwrap(),
        ToPhone::Welcome { protocol, scopes, .. }
            if protocol == oxide_companion::proto::PROTOCOL && scopes == Scopes::default()
    ));
    assert!(q.recv().is_err());
}
