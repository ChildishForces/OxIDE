//! Sessions, transcripts and acts: what a paired phone sees and may do.

mod common;

use std::time::Duration;

use common::*;
use oxide_companion::proto::act::{self, Act, ActKind, PreviewChange, Scope};
use oxide_companion::proto::msg::{
    AgentChoice, Ask, AskDetail, Entry, EntryBody, EntryMedia, MAX_CHUNK, MAX_THUMBNAIL, Preview,
    PreviewPicture, PreviewState, ProjectSummary, Refusal, Scopes, SessionRef, ToMac, ToPhone,
};
use oxide_companion::{Event, Limits, ProjectScope};

fn answer(request: &str, option: &str) -> ActKind {
    ActKind::Answer {
        request: request.into(),
        option: option.into(),
    }
}

/// A phone that has opened session p/s, whose transcript holds a card.
fn watching(mac: &Mac, scopes: Scopes) -> (Phone, SessionRef) {
    mac.c.set_sessions(vec![summary("p", "s", "Work")]);
    let mut p = pair(mac, scopes, ProjectScope::All);
    let s = session("p", "s");
    p.send(&ToMac::Open { session: s.clone() }).unwrap();
    mac.expect("interest", |e| match e {
        Event::Interest { sessions } if sessions.contains(&s) => Some(()),
        _ => None,
    });
    mac.c.set_transcript(s.clone(), vec![permission(1, "r1")]);
    p.recv_until(|m| matches!(m, ToPhone::Transcript { last: true, .. }).then_some(()));
    (p, s)
}

fn act_event(mac: &Mac) -> (u64, Act) {
    mac.expect("act", |e| match e {
        Event::Act { ticket, act, .. } => Some((*ticket, act.clone())),
        _ => None,
    })
}

#[test]
fn a_signed_act_reaches_the_workbench_and_its_outcome_the_phone() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let sent = p.act(1, Some(s.clone()), answer("r1", "once"));
    let (ticket, got) = act_event(&mac);
    assert_eq!(got, sent);
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(1), Ok(()));

    p.act(2, Some(s), ActKind::Stop {});
    let (ticket, _) = act_event(&mac);
    mac.c.act_done(ticket, Err(Refusal::NotAllowed {}));
    assert_eq!(p.act_result(2), Err(Refusal::NotAllowed {}));
}

#[test]
fn an_act_outside_the_devices_scopes_is_refused() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(
        &mac,
        Scopes {
            prompt: false,
            ..Scopes::DEFAULT
        },
    );
    p.act(
        1,
        Some(s.clone()),
        ActKind::Prompt {
            text: "rm -rf".into(),
            media: Vec::new(),
        },
    );
    assert_eq!(
        p.act_result(1),
        Err(Refusal::Scope {
            needed: Scope::Prompt
        })
    );
    p.act(
        2,
        Some(s.clone()),
        ActKind::SetMode {
            mode: "plan".into(),
        },
    );
    assert_eq!(
        p.act_result(2),
        Err(Refusal::Scope {
            needed: Scope::Modes
        })
    );
    // Allow Always needs its own scope; the Mac knows the option's kind.
    p.act(3, Some(s), answer("r1", "always"));
    assert_eq!(
        p.act_result(3),
        Err(Refusal::Scope {
            needed: Scope::Always
        })
    );
    assert!(!mac.sees(Duration::from_millis(100), |e| matches!(
        e,
        Event::Act { .. }
    )));
}

#[test]
fn a_nonce_serves_one_act() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let a = p.act(1, Some(s), answer("r1", "once"));
    act_event(&mac);
    // The same act, signed again, with the used nonce.
    let again = Act { id: 2, ..a };
    let signed = act::sign(&*p.act, again, &p.mac, &p.device_id().0).unwrap();
    p.send(&ToMac::Act { act: signed }).unwrap();
    assert_eq!(p.act_result(2), Err(Refusal::StaleNonce {}));
    // And one the Mac never gave.
    let forged = Act {
        id: 3,
        nonce: [9; 16],
        session: Some(session("p", "s")),
        kind: ActKind::Stop {},
    };
    let signed = act::sign(&*p.act, forged, &p.mac, &p.device_id().0).unwrap();
    p.send(&ToMac::Act { act: signed }).unwrap();
    assert_eq!(p.act_result(3), Err(Refusal::StaleNonce {}));
}

#[test]
fn an_expired_nonce_is_refused() {
    let mac = Mac::start(Limits {
        nonce_valid: Duration::from_millis(100),
        ..quick()
    });
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let nonce = p.nonce();
    std::thread::sleep(Duration::from_millis(200));
    let a = Act {
        id: 1,
        nonce,
        session: Some(s),
        kind: ActKind::Stop {},
    };
    let signed = act::sign(&*p.act, a, &p.mac, &p.device_id().0).unwrap();
    p.send(&ToMac::Act { act: signed }).unwrap();
    assert_eq!(p.act_result(1), Err(Refusal::StaleNonce {}));
}

#[test]
fn an_act_not_signed_by_the_devices_act_key_is_refused() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let nonce = p.nonce();
    let a = Act {
        id: 1,
        nonce,
        session: Some(s),
        kind: answer("r1", "once"),
    };
    // The channel key, say: it doesn't need the owner's face.
    let signed = act::sign(&*p.channel, a, &p.mac, &p.device_id().0).unwrap();
    p.send(&ToMac::Act { act: signed }).unwrap();
    assert_eq!(p.act_result(1), Err(Refusal::BadSignature {}));
    // Or signed for another Mac.
    let nonce = p.nonce();
    let a = Act {
        id: 2,
        nonce,
        session: Some(session("p", "s")),
        kind: answer("r1", "once"),
    };
    let signed = act::sign(&*p.act, a, &[1; 32], &p.device_id().0).unwrap();
    p.send(&ToMac::Act { act: signed }).unwrap();
    assert_eq!(p.act_result(2), Err(Refusal::BadSignature {}));
}

#[test]
fn a_device_sees_only_its_projects() {
    let mac = Mac::start(quick());
    mac.c.set_sessions(vec![
        summary("mine", "a", "Mine"),
        summary("theirs", "b", "Theirs"),
    ]);
    let mut p = pair(
        &mac,
        Scopes::DEFAULT,
        ProjectScope::Only(vec!["mine".into()]),
    );
    p.send(&ToMac::ListSessions {}).unwrap();
    let sessions = p.recv_until(|m| match m {
        ToPhone::Sessions { sessions } => Some(sessions.clone()),
        _ => None,
    });
    assert_eq!(
        sessions.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
        vec![session("mine", "a")]
    );
    // Opening the other's transcript gives an empty page, and no interest.
    p.send(&ToMac::Open {
        session: session("theirs", "b"),
    })
    .unwrap();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Transcript {
            session: session("theirs", "b"),
            entries: vec![],
            last: true
        }
    );
    // Nor may it act there.
    p.act(1, Some(session("theirs", "b")), ActKind::Stop {});
    assert_eq!(p.act_result(1), Err(Refusal::UnknownSession {}));
    p.act(
        2,
        None,
        ActKind::NewSession {
            project: "theirs".into(),
            agent: "agent".into(),
            worktree: false,
        },
    );
    assert_eq!(p.act_result(2), Err(Refusal::UnknownSession {}));
}

#[test]
fn without_watch_a_device_sees_no_sessions() {
    let mac = Mac::start(quick());
    mac.c.set_sessions(vec![summary("p", "s", "Work")]);
    let mut p = pair(
        &mac,
        Scopes {
            watch: false,
            ..Scopes::DEFAULT
        },
        ProjectScope::All,
    );
    mac.c.set_projects(vec![project("p", &["agent"])]);
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(p.recv().unwrap(), ToPhone::Projects { projects: vec![] });
    assert_eq!(p.recv().unwrap(), ToPhone::Sessions { sessions: vec![] });
}

/// A phone that closes a session and opens it again before the workbench
/// looks (the app coming back to the front reconnects and reopens it)
/// leaves the companion without its transcript: it asks for it whole
/// again, rather than drop every entry given meanwhile.
#[test]
fn a_transcript_let_go_and_opened_again_is_asked_for_whole() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    p.send(&ToMac::Close { session: s.clone() }).unwrap();
    p.send(&ToMac::Open { session: s.clone() }).unwrap();
    // Asked for when first opened (`watching`), and again now.
    for what in ["first asked", "asked again"] {
        mac.expect(what, |e| match e {
            Event::TranscriptWanted { session } if *session == s => Some(()),
            _ => None,
        });
    }
    // An entry given before the workbench answers can't be sent: it asks
    // once, not again for each.
    let entry = |id: u64, text: &str| Entry {
        id,
        body: EntryBody::Agent {
            markdown: text.into(),
            media: Vec::new(),
        },
    };
    mac.c.put_entry(s.clone(), entry(2, "Look"));
    assert!(!mac.sees(Duration::from_millis(200), |e| matches!(
        e,
        Event::TranscriptWanted { .. }
    )));
    mac.c
        .set_transcript(s.clone(), vec![permission(1, "r1"), entry(2, "Look")]);
    let got = p.recv_until(|m| match m {
        ToPhone::Transcript {
            entries,
            last: true,
            ..
        } => Some(entries.len()),
        _ => None,
    });
    assert_eq!(got, 2);
    // And it streams on from there.
    mac.c.put_entry(s.clone(), entry(2, "Looking at it"));
    let e = p.recv_until(|m| match m {
        ToPhone::Entry { entry, .. } => Some(entry.clone()),
        _ => None,
    });
    assert_eq!(e, entry(2, "Looking at it"));
}

fn project(id: &str, agents: &[&str]) -> ProjectSummary {
    ProjectSummary {
        id: id.into(),
        name: format!("Project {id}"),
        agents: agents
            .iter()
            .map(|a| AgentChoice {
                id: a.to_string(),
                name: a.to_uppercase(),
            })
            .collect(),
        worktrees: true,
    }
}

fn new_session(project: &str) -> ActKind {
    ActKind::NewSession {
        project: project.into(),
        agent: "agent".into(),
        worktree: true,
    }
}

/// The phone hears the open projects it may see and their agents, first
/// and whenever they change for it; a new session's act is answered
/// with the session, after the list that has it.
#[test]
fn a_new_session_is_offered_where_the_phone_may_see_and_answered_with_its_session() {
    let mac = Mac::start(quick());
    mac.c.set_projects(vec![
        project("mine", &["agent"]),
        project("theirs", &["agent"]),
    ]);
    let mut p = pair(
        &mac,
        Scopes::DEFAULT,
        ProjectScope::Only(vec!["mine".into()]),
    );
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Projects {
            projects: vec![project("mine", &["agent"])]
        }
    );
    assert_eq!(p.recv().unwrap(), ToPhone::Sessions { sessions: vec![] });

    // A change it can't see isn't sent; one it can is, whole.
    mac.c.set_projects(vec![
        project("mine", &["agent"]),
        project("theirs", &["agent", "other"]),
    ]);
    mac.c.set_projects(vec![
        project("mine", &["agent", "other"]),
        project("theirs", &["agent", "other"]),
    ]);
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Projects {
            projects: vec![project("mine", &["agent", "other"])]
        }
    );

    p.act(1, None, new_session("mine"));
    let (ticket, got) = act_event(&mac);
    assert_eq!(got.kind, new_session("mine"));
    mac.c
        .set_sessions(vec![summary("mine", "new", "New Session")]);
    mac.c.session_started(ticket, Ok(session("mine", "new")));
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::Sessions {
            sessions: vec![summary("mine", "new", "New Session")]
        }
    );
    assert_eq!(
        p.recv().unwrap(),
        ToPhone::ActDone {
            id: 1,
            session: Some(session("mine", "new"))
        }
    );

    // A start that failed says why.
    p.act(2, None, new_session("mine"));
    let (ticket, _) = act_event(&mac);
    let failed = Refusal::Failed {
        message: "The agent didn't start.".into(),
    };
    mac.c.session_started(ticket, Err(failed.clone()));
    assert_eq!(p.act_result(2), Err(failed));

    // Not in a project that isn't open, even one it may see.
    let mut q = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    q.act(3, None, new_session("closed"));
    assert_eq!(q.act_result(3), Err(Refusal::UnknownSession {}));
    // Nor without the prompt scope.
    let mut r = pair(
        &mac,
        Scopes {
            prompt: false,
            ..Scopes::DEFAULT
        },
        ProjectScope::All,
    );
    r.act(4, None, new_session("mine"));
    assert_eq!(
        r.act_result(4),
        Err(Refusal::Scope {
            needed: Scope::Prompt
        })
    );
}

#[test]
fn the_sessions_and_an_open_transcript_stay_current() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    p.send(&ToMac::ListSessions {}).unwrap();
    p.recv_until(|m| matches!(m, ToPhone::Sessions { .. }).then_some(()));
    // A changed summary.
    mac.c.set_sessions(vec![summary("p", "s", "Renamed")]);
    let changed = p.recv_until(|m| match m {
        ToPhone::SessionChanged { summary } => Some(summary.title.clone()),
        _ => None,
    });
    assert_eq!(changed, "Renamed");
    // A new session: the whole list again.
    mac.c
        .set_sessions(vec![summary("p", "s", "Renamed"), summary("p", "t", "New")]);
    let n = p.recv_until(|m| match m {
        ToPhone::Sessions { sessions } => Some(sessions.len()),
        _ => None,
    });
    assert_eq!(n, 2);
    // A new entry, then the card answered on the Mac.
    let e = Entry {
        id: 2,
        body: EntryBody::Agent {
            markdown: "Done.".into(),
            media: Vec::new(),
        },
    };
    mac.c.put_entry(s.clone(), e.clone());
    assert_eq!(
        p.recv_until(|m| match m {
            ToPhone::Entry { entry, .. } => Some(entry.clone()),
            _ => None,
        }),
        e
    );
    // Closing it ends the interest.
    p.send(&ToMac::Close { session: s }).unwrap();
    mac.expect("no interest", |e| match e {
        Event::Interest { sessions } if sessions.is_empty() => Some(()),
        _ => None,
    });
}

#[test]
fn a_large_transcript_arrives_in_pages() {
    let mac = Mac::start(quick());
    mac.c.set_sessions(vec![summary("p", "s", "Work")]);
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    let s = session("p", "s");
    p.send(&ToMac::Open { session: s.clone() }).unwrap();
    mac.expect("interest", |e| {
        matches!(e, Event::Interest { .. }).then_some(())
    });
    let entries: Vec<Entry> = (0..20)
        .map(|i| Entry {
            id: i,
            body: EntryBody::Agent {
                markdown: "y".repeat(200 * 1024),
                media: Vec::new(),
            },
        })
        .collect();
    mac.c.set_transcript(s, entries);
    let mut pages = 0;
    let mut ids = Vec::new();
    loop {
        let ToPhone::Transcript { entries, last, .. } = p.recv().unwrap() else {
            continue;
        };
        pages += 1;
        ids.extend(entries.iter().map(|e| e.id));
        if last {
            break;
        }
    }
    assert!(pages > 1);
    assert_eq!(ids, (0..20).collect::<Vec<_>>());
}

#[test]
fn acts_past_the_rate_are_refused() {
    let mac = Mac::start(Limits {
        acts_burst: 2,
        acts_per_sec: 0.01,
        ..quick()
    });
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    for id in 1..=2 {
        p.act(id, Some(s.clone()), ActKind::Stop {});
        let (ticket, _) = act_event(&mac);
        mac.c.act_done(ticket, Ok(()));
        assert_eq!(p.act_result(id), Ok(()));
    }
    p.act(3, Some(s), ActKind::Stop {});
    assert_eq!(p.act_result(3), Err(Refusal::RateLimited {}));
}

#[test]
fn the_audit_log_records_acts_without_what_was_typed() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, all_scopes());
    p.act(
        1,
        Some(s.clone()),
        ActKind::Prompt {
            text: "my secret plan".into(),
            media: Vec::new(),
        },
    );
    let (ticket, _) = act_event(&mac);
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(1), Ok(()));
    p.act(2, Some(s), answer("r1", "always"));
    let (ticket, _) = act_event(&mac);
    mac.c.act_done(ticket, Ok(()));
    p.act_result(2).unwrap();
    // Written by the background thread.
    let path = mac.c.audit_path();
    let end = std::time::Instant::now() + WAIT;
    let log = loop {
        let log = std::fs::read_to_string(&path).unwrap_or_default();
        if log.matches("\"done\"").count() >= 2 || std::time::Instant::now() > end {
            break log;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(log.contains("\"kind\":\"prompt\""), "{log}");
    assert!(log.contains("\"bytes\":14"), "{log}");
    assert!(log.contains("\"value\":\"always\""), "{log}");
    assert!(!log.contains("secret plan"), "{log}");
    assert!(log.contains("\"event\":\"pairing\""), "{log}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

fn sha256(data: &[u8]) -> [u8; 32] {
    ring::digest::digest(&ring::digest::SHA256, data)
        .as_ref()
        .try_into()
        .unwrap()
}

/// Sends `data` as upload `upload`, in chunks of `chunk` bytes.
fn upload(p: &mut Phone, upload: u64, name: &str, data: &[u8], chunk: usize) {
    p.send(&ToMac::Upload {
        upload,
        name: name.into(),
        media_type: "image/png".into(),
        size: data.len() as u64,
    })
    .unwrap();
    for part in data.chunks(chunk) {
        p.send(&ToMac::Chunk {
            upload,
            data: part.to_vec(),
        })
        .unwrap();
    }
}

#[test]
fn a_prompts_pictures_are_uploaded_then_claimed_by_their_signed_hash() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let picture: Vec<u8> = (0..1_500_000u32).map(|i| (i % 251) as u8).collect();
    upload(
        &mut p,
        1,
        "../shot.png",
        &picture,
        oxide_companion::proto::msg::MAX_CHUNK,
    );
    let media = vec![act::MediaRef {
        sha256: sha256(&picture),
    }];
    p.act(
        1,
        Some(s.clone()),
        ActKind::Prompt {
            text: String::new(),
            media: media.clone(),
        },
    );
    let (ticket, kept) = mac.expect("act", |e| match e {
        Event::Act { ticket, media, .. } => Some((*ticket, media.clone())),
        _ => None,
    });
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name, "../shot.png");
    assert!(
        kept[0].path.starts_with(mac.dir.join("media")),
        "{:?}",
        kept[0].path
    );
    assert!(kept[0].path.ends_with("shot.png"));
    assert_eq!(std::fs::read(&kept[0].path).unwrap(), picture);
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(1), Ok(()));

    // Claimed once: naming it again, or naming bytes never sent, is
    // refused before the workbench hears of it.
    p.act(
        2,
        Some(s.clone()),
        ActKind::Prompt {
            text: "again".into(),
            media,
        },
    );
    assert!(matches!(p.act_result(2), Err(Refusal::Failed { .. })));
    // An upload longer than it said is dropped, and the prompt says so.
    p.send(&ToMac::Upload {
        upload: 2,
        name: "b.png".into(),
        media_type: "image/png".into(),
        size: 2,
    })
    .unwrap();
    p.send(&ToMac::Chunk {
        upload: 2,
        data: b"abc".to_vec(),
    })
    .unwrap();
    p.act(
        3,
        Some(s),
        ActKind::Prompt {
            text: "look".into(),
            media: vec![act::MediaRef {
                sha256: sha256(b"abc"),
            }],
        },
    );
    match p.act_result(3) {
        Err(Refusal::Failed { message }) => assert!(message.contains("longer"), "{message}"),
        other => panic!("{other:?}"),
    }
    assert!(!mac.sees(Duration::from_millis(100), |e| matches!(
        e,
        Event::Act { .. }
    )));
}

#[test]
fn uploads_no_prompt_claimed_are_deleted_when_the_phone_leaves() {
    let mac = Mac::start(quick());
    let (mut p, _s) = watching(&mac, Scopes::DEFAULT);
    upload(&mut p, 1, "a.png", b"never sent", 4);
    // A round trip: everything before it has been read.
    p.send(&ToMac::Ping { n: 7 }).unwrap();
    p.recv_until(|m| matches!(m, ToPhone::Pong { n: 7 }).then_some(()));
    let incoming = mac.dir.join("media/incoming");
    assert_eq!(std::fs::read_dir(&incoming).unwrap().count(), 1);
    drop(p);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::fs::read_dir(&incoming).unwrap().count() > 0 {
        assert!(std::time::Instant::now() < deadline, "the upload was kept");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// An upload's chunks don't count against the message rate (a video is
/// hundreds of them); chunks nobody awaits do.
#[test]
fn an_uploads_chunks_are_not_a_flood_but_stray_ones_are() {
    let mac = Mac::start(Limits {
        messages_burst: 20,
        messages_per_sec: 1.0,
        ..quick()
    });
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let data: Vec<u8> = (0..100u8).collect();
    upload(&mut p, 1, "a.png", &data, 1);
    p.act(
        1,
        Some(s),
        ActKind::Prompt {
            text: String::new(),
            media: vec![act::MediaRef {
                sha256: sha256(&data),
            }],
        },
    );
    let (ticket, _) = act_event(&mac);
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(1), Ok(()));
    let closed = (0..100).any(|_| {
        p.send(&ToMac::Chunk {
            upload: 9,
            data: vec![1],
        })
        .is_err()
    }) || p.recv_until(|m| matches!(m, ToPhone::Bye { .. }).then_some(true));
    assert!(closed);
}

fn ask(id: &str, project: &str, session: Option<SessionRef>) -> Ask {
    Ask {
        id: id.into(),
        project: project.into(),
        project_name: format!("Project {project}"),
        session,
        title: "Run?".into(),
        text: "An agent wants to run:".into(),
        details: vec![AskDetail {
            label: "Command".into(),
            text: "make test".into(),
        }],
        allow: Some("Run".into()),
        refuse: Some("Cancel".into()),
    }
}

fn answer_ask(project: &str, ask: &str, allow: bool) -> ActKind {
    ActKind::AnswerAsk {
        project: project.into(),
        ask: ask.into(),
        allow,
    }
}

/// The next asks the phone is sent, by id.
fn asks(p: &mut Phone) -> Vec<String> {
    p.recv_until(|m| match m {
        ToPhone::Asks { asks } => Some(asks.iter().map(|a| a.id.clone()).collect()),
        _ => None,
    })
}

#[test]
fn asks_reach_the_devices_of_their_project_and_are_answered_once_shown() {
    let mac = Mac::start(quick());
    // Asked before the phone looks: sent with the list. One whose session
    // is in a project the phone may not see isn't.
    mac.c.set_asks(vec![
        ask("a1", "p", None),
        ask("a2", "other", None),
        ask("a3", "p", Some(session("other", "s"))),
    ]);
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::Only(vec!["p".into()]));
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(asks(&mut p), ["a1"]);
    // Changes are sent as they come; what it may not see changes nothing.
    let held = Ask {
        allow: None,
        refuse: None,
        ..ask("a4", "p", None)
    };
    mac.c.set_asks(vec![ask("a5", "other", None)]);
    assert!(asks(&mut p).is_empty());
    mac.c
        .set_asks(vec![ask("a1", "p", None), ask("a2", "other", None), held]);
    assert_eq!(asks(&mut p), ["a1", "a4"]);

    p.act(1, None, answer_ask("p", "a1", true));
    let (ticket, got) = act_event(&mac);
    assert_eq!(got.kind, answer_ask("p", "a1", true));
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(1), Ok(()));
    for (n, project, id, refusal) in [
        (2, "other", "a2", Refusal::UnknownRequest {}),
        (3, "p", "a2", Refusal::UnknownRequest {}),
        (4, "p", "gone", Refusal::UnknownRequest {}),
        // It has no buttons: only the Mac answers it.
        (5, "p", "a4", Refusal::NotAllowed {}),
    ] {
        p.act(n, None, answer_ask(project, id, true));
        assert_eq!(p.act_result(n), Err(refusal), "{project}/{id}");
    }
    // Written by the background thread: what was answered, with what it
    // was about.
    let end = std::time::Instant::now() + WAIT;
    let log = loop {
        let log = std::fs::read_to_string(mac.c.audit_path()).unwrap_or_default();
        if log.contains("\"done\"") || std::time::Instant::now() > end {
            break log;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(log.contains("\"kind\":\"answer_ask\""), "{log}");
    assert!(log.contains("wants to run: make test"), "{log}");
}

#[test]
fn asks_need_watch_to_see_and_answer_to_answer() {
    let mac = Mac::start(quick());
    mac.c.set_asks(vec![ask("a1", "p", None)]);
    let mut p = pair(
        &mac,
        Scopes {
            answer: false,
            ..Scopes::DEFAULT
        },
        ProjectScope::All,
    );
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(asks(&mut p), ["a1"]);
    p.act(1, None, answer_ask("p", "a1", false));
    assert_eq!(
        p.act_result(1),
        Err(Refusal::Scope {
            needed: Scope::Answer
        })
    );
    // Watching taken away takes the asks with it.
    mac.c.set_scopes(
        p.device_id(),
        Scopes {
            watch: false,
            ..Scopes::DEFAULT
        },
        ProjectScope::All,
    );
    assert!(asks(&mut p).is_empty());
}

fn preview(project: &str, picture: Option<(u64, usize)>) -> Preview {
    Preview {
        project: project.into(),
        project_name: format!("Project {project}"),
        file: "Card.view".into(),
        previews: vec!["Card".into()],
        selected: 0,
        devices: Vec::new(),
        device: None,
        dark: false,
        state: PreviewState::Ready {},
        picture: picture.map(|(id, size)| PreviewPicture {
            id,
            width: 1,
            height: 1,
            size: size as u64,
        }),
    }
}

/// A picture asked for: all its bytes, put together.
fn picture(p: &mut Phone, id: u64) -> Vec<u8> {
    p.send(&ToMac::GetPicture { picture: id }).unwrap();
    let mut all = Vec::new();
    loop {
        let (data, last) = p.recv_until(|m| match m {
            ToPhone::PictureChunk {
                picture,
                data,
                last,
            } if *picture == id => Some((data.clone(), *last)),
            _ => None,
        });
        all.extend(data);
        if last {
            return all;
        }
    }
}

#[test]
fn previews_and_their_pictures_reach_the_devices_of_their_project() {
    let mac = Mac::start(quick());
    let big: Vec<u8> = (0..1_300_000u32).map(|i| (i % 251) as u8).collect();
    mac.c.set_previews(
        vec![
            preview("p", Some((1, big.len()))),
            preview("other", Some((2, 3))),
        ],
        [(1, big.clone().into()), (2, vec![1, 2, 3].into())].into(),
    );
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::Only(vec!["p".into()]));
    p.send(&ToMac::ListSessions {}).unwrap();
    let seen = p.recv_until(|m| match m {
        ToPhone::Previews { previews } => Some(previews.clone()),
        _ => None,
    });
    assert_eq!(seen, vec![preview("p", Some((1, big.len())))]);
    // Three chunks' worth, whole; not one of a project it can't see, nor
    // one that's gone.
    assert!(picture(&mut p, 1) == big);
    assert!(picture(&mut p, 2).is_empty());
    assert!(picture(&mut p, 9).is_empty());
    // Pictures are wanted only while a phone shows a preview.
    let watching = |on: bool| {
        mac.expect("watching", |e| match e {
            Event::WatchingPreviews { on } => Some(*on),
            _ => None,
        }) == on
    };
    p.send(&ToMac::WatchPreviews { on: true }).unwrap();
    assert!(watching(true));

    let change = |project: &str, file: &str| ActKind::ChangePreview {
        project: project.into(),
        file: file.into(),
        change: PreviewChange::Appearance { dark: true },
    };
    p.act(1, None, change("p", "Card.view"));
    let (ticket, _) = act_event(&mac);
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(1), Ok(()));
    for (n, project, file) in [(2, "other", "Card.view"), (3, "p", "Other.view")] {
        p.act(n, None, change(project, file));
        assert_eq!(p.act_result(n), Err(Refusal::UnknownRequest {}));
    }
    // The phone leaves without saying so.
    drop(p);
    assert!(watching(false));
}

/// The models and modes of a session reach the phones that have it open:
/// at once when they change, and first thing when it's opened later.
#[test]
fn a_sessions_choices_reach_the_phones_with_it_open() {
    let mac = Mac::start(quick());
    mac.c
        .set_sessions(vec![summary("p", "s1", "One"), summary("p", "s2", "Two")]);
    let choices = |current: &str| oxide_companion::proto::msg::Choices {
        current: current.into(),
        name: current.into(),
        options: vec![oxide_companion::proto::msg::Choice {
            id: "m1".into(),
            name: "One".into(),
            description: None,
        }],
    };
    let heard = |p: &mut Phone| {
        p.recv_until(|m| match m {
            ToPhone::Choices { session, model, .. } => {
                Some((session.session.clone(), model.clone().unwrap().current))
            }
            _ => None,
        })
    };
    let one = session("p", "s1");
    mac.c.set_choices(one.clone(), Some(choices("m1")), None);
    mac.c
        .set_choices(session("p", "s2"), Some(choices("no")), None);
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    p.send(&ToMac::ListSessions {}).unwrap();
    p.send(&ToMac::Open {
        session: one.clone(),
    })
    .unwrap();
    assert_eq!(heard(&mut p), ("s1".into(), "m1".into()));
    // Another session's, and the same again, aren't sent.
    mac.c
        .set_choices(session("p", "s2"), Some(choices("still no")), None);
    mac.c.set_choices(one.clone(), Some(choices("m1")), None);
    mac.c.set_choices(one, Some(choices("m2")), None);
    assert_eq!(heard(&mut p), ("s1".into(), "m2".into()));
}

/// A session's queue reaches the phones that have it open: as it changes,
/// emptied too, and first thing when it's opened later, if there is any.
#[test]
fn a_sessions_queue_reaches_the_phones_with_it_open() {
    let mac = Mac::start(quick());
    let (one, two) = (session("p", "s1"), session("p", "s2"));
    mac.c
        .set_sessions(vec![summary("p", "s1", "One"), summary("p", "s2", "Two")]);
    let queue = |ids: &[u64]| -> Vec<oxide_companion::proto::msg::QueuedPrompt> {
        ids.iter()
            .map(|&id| oxide_companion::proto::msg::QueuedPrompt {
                id,
                text: format!("prompt {id}"),
                truncated: false,
                attached: 0,
            })
            .collect()
    };
    let heard = |p: &mut Phone| {
        p.recv_until(|m| match m {
            ToPhone::Queue {
                session, prompts, ..
            } => Some((
                session.session.clone(),
                prompts.iter().map(|q| q.id).collect::<Vec<_>>(),
            )),
            _ => None,
        })
    };
    mac.c.set_queue(one.clone(), queue(&[1, 2]), 0);
    mac.c.set_queue(two.clone(), queue(&[9]), 0);
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::All);
    p.send(&ToMac::ListSessions {}).unwrap();
    p.send(&ToMac::Open {
        session: one.clone(),
    })
    .unwrap();
    assert_eq!(heard(&mut p), ("s1".into(), vec![1, 2]));
    // Another session's, and the same again, aren't sent.
    mac.c.set_queue(two, Vec::new(), 0);
    mac.c.set_queue(one.clone(), queue(&[1, 2]), 0);
    mac.c.set_queue(one.clone(), queue(&[2]), 0);
    assert_eq!(heard(&mut p), ("s1".into(), vec![2]));
    mac.c.set_queue(one, Vec::new(), 0);
    assert_eq!(heard(&mut p), ("s1".into(), vec![]));
}

/// The files agents opened reach the devices of their project and their
/// session's, and so does their text; nobody else's, nor with no Watch.
#[test]
fn opened_files_reach_the_devices_of_their_project() {
    use oxide_companion::FileText;
    use oxide_companion::proto::msg::OpenedFile;
    let mac = Mac::start(quick());
    let file = |id, project: &str, of: &str| OpenedFile {
        id,
        project: project.into(),
        project_name: "P".into(),
        session: Some(session(of, "s")),
        path: "a".into(),
        line: None,
    };
    let text = |t: &str| FileText {
        first_line: 1,
        text: Some(t.into()),
        truncated: false,
    };
    mac.c.set_files(
        vec![
            file(1, "p", "p"),
            file(2, "other", "other"),
            file(3, "p", "other"),
        ],
        [(1, text("one")), (2, text("two")), (3, text("three"))].into(),
    );
    let mut p = pair(&mac, Scopes::DEFAULT, ProjectScope::Only(vec!["p".into()]));
    let files = |p: &mut Phone| {
        p.recv_until(|m| match m {
            ToPhone::Files { files } => Some(files.iter().map(|f| f.id).collect::<Vec<_>>()),
            _ => None,
        })
    };
    p.send(&ToMac::ListSessions {}).unwrap();
    assert_eq!(files(&mut p), [1]);
    let mut get = |n: u64| {
        p.send(&ToMac::GetFile { file: n }).unwrap();
        p.recv_until(|m| match m {
            ToPhone::File { file, text, .. } if *file == n => Some(text.clone()),
            _ => None,
        })
    };
    assert_eq!(get(1).as_deref(), Some("one"));
    for n in [2, 3, 9] {
        assert_eq!(get(n), None);
    }
    mac.c.set_files(vec![file(4, "p", "p")], Default::default());
    assert_eq!(files(&mut p), [4]);
}

/// A message's picture is asked of the workbench once however many phones
/// want it, only for what an open transcript lists, and only goes to those
/// that still have the session open.
#[test]
fn a_messages_pictures_are_sent_to_the_phones_that_ask() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let ask = |media| ToMac::GetThumbnail {
        session: session("p", "s"),
        media,
    };
    let thumbnail = |p: &mut Phone| {
        p.recv_until(|m| match m {
            ToPhone::Thumbnail { media, data, .. } => Some((*media, data.len())),
            _ => None,
        })
    };
    let wanted = |m: u64| {
        mac.expect("thumbnail", |e| match e {
            Event::ThumbnailWanted { media, .. } if *media == m => Some(()),
            _ => None,
        })
    };
    let none_wanted = || {
        assert!(!mac.sees(Duration::from_millis(200), |e| matches!(
            e,
            Event::ThumbnailWanted { .. }
        )))
    };
    // Nothing lists it.
    p.send(&ask(7)).unwrap();
    assert_eq!(thumbnail(&mut p), (7, 0));
    let file = |id| EntryMedia {
        id,
        name: "shot.png".into(),
        video: false,
    };
    mac.c.put_entry(
        s.clone(),
        Entry {
            id: 2,
            body: EntryBody::User {
                text: "Look".into(),
                media: vec![file(7), file(8)],
            },
        },
    );
    p.send(&ask(7)).unwrap();
    p.send(&ask(7)).unwrap();
    wanted(7);
    none_wanted();
    mac.c.set_thumbnail(s.clone(), 7, vec![1; MAX_THUMBNAIL]);
    assert_eq!(thumbnail(&mut p), (7, MAX_THUMBNAIL));
    // One too big to send is none.
    p.send(&ask(8)).unwrap();
    wanted(8);
    mac.c
        .set_thumbnail(s.clone(), 8, vec![1; MAX_THUMBNAIL + 1]);
    assert_eq!(thumbnail(&mut p), (8, 0));
    // What the agent showed (D-1797660549) is asked for alike.
    mac.c.put_entry(
        s.clone(),
        Entry {
            id: 3,
            body: EntryBody::Agent {
                markdown: String::new(),
                media: vec![file(9)],
            },
        },
    );
    p.send(&ask(9)).unwrap();
    wanted(9);
    mac.c.set_thumbnail(s.clone(), 9, vec![1; 10]);
    assert_eq!(thumbnail(&mut p), (9, 10));
    // Closed: not its to ask for any more.
    p.send(&ToMac::Close { session: s }).unwrap();
    p.send(&ask(7)).unwrap();
    assert_eq!(thumbnail(&mut p), (7, 0));
    none_wanted();
}

/// A message's video is played from ranges of its file: the workbench is
/// asked for the file once, and only for a video an open transcript lists;
/// the ranges are what the file holds, and none once it's gone or the
/// session is closed.
#[test]
fn a_messages_video_is_read_in_ranges_for_the_phones_that_ask() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, Scopes::DEFAULT);
    let dir = std::env::temp_dir().join(format!("oxide-companion-media-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    std::fs::write(&clip, (0u8..10).collect::<Vec<_>>()).unwrap();
    let ask = |media, offset, len| ToMac::GetMedia {
        session: session("p", "s"),
        media,
        offset,
        len,
    };
    let range = |p: &mut Phone| {
        p.recv_until(|m| match m {
            ToPhone::MediaRange {
                media,
                offset,
                size,
                data,
                ..
            } => Some((*media, *offset, *size, data.clone())),
            _ => None,
        })
    };
    let wanted = |m: u64| {
        mac.expect("media", |e| match e {
            Event::MediaWanted { media, .. } if *media == m => Some(()),
            _ => None,
        })
    };
    let none_wanted = || {
        assert!(!mac.sees(Duration::from_millis(200), |e| matches!(
            e,
            Event::MediaWanted { .. }
        )))
    };
    // Nothing lists it.
    p.send(&ask(7, 0, 4)).unwrap();
    assert_eq!(range(&mut p), (7, 0, 0, vec![]));
    let media = |id, video| EntryMedia {
        id,
        name: if video { "clip.mov" } else { "shot.png" }.into(),
        video,
    };
    mac.c.put_entry(
        s.clone(),
        Entry {
            id: 2,
            body: EntryBody::Agent {
                markdown: String::new(),
                media: vec![media(7, true), media(8, false), media(9, true)],
            },
        },
    );
    // A picture isn't played.
    p.send(&ask(8, 0, 4)).unwrap();
    assert_eq!(range(&mut p), (8, 0, 0, vec![]));
    // Two ranges asked before the file's named: it's asked for once.
    p.send(&ask(7, 0, 4)).unwrap();
    p.send(&ask(7, 4, 4)).unwrap();
    wanted(7);
    none_wanted();
    mac.c.set_media_file(s.clone(), 7, Some(clip.clone()));
    assert_eq!(range(&mut p), (7, 0, 10, vec![0, 1, 2, 3]));
    assert_eq!(range(&mut p), (7, 4, 10, vec![4, 5, 6, 7]));
    // Then read straight away: the end, and past it.
    p.send(&ask(7, 8, MAX_CHUNK as u32)).unwrap();
    assert_eq!(range(&mut p), (7, 8, 10, vec![8, 9]));
    p.send(&ask(7, 20, 4)).unwrap();
    assert_eq!(range(&mut p), (7, 20, 10, vec![]));
    none_wanted();
    // One the workbench has no file for.
    p.send(&ask(9, 0, 4)).unwrap();
    wanted(9);
    mac.c.set_media_file(s.clone(), 9, None);
    assert_eq!(range(&mut p), (9, 0, 0, vec![]));
    // Gone from the disk.
    std::fs::remove_file(&clip).unwrap();
    p.send(&ask(7, 0, 4)).unwrap();
    assert_eq!(range(&mut p), (7, 0, 0, vec![]));
    // Closed: not its to ask for any more.
    p.send(&ToMac::Close { session: s }).unwrap();
    p.send(&ask(7, 0, 4)).unwrap();
    assert_eq!(range(&mut p), (7, 0, 0, vec![]));
    none_wanted();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A phone newer than this OxIDE, on the same protocol: what isn't known
/// is refused or left unanswered, and the connection goes on.
#[test]
fn what_a_newer_phone_sends_doesnt_end_the_connection() {
    let mac = Mac::start(quick());
    let (mut p, s) = watching(&mac, all_scopes());
    let frame = |json: String| [&(json.len() as u32).to_be_bytes()[..], json.as_bytes()].concat();
    p.raw(&frame(r#"{"type":"later","x":{"y":1}}"#.into()))
        .unwrap();
    p.raw(&frame(
        r#"{"type":"act","act":{"act":{"id":7,"nonce":"BgYGBgYGBgYGBgYGBgYGBg","session":{"project":"p","session":"s"},"kind":{"act":"later","x":1}},"signature":"AQID"}}"#
            .into(),
    ))
    .unwrap();
    assert_eq!(p.act_result(7), Err(Refusal::Unsupported {}));
    p.act(8, Some(s), ActKind::Stop {});
    let (ticket, got) = act_event(&mac);
    assert_eq!(got.id, 8, "the unknown act never reached the workbench");
    mac.c.act_done(ticket, Ok(()));
    assert_eq!(p.act_result(8), Ok(()));
}
