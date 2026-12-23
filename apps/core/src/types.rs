//! The protocol's types as Swift sees them: UniFFI records and enums,
//! each converted by hand to and from `oxide-companion-proto`'s, so the
//! protocol crate needn't know about bindings. What arrives has been
//! decoded and checked by the protocol crate (`decode`, `Validate`)
//! before it's converted; what's sent is checked again when encoded.
//!
//! Every text here is untrusted (ADR 0026, T7): the app draws it without
//! loading anything it names.

use oxide_companion_proto::act as pa;
use oxide_companion_proto::msg as pm;

/// What a device may do, as the Mac chose at pairing (ADR 0026,
/// Question 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Scopes {
    pub watch: bool,
    pub answer: bool,
    pub prompt: bool,
    pub modes: bool,
    pub always: bool,
}

impl From<pm::Scopes> for Scopes {
    fn from(s: pm::Scopes) -> Self {
        Self {
            watch: s.watch,
            answer: s.answer,
            prompt: s.prompt,
            modes: s.modes,
            always: s.always,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct SessionRef {
    pub project: String,
    pub session: String,
}

impl From<pm::SessionRef> for SessionRef {
    fn from(s: pm::SessionRef) -> Self {
        Self {
            project: s.project,
            session: s.session,
        }
    }
}

impl From<SessionRef> for pm::SessionRef {
    fn from(s: SessionRef) -> Self {
        Self {
            project: s.project,
            session: s.session,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SessionState {
    Idle,
    Working,
    Waiting,
    Failed,
}

/// An open project on the Mac, and the agents a new session there may
/// use (none: none can start).
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    pub agents: Vec<AgentChoice>,
    /// Whether a new session may work in a git worktree of its own.
    pub worktrees: bool,
}

/// An agent, by the id a new session names it with.
#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct AgentChoice {
    pub id: String,
    pub name: String,
}

impl From<pm::ProjectSummary> for ProjectSummary {
    fn from(p: pm::ProjectSummary) -> Self {
        Self {
            id: p.id,
            name: p.name,
            agents: p
                .agents
                .into_iter()
                .map(|a| AgentChoice {
                    id: a.id,
                    name: a.name,
                })
                .collect(),
            worktrees: p.worktrees,
        }
    }
}

/// What OxIDE asks before it does something for an agent or an MCP client
/// (or while it can't yet), answered with [`ActKind::AnswerAsk`].
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Ask {
    pub id: String,
    pub project: String,
    pub project_name: String,
    /// The session whose agent asked, when it's known.
    pub session: Option<SessionRef>,
    pub title: String,
    /// Who wants what.
    pub text: String,
    /// What would be done, whole.
    pub details: Vec<AskDetail>,
    /// The buttons; none: it's answered on the Mac.
    pub allow: Option<String>,
    pub refuse: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct AskDetail {
    pub label: String,
    pub text: String,
}

impl From<pm::Ask> for Ask {
    fn from(a: pm::Ask) -> Self {
        Self {
            id: a.id,
            project: a.project,
            project_name: a.project_name,
            session: a.session.map(Into::into),
            title: a.title,
            text: a.text,
            details: a
                .details
                .into_iter()
                .map(|d| AskDetail {
                    label: d.label,
                    text: d.text,
                })
                .collect(),
            allow: a.allow,
            refuse: a.refuse,
        }
    }
}

/// A file an agent opened on the Mac; its text with `Connection::get_file`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OpenedFile {
    pub id: u64,
    pub project: String,
    pub project_name: String,
    /// The session whose agent opened it, when it's known.
    pub session: Option<SessionRef>,
    pub path: String,
    /// The line it was opened at, from 1.
    pub line: Option<u32>,
}

/// An opened file's text, as it was then.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FileText {
    /// The number of the text's first line, from 1.
    pub first_line: u32,
    /// None: it isn't text, or it's no longer listed.
    pub text: Option<String>,
    /// There's more of the file than this.
    pub truncated: bool,
}

impl From<pm::OpenedFile> for OpenedFile {
    fn from(f: pm::OpenedFile) -> Self {
        Self {
            id: f.id,
            project: f.project,
            project_name: f.project_name,
            session: f.session.map(Into::into),
            path: f.path,
            line: f.line,
        }
    }
}

/// A session's model or mode, and what it may be switched to.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Choices {
    /// The one in use: not always among the options.
    pub current: String,
    pub name: String,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

impl From<pm::Choices> for Choices {
    fn from(c: pm::Choices) -> Self {
        Self {
            current: c.current,
            name: c.name,
            options: c
                .options
                .into_iter()
                .map(|o| Choice {
                    id: o.id,
                    name: o.name,
                    description: o.description,
                })
                .collect(),
        }
    }
}

/// A prompt waiting in a session for its agent to be done. Edited, it has
/// another id.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct QueuedPrompt {
    pub id: u64,
    pub text: String,
    /// There's more of it than this: it can't be edited here.
    pub truncated: bool,
    /// How many files, pictures and other things are attached to it.
    pub attached: u32,
}

impl From<pm::QueuedPrompt> for QueuedPrompt {
    fn from(p: pm::QueuedPrompt) -> Self {
        Self {
            id: p.id,
            text: p.text,
            truncated: p.truncated,
            attached: p.attached,
        }
    }
}

/// What a project's Preview window on the Mac shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Preview {
    pub project: String,
    pub project_name: String,
    pub file: String,
    pub previews: Vec<String>,
    pub selected: u32,
    /// None: it shows in one place only.
    pub devices: Vec<PreviewDevice>,
    pub device: Option<String>,
    pub dark: bool,
    pub state: PreviewState,
    /// The last picture of it, to ask for with `Connection::get_picture`.
    pub picture: Option<PreviewPicture>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PreviewDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PreviewState {
    Idle,
    Working { step: String },
    Ready,
    Failed { message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PreviewPicture {
    pub id: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PreviewChange {
    Select { preview: u32 },
    Device { device: String },
    Appearance { dark: bool },
    Refresh,
}

impl From<pm::Preview> for Preview {
    fn from(p: pm::Preview) -> Self {
        Self {
            project: p.project,
            project_name: p.project_name,
            file: p.file,
            previews: p.previews,
            selected: p.selected,
            devices: p
                .devices
                .into_iter()
                .map(|d| PreviewDevice {
                    id: d.id,
                    name: d.name,
                })
                .collect(),
            device: p.device,
            dark: p.dark,
            state: match p.state {
                pm::PreviewState::Idle {} => PreviewState::Idle,
                pm::PreviewState::Working { step } => PreviewState::Working { step },
                pm::PreviewState::Ready {} => PreviewState::Ready,
                pm::PreviewState::Failed { message } => PreviewState::Failed { message },
            },
            picture: p.picture.map(|p| PreviewPicture {
                id: p.id,
                width: p.width,
                height: p.height,
            }),
        }
    }
}

impl From<PreviewChange> for pa::PreviewChange {
    fn from(c: PreviewChange) -> Self {
        match c {
            PreviewChange::Select { preview } => pa::PreviewChange::Select { preview },
            PreviewChange::Device { device } => pa::PreviewChange::Device { device },
            PreviewChange::Appearance { dark } => pa::PreviewChange::Appearance { dark },
            PreviewChange::Refresh => pa::PreviewChange::Refresh {},
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SessionSummary {
    pub id: SessionRef,
    pub project_name: String,
    pub agent: String,
    pub title: String,
    pub state: SessionState,
    pub waiting: u32,
    /// Seconds since the Unix epoch.
    pub updated: u64,
}

impl From<pm::SessionSummary> for SessionSummary {
    fn from(s: pm::SessionSummary) -> Self {
        Self {
            id: s.id.into(),
            project_name: s.project_name,
            agent: s.agent,
            title: s.title,
            state: match s.state {
                pm::SessionState::Idle => SessionState::Idle,
                pm::SessionState::Working => SessionState::Working,
                pm::SessionState::Waiting => SessionState::Waiting,
                pm::SessionState::Failed => SessionState::Failed,
            },
            waiting: s.waiting,
            updated: s.updated,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Entry {
    pub id: u64,
    pub body: EntryBody,
}

/// A picture or video in a message: a file on the Mac, shown by asking for
/// it (`Connection::get_thumbnail`). Its id stays the same.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EntryMedia {
    pub id: u64,
    pub name: String,
    pub video: bool,
}

impl From<pm::EntryMedia> for EntryMedia {
    fn from(m: pm::EntryMedia) -> Self {
        Self {
            id: m.id,
            name: m.name,
            video: m.video,
        }
    }
}

impl From<EntryMedia> for pm::EntryMedia {
    fn from(m: EntryMedia) -> Self {
        Self {
            id: m.id,
            name: m.name,
            video: m.video,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EntryBody {
    User {
        text: String,
        media: Vec<EntryMedia>,
        /// The names of its other attachments (files, selections, commits).
        files: Vec<String>,
    },
    Agent {
        markdown: String,
        /// Pictures and videos the agent showed (D-1797660549).
        media: Vec<EntryMedia>,
    },
    Thought {
        text: String,
    },
    Tool {
        title: String,
        tool: ToolKind,
        status: ToolStatus,
        detail: Option<String>,
    },
    Diff {
        path: String,
        patch: String,
        truncated: bool,
    },
    Permission {
        request: String,
        title: String,
        options: Vec<PermissionChoice>,
        answered: Option<String>,
    },
    Question {
        request: String,
        title: String,
        fields: Vec<Field>,
        /// What was answered (or "Skipped"), once it was.
        answered: Option<String>,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    Usage {
        used: u64,
        size: u64,
    },
    Notice {
        text: String,
    },
}

/// What a tool call does: its icon, and how a folded run counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ToolKind {
    Read,
    Edit,
    Search,
    Execute,
    Fetch,
    Think,
    Subagent,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ToolStatus {
    Pending,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PermissionChoice {
    pub id: String,
    pub name: String,
    pub kind: ChoiceKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ChoiceKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Field {
    pub id: String,
    /// The question.
    pub label: String,
    /// A word or two naming it, if the agent gave one.
    pub header: Option<String>,
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FieldKind {
    Text {
        multiline: bool,
        /// Only a number answers it.
        number: bool,
    },
    Choice {
        options: Vec<ChoiceOption>,
        multiple: bool,
        /// An answer of the user's own is taken too, sent as a value
        /// that's none of the options' labels.
        other: bool,
    },
}

/// One of a choice's options, answered by its label.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChoiceOption {
    pub label: String,
    pub description: Option<String>,
    pub recommended: bool,
}

impl From<pm::FieldKind> for FieldKind {
    fn from(k: pm::FieldKind) -> Self {
        match k {
            pm::FieldKind::Text { multiline, number } => FieldKind::Text { multiline, number },
            pm::FieldKind::Choice {
                options,
                multiple,
                other,
            } => FieldKind::Choice {
                options: options
                    .into_iter()
                    .map(|o| ChoiceOption {
                        label: o.label,
                        description: o.description,
                        recommended: o.recommended,
                    })
                    .collect(),
                multiple,
                other,
            },
        }
    }
}

impl From<FieldKind> for pm::FieldKind {
    fn from(k: FieldKind) -> Self {
        match k {
            FieldKind::Text { multiline, number } => pm::FieldKind::Text { multiline, number },
            FieldKind::Choice {
                options,
                multiple,
                other,
            } => pm::FieldKind::Choice {
                options: options
                    .into_iter()
                    .map(|o| pm::ChoiceOption {
                        label: o.label,
                        description: o.description,
                        recommended: o.recommended,
                    })
                    .collect(),
                multiple,
                other,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlanStep {
    pub text: String,
    pub status: StepStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StepStatus {
    Pending,
    InProgress,
    Done,
}

impl From<pm::Entry> for Entry {
    fn from(e: pm::Entry) -> Self {
        use pm::EntryBody as B;
        let body = match e.body {
            B::User { text, media } => {
                let (text, files) = pm::split_attached(&text);
                EntryBody::User {
                    text: text.to_string(),
                    media: media.into_iter().map(EntryMedia::from).collect(),
                    files,
                }
            }
            B::Agent { markdown, media } => EntryBody::Agent {
                markdown,
                media: media.into_iter().map(EntryMedia::from).collect(),
            },
            B::Thought { text } => EntryBody::Thought { text },
            B::Tool {
                title,
                tool,
                status,
                detail,
            } => EntryBody::Tool {
                title,
                tool: match tool {
                    pm::ToolKind::Read => ToolKind::Read,
                    pm::ToolKind::Edit => ToolKind::Edit,
                    pm::ToolKind::Search => ToolKind::Search,
                    pm::ToolKind::Execute => ToolKind::Execute,
                    pm::ToolKind::Fetch => ToolKind::Fetch,
                    pm::ToolKind::Think => ToolKind::Think,
                    pm::ToolKind::Subagent => ToolKind::Subagent,
                    pm::ToolKind::Other => ToolKind::Other,
                },
                status: match status {
                    pm::ToolStatus::Pending => ToolStatus::Pending,
                    pm::ToolStatus::Running => ToolStatus::Running,
                    pm::ToolStatus::Done => ToolStatus::Done,
                    pm::ToolStatus::Failed => ToolStatus::Failed,
                },
                detail,
            },
            B::Diff {
                path,
                patch,
                truncated,
            } => EntryBody::Diff {
                path,
                patch,
                truncated,
            },
            B::Permission {
                request,
                title,
                options,
                answered,
            } => EntryBody::Permission {
                request,
                title,
                options: options
                    .into_iter()
                    .map(|o| PermissionChoice {
                        id: o.id,
                        name: o.name,
                        kind: match o.kind {
                            pm::ChoiceKind::AllowOnce => ChoiceKind::AllowOnce,
                            pm::ChoiceKind::AllowAlways => ChoiceKind::AllowAlways,
                            pm::ChoiceKind::RejectOnce => ChoiceKind::RejectOnce,
                            pm::ChoiceKind::RejectAlways => ChoiceKind::RejectAlways,
                        },
                    })
                    .collect(),
                answered,
            },
            B::Question {
                request,
                title,
                fields,
                answered,
            } => EntryBody::Question {
                request,
                title,
                fields: fields
                    .into_iter()
                    .map(|f| Field {
                        id: f.id,
                        label: f.label,
                        header: f.header,
                        kind: f.kind.into(),
                    })
                    .collect(),
                answered,
            },
            B::Plan { steps } => EntryBody::Plan {
                steps: steps
                    .into_iter()
                    .map(|s| PlanStep {
                        text: s.text,
                        status: match s.status {
                            pm::StepStatus::Pending => StepStatus::Pending,
                            pm::StepStatus::InProgress => StepStatus::InProgress,
                            pm::StepStatus::Done => StepStatus::Done,
                        },
                    })
                    .collect(),
            },
            B::Usage { used, size } => EntryBody::Usage { used, size },
            B::Notice { text } => EntryBody::Notice { text },
            B::Unknown => EntryBody::Notice {
                text: "Update this app to see what's here.".into(),
            },
        };
        Self { id: e.id, body }
    }
}

/// Back to the protocol's, for the cache (`encode_transcript`), whose
/// file is read through the protocol's checks again.
impl From<Entry> for pm::Entry {
    fn from(e: Entry) -> Self {
        use pm::EntryBody as B;
        let body = match e.body {
            EntryBody::User { text, media, files } => B::User {
                text: pm::with_attached(&text, &files),
                media: media.into_iter().map(pm::EntryMedia::from).collect(),
            },
            EntryBody::Agent { markdown, media } => B::Agent {
                markdown,
                media: media.into_iter().map(pm::EntryMedia::from).collect(),
            },
            EntryBody::Thought { text } => B::Thought { text },
            EntryBody::Tool {
                title,
                tool,
                status,
                detail,
            } => B::Tool {
                title,
                tool: match tool {
                    ToolKind::Read => pm::ToolKind::Read,
                    ToolKind::Edit => pm::ToolKind::Edit,
                    ToolKind::Search => pm::ToolKind::Search,
                    ToolKind::Execute => pm::ToolKind::Execute,
                    ToolKind::Fetch => pm::ToolKind::Fetch,
                    ToolKind::Think => pm::ToolKind::Think,
                    ToolKind::Subagent => pm::ToolKind::Subagent,
                    ToolKind::Other => pm::ToolKind::Other,
                },
                status: match status {
                    ToolStatus::Pending => pm::ToolStatus::Pending,
                    ToolStatus::Running => pm::ToolStatus::Running,
                    ToolStatus::Done => pm::ToolStatus::Done,
                    ToolStatus::Failed => pm::ToolStatus::Failed,
                },
                detail,
            },
            EntryBody::Diff {
                path,
                patch,
                truncated,
            } => B::Diff {
                path,
                patch,
                truncated,
            },
            EntryBody::Permission {
                request,
                title,
                options,
                answered,
            } => B::Permission {
                request,
                title,
                options: options
                    .into_iter()
                    .map(|o| pm::PermissionChoice {
                        id: o.id,
                        name: o.name,
                        kind: match o.kind {
                            ChoiceKind::AllowOnce => pm::ChoiceKind::AllowOnce,
                            ChoiceKind::AllowAlways => pm::ChoiceKind::AllowAlways,
                            ChoiceKind::RejectOnce => pm::ChoiceKind::RejectOnce,
                            ChoiceKind::RejectAlways => pm::ChoiceKind::RejectAlways,
                        },
                    })
                    .collect(),
                answered,
            },
            EntryBody::Question {
                request,
                title,
                fields,
                answered,
            } => B::Question {
                request,
                title,
                fields: fields
                    .into_iter()
                    .map(|f| pm::Field {
                        id: f.id,
                        label: f.label,
                        header: f.header,
                        kind: f.kind.into(),
                    })
                    .collect(),
                answered,
            },
            EntryBody::Plan { steps } => B::Plan {
                steps: steps
                    .into_iter()
                    .map(|s| pm::PlanStep {
                        text: s.text,
                        status: match s.status {
                            StepStatus::Pending => pm::StepStatus::Pending,
                            StepStatus::InProgress => pm::StepStatus::InProgress,
                            StepStatus::Done => pm::StepStatus::Done,
                        },
                    })
                    .collect(),
            },
            EntryBody::Usage { used, size } => B::Usage { used, size },
            EntryBody::Notice { text } => B::Notice { text },
        };
        Self { id: e.id, body }
    }
}

/// What the phone asks the Mac to do. Each is signed with the act key,
/// which asks for the owner's biometrics (ADR 0026, "User presence").
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ActKind {
    /// A permission card's option.
    Answer {
        request: String,
        option: String,
    },
    AnswerQuestion {
        request: String,
        answers: Vec<FieldAnswer>,
    },
    /// A question declined.
    Decline {
        request: String,
    },
    /// A prompt, with pictures and videos from the phone's files (the
    /// text may be empty when there are some). The core uploads each
    /// before the act is signed; the signature covers their contents.
    Prompt {
        text: String,
        media: Vec<MediaFile>,
    },
    /// Stop the turn.
    Stop,
    /// Replace the text of a waiting prompt ([`QueuedPrompt`]), which keeps
    /// its place and what's attached to it.
    EditQueued {
        prompt: u64,
        text: String,
    },
    /// Stop the turn and send a waiting prompt next.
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
    SetMode {
        mode: String,
    },
    /// A new session, in the project's folder or (`worktree`) a git
    /// worktree the Mac makes for it.
    NewSession {
        project: String,
        agent: String,
        worktree: bool,
    },
    /// Allow or refuse an [`Ask`].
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
}

/// A picture or video to send: a file the app can read (a copy of the
/// library's), the name to show, and its media type (`image/…` or
/// `video/…`).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MediaFile {
    pub path: String,
    pub name: String,
    pub media_type: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FieldAnswer {
    pub field: String,
    pub values: Vec<String>,
}

impl From<ActKind> for pa::ActKind {
    fn from(k: ActKind) -> Self {
        match k {
            ActKind::Answer { request, option } => pa::ActKind::Answer { request, option },
            ActKind::AnswerQuestion { request, answers } => pa::ActKind::AnswerQuestion {
                request,
                answers: answers
                    .into_iter()
                    .map(|a| pa::FieldAnswer {
                        field: a.field,
                        values: a.values,
                    })
                    .collect(),
            },
            ActKind::Decline { request } => pa::ActKind::Decline { request },
            // The media's hashes are filled in as they're uploaded.
            ActKind::Prompt { text, .. } => pa::ActKind::Prompt {
                text,
                media: Vec::new(),
            },
            ActKind::Stop => pa::ActKind::Stop {},
            ActKind::EditQueued { prompt, text } => pa::ActKind::EditQueued { prompt, text },
            ActKind::SendQueued { prompt } => pa::ActKind::SendQueued { prompt },
            ActKind::RemoveQueued { prompt } => pa::ActKind::RemoveQueued { prompt },
            ActKind::SetModel { value } => pa::ActKind::SetModel { value },
            ActKind::SetMode { mode } => pa::ActKind::SetMode { mode },
            ActKind::NewSession {
                project,
                agent,
                worktree,
            } => pa::ActKind::NewSession {
                project,
                agent,
                worktree,
            },
            ActKind::AnswerAsk {
                project,
                ask,
                allow,
            } => pa::ActKind::AnswerAsk {
                project,
                ask,
                allow,
            },
            ActKind::ChangePreview {
                project,
                file,
                change,
            } => pa::ActKind::ChangePreview {
                project,
                file,
                change: change.into(),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Scope {
    Watch,
    Answer,
    Prompt,
    Modes,
    Always,
}

/// Why the Mac didn't do an act.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Refusal {
    Scope {
        needed: Scope,
    },
    NotAllowed,
    BadSignature,
    StaleNonce,
    UnknownSession,
    UnknownRequest,
    RateLimited,
    /// The Mac's OxIDE is older than the app and doesn't know the act.
    Unsupported,
    Failed {
        message: String,
    },
}

impl From<pm::Refusal> for Refusal {
    fn from(r: pm::Refusal) -> Self {
        match r {
            pm::Refusal::Scope { needed } => Refusal::Scope {
                needed: match needed {
                    pa::Scope::Watch => Scope::Watch,
                    pa::Scope::Answer => Scope::Answer,
                    pa::Scope::Prompt => Scope::Prompt,
                    pa::Scope::Modes => Scope::Modes,
                    pa::Scope::Always => Scope::Always,
                },
            },
            pm::Refusal::NotAllowed {} => Refusal::NotAllowed,
            pm::Refusal::BadSignature {} => Refusal::BadSignature,
            pm::Refusal::StaleNonce {} => Refusal::StaleNonce,
            pm::Refusal::UnknownSession {} => Refusal::UnknownSession,
            pm::Refusal::UnknownRequest {} => Refusal::UnknownRequest,
            pm::Refusal::RateLimited {} => Refusal::RateLimited,
            pm::Refusal::Unsupported {} => Refusal::Unsupported,
            pm::Refusal::Failed { message } => Refusal::Failed { message },
        }
    }
}

/// How an act ended.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ActOutcome {
    /// Done; for a new session, the session it started (its summary has
    /// arrived first).
    Done {
        session: Option<SessionRef>,
    },
    Refused {
        reason: Refusal,
    },
    /// It never reached the Mac: the signature was canceled or failed,
    /// or the connection closed first.
    NotSent {
        message: String,
    },
    /// Sent, but the connection closed before the Mac answered: it may or
    /// may not have been done.
    Unanswered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ByeReason {
    Revoked,
    TurnedOff,
    Quitting,
    PairingRefused,
    ProtocolError,
    Idle,
}

impl From<pm::ByeReason> for ByeReason {
    fn from(r: pm::ByeReason) -> Self {
        match r {
            pm::ByeReason::Revoked => ByeReason::Revoked,
            pm::ByeReason::TurnedOff => ByeReason::TurnedOff,
            pm::ByeReason::Quitting => ByeReason::Quitting,
            pm::ByeReason::PairingRefused => ByeReason::PairingRefused,
            pm::ByeReason::ProtocolError => ByeReason::ProtocolError,
            pm::ByeReason::Idle => ByeReason::Idle,
        }
    }
}

/// Why a session connection ended.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CloseReason {
    /// The Mac said why.
    Bye { reason: ByeReason },
    /// The Mac revoked this device: the app erases its keys and pin for
    /// it now. `acknowledged`: `RevocationReceived` was sent.
    Revoked { acknowledged: bool },
    /// The connection broke or went quiet.
    Lost { message: String },
    /// The app disconnected.
    Disconnected,
}

/// A paired Mac, as the app keeps it: its pinned key's fingerprint, its
/// name, the addresses to try (in order) and the scopes it granted.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PairedMac {
    /// SHA-256 of the Mac's channel key (32 bytes): the pin.
    pub fingerprint: Vec<u8>,
    pub name: String,
    pub addresses: Vec<String>,
    pub scopes: Scopes,
}
