use crate::Error;
use crate::act::{Act, ActKind, SignedAct};
use crate::frame::{FrameReader, MAX_FRAME, decode, encode};
use crate::msg::*;

pub(crate) fn session() -> SessionRef {
    SessionRef {
        project: "p1".into(),
        session: "s1".into(),
    }
}

/// One of every message each way.
pub(crate) fn samples() -> (Vec<ToMac>, Vec<ToPhone>) {
    let summary = SessionSummary {
        id: session(),
        project_name: "app".into(),
        agent: "Agent".into(),
        title: "Fix the build".into(),
        state: SessionState::Waiting,
        waiting: 1,
        updated: 1_797_000_000,
    };
    let entries = vec![
        Entry {
            id: 1,
            body: EntryBody::User {
                text: "Fix it".into(),
            },
        },
        Entry {
            id: 2,
            body: EntryBody::Agent {
                markdown: "**On it**\n".into(),
            },
        },
        Entry {
            id: 3,
            body: EntryBody::Thought { text: "hmm".into() },
        },
        Entry {
            id: 4,
            body: EntryBody::Tool {
                title: "Run tests".into(),
                status: ToolStatus::Running,
                detail: Some("ok".into()),
            },
        },
        Entry {
            id: 5,
            body: EntryBody::Diff {
                path: "src/main.rs".into(),
                patch: "@@ -1 +1 @@\n-a\n+b\n".into(),
                truncated: false,
            },
        },
        Entry {
            id: 6,
            body: EntryBody::Permission {
                request: "r1".into(),
                title: "Run `rm -rf target`?".into(),
                options: vec![
                    PermissionChoice {
                        id: "allow".into(),
                        name: "Allow".into(),
                        kind: ChoiceKind::AllowOnce,
                    },
                    PermissionChoice {
                        id: "always".into(),
                        name: "Allow Always".into(),
                        kind: ChoiceKind::AllowAlways,
                    },
                    PermissionChoice {
                        id: "reject".into(),
                        name: "Reject".into(),
                        kind: ChoiceKind::RejectOnce,
                    },
                ],
                answered: None,
            },
        },
        Entry {
            id: 7,
            body: EntryBody::Question {
                request: "q1".into(),
                title: "Which?".into(),
                fields: vec![
                    Field {
                        id: "f1".into(),
                        label: "Name".into(),
                        kind: FieldKind::Text { multiline: false },
                    },
                    Field {
                        id: "f2".into(),
                        label: "Pick".into(),
                        kind: FieldKind::Choice {
                            options: vec!["a".into(), "b".into()],
                            multiple: true,
                        },
                    },
                ],
                answered: false,
            },
        },
        Entry {
            id: 8,
            body: EntryBody::Plan {
                steps: vec![PlanStep {
                    text: "Build".into(),
                    status: StepStatus::InProgress,
                }],
            },
        },
        Entry {
            id: 9,
            body: EntryBody::Usage {
                used: 10,
                size: 200,
            },
        },
        Entry {
            id: 10,
            body: EntryBody::Notice {
                text: "Allowed from My iPhone".into(),
            },
        },
    ];
    let act = SignedAct {
        act: Act {
            id: 1,
            nonce: [3; 16],
            session: Some(session()),
            kind: ActKind::Stop,
        },
        signature: vec![1, 2, 3],
    };
    let to_mac = vec![
        ToMac::Hello { min: 1, max: 1 },
        ToMac::Pair {
            name: "My iPhone".into(),
            act_key: crate::tls::spki(&[4; 65]),
            proof: [9; 32],
        },
        ToMac::ListSessions,
        ToMac::Open { session: session() },
        ToMac::Close { session: session() },
        ToMac::NonceRequest,
        ToMac::Act { act },
        ToMac::Ping { n: 7 },
    ];
    let to_phone = vec![
        ToPhone::Welcome {
            protocol: 1,
            mac: "The Mac".into(),
            scopes: Scopes::default(),
        },
        ToPhone::Paired {
            scopes: Scopes::DEFAULT,
        },
        ToPhone::Sessions {
            sessions: vec![summary.clone()],
        },
        ToPhone::SessionChanged { summary },
        ToPhone::Transcript {
            session: session(),
            entries: entries.clone(),
            last: true,
        },
        ToPhone::Entry {
            session: session(),
            entry: entries[5].clone(),
        },
        ToPhone::Nonce {
            nonce: [5; 16],
            valid_ms: 60_000,
        },
        ToPhone::ActDone { id: 1 },
        ToPhone::ActRefused {
            id: 2,
            reason: Refusal::Scope {
                needed: crate::Scope::Always,
            },
        },
        ToPhone::ActRefused {
            id: 3,
            reason: Refusal::Failed {
                message: "agent gone".into(),
            },
        },
        ToPhone::Bye {
            reason: ByeReason::Revoked,
        },
        ToPhone::Pong { n: 7 },
    ];
    (to_mac, to_phone)
}

fn body(frame: &[u8]) -> &[u8] {
    &frame[4..]
}

#[test]
fn every_message_round_trips() {
    let (to_mac, to_phone) = samples();
    for m in to_mac {
        let f = encode(&m).unwrap();
        assert_eq!(
            u32::from_be_bytes(f[..4].try_into().unwrap()) as usize,
            f.len() - 4
        );
        assert_eq!(decode::<ToMac>(body(&f)).unwrap(), m);
    }
    for m in to_phone {
        let f = encode(&m).unwrap();
        assert_eq!(decode::<ToPhone>(body(&f)).unwrap(), m);
    }
}

#[test]
fn the_wire_form_is_tagged_json() {
    let f = encode(&ToMac::Ping { n: 7 }).unwrap();
    assert_eq!(body(&f), br#"{"type":"ping","n":7}"#);
}

#[test]
fn unknown_and_missing_fields_are_refused() {
    for json in [
        r#"{"type":"ping","n":7,"extra":1}"#,
        r#"{"type":"ping"}"#,
        r#"{"type":"run_command","cmd":"ls"}"#,
        r#"{"n":7}"#,
        r#"{"type":"open","session":{"project":"p","session":"s","x":1}}"#,
        r#"[1,2]"#,
        r#"{"type":"ping","n":-1}"#,
        r#"{"type":"ping","n":7} trailing"#,
    ] {
        assert!(
            matches!(decode::<ToMac>(json.as_bytes()), Err(Error::Malformed(_))),
            "accepted {json}"
        );
    }
}

#[test]
fn identifiers_and_names_refuse_hidden_characters() {
    let pair = |name: &str| ToMac::Pair {
        name: name.into(),
        act_key: crate::tls::spki(&[4; 65]),
        proof: [0; 32],
    };
    assert!(pair("Alex's iPhone").validate().is_ok());
    assert!(pair("iPhone 📱").validate().is_ok());
    for bad in [
        "",
        "   ",
        "My\u{202E}enohPi", // right-to-left override
        "My\u{2066}Mac\u{2069}",
        "zero\u{200B}width",
        "line\nbreak",
        "bell\u{7}",
        &"x".repeat(MAX_NAME + 1),
    ] {
        assert!(pair(bad).validate().is_err(), "accepted {bad:?}");
    }
    let open = |p: &str, s: &str| ToMac::Open {
        session: SessionRef {
            project: p.into(),
            session: s.into(),
        },
    };
    assert!(open("p", "s").validate().is_ok());
    assert!(open("", "s").validate().is_err());
    assert!(open("p", &"s".repeat(MAX_ID + 1)).validate().is_err());
    assert!(open("p\u{0}", "s").validate().is_err());
}

#[test]
fn a_pairing_key_must_be_p256() {
    let pair = |act_key: Vec<u8>| ToMac::Pair {
        name: "Phone".into(),
        act_key,
        proof: [0; 32],
    };
    assert!(pair(crate::tls::spki(&[4; 65])).validate().is_ok());
    assert!(pair(vec![0; 91]).validate().is_err());
    assert!(pair(vec![]).validate().is_err());
    // Longer than any key: refused while parsing.
    let json = format!(
        r#"{{"type":"pair","name":"P","act_key":"{}","proof":"{}"}}"#,
        "A".repeat(400),
        "A".repeat(43)
    );
    assert!(decode::<ToMac>(json.as_bytes()).is_err());
}

#[test]
fn texts_and_lists_are_bounded() {
    let entry = |body| ToPhone::Entry {
        session: session(),
        entry: Entry { id: 1, body },
    };
    assert!(
        entry(EntryBody::User {
            text: "x".repeat(MAX_TEXT)
        })
        .validate()
        .is_ok()
    );
    assert!(
        entry(EntryBody::User {
            text: "x".repeat(MAX_TEXT + 1)
        })
        .validate()
        .is_err()
    );
    assert!(
        entry(EntryBody::User {
            text: "nul\0".into()
        })
        .validate()
        .is_err()
    );
    assert!(
        entry(EntryBody::Diff {
            path: "a".into(),
            patch: "x".repeat(MAX_PATCH + 1),
            truncated: true
        })
        .validate()
        .is_err()
    );
    assert!(
        entry(EntryBody::Permission {
            request: "r".into(),
            title: "t".into(),
            options: vec![],
            answered: None
        })
        .validate()
        .is_err()
    );
    let steps = vec![
        PlanStep {
            text: "s".into(),
            status: StepStatus::Pending
        };
        MAX_ITEMS + 1
    ];
    assert!(entry(EntryBody::Plan { steps }).validate().is_err());
    assert!(ToMac::Hello { min: 2, max: 1 }.validate().is_err());
    assert!(ToMac::Hello { min: 0, max: 1 }.validate().is_err());
}

#[test]
fn what_breaks_a_rule_isnt_sent() {
    let bad = ToMac::Open {
        session: SessionRef {
            project: String::new(),
            session: "s".into(),
        },
    };
    assert!(matches!(encode(&bad), Err(Error::Invalid(_))));
    // Valid, but larger than a frame.
    let page = ToPhone::Transcript {
        session: session(),
        entries: (0..5)
            .map(|i| Entry {
                id: i,
                body: EntryBody::User {
                    text: "x".repeat(MAX_TEXT),
                },
            })
            .collect(),
        last: true,
    };
    assert!(matches!(encode(&page), Err(Error::TooLarge(_))));
}

#[test]
fn frames_split_anywhere_come_out_whole() {
    let (to_mac, _) = samples();
    let stream: Vec<u8> = to_mac.iter().flat_map(|m| encode(m).unwrap()).collect();
    for chunk in [1, 2, 3, 5, 64, stream.len()] {
        let mut r = FrameReader::new();
        let mut got = Vec::new();
        for piece in stream.chunks(chunk) {
            r.push(piece).unwrap();
            while let Some(f) = r.next_frame().unwrap() {
                got.push(decode::<ToMac>(&f).unwrap());
            }
        }
        assert_eq!(got, to_mac, "chunks of {chunk}");
        assert_eq!(r.pending(), 0);
    }
}

#[test]
fn bad_lengths_fail_the_reader_for_good() {
    let mut r = FrameReader::new();
    r.push(&0u32.to_be_bytes()).unwrap();
    assert_eq!(r.next_frame(), Err(Error::FrameLength(0)));
    // Failed: a valid frame afterwards doesn't revive it.
    assert!(r.push(&encode(&ToMac::Ping { n: 1 }).unwrap()).is_err());
    assert!(r.next_frame().is_err());

    let mut r = FrameReader::new();
    r.push(&((MAX_FRAME + 1) as u32).to_be_bytes()).unwrap();
    assert!(matches!(r.next_frame(), Err(Error::FrameLength(_))));

    let mut r = FrameReader::new();
    r.push(&u32::MAX.to_be_bytes()).unwrap();
    assert!(r.next_frame().is_err());

    // A whole frame of the largest size is fine; the reader won't hold
    // more than two.
    let mut r = FrameReader::new();
    r.push(&(MAX_FRAME as u32).to_be_bytes()).unwrap();
    r.push(&vec![b' '; MAX_FRAME]).unwrap();
    assert_eq!(r.next_frame().unwrap().unwrap().len(), MAX_FRAME);
    let mut r = FrameReader::new();
    assert!(r.push(&vec![0; 2 * (MAX_FRAME + 4) + 1]).is_err());
}
