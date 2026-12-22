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

pub(crate) fn preview() -> Preview {
    Preview {
        project: "p1".into(),
        project_name: "app".into(),
        file: "src/Card.view".into(),
        previews: vec!["Card".into(), "Card, long".into()],
        selected: 1,
        devices: vec![PreviewDevice {
            id: "sim:1".into(),
            name: "A Phone".into(),
        }],
        device: None,
        dark: true,
        state: PreviewState::Failed {
            message: "error: no".into(),
        },
        picture: Some(PreviewPicture {
            id: 7,
            width: 10,
            height: 20,
            size: 3,
        }),
    }
}

#[test]
fn previews_are_bounded() {
    let fails = |f: &dyn Fn(&mut Preview)| {
        let mut p = preview();
        f(&mut p);
        assert!(p.validate().is_err());
    };
    assert!(preview().validate().is_ok());
    fails(&|p| p.picture.as_mut().unwrap().size = MAX_PICTURE + 1);
    fails(&|p| p.picture.as_mut().unwrap().size = 0);
    fails(&|p| p.previews = vec!["x".into(); MAX_PREVIEW_NAMES + 1]);
    fails(&|p| p.previews[0] = "a\u{202E}b".into());
    fails(&|p| {
        p.state = PreviewState::Failed {
            message: "x".repeat(MAX_PREVIEW_ERROR + 1),
        }
    });
    // The longest list fits a frame.
    let mut big = preview();
    big.previews = vec!["\u{1F4F1}".repeat(MAX_NAME); MAX_PREVIEW_NAMES];
    big.state = PreviewState::Failed {
        message: "\"".repeat(MAX_PREVIEW_ERROR),
    };
    let m = ToPhone::Previews {
        previews: vec![big; MAX_PREVIEWS],
    };
    assert!(m.validate().is_ok());
    assert!(encode(&m).is_ok());
    let empty = ToPhone::PictureChunk {
        picture: 1,
        data: Vec::new(),
        last: false,
    };
    assert!(empty.validate().is_err());
}

fn opened(id: u64) -> OpenedFile {
    OpenedFile {
        id,
        project: "p1".into(),
        project_name: "app".into(),
        session: Some(session()),
        path: "src/main.x".into(),
        line: Some(3),
    }
}

/// The longest text fits a frame however it's escaped, and the list is
/// bounded.
#[test]
fn an_opened_files_text_fits_a_frame() {
    let m = |n: usize| ToPhone::File {
        file: 1,
        first_line: 1,
        text: Some("\u{1}".repeat(n)),
        truncated: false,
    };
    assert!(m(MAX_FILE_TEXT).validate().is_ok());
    assert!(encode(&m(MAX_FILE_TEXT)).is_ok());
    assert!(m(MAX_FILE_TEXT + 1).validate().is_err());
    let list = |n: usize| ToPhone::Files {
        files: vec![opened(1); n],
    };
    assert!(list(MAX_FILES).validate().is_ok());
    assert!(list(MAX_FILES + 1).validate().is_err());
}

fn queued(id: u64, text: &str) -> QueuedPrompt {
    QueuedPrompt {
        id,
        text: text.into(),
        truncated: false,
        attached: 1,
    }
}

/// As much of a queue as may be listed fits a frame however it's escaped,
/// and no more passes.
#[test]
fn a_sessions_queue_is_bounded() {
    let m = |n: usize, each: usize| ToPhone::Queue {
        session: session(),
        prompts: (0..n)
            .map(|k| queued(u64::MAX - k as u64, &"\u{1}".repeat(each)))
            .collect(),
        more: u32::MAX,
    };
    let each = MAX_QUEUE_TEXT / MAX_QUEUED;
    assert!(encode(&m(MAX_QUEUED, each)).is_ok());
    assert!(encode(&m(1, MAX_QUEUE_TEXT)).is_ok());
    assert!(m(0, 0).validate().is_ok());
    assert!(m(MAX_QUEUED + 1, 1).validate().is_err());
    assert!(m(MAX_QUEUED, each + 1).validate().is_err());
}

fn choices(n: usize) -> Choices {
    Choices {
        current: "c0".into(),
        name: "Choice 0".into(),
        options: (0..n)
            .map(|i| Choice {
                id: format!("c{i}"),
                name: format!("Choice {i}"),
                description: (i > 0).then(|| "\"".repeat(MAX_TITLE)),
            })
            .collect(),
    }
}

/// As many as a session may offer fit a frame, and no more pass.
#[test]
fn a_sessions_choices_are_bounded() {
    let m = |n, id: &str| ToPhone::Choices {
        session: session(),
        model: Some(choices(n)),
        mode: Some(Choices {
            current: id.into(),
            ..choices(n)
        }),
    };
    assert!(m(MAX_CHOICES, "c").validate().is_ok());
    assert!(encode(&m(MAX_CHOICES, "c")).is_ok());
    assert!(m(MAX_CHOICES + 1, "c").validate().is_err());
    assert!(m(1, "").validate().is_err());
    assert!(m(1, "a\u{202E}b").validate().is_err());
}

pub(crate) fn ask() -> Ask {
    Ask {
        id: "a1".into(),
        project: "p1".into(),
        project_name: "app".into(),
        session: Some(session()),
        title: "Run?".into(),
        text: "An agent wants to run a command.".into(),
        details: vec![AskDetail {
            label: "Command".into(),
            text: "make test".into(),
        }],
        allow: Some("Run".into()),
        refuse: None,
    }
}

#[test]
fn asks_are_bounded_together() {
    assert!(ask().validate().is_ok());
    let mut long = ask();
    long.details[0].text = "x".repeat(MAX_ASK - 100);
    assert!(long.validate().is_ok());
    long.details.push(long.details[0].clone());
    assert!(long.validate().is_err());
    let asks = |n| ToPhone::Asks {
        asks: vec![ask(); n],
    };
    assert!(asks(MAX_ASKS).validate().is_ok());
    assert!(asks(MAX_ASKS + 1).validate().is_err());
    // The longest list fits a frame, escaped.
    let mut quoted = ask();
    quoted.details[0].text = "\"".repeat(MAX_ASK - 100);
    let m = ToPhone::Asks {
        asks: vec![quoted; MAX_ASKS],
    };
    assert!(encode(&m).is_ok());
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
                media: vec![EntryMedia {
                    id: 7,
                    name: "shot.png".into(),
                    video: false,
                }],
            },
        },
        Entry {
            id: 2,
            body: EntryBody::Agent {
                markdown: "**On it**\n".into(),
                media: Vec::new(),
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
                tool: ToolKind::Execute,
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
                        header: None,
                        kind: FieldKind::Text {
                            multiline: false,
                            number: true,
                        },
                    },
                    Field {
                        id: "f2".into(),
                        label: "Pick".into(),
                        header: Some("Choice".into()),
                        kind: FieldKind::Choice {
                            options: vec![
                                ChoiceOption {
                                    label: "a".into(),
                                    description: Some("The first".into()),
                                    recommended: true,
                                },
                                ChoiceOption {
                                    label: "b".into(),
                                    description: None,
                                    recommended: false,
                                },
                            ],
                            multiple: true,
                            other: true,
                        },
                    },
                ],
                answered: None,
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
            kind: ActKind::Stop {},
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
        ToMac::ListSessions {},
        ToMac::Open { session: session() },
        ToMac::Close { session: session() },
        ToMac::NonceRequest {},
        ToMac::RevocationReceived {},
        ToMac::Act { act },
        ToMac::Upload {
            upload: 1,
            name: "IMG_0001.HEIC".into(),
            media_type: "image/heic".into(),
            size: 3,
        },
        ToMac::Chunk {
            upload: 1,
            data: vec![1, 2, 3],
        },
        ToMac::WatchPreviews { on: true },
        ToMac::GetPicture { picture: 7 },
        ToMac::GetFile { file: 7 },
        ToMac::GetThumbnail {
            session: session(),
            media: 7,
        },
        ToMac::GetMedia {
            session: session(),
            media: 7,
            offset: 1 << 33,
            len: MAX_CHUNK as u32,
        },
        ToMac::Ping { n: 7 },
    ];
    let to_phone = vec![
        ToPhone::Welcome {
            protocol: crate::PROTOCOL,
            mac: "The Mac".into(),
            scopes: Scopes::default(),
        },
        ToPhone::Paired {
            scopes: Scopes::DEFAULT,
        },
        ToPhone::Projects {
            projects: vec![ProjectSummary {
                id: "p1".into(),
                name: "oxide".into(),
                agents: vec![AgentChoice {
                    id: "agent".into(),
                    name: "An Agent".into(),
                }],
                worktrees: true,
            }],
        },
        ToPhone::Sessions {
            sessions: vec![summary.clone()],
        },
        ToPhone::Asks { asks: vec![ask()] },
        ToPhone::Files {
            files: vec![opened(1)],
        },
        ToPhone::File {
            file: 1,
            first_line: 4,
            text: Some("fn main() {}\n".into()),
            truncated: true,
        },
        ToPhone::File {
            file: 2,
            first_line: 1,
            text: None,
            truncated: false,
        },
        ToPhone::Choices {
            session: session(),
            model: Some(choices(2)),
            mode: None,
        },
        ToPhone::Queue {
            session: session(),
            prompts: vec![queued(1, "Then the docs")],
            more: 2,
        },
        ToPhone::Previews {
            previews: vec![preview()],
        },
        ToPhone::PictureChunk {
            picture: 7,
            data: vec![1, 2, 3],
            last: false,
        },
        ToPhone::PictureChunk {
            picture: 8,
            data: Vec::new(),
            last: true,
        },
        ToPhone::Thumbnail {
            session: session(),
            media: 7,
            data: vec![1, 2, 3],
        },
        ToPhone::MediaRange {
            session: session(),
            media: 7,
            offset: 1 << 33,
            size: (1 << 33) + 3,
            data: vec![1, 2, 3],
        },
        ToPhone::MediaRange {
            session: session(),
            media: 7,
            offset: 0,
            size: 0,
            data: Vec::new(),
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
        ToPhone::ActDone {
            id: 1,
            session: None,
        },
        ToPhone::ActDone {
            id: 4,
            session: Some(session()),
        },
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
            text: "x".repeat(MAX_TEXT),
            media: Vec::new(),
        })
        .validate()
        .is_ok()
    );
    assert!(
        entry(EntryBody::User {
            text: "x".repeat(MAX_TEXT + 1),
            media: Vec::new(),
        })
        .validate()
        .is_err()
    );
    assert!(
        entry(EntryBody::User {
            text: "nul\0".into(),
            media: Vec::new(),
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
                    media: Vec::new(),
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

#[test]
fn messages_without_fields_refuse_extra_ones() {
    // serde's internally tagged unit variants ignore unknown fields even
    // with `deny_unknown_fields`; these are empty struct variants instead.
    for json in [
        r#"{"type":"list_sessions","extra":1}"#,
        r#"{"type":"nonce_request","extra":1}"#,
        r#"{"type":"revocation_received","extra":1}"#,
    ] {
        assert!(
            matches!(decode::<ToMac>(json.as_bytes()), Err(Error::Malformed(_))),
            "accepted {json}"
        );
    }
    for why in [
        "not_allowed",
        "bad_signature",
        "stale_nonce",
        "unknown_session",
        "unknown_request",
        "rate_limited",
    ] {
        let json = format!(r#"{{"type":"act_refused","id":1,"reason":{{"why":"{why}","x":1}}}}"#);
        assert!(
            matches!(decode::<ToPhone>(json.as_bytes()), Err(Error::Malformed(_))),
            "accepted {json}"
        );
        let plain = json.replace(r#","x":1"#, "");
        assert!(
            decode::<ToPhone>(plain.as_bytes()).is_ok(),
            "refused {plain}"
        );
    }
    let stop = r#"{"id":1,"nonce":"BgYGBgYGBgYGBgYGBgYGBg","session":{"project":"p","session":"s"},"kind":{"act":"stop","x":1}}"#;
    assert!(serde_json::from_str::<Act>(stop).is_err());
    assert!(serde_json::from_str::<Act>(&stop.replace(r#","x":1"#, "")).is_ok());
    // The wire form is the same as a unit variant's.
    assert_eq!(
        body(&encode(&ToMac::ListSessions {}).unwrap()),
        br#"{"type":"list_sessions"}"#
    );
}

#[test]
fn byte_fields_too_long_to_read_arent_sent() {
    let act = |len: usize| ToMac::Act {
        act: SignedAct {
            act: Act {
                id: 1,
                nonce: [6; 16],
                session: Some(session()),
                kind: ActKind::Stop {},
            },
            signature: vec![1; len],
        },
    };
    let f = encode(&act(256)).unwrap();
    assert!(decode::<ToMac>(body(&f)).is_ok());
    assert!(encode(&act(257)).is_err());
}

#[test]
fn what_is_read_writes_back_within_a_frame() {
    // A full frame that leaves out an optional field: written back, the
    // field mustn't come back as `null` and push it over the limit.
    let entry = |id: usize, text: &str| {
        format!(r#"{{"id":{id},"body":{{"kind":"user","text":"{text}"}}}}"#)
    };
    let tool = r#"{"id":4,"body":{"kind":"tool","title":"t","tool":"read","status":"done"}}"#;
    let full = "x".repeat(MAX_TEXT);
    let frame = |filler: usize| {
        format!(
            r#"{{"type":"transcript","session":{{"project":"p","session":"s"}},"entries":[{},{},{},{},{tool}],"last":true}}"#,
            entry(0, &full),
            entry(1, &full),
            entry(2, &full),
            entry(3, &"x".repeat(filler)),
        )
    };
    let filler = MAX_FRAME - frame(0).len();
    let json = frame(filler);
    assert_eq!(json.len(), MAX_FRAME);
    let msg = decode::<ToPhone>(json.as_bytes()).unwrap();
    let again = encode(&msg).expect("an accepted message encodes");
    assert_eq!(decode::<ToPhone>(body(&again)).unwrap(), msg);
}

#[test]
fn a_batch_of_small_frames_is_read_in_linear_time() {
    let one = encode(&ToMac::Ping { n: 1 }).unwrap();
    let count = 2 * (MAX_FRAME + 4) / one.len();
    let batch: Vec<u8> = one
        .iter()
        .copied()
        .cycle()
        .take(count * one.len())
        .collect();
    let mut r = FrameReader::new();
    let t = std::time::Instant::now();
    r.push(&batch).unwrap();
    let mut n = 0;
    while let Some(f) = r.next_frame().unwrap() {
        assert_eq!(f, &one[4..]);
        n += 1;
        assert_eq!(r.pending(), (count - n) * one.len());
    }
    assert_eq!(n, count);
    assert_eq!(r.pending(), 0);
    // Shifting what's left after every frame took 1.4 s here on an M4 Max
    // (about 88 GB copied); reading by offset takes a few ms.
    assert!(
        t.elapsed() < std::time::Duration::from_millis(250),
        "{:?}",
        t.elapsed()
    );
    // And it keeps reading what's pushed afterwards.
    r.push(&one[..10]).unwrap();
    assert_eq!(r.next_frame().unwrap(), None);
    r.push(&one[10..]).unwrap();
    assert_eq!(r.next_frame().unwrap().unwrap(), &one[4..]);
}

#[test]
fn what_would_grow_past_a_frame_when_written_back_is_refused() {
    // serde's derived structs also read the array form; a session written
    // `["p","s"]` writes back as an object, 20 bytes larger.
    let entry = |id: usize, text: &str| {
        format!(r#"{{"id":{id},"body":{{"kind":"user","text":"{text}"}}}}"#)
    };
    let full = "x".repeat(MAX_TEXT);
    let frame = |session: &str, filler: usize| {
        format!(
            r#"{{"type":"transcript","session":{session},"entries":[{},{},{},{}],"last":true}}"#,
            entry(0, &full),
            entry(1, &full),
            entry(2, &full),
            entry(3, &"x".repeat(filler)),
        )
    };
    let array = r#"["p","s"]"#;
    let object = r#"{"project":"p","session":"s"}"#;
    // The array form at the limit is refused...
    let json = frame(array, MAX_FRAME - frame(array, 0).len());
    assert_eq!(json.len(), MAX_FRAME);
    assert!(
        matches!(decode::<ToPhone>(json.as_bytes()), Err(Error::Invalid(_))),
        "accepted a frame that writes back larger"
    );
    // ...the object form at the limit isn't.
    let json = frame(object, MAX_FRAME - frame(object, 0).len());
    assert_eq!(json.len(), MAX_FRAME);
    let msg = decode::<ToPhone>(json.as_bytes()).unwrap();
    assert_eq!(encode(&msg).unwrap().len(), 4 + MAX_FRAME);
    // A small message in the array form still reads, and writes back as
    // an object.
    let small = decode::<ToMac>(br#"{"type":"open","session":["p","s"]}"#).unwrap();
    assert_eq!(
        body(&encode(&small).unwrap()),
        br#"{"type":"open","session":{"project":"p","session":"s"}}"#
    );
}

#[test]
fn a_page_far_over_a_frame_stops_being_written_at_the_limit() {
    let page = ToPhone::Transcript {
        session: session(),
        entries: (0..64)
            .map(|i| Entry {
                id: i,
                body: EntryBody::User {
                    text: "x".repeat(MAX_TEXT),
                    media: Vec::new(),
                },
            })
            .collect(),
        last: true,
    };
    match encode(&page) {
        // Stopped just past the limit, not after all 16 MiB.
        Err(Error::TooLarge(n)) => assert!(n > MAX_FRAME && n < MAX_FRAME + MAX_TEXT + 64, "{n}"),
        other => panic!("{other:?}"),
    }
}

/// A message's other attachments are named on its last line, and only a
/// line written so is read as one.
#[test]
fn a_messages_attachments_come_apart_from_its_text() {
    use crate::msg::{split_attached, with_attached};
    let names = vec!["main.rs".to_string(), "a b.rs:3-9".to_string()];
    for text in ["", "Fix it", "Two\n\nparagraphs"] {
        let kept = with_attached(text, &names);
        assert_eq!(split_attached(&kept), (text, names.clone()));
        assert_eq!(with_attached(text, &[]), text);
    }
    for text in ["", "📎 main.rs", "📎 `", "📎 ``", "📎 `a`\n\nafter"] {
        assert_eq!(split_attached(text), (text, Vec::new()));
    }
}

/// A message lists a bounded number of files, by names that can't disguise
/// themselves, and its picture fits a frame.
#[test]
fn a_messages_media_is_bounded() {
    let with = |media| Entry {
        id: 1,
        body: EntryBody::User {
            text: String::new(),
            media,
        },
    };
    let file = |name: &str| EntryMedia {
        id: 1,
        name: name.into(),
        video: true,
    };
    assert!(
        with(vec![file("a.mov"); MAX_MESSAGE_MEDIA])
            .validate()
            .is_ok()
    );
    assert!(
        with(vec![file("a.mov"); MAX_MESSAGE_MEDIA + 1])
            .validate()
            .is_err()
    );
    assert!(with(vec![file("a\u{202e}gnp.mov")]).validate().is_err());
    // An agent's (D-1797660549) alike.
    let agent = |media| Entry {
        id: 1,
        body: EntryBody::Agent {
            markdown: String::new(),
            media,
        },
    };
    assert!(
        agent(vec![file("a.mov"); MAX_MESSAGE_MEDIA])
            .validate()
            .is_ok()
    );
    assert!(
        agent(vec![file("a.mov"); MAX_MESSAGE_MEDIA + 1])
            .validate()
            .is_err()
    );
    assert!(agent(vec![file("a\u{202e}gnp.mov")]).validate().is_err());
    let thumbnail = |n: usize| ToPhone::Thumbnail {
        session: session(),
        media: 1,
        data: vec![0; n],
    };
    assert!(encode(&thumbnail(MAX_THUMBNAIL)).is_ok());
    assert!(encode(&thumbnail(MAX_THUMBNAIL + 1)).is_err());
}

/// A video's ranges: asked for at most a chunk at a time, and answered
/// within the file's size.
#[test]
fn media_ranges_stay_within_a_chunk_and_the_file() {
    let get = |len: u32| ToMac::GetMedia {
        session: session(),
        media: 1,
        offset: 0,
        len,
    };
    assert!(get(1).validate().is_ok());
    assert!(get(MAX_CHUNK as u32).validate().is_ok());
    assert!(get(0).validate().is_err());
    assert!(get(MAX_CHUNK as u32 + 1).validate().is_err());

    let range = |offset: u64, size: u64, n: usize| ToPhone::MediaRange {
        session: session(),
        media: 1,
        offset,
        size,
        data: vec![0; n],
    };
    // A whole chunk, the file's last bytes, and none past its end.
    assert!(range(0, 10 << 20, MAX_CHUNK).validate().is_ok());
    assert!(range(7, 10, 3).validate().is_ok());
    assert!(range(10, 10, 0).validate().is_ok());
    assert!(range(0, 0, 0).validate().is_ok());
    // Bytes beyond the size it gives, or past u64.
    assert!(range(8, 10, 3).validate().is_err());
    assert!(range(0, 0, 1).validate().is_err());
    assert!(range(u64::MAX, u64::MAX, 1).validate().is_err());
    // More than a chunk doesn't encode, let alone validate.
    assert!(range(0, 10 << 20, MAX_CHUNK + 1).validate().is_err());
    assert!(encode(&range(0, 10 << 20, MAX_CHUNK + 1)).is_err());
}
