//! Revocation, the devices' file and the connection limits.

mod common;

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use oxide_companion::proto::frame::MAX_FRAME;
use oxide_companion::proto::msg::{ByeReason, Scopes, ToMac, ToPhone};
use oxide_companion::{
    DEVICES_FILE, Event, Limits, MemoryKey, ProjectScope, RevocationState, TurnedOff,
};

#[test]
fn revoking_a_connected_device_tells_it_and_hears_its_acknowledgment() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let id = p.device_id();
    mac.c.revoke(id);
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::Revoked
        }
    );
    p.send(&ToMac::RevocationReceived {}).unwrap();
    mac.wait_device(id, |d| {
        matches!(
            d.revocation.map(|r| r.state),
            Some(RevocationState::Received { .. })
        )
    });
    // The key is kept, so a late reconnect is told again.
    assert!(mac.c.devices().iter().any(|d| d.id == id));
}

#[test]
fn a_revoked_device_that_was_away_is_told_when_it_connects() {
    let mac = Mac::start(Limits {
        revoked_ack_wait: Duration::from_millis(300),
        ..quick()
    });
    mac.c.set_sessions(vec![summary("p", "s", "Secret work")]);
    let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let id = p.device_id();
    let (channel, act, pin) = (p.channel.clone(), p.act.clone(), p.mac);
    drop(p);
    mac.expect("gone", |e| {
        (*e == Event::Disconnected { device: id }).then_some(())
    });
    mac.c.revoke(id);
    assert!(matches!(
        mac.device(id).revocation.map(|r| r.state),
        Some(RevocationState::Pending)
    ));
    // It comes back and doesn't acknowledge: "sent", a resting state.
    let mut q = Phone::connect(mac.addr(), pin, channel.clone(), act.clone()).unwrap();
    assert_eq!(
        q.hello().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::Revoked
        }
    );
    // Nothing else is read: asking for sessions gets nothing back.
    let _ = q.send(&ToMac::ListSessions {});
    assert!(q.recv().is_err());
    assert!(matches!(
        mac.device(id).revocation.map(|r| r.state),
        Some(RevocationState::Sent { .. })
    ));
    // Again, acknowledging this time.
    let mut q = Phone::connect(mac.addr(), pin, channel, act).unwrap();
    assert_eq!(
        q.hello().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::Revoked
        }
    );
    q.send(&ToMac::RevocationReceived {}).unwrap();
    mac.wait_device(id, |d| {
        matches!(
            d.revocation.map(|r| r.state),
            Some(RevocationState::Received { .. })
        )
    });
}

#[test]
fn a_forgotten_device_is_refused() {
    let mac = Mac::start(quick());
    let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let id = p.device_id();
    let (channel, act, pin) = (p.channel.clone(), p.act.clone(), p.mac);
    drop(p);
    mac.c.forget(id);
    assert!(mac.c.devices().is_empty());
    match Phone::connect(mac.addr(), pin, channel, act) {
        Err(_) => {}
        Ok(mut q) => assert!(q.hello().is_err()),
    }
}

#[test]
fn the_devices_survive_a_restart_and_an_edited_file_is_refused() {
    let dir = temp_dir();
    let keys = Arc::new(MemoryKey::new());
    let id = {
        let mac = Mac::start_in(dir.clone(), keys.clone(), quick());
        let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
        let id = p.device_id();
        // Saved by the background thread.
        let end = std::time::Instant::now() + WAIT;
        while !std::fs::read_to_string(dir.join(DEVICES_FILE))
            .unwrap_or_default()
            .contains(&id.to_string())
        {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
        id
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join(DEVICES_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    {
        let mac = Mac::start_in(dir.clone(), keys.clone(), quick());
        assert_eq!(mac.c.devices().len(), 1);
        assert_eq!(mac.c.devices()[0].id, id);
    }
    // Someone gives the device every scope by editing the file.
    let path = dir.join(DEVICES_FILE);
    let text = std::fs::read_to_string(&path).unwrap();
    let edited = text.replace("\"modes\": false", "\"modes\": true");
    assert_ne!(text, edited);
    std::fs::File::create(&path)
        .unwrap()
        .write_all(edited.as_bytes())
        .unwrap();
    let mac = Mac::start_in(dir.clone(), keys, quick());
    assert!(mac.c.devices().is_empty());
    mac.expect("problem", |e| {
        matches!(e, Event::Problem { .. }).then_some(())
    });
    assert!(dir.join("companion-devices.json.rejected").exists());
}

#[test]
fn the_same_file_under_another_key_is_refused() {
    let dir = temp_dir();
    {
        let mac = Mac::start_in(dir.clone(), Arc::new(MemoryKey::new()), quick());
        let _p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
        let end = std::time::Instant::now() + WAIT;
        while !dir.join(DEVICES_FILE).exists() {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let mac = Mac::start_in(dir, Arc::new(MemoryKey::new()), quick());
    assert!(mac.c.devices().is_empty());
}

#[test]
fn an_oversized_frame_closes_the_connection() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    p.raw(&((MAX_FRAME as u32) + 1).to_be_bytes()).unwrap();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::ProtocolError
        }
    );
    assert!(p.recv().is_err());
}

#[test]
fn a_malformed_message_closes_the_connection() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let body = br#"{"type":"list_sessions","extra":1}"#;
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend_from_slice(body);
    p.raw(&frame).unwrap();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::ProtocolError
        }
    );
}

#[test]
fn an_idle_connection_is_closed() {
    let mac = Mac::start(Limits {
        idle: Duration::from_millis(200),
        ..quick()
    });
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::Idle
        }
    );
}

#[test]
fn a_flood_of_messages_closes_the_connection() {
    let mac = Mac::start(Limits {
        messages_burst: 5,
        messages_per_sec: 0.01,
        ..quick()
    });
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    for n in 0..10 {
        if p.send(&ToMac::Ping { n }).is_err() {
            break;
        }
    }
    let bye = p.recv_until(|m| match m {
        ToPhone::Bye { reason } => Some(*reason),
        _ => None,
    });
    assert_eq!(bye, ByeReason::ProtocolError);
}

#[test]
fn an_address_that_keeps_failing_handshakes_is_refused_for_a_while() {
    let mac = Mac::start(Limits {
        failed_handshakes: 2,
        ..quick()
    });
    let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    for _ in 0..2 {
        let (c, a) = new_keys();
        if let Ok(mut q) = Phone::connect(mac.addr(), mac.c.fingerprint(), c, a) {
            assert!(q.hello().is_err());
        }
    }
    // Loopback is now blocked: even the paired phone is turned away.
    let blocked = match Phone::connect(mac.addr(), p.mac, p.channel.clone(), p.act.clone()) {
        Err(_) => true,
        Ok(mut q) => q.hello().is_err(),
    };
    assert!(blocked);
}

#[test]
fn connections_past_the_limit_are_refused() {
    let mac = Mac::start(Limits {
        max_connections: 2,
        ..quick()
    });
    let p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let _second = reconnect(&mac, &p);
    let refused = match Phone::connect(mac.addr(), p.mac, p.channel.clone(), p.act.clone()) {
        Err(_) => true,
        Ok(mut q) => q.hello().is_err(),
    };
    assert!(refused);
}

#[test]
fn listening_turns_off_after_a_while_without_devices() {
    let mac = Mac::start(Limits {
        auto_off: Some(Duration::from_millis(200)),
        ..quick()
    });
    mac.expect("off", |e| {
        (*e == Event::TurnedOff {
            why: TurnedOff::AutoOff,
        })
        .then_some(())
    });
}

#[test]
fn stopping_says_goodbye_to_every_device() {
    let mac = Mac::start(quick());
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let Mac { c, .. } = mac;
    c.stop();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Bye {
            reason: ByeReason::TurnedOff
        }
    );
}
