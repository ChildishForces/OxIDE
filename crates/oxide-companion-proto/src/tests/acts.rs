use crate::Error;
use crate::act::*;
use crate::msg::{SessionRef, Validate};
use crate::tls::{P256Key, SoftwareKey, spki};

use super::messages::session;

const MAC: [u8; 32] = [1; 32];
const DEVICE: [u8; 32] = [2; 32];

pub(crate) fn act(kind: ActKind) -> Act {
    let session = match kind {
        ActKind::NewSession { .. } | ActKind::AnswerAsk { .. } | ActKind::ChangePreview { .. } => {
            None
        }
        _ => Some(session()),
    };
    Act {
        id: 9,
        nonce: [6; 16],
        session,
        kind,
    }
}

struct ChangedPreview(&'static str, &'static str, PreviewChange);

impl From<ChangedPreview> for ActKind {
    fn from(c: ChangedPreview) -> Self {
        ActKind::ChangePreview {
            project: c.0.into(),
            file: c.1.into(),
            change: c.2,
        }
    }
}

pub(crate) fn kinds() -> Vec<ActKind> {
    vec![
        ActKind::Answer {
            request: "r".into(),
            option: "allow".into(),
        },
        ActKind::AnswerQuestion {
            request: "q".into(),
            answers: vec![FieldAnswer {
                field: "f".into(),
                values: vec!["a".into()],
            }],
        },
        ActKind::Decline {
            request: "q".into(),
        },
        ActKind::Prompt {
            text: "Carry on".into(),
            media: Vec::new(),
        },
        ActKind::Stop {},
        ActKind::SetModel {
            value: "big".into(),
        },
        ActKind::SetMode {
            mode: "plan".into(),
        },
        ActKind::NewSession {
            project: "p1".into(),
            agent: "agent".into(),
            worktree: false,
        },
        ActKind::AnswerAsk {
            project: "p1".into(),
            ask: "a1".into(),
            allow: false,
        },
        ActKind::ChangePreview {
            project: "p1".into(),
            file: "a.view".into(),
            change: PreviewChange::Select { preview: 1 },
        },
        ActKind::ChangePreview {
            project: "p1".into(),
            file: "a.view".into(),
            change: PreviewChange::Device { device: "1".into() },
        },
        ActKind::EditQueued {
            prompt: 7,
            text: "Carry on".into(),
        },
        ActKind::SendQueued { prompt: 7 },
        ActKind::RemoveQueued { prompt: 7 },
    ]
}

/// Acts on a waiting prompt need what sending one does, and an edit leaves
/// it something to say.
#[test]
fn a_queued_prompts_edit_isnt_empty() {
    let edit = |text: &str| ActKind::EditQueued {
        prompt: 7,
        text: text.into(),
    };
    for k in [
        edit("a"),
        ActKind::SendQueued { prompt: 7 },
        ActKind::RemoveQueued { prompt: 7 },
    ] {
        assert_eq!(k.scope(), Scope::Prompt);
        assert!(act(k).validate().is_ok());
    }
    assert!(act(edit(" \n")).validate().is_err());
}

#[test]
fn signed_acts_verify_for_this_mac_and_device_only() {
    let k = SoftwareKey::generate();
    let act_key = spki(&k.point());
    for kind in kinds() {
        let signed = sign(&k, act(kind), &MAC, &DEVICE).unwrap();
        verify(&act_key, &MAC, &DEVICE, &signed).unwrap();
        assert_eq!(
            verify(&act_key, &[9; 32], &DEVICE, &signed),
            Err(Error::BadSignature)
        );
        assert_eq!(
            verify(&act_key, &MAC, &[9; 32], &signed),
            Err(Error::BadSignature)
        );
        let other = spki(&SoftwareKey::generate().point());
        assert_eq!(
            verify(&other, &MAC, &DEVICE, &signed),
            Err(Error::BadSignature)
        );
    }
}

#[test]
fn any_change_to_a_signed_act_breaks_it() {
    let k = SoftwareKey::generate();
    let act_key = spki(&k.point());
    let signed = sign(
        &k,
        act(ActKind::Answer {
            request: "r".into(),
            option: "reject".into(),
        }),
        &MAC,
        &DEVICE,
    )
    .unwrap();
    type Tamper = Box<dyn Fn(&mut SignedAct)>;
    let tampered: Vec<Tamper> = vec![
        Box::new(|s| s.act.id += 1),
        Box::new(|s| s.act.nonce[0] ^= 1),
        Box::new(|s| s.act.session.as_mut().unwrap().session = "s2".into()),
        Box::new(|s| s.act.session.as_mut().unwrap().project = "p2".into()),
        Box::new(|s| {
            s.act.kind = ActKind::Answer {
                request: "r".into(),
                option: "allow".into(),
            }
        }),
        Box::new(|s| {
            s.act.kind = ActKind::Decline {
                request: "r".into(),
            }
        }),
        Box::new(|s| s.signature[10] ^= 1),
        Box::new(|s| s.signature.truncate(10)),
    ];
    for t in tampered {
        let mut s = signed.clone();
        t(&mut s);
        assert_eq!(
            verify(&act_key, &MAC, &DEVICE, &s),
            Err(Error::BadSignature)
        );
    }
    assert_eq!(verify(&[0; 91], &MAC, &DEVICE, &signed), Err(Error::BadKey));
}

#[test]
fn the_encoding_has_no_two_readings() {
    let a = act(ActKind::Answer {
        request: "ab".into(),
        option: "c".into(),
    });
    let b = act(ActKind::Answer {
        request: "a".into(),
        option: "bc".into(),
    });
    assert_ne!(
        signed_bytes(&a, &MAC, &DEVICE),
        signed_bytes(&b, &MAC, &DEVICE)
    );
    let all: Vec<Vec<u8>> = kinds()
        .into_iter()
        .map(|k| signed_bytes(&act(k), &MAC, &DEVICE))
        .collect();
    for (i, x) in all.iter().enumerate() {
        assert!(x.starts_with(DOMAIN));
        for y in &all[i + 1..] {
            assert_ne!(x, y);
        }
    }
}

#[test]
fn acts_name_their_session_except_a_new_one() {
    let mut a = act(ActKind::Stop {});
    assert!(a.validate().is_ok());
    a.session = None;
    assert!(a.validate().is_err());
    let mut n = act(ActKind::NewSession {
        project: "p".into(),
        agent: "x".into(),
        worktree: false,
    });
    assert!(n.validate().is_ok());
    n.session = Some(SessionRef {
        project: "p".into(),
        session: "s".into(),
    });
    assert!(n.validate().is_err());
    n.kind = ActKind::AnswerAsk {
        project: "p".into(),
        ask: "a".into(),
        allow: true,
    };
    assert!(n.validate().is_err());
    n.session = None;
    assert!(n.validate().is_ok());
    assert!(
        act(ActKind::Prompt {
            text: "  \n".into(),
            media: Vec::new()
        })
        .validate()
        .is_err()
    );
    assert!(
        act(ActKind::Answer {
            request: "r".into(),
            option: "a\u{202E}".into()
        })
        .validate()
        .is_err()
    );
    // Invalid acts aren't signed, nor accepted when signed anyway.
    let k = SoftwareKey::generate();
    assert!(
        sign(
            &k,
            act(ActKind::Prompt {
                text: String::new(),
                media: Vec::new()
            }),
            &MAC,
            &DEVICE
        )
        .is_err()
    );
    let mut bad = act(ActKind::Prompt {
        text: "x".into(),
        media: Vec::new(),
    });
    bad.session = None;
    let sig = k.sign(&signed_bytes(&bad, &MAC, &DEVICE)).unwrap();
    let signed = SignedAct {
        act: bad,
        signature: sig,
    };
    assert!(matches!(
        verify(&spki(&k.point()), &MAC, &DEVICE, &signed),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn scopes() {
    use ActKind::*;
    let scope = |k: ActKind| k.scope();
    assert_eq!(
        scope(Answer {
            request: "r".into(),
            option: "o".into()
        }),
        Scope::Answer
    );
    assert_eq!(
        scope(Decline {
            request: "r".into()
        }),
        Scope::Answer
    );
    assert_eq!(
        scope(Prompt {
            text: "x".into(),
            media: Vec::new()
        }),
        Scope::Prompt
    );
    assert_eq!(scope(Stop {}), Scope::Prompt);
    assert_eq!(scope(SetModel { value: "m".into() }), Scope::Prompt);
    assert_eq!(
        scope(NewSession {
            project: "p".into(),
            agent: "a".into(),
            worktree: false,
        }),
        Scope::Prompt
    );
    assert_eq!(
        scope(AnswerAsk {
            project: "p".into(),
            ask: "a".into(),
            allow: true
        }),
        Scope::Answer
    );
    assert_eq!(
        scope(ChangedPreview("p", "f", PreviewChange::Refresh {}).into()),
        Scope::Prompt
    );
    assert_eq!(scope(SetMode { mode: "m".into() }), Scope::Modes);
}

#[test]
fn every_field_of_every_act_kind_is_signed() {
    // Each kind, then copies of it with one field changed to another valid
    // value, verified against the original's signature.
    let qa = |field: &str, values: &[&str]| FieldAnswer {
        field: field.into(),
        values: values.iter().map(|v| v.to_string()).collect(),
    };
    let cases: Vec<(ActKind, Vec<ActKind>)> = vec![
        (
            ActKind::Answer {
                request: "r".into(),
                option: "o".into(),
            },
            vec![
                ActKind::Answer {
                    request: "r2".into(),
                    option: "o".into(),
                },
                ActKind::Answer {
                    request: "r".into(),
                    option: "o2".into(),
                },
            ],
        ),
        (
            ActKind::AnswerQuestion {
                request: "q".into(),
                answers: vec![qa("f", &["a"])],
            },
            vec![
                ActKind::AnswerQuestion {
                    request: "q2".into(),
                    answers: vec![qa("f", &["a"])],
                },
                ActKind::AnswerQuestion {
                    request: "q".into(),
                    answers: vec![qa("g", &["a"])],
                },
                ActKind::AnswerQuestion {
                    request: "q".into(),
                    answers: vec![qa("f", &["b"])],
                },
                ActKind::AnswerQuestion {
                    request: "q".into(),
                    answers: vec![qa("f", &["a", "b"])],
                },
                ActKind::AnswerQuestion {
                    request: "q".into(),
                    answers: vec![qa("f", &[])],
                },
                ActKind::AnswerQuestion {
                    request: "q".into(),
                    answers: vec![qa("f", &["a"]), qa("g", &["a"])],
                },
                ActKind::AnswerQuestion {
                    request: "q".into(),
                    answers: vec![],
                },
            ],
        ),
        (
            ActKind::Decline {
                request: "q".into(),
            },
            vec![ActKind::Decline {
                request: "q2".into(),
            }],
        ),
        (
            ActKind::Prompt {
                text: "Carry on".into(),
                media: Vec::new(),
            },
            vec![
                ActKind::Prompt {
                    text: "Carry on!".into(),
                    media: Vec::new(),
                },
                ActKind::Prompt {
                    text: "carry on".into(),
                    media: Vec::new(),
                },
                ActKind::Prompt {
                    text: "Carry on".into(),
                    media: vec![MediaRef { sha256: [3; 32] }],
                },
            ],
        ),
        (
            ActKind::Stop {},
            vec![ActKind::Decline {
                request: "q".into(),
            }],
        ),
        (
            ActKind::SetModel {
                value: "big".into(),
            },
            vec![
                ActKind::SetModel {
                    value: "small".into(),
                },
                ActKind::SetMode { mode: "big".into() },
            ],
        ),
        (
            ActKind::SetMode {
                mode: "plan".into(),
            },
            vec![
                ActKind::SetMode {
                    mode: "auto".into(),
                },
                ActKind::SetModel {
                    value: "plan".into(),
                },
            ],
        ),
        (
            ActKind::NewSession {
                project: "p1".into(),
                agent: "agent".into(),
                worktree: false,
            },
            vec![
                ActKind::NewSession {
                    project: "p2".into(),
                    agent: "agent".into(),
                    worktree: false,
                },
                ActKind::NewSession {
                    project: "p1".into(),
                    agent: "other".into(),
                    worktree: false,
                },
                ActKind::NewSession {
                    project: "p1".into(),
                    agent: "agent".into(),
                    worktree: true,
                },
                // A string moved from one field to the other.
                ActKind::NewSession {
                    project: "p1a".into(),
                    agent: "gent".into(),
                    worktree: false,
                },
            ],
        ),
        (
            ActKind::AnswerAsk {
                project: "p1".into(),
                ask: "a1".into(),
                allow: false,
            },
            vec![
                ActKind::AnswerAsk {
                    project: "p1".into(),
                    ask: "a1".into(),
                    allow: true,
                },
                ActKind::AnswerAsk {
                    project: "p1".into(),
                    ask: "a2".into(),
                    allow: false,
                },
                ActKind::AnswerAsk {
                    project: "p2".into(),
                    ask: "a1".into(),
                    allow: false,
                },
            ],
        ),
        (
            ChangedPreview("p1", "a.view", PreviewChange::Select { preview: 1 }).into(),
            vec![
                ChangedPreview("p2", "a.view", PreviewChange::Select { preview: 1 }).into(),
                ChangedPreview("p1", "b.view", PreviewChange::Select { preview: 1 }).into(),
                ChangedPreview("p1", "a.view", PreviewChange::Select { preview: 2 }).into(),
                ChangedPreview("p1", "a.view", PreviewChange::Device { device: "1".into() }).into(),
                ChangedPreview("p1", "a.view", PreviewChange::Refresh {}).into(),
            ],
        ),
        (
            ChangedPreview("p1", "a.view", PreviewChange::Appearance { dark: true }).into(),
            vec![
                ChangedPreview("p1", "a.view", PreviewChange::Appearance { dark: false }).into(),
                ChangedPreview("p1", "a.view", PreviewChange::Select { preview: 1 }).into(),
            ],
        ),
        (
            ActKind::EditQueued {
                prompt: 7,
                text: "Carry on".into(),
            },
            vec![
                ActKind::EditQueued {
                    prompt: 8,
                    text: "Carry on".into(),
                },
                ActKind::EditQueued {
                    prompt: 7,
                    text: "Carry on!".into(),
                },
            ],
        ),
        (
            ActKind::SendQueued { prompt: 7 },
            vec![
                ActKind::SendQueued { prompt: 8 },
                ActKind::RemoveQueued { prompt: 7 },
            ],
        ),
        (
            ActKind::RemoveQueued { prompt: 7 },
            vec![
                ActKind::RemoveQueued { prompt: 8 },
                ActKind::SendQueued { prompt: 7 },
            ],
        ),
    ];
    assert_eq!(cases.len(), kinds().len(), "a case for every kind");
    let k = SoftwareKey::generate();
    let act_key = spki(&k.point());
    for (kind, changed) in cases {
        let signed = sign(&k, act(kind.clone()), &MAC, &DEVICE).unwrap();
        verify(&act_key, &MAC, &DEVICE, &signed).unwrap();
        for other in changed {
            let mut s = signed.clone();
            s.act.kind = other.clone();
            assert_eq!(
                verify(&act_key, &MAC, &DEVICE, &s),
                Err(Error::BadSignature),
                "{kind:?} signed, then changed to {other:?}"
            );
        }
    }
}

#[test]
fn a_prompts_media_is_signed_bounded_and_may_stand_alone() {
    let with = |media: Vec<MediaRef>| {
        act(ActKind::Prompt {
            text: String::new(),
            media,
        })
    };
    let one = |b: u8| MediaRef { sha256: [b; 32] };
    // A picture alone is a prompt.
    assert!(with(vec![one(1)]).validate().is_ok());
    assert!(with(vec![]).validate().is_err());
    assert!(with(vec![one(1), one(1)]).validate().is_err());
    let most: Vec<MediaRef> = (0..crate::msg::MAX_PROMPT_MEDIA as u8).map(one).collect();
    assert!(with(most.clone()).validate().is_ok());
    let mut over = most;
    over.push(one(200));
    assert!(with(over).validate().is_err());
    // Which pictures, and their order, are signed.
    let bytes = |m| signed_bytes(&with(m), &MAC, &DEVICE);
    assert_ne!(bytes(vec![one(1)]), bytes(vec![one(2)]));
    assert_ne!(bytes(vec![one(1), one(2)]), bytes(vec![one(2), one(1)]));
}

#[test]
fn uploads_carry_pictures_and_videos_within_their_limits() {
    use crate::msg::{MAX_CHUNK, MAX_MEDIA, ToMac};
    let upload = |media_type: &str, size: u64| ToMac::Upload {
        upload: 1,
        name: "a".into(),
        media_type: media_type.into(),
        size,
    };
    assert!(upload("image/png", 1).validate().is_ok());
    assert!(upload("video/quicktime", MAX_MEDIA).validate().is_ok());
    assert!(upload("video/mp4", MAX_MEDIA + 1).validate().is_err());
    assert!(upload("image/png", 0).validate().is_err());
    for bad in [
        "text/plain",
        "image/",
        "image/png;x=1",
        "application/octet-stream",
    ] {
        assert!(upload(bad, 1).validate().is_err(), "{bad}");
    }
    let chunk = |n: usize| ToMac::Chunk {
        upload: 1,
        data: vec![7; n],
    };
    assert!(chunk(0).validate().is_err());
    // The largest chunk fits a frame; a larger one isn't sent or read.
    assert!(crate::encode(&chunk(MAX_CHUNK)).is_ok());
    assert!(crate::encode(&chunk(MAX_CHUNK + 1)).is_err());
    let big = format!(
        r#"{{"type":"chunk","upload":1,"data":"{}"}}"#,
        "A".repeat((MAX_CHUNK + 3) / 3 * 4)
    );
    assert!(crate::decode::<ToMac>(big.as_bytes()).is_err());
}
