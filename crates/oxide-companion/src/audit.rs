//! The audit log (ADR 0026): every act from a phone (who, when, what,
//! which session, allowed or refused), pairings and revocations, a JSON
//! line each in `companion-audit.jsonl`, owner-only, rotated at
//! [`MAX_LOG`] to `companion-audit.1.jsonl`.
//!
//! What a prompt or an answer says isn't logged, only its size: the
//! transcript has it, and the log shouldn't be a second copy of what the
//! user typed.

use std::io::Write;
use std::path::{Path, PathBuf};

use oxide_companion_proto::act::{Act, ActKind, PreviewChange};
use oxide_companion_proto::msg::{Ask, Refusal, SessionRef};
use serde::Serialize;

use crate::platform;
use crate::store::DeviceId;

pub const AUDIT_FILE: &str = "companion-audit.jsonl";
pub const AUDIT_ROTATED: &str = "companion-audit.1.jsonl";
/// The log's size at most before it's rotated.
pub const MAX_LOG: u64 = 1 << 20;

/// An ask's description at most, in characters.
const MAX_ABOUT: usize = 400;

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Record {
    /// Seconds since the epoch.
    pub time: u64,
    pub event: &'static str,
    pub device: String,
    pub device_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub act: Option<ActSummary>,
    /// What an answered ask was about: who wanted what, and the first of
    /// what would be done, cut to [`MAX_ABOUT`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// `allowed` (handed to the session), `done`, `refused`, or what
    /// happened (`paired`, `revoked`, …).
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Record {
    pub(crate) fn new(event: &'static str, device: &DeviceId, name: &str, outcome: &str) -> Self {
        Self {
            time: crate::now(),
            event,
            device: device.to_string(),
            device_name: name.to_string(),
            session: None,
            act: None,
            about: None,
            outcome: outcome.to_string(),
            reason: None,
        }
    }

    pub(crate) fn act(device: &DeviceId, name: &str, act: &Act, outcome: &str) -> Self {
        Self {
            session: act.session.clone(),
            act: Some(ActSummary::of(act)),
            ..Self::new("act", device, name, outcome)
        }
    }

    /// An answer to `ask`: what it was about, and its session.
    pub(crate) fn about(mut self, ask: Option<&Ask>) -> Self {
        if let Some(a) = ask {
            let mut text = a.text.clone();
            if let Some(d) = a.details.first() {
                text.push(' ');
                text.push_str(&d.text);
            }
            self.about = Some(text.chars().take(MAX_ABOUT).collect());
            self.session = a.session.clone();
        }
        self
    }

    pub(crate) fn refused(mut self, reason: &Refusal) -> Self {
        self.outcome = "refused".into();
        self.reason = Some(refusal_text(reason));
        self
    }
}

pub(crate) fn refusal_text(r: &Refusal) -> String {
    match r {
        Refusal::Scope { needed } => format!("needs the {needed:?} scope").to_lowercase(),
        Refusal::NotAllowed {} => "never from a phone".into(),
        Refusal::BadSignature {} => "bad signature".into(),
        Refusal::StaleNonce {} => "stale nonce".into(),
        Refusal::UnknownSession {} => "unknown session".into(),
        Refusal::UnknownRequest {} => "unknown request".into(),
        Refusal::RateLimited {} => "rate limited".into(),
        Refusal::Unsupported {} => "not known to this version".into(),
        Refusal::Failed { message } => format!("failed: {message}"),
    }
}

/// What an act did, without what the user wrote.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ActSummary {
    pub id: u64,
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// The option chosen, the model or the mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A prompt's or answers' size in bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<usize>,
    /// The pictures and videos a prompt carried.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<usize>,
    /// A new session's: asked for in a worktree of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<bool>,
}

impl ActSummary {
    pub(crate) fn of(act: &Act) -> Self {
        let mut s = Self {
            id: act.id,
            kind: "",
            request: None,
            value: None,
            bytes: None,
            media: None,
            worktree: None,
        };
        match &act.kind {
            ActKind::Answer { request, option } => {
                s.kind = "answer";
                s.request = Some(request.clone());
                s.value = Some(option.clone());
            }
            ActKind::AnswerQuestion { request, answers } => {
                s.kind = "answer_question";
                s.request = Some(request.clone());
                s.bytes = Some(
                    answers
                        .iter()
                        .flat_map(|a| &a.values)
                        .map(String::len)
                        .sum(),
                );
            }
            ActKind::Decline { request } => {
                s.kind = "decline";
                s.request = Some(request.clone());
            }
            ActKind::Prompt { text, media } => {
                s.kind = "prompt";
                s.bytes = Some(text.len());
                if !media.is_empty() {
                    s.media = Some(media.len());
                }
            }
            ActKind::Stop {} => s.kind = "stop",
            ActKind::Unknown => s.kind = "unknown",
            ActKind::EditQueued { prompt, text } => {
                s.kind = "edit_queued";
                s.request = Some(prompt.to_string());
                s.bytes = Some(text.len());
            }
            ActKind::SendQueued { prompt } => {
                s.kind = "send_queued";
                s.request = Some(prompt.to_string());
            }
            ActKind::RemoveQueued { prompt } => {
                s.kind = "remove_queued";
                s.request = Some(prompt.to_string());
            }
            ActKind::SetModel { value } => {
                s.kind = "set_model";
                s.value = Some(value.clone());
            }
            ActKind::SetMode { mode } => {
                s.kind = "set_mode";
                s.value = Some(mode.clone());
            }
            ActKind::NewSession {
                project,
                agent,
                worktree,
            } => {
                s.kind = "new_session";
                s.request = Some(project.clone());
                s.value = Some(agent.clone());
                s.worktree = Some(*worktree);
            }
            ActKind::AnswerAsk { ask, allow, .. } => {
                s.kind = "answer_ask";
                s.request = Some(ask.clone());
                s.value = Some(if *allow { "allow" } else { "refuse" }.into());
            }
            ActKind::ChangePreview { file, change, .. } => {
                s.kind = "change_preview";
                s.request = Some(file.clone());
                s.value = Some(match change {
                    PreviewChange::Select { preview } => format!("preview {preview}"),
                    PreviewChange::Device { device } => device.clone(),
                    PreviewChange::Appearance { dark } => {
                        if *dark { "dark" } else { "light" }.into()
                    }
                    PreviewChange::Refresh {} => "refresh".into(),
                });
            }
        }
        s
    }
}

pub(crate) struct Audit {
    path: PathBuf,
    rotated: PathBuf,
}

impl Audit {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(AUDIT_FILE),
            rotated: dir.join(AUDIT_ROTATED),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Appends a record, rotating first if the log is full. Called only
    /// from the companion's background thread, one at a time.
    pub(crate) fn write(&self, record: &Record) -> Result<(), String> {
        let mut line = serde_json::to_vec(record).map_err(|e| e.to_string())?;
        line.push(b'\n');
        let size = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        if size + line.len() as u64 > MAX_LOG {
            std::fs::rename(&self.path, &self.rotated).map_err(|e| e.to_string())?;
        }
        let mut f = platform::private_file(&self.path, true).map_err(|e| e.to_string())?;
        f.write_all(&line).map_err(|e| e.to_string())
    }
}
