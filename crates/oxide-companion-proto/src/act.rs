//! Acts: what the phone asks OxIDE to do, each signed by the phone's act
//! key (an enclave key that signs only after a fresh biometric check)
//! over a nonce the Mac gave for it (ADR 0026, Question 3). The Mac checks
//! the signature as well as the channel, so a hijacked connection or an
//! unlocked phone can't act without the owner.
//!
//! What's signed isn't the JSON (whose bytes can vary) but
//! [`signed_bytes`]: a fixed encoding of the act, bound to this Mac and
//! this device by their fingerprints. The Mac's other checks (the nonce
//! is one it issued and unused, the device's scopes, the request is still
//! open) are `oxide-companion`'s.

use ring::signature::{ECDSA_P256_SHA256_ASN1, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::Error;
use crate::msg::{
    MAX_PROMPT_MEDIA, MAX_TEXT, MAX_TITLE, SessionRef, Validate, check_id, check_len, check_text,
};
use crate::tls::{P256Key, point_of};

/// What a device must be allowed to do an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Watch,
    Answer,
    Prompt,
    Modes,
    /// "Allow Always" answers.
    Always,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Act {
    /// The phone's number for it, echoed in the answer.
    pub id: u64,
    /// From [`crate::ToPhone::Nonce`]; good for one act.
    #[serde(with = "crate::b64::fixed")]
    pub nonce: [u8; 16],
    /// The session it's for; `None` only for [`ActKind::NewSession`],
    /// [`ActKind::AnswerAsk`] and [`ActKind::ChangePreview`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionRef>,
    pub kind: ActKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActKind {
    /// Choose one of a permission card's options. An `AllowAlways` option
    /// also needs [`Scope::Always`]: the Mac knows the option's kind.
    Answer {
        request: String,
        option: String,
    },
    /// Answer a question's form.
    AnswerQuestion {
        request: String,
        answers: Vec<FieldAnswer>,
    },
    /// Decline a question.
    Decline {
        request: String,
    },
    /// A prompt, with the pictures and videos uploaded for it (by hash;
    /// see [`crate::ToMac::Upload`]). The text may be empty when there's
    /// media.
    Prompt {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        media: Vec<MediaRef>,
    },
    /// Stop the running turn.
    Stop {},
    /// Replace the text of a prompt waiting in the session
    /// ([`crate::msg::QueuedPrompt`]). It keeps its place and what's
    /// attached to it.
    EditQueued {
        prompt: u64,
        text: String,
    },
    /// Stop the running turn and send this waiting prompt next.
    SendQueued {
        prompt: u64,
    },
    /// Take a waiting prompt out of the queue, unsent.
    RemoveQueued {
        prompt: u64,
    },
    SetModel {
        value: String,
    },
    /// Switch mode. The Mac refuses modes that skip permissions, whatever
    /// the scopes.
    SetMode {
        mode: String,
    },
    /// A new session in a project the device may see, with an agent by id.
    /// `worktree`: in a git worktree of its own, made for it, rather than
    /// the project's folder (only where
    /// [`crate::msg::ProjectSummary::worktrees`] says it can be). The Mac
    /// refuses the act if it can't make one: a session asked to stay out
    /// of the user's checkout never starts in it.
    NewSession {
        project: String,
        agent: String,
        worktree: bool,
    },
    /// Allow or refuse what OxIDE asks before doing something for an agent
    /// ([`crate::msg::Ask`]), in its project.
    AnswerAsk {
        project: String,
        ask: String,
        allow: bool,
    },
    /// Change what a project's Preview window shows, while it's `file`.
    ChangePreview {
        project: String,
        file: String,
        change: PreviewChange,
    },
    /// A kind this side doesn't know, from a newer app: refused
    /// ([`crate::msg::Refusal::Unsupported`]) before anything else is
    /// checked. Never signed, and never passes [`verify`].
    ///
    /// Everything else in an act is strict: a field ignored here would be
    /// one the owner signed and the Mac dropped. What an act does changes
    /// with a new kind, not a new field.
    #[serde(other)]
    Unknown,
}

/// As the Preview window's own controls do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case", deny_unknown_fields)]
pub enum PreviewChange {
    /// Another of the file's previews, by its place in the list.
    Select {
        preview: u32,
    },
    Device {
        device: String,
    },
    Appearance {
        dark: bool,
    },
    /// Built again from scratch.
    Refresh {},
}

/// A picture or video uploaded on this connection, by its contents'
/// SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaRef {
    #[serde(with = "crate::b64::fixed")]
    pub sha256: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldAnswer {
    pub field: String,
    pub values: Vec<String>,
}

impl ActKind {
    /// The scope it needs at least (the Mac may need more: see
    /// [`ActKind::Answer`]).
    pub fn scope(&self) -> Scope {
        match self {
            ActKind::Answer { .. }
            | ActKind::AnswerQuestion { .. }
            | ActKind::Decline { .. }
            | ActKind::AnswerAsk { .. } => Scope::Answer,
            ActKind::ChangePreview { .. }
            | ActKind::Prompt { .. }
            | ActKind::Stop {}
            | ActKind::EditQueued { .. }
            | ActKind::SendQueued { .. }
            | ActKind::RemoveQueued { .. }
            | ActKind::SetModel { .. }
            | ActKind::NewSession { .. } => Scope::Prompt,
            // Refused before its scope matters; the least given if not.
            ActKind::SetMode { .. } | ActKind::Unknown => Scope::Modes,
        }
    }
}

/// An act and its signature (ECDSA P-256 with SHA-256, DER) over
/// [`signed_bytes`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedAct {
    pub act: Act,
    #[serde(with = "crate::b64::var")]
    pub signature: Vec<u8>,
}

impl Validate for Act {
    fn validate(&self) -> Result<(), Error> {
        match (&self.kind, &self.session) {
            (ActKind::Unknown, None) => {}
            (
                ActKind::NewSession { .. }
                | ActKind::AnswerAsk { .. }
                | ActKind::ChangePreview { .. },
                None,
            ) => {}
            (ActKind::NewSession { .. }, Some(_)) => {
                return Err(Error::Invalid("a new session names no session".into()));
            }
            (ActKind::AnswerAsk { .. } | ActKind::ChangePreview { .. }, Some(_)) => {
                return Err(Error::Invalid("this act names no session".into()));
            }
            (_, None) => return Err(Error::Invalid("an act needs its session".into())),
            (_, Some(s)) => s.validate()?,
        }
        match &self.kind {
            ActKind::Answer { request, option } => {
                check_id(request, "request id")?;
                check_id(option, "option id")
            }
            ActKind::AnswerQuestion { request, answers } => {
                check_id(request, "request id")?;
                check_len(answers, "answers")?;
                for a in answers {
                    check_id(&a.field, "field id")?;
                    check_len(&a.values, "values")?;
                    for v in &a.values {
                        check_text(v, MAX_TEXT, "answer")?;
                    }
                }
                Ok(())
            }
            ActKind::Decline { request } => check_id(request, "request id"),
            ActKind::Prompt { text, media } => {
                if text.trim().is_empty() && media.is_empty() {
                    return Err(Error::Invalid("an empty prompt".into()));
                }
                if media.len() > MAX_PROMPT_MEDIA {
                    return Err(Error::Invalid("too many pictures and videos".into()));
                }
                for (k, m) in media.iter().enumerate() {
                    if media[..k].contains(m) {
                        return Err(Error::Invalid("the same picture twice".into()));
                    }
                }
                check_text(text, MAX_TEXT, "prompt")
            }
            ActKind::Stop {}
            | ActKind::SendQueued { .. }
            | ActKind::RemoveQueued { .. }
            | ActKind::Unknown => Ok(()),
            ActKind::EditQueued { text, .. } => {
                if text.trim().is_empty() {
                    return Err(Error::Invalid("an empty prompt".into()));
                }
                check_text(text, MAX_TEXT, "prompt")
            }
            ActKind::SetModel { value } => check_id(value, "model"),
            ActKind::SetMode { mode } => check_id(mode, "mode"),
            ActKind::NewSession { project, agent, .. } => {
                check_id(project, "project id")?;
                check_id(agent, "agent id")
            }
            ActKind::AnswerAsk { project, ask, .. } => {
                check_id(project, "project id")?;
                check_id(ask, "ask id")
            }
            ActKind::ChangePreview {
                project,
                file,
                change,
            } => {
                check_id(project, "project id")?;
                check_text(file, MAX_TITLE, "preview's file")?;
                match change {
                    PreviewChange::Device { device } => check_id(device, "device id"),
                    _ => Ok(()),
                }
            }
        }
    }
}

/// Separates act signatures from any other use of the key.
pub const DOMAIN: &[u8] = b"oxide-companion act v1\0";

/// The bytes an act's signature covers: [`DOMAIN`], the Mac's and the
/// device's channel key fingerprints, then every field of the act in a
/// fixed order, each string and list length-prefixed (so no two acts
/// share an encoding).
pub fn signed_bytes(act: &Act, mac: &[u8; 32], device: &[u8; 32]) -> Vec<u8> {
    let mut w = Writer(Vec::with_capacity(256));
    w.raw(DOMAIN);
    w.raw(mac);
    w.raw(device);
    w.raw(&act.nonce);
    w.u64(act.id);
    match &act.session {
        None => w.tag(0),
        Some(s) => {
            w.tag(1);
            w.str(&s.project);
            w.str(&s.session);
        }
    }
    match &act.kind {
        ActKind::Answer { request, option } => {
            w.tag(1);
            w.str(request);
            w.str(option);
        }
        ActKind::AnswerQuestion { request, answers } => {
            w.tag(2);
            w.str(request);
            w.u64(answers.len() as u64);
            for a in answers {
                w.str(&a.field);
                w.u64(a.values.len() as u64);
                for v in &a.values {
                    w.str(v);
                }
            }
        }
        ActKind::Decline { request } => {
            w.tag(3);
            w.str(request);
        }
        ActKind::Prompt { text, media } => {
            w.tag(4);
            w.str(text);
            w.u64(media.len() as u64);
            for m in media {
                w.raw(&m.sha256);
            }
        }
        ActKind::Stop {} => w.tag(5),
        ActKind::SetModel { value } => {
            w.tag(6);
            w.str(value);
        }
        ActKind::SetMode { mode } => {
            w.tag(7);
            w.str(mode);
        }
        ActKind::NewSession {
            project,
            agent,
            worktree,
        } => {
            w.tag(8);
            w.str(project);
            w.str(agent);
            w.tag(u8::from(*worktree));
        }
        ActKind::AnswerAsk {
            project,
            ask,
            allow,
        } => {
            w.tag(9);
            w.str(project);
            w.str(ask);
            w.tag(u8::from(*allow));
        }
        ActKind::ChangePreview {
            project,
            file,
            change,
        } => {
            w.tag(10);
            w.str(project);
            w.str(file);
            match change {
                PreviewChange::Select { preview } => {
                    w.tag(1);
                    w.str(&preview.to_string());
                }
                PreviewChange::Device { device } => {
                    w.tag(2);
                    w.str(device);
                }
                PreviewChange::Appearance { dark } => {
                    w.tag(3);
                    w.tag(u8::from(*dark));
                }
                PreviewChange::Refresh {} => w.tag(4),
            }
        }
        ActKind::EditQueued { prompt, text } => {
            w.tag(11);
            w.u64(*prompt);
            w.str(text);
        }
        ActKind::SendQueued { prompt } => {
            w.tag(12);
            w.u64(*prompt);
        }
        ActKind::RemoveQueued { prompt } => {
            w.tag(13);
            w.u64(*prompt);
        }
        // Never signed or verified.
        ActKind::Unknown => w.tag(0),
    }
    w.0
}

struct Writer(Vec<u8>);

impl Writer {
    fn raw(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b);
    }
    fn tag(&mut self, t: u8) {
        self.0.push(t);
    }
    fn u64(&mut self, n: u64) {
        self.0.extend_from_slice(&n.to_be_bytes());
    }
    fn str(&mut self, s: &str) {
        self.u64(s.len() as u64);
        self.raw(s.as_bytes());
    }
}

fn known(act: &Act) -> Result<(), Error> {
    match act.kind {
        ActKind::Unknown => Err(Error::Invalid("an act of an unknown kind".into())),
        _ => Ok(()),
    }
}

/// Signs an act with the device's act key (on the phone, the enclave asks
/// for Face ID here).
pub fn sign(
    key: &dyn P256Key,
    act: Act,
    mac: &[u8; 32],
    device: &[u8; 32],
) -> Result<SignedAct, String> {
    act.validate().map_err(|e| e.to_string())?;
    known(&act).map_err(|e| e.to_string())?;
    let signature = key.sign(&signed_bytes(&act, mac, device))?;
    Ok(SignedAct { act, signature })
}

/// The Mac's check: the act is valid and signed by `act_key` (the device's
/// act key from pairing, a `SubjectPublicKeyInfo`) for this Mac and this
/// device.
pub fn verify(
    act_key: &[u8],
    mac: &[u8; 32],
    device: &[u8; 32],
    signed: &SignedAct,
) -> Result<(), Error> {
    signed.act.validate()?;
    known(&signed.act)?;
    let point = point_of(act_key)?;
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point)
        .verify(&signed_bytes(&signed.act, mac, device), &signed.signature)
        .map_err(|_| Error::BadSignature)
}
