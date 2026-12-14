use crate::Error;
use crate::act::*;
use crate::msg::{SessionRef, Validate};
use crate::tls::{P256Key, SoftwareKey, spki};

use super::messages::session;

const MAC: [u8; 32] = [1; 32];
const DEVICE: [u8; 32] = [2; 32];

fn act(kind: ActKind) -> Act {
    let session = match kind {
        ActKind::NewSession { .. } => None,
        _ => Some(session()),
    };
    Act {
        id: 9,
        nonce: [6; 16],
        session,
        kind,
    }
}

fn kinds() -> Vec<ActKind> {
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
        },
    ]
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
    });
    assert!(n.validate().is_ok());
    n.session = Some(SessionRef {
        project: "p".into(),
        session: "s".into(),
    });
    assert!(n.validate().is_err());
    assert!(
        act(ActKind::Prompt {
            text: "  \n".into()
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
                text: String::new()
            }),
            &MAC,
            &DEVICE
        )
        .is_err()
    );
    let mut bad = act(ActKind::Prompt { text: "x".into() });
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
    assert_eq!(scope(Prompt { text: "x".into() }), Scope::Prompt);
    assert_eq!(scope(Stop {}), Scope::Prompt);
    assert_eq!(scope(SetModel { value: "m".into() }), Scope::Prompt);
    assert_eq!(
        scope(NewSession {
            project: "p".into(),
            agent: "a".into()
        }),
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
            },
            vec![
                ActKind::Prompt {
                    text: "Carry on!".into(),
                },
                ActKind::Prompt {
                    text: "carry on".into(),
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
            },
            vec![
                ActKind::NewSession {
                    project: "p2".into(),
                    agent: "agent".into(),
                },
                ActKind::NewSession {
                    project: "p1".into(),
                    agent: "other".into(),
                },
                // A string moved from one field to the other.
                ActKind::NewSession {
                    project: "p1a".into(),
                    agent: "gent".into(),
                },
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
