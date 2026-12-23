//! What lets the two sides be of different ages (D-1798054652): additions
//! are read past, and nothing that was is changed without a new
//! [`PROTOCOL`].

use serde_json::Value;

use super::acts::{act, kinds};
use super::messages::samples;
use crate::act::{Act, ActKind, SignedAct, sign, verify};
use crate::frame::{decode, encode};
use crate::msg::*;
use crate::tls::{P256Key, SoftwareKey, spki};
use crate::{Error, PROTOCOL};

fn mac(json: &str) -> Result<ToMac, Error> {
    decode(json.as_bytes())
}

fn phone(json: &str) -> Result<ToPhone, Error> {
    decode(json.as_bytes())
}

#[test]
fn what_a_newer_side_added_is_read_past() {
    assert_eq!(
        mac(r#"{"type":"ping","n":7,"extra":{"a":[1]}}"#),
        Ok(ToMac::Ping { n: 7 })
    );
    assert_eq!(
        mac(r#"{"type":"list_sessions","extra":1}"#),
        Ok(ToMac::ListSessions {})
    );
    assert_eq!(mac(r#"{"type":"later","a":{"b":1}}"#), Ok(ToMac::Unknown));
    assert_eq!(phone(r#"{"type":"later","a":[1]}"#), Ok(ToPhone::Unknown));
    // One new kind of entry doesn't cost the page.
    let page = phone(
        r#"{"type":"transcript","session":{"project":"p","session":"s"},"last":true,"entries":[
            {"id":1,"body":{"kind":"later","x":{"y":1}}},
            {"id":2,"new":1,"body":{"kind":"tool","title":"t","tool":"later","status":"done"}}]}"#,
    )
    .unwrap();
    let ToPhone::Transcript { entries, .. } = page else {
        panic!("{page:?}");
    };
    assert_eq!(entries[0].body, EntryBody::Unknown);
    assert!(matches!(
        entries[1].body,
        EntryBody::Tool {
            tool: ToolKind::Other,
            ..
        }
    ));
}

/// `Hello` and `Welcome` say which version each side speaks, so any
/// version must read any other's.
#[test]
fn a_later_versions_greeting_is_read() {
    assert_eq!(
        mac(r#"{"type":"hello","min":90,"max":99,"new":1}"#),
        Ok(ToMac::Hello { min: 90, max: 99 })
    );
    assert!(matches!(
        phone(
            r#"{"type":"welcome","protocol":99,"mac":"M","new":1,"scopes":{"watch":false,"answer":false,"prompt":false,"modes":false,"always":false,"new":true}}"#
        ),
        Ok(ToPhone::Welcome { protocol: 99, .. })
    ));
}

#[test]
fn acts_and_what_is_approved_stay_strict() {
    let stop = r#"{"id":1,"nonce":"BgYGBgYGBgYGBgYGBgYGBg","session":{"project":"p","session":"s"},"kind":{"act":"stop"}}"#;
    assert!(serde_json::from_str::<Act>(stop).is_ok());
    for (from, to) in [
        (r#""act":"stop""#, r#""act":"decline","request":"r","x":1"#),
        (r#""id":1"#, r#""id":1,"x":1"#),
        (r#""session":"s""#, r#""session":"s","x":1"#),
    ] {
        let json = stop.replace(from, to);
        assert_ne!(json, stop);
        assert!(serde_json::from_str::<Act>(&json).is_err(), "read {json}");
    }
    let ask = r#"{"type":"asks","asks":[{"id":"a","project":"p","project_name":"app","title":"Run?","text":"t","details":[]}]}"#;
    assert!(phone(ask).is_ok());
    assert!(phone(&ask.replace(r#""id":"a""#, r#""id":"a","warning":"!""#)).is_err());
}

#[test]
fn an_act_of_an_unknown_kind_is_read_but_never_signed_or_verified() {
    let json = r#"{"type":"act","act":{"act":{"id":5,"nonce":"BgYGBgYGBgYGBgYGBgYGBg","kind":{"act":"later","x":1}},"signature":"AQID"}}"#;
    let ToMac::Act { act: read } = mac(json).unwrap() else {
        panic!("not an act");
    };
    assert_eq!((read.act.id, &read.act.kind), (5, &ActKind::Unknown));
    let key = SoftwareKey::generate();
    assert!(sign(&key, read.act.clone(), &[1; 32], &[2; 32]).is_err());
    let signature = key
        .sign(&crate::act::signed_bytes(&read.act, &[1; 32], &[2; 32]))
        .unwrap();
    let forged = SignedAct {
        act: read.act,
        signature,
    };
    assert!(verify(&spki(&key.point()), &[1; 32], &[2; 32], &forged).is_err());
}

/// Every message, entry and act as this version writes it, a line each.
fn written() -> Vec<String> {
    let line = |to: &str, frame: Vec<u8>| {
        format!("{to} {}", String::from_utf8(frame[4..].to_vec()).unwrap())
    };
    let (to_mac, to_phone) = samples();
    let acts = kinds().into_iter().map(|k| ToMac::Act {
        act: SignedAct {
            act: act(k),
            signature: vec![1, 2, 3],
        },
    });
    let mut lines: Vec<String> = to_mac
        .into_iter()
        .chain(acts)
        .map(|m| line("mac", encode(&m).unwrap()))
        .collect();
    lines.extend(to_phone.iter().map(|m| line("phone", encode(m).unwrap())));
    lines
}

/// Whether `now` still says everything `then` did (it may say more).
fn keeps(then: &Value, now: &Value) -> bool {
    match (then, now) {
        (Value::Object(a), Value::Object(b)) => {
            a.iter().all(|(k, v)| b.get(k).is_some_and(|w| keeps(v, w)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(v, w)| keeps(v, w))
        }
        _ => then == now,
    }
}

/// `protocol-N.jsonl` holds what version N has written since it began, and
/// is only ever added to: the other side may be as old as its first line.
///
/// A line that no longer reads the same is a breaking change: make it
/// compatible, or raise `PROTOCOL` and start its file. For a new message
/// or field, run this test with `OXIDE_PROTOCOL_RECORD=1` to add its line.
#[test]
fn what_this_version_ever_wrote_still_reads() {
    // Tests run in their crate's folder.
    let path = format!("src/tests/protocol-{PROTOCOL}.jsonl");
    let mut held = std::fs::read_to_string(&path).unwrap_or_default();
    let new: Vec<String> = written()
        .into_iter()
        .filter(|l| !held.lines().any(|h| h == l))
        .collect();
    if std::env::var_os("OXIDE_PROTOCOL_RECORD").is_some() {
        for l in &new {
            held.push_str(l);
            held.push('\n');
        }
        std::fs::write(&path, &held).unwrap();
    } else {
        assert!(
            new.is_empty(),
            "not in {path}; if they're additions, record them with OXIDE_PROTOCOL_RECORD=1:\n{}",
            new.join("\n")
        );
    }
    for l in held.lines() {
        let (to, json) = l.split_once(' ').unwrap();
        let again = match to {
            "mac" => mac(json).and_then(|m| encode(&m)),
            _ => phone(json).and_then(|m| encode(&m)),
        }
        .unwrap_or_else(|e| panic!("a breaking change ({e}): {l}"));
        let (then, now): (Value, Value) = (
            serde_json::from_str(json).unwrap(),
            serde_json::from_slice(&again[4..]).unwrap(),
        );
        assert!(keeps(&then, &now), "a breaking change: {l}\nreads as {now}");
    }
}
