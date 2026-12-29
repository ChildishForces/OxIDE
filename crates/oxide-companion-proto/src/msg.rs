//! The messages, each way. A closed set: each of the phone's requests maps
//! to one thing the chat tab does (ADR 0026, "No generic RPC").
//!
//! Messages may be added to without a new [`PROTOCOL`](crate::PROTOCOL)
//! version (it says what may): fields a side doesn't know are ignored, and
//! a message, an entry or an act of a kind it doesn't know reads as
//! `Unknown`. Four types stay strict (`deny_unknown_fields`), as ignoring
//! part of one would be wrong: [`SessionRef`], which acts are signed over,
//! and [`Ask`], [`AskDetail`] and [`PermissionChoice`], which the user
//! approves by what's shown.
//!
//! Every message is checked by [`Validate`] after parsing and before
//! sending: identifiers and names are short and free of control and
//! bidirectional-override characters (a device's name is shown in the
//! Mac's pairing prompt, and mustn't be able to disguise itself), texts
//! and lists are bounded. The limits below are the protocol's.

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::act::SignedAct;

/// An identifier (a session's, a request's, an option's) at most, in bytes.
pub const MAX_ID: usize = 256;
/// A name shown to the user (a device, a project, an agent) at most, in
/// characters.
pub const MAX_NAME: usize = 128;
/// A title (a session's, a tool call's) at most, in bytes.
pub const MAX_TITLE: usize = 1024;
/// A message's or a prompt's text at most, in bytes.
pub const MAX_TEXT: usize = 256 * 1024;
/// A diff's patch at most, in bytes (longer ones are cut and marked).
pub const MAX_PATCH: usize = 512 * 1024;
/// Items in any one list at most (entries in a page, sessions, options).
pub const MAX_ITEMS: usize = 4096;
/// What OxIDE asks before doing something for an agent at most, at once.
/// With [`MAX_ASK`] each, the list fits a frame however it's escaped in
/// practice.
pub const MAX_ASKS: usize = 8;
/// An ask's texts together at most, in bytes. A longer one isn't cut: what
/// would run must be shown whole, so it can only be answered on the Mac.
pub const MAX_ASK: usize = 32 << 10;
/// Previews listed at most (one per project window), each one's names and
/// devices, and a failure's message in bytes: together they fit a frame.
pub const MAX_PREVIEWS: usize = 8;
pub const MAX_PREVIEW_NAMES: usize = 100;
pub const MAX_PREVIEW_ERROR: usize = 16 << 10;
/// A preview's picture at most, in bytes, as it's sent (PNG or JPEG).
pub const MAX_PICTURE: u64 = 8 << 20;
/// Files agents opened, listed at most, and the text sent of one in bytes
/// (a longer file is cut round the line it was opened at): however it's
/// escaped, it fits a frame.
pub const MAX_FILES: usize = 32;
pub const MAX_FILE_TEXT: usize = 128 << 10;
/// Models, or modes, a session offers a phone at most.
pub const MAX_CHOICES: usize = 200;
/// Prompts waiting in a session, listed at most, and their texts together
/// in bytes: however they're escaped, the list fits a frame.
pub const MAX_QUEUED: usize = 32;
pub const MAX_QUEUE_TEXT: usize = 128 << 10;
/// A picture or video sent from the phone at most: 100 MiB.
pub const MAX_MEDIA: u64 = 100 << 20;
/// An upload's chunk at most: 512 KiB, under 700 KiB of a frame in
/// base64.
pub const MAX_CHUNK: usize = 512 << 10;
/// Pictures and videos one prompt carries at most.
pub const MAX_PROMPT_MEDIA: usize = 8;
/// Pictures and videos one message in a transcript lists at most (the rest
/// are named in its text).
pub const MAX_MESSAGE_MEDIA: usize = 64;
/// A message's picture as it's sent to the phone (PNG or JPEG) at most, in
/// bytes: one frame holds it.
pub const MAX_THUMBNAIL: usize = MAX_CHUNK;

/// Checks a message against the protocol's limits and rules.
pub trait Validate {
    fn validate(&self) -> Result<(), Error>;
}

/// From the phone to the Mac.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToMac {
    /// First on every connection: the protocol versions the app speaks.
    Hello {
        min: u16,
        max: u16,
    },
    /// On a pairing connection, after [`ToPhone::Welcome`]: the phone's
    /// name, its act key (a P-256 `SubjectPublicKeyInfo` held by the
    /// enclave behind biometrics), and the proof that it scanned the QR
    /// code ([`crate::pairing::proof`]).
    Pair {
        name: String,
        #[serde(with = "crate::b64::var")]
        act_key: Vec<u8>,
        #[serde(with = "crate::b64::fixed")]
        proof: [u8; 32],
    },
    /// The projects and sessions the device may see, answered with
    /// [`ToPhone::Projects`] and then [`ToPhone::Sessions`], both kept
    /// current from then on (the projects sent again whole when they
    /// change; the sessions with [`ToPhone::SessionChanged`]).
    ListSessions {},
    /// Start following a session: its transcript in pages, then each
    /// entry as it's added or changes.
    Open {
        session: SessionRef,
    },
    /// Stop following it.
    Close {
        session: SessionRef,
    },
    /// A nonce for the next act ([`ToPhone::Nonce`]).
    NonceRequest {},
    /// A picture or video for a prompt: `size` bytes follow in
    /// [`ToMac::Chunk`]s, in order. One upload at a time per connection
    /// (a new one drops an unfinished one). The Mac keeps it, by its
    /// SHA-256, until the connection ends; a prompt names it by that hash
    /// ([`crate::act::MediaRef`]), so the act's signature covers it.
    Upload {
        upload: u64,
        name: String,
        media_type: String,
        size: u64,
    },
    /// The next bytes of upload `upload`.
    Chunk {
        upload: u64,
        #[serde(with = "crate::b64::chunk")]
        data: Vec<u8>,
    },
    /// Whether the phone is showing a preview: the Mac makes their
    /// pictures only while one is.
    WatchPreviews {
        on: bool,
    },
    /// A preview's picture, by its [`PreviewPicture::id`]: answered with
    /// [`ToPhone::PictureChunk`]s.
    GetPicture {
        picture: u64,
    },
    /// A file an agent opened ([`ToPhone::Files`]), answered with
    /// [`ToPhone::File`].
    GetFile {
        file: u64,
    },
    /// What to show of a picture or video in an open session's message, or
    /// one its agent showed ([`EntryMedia::id`]), answered with [`ToPhone::Thumbnail`].
    GetThumbnail {
        session: SessionRef,
        media: u64,
    },
    /// Bytes `offset..offset + len` of a video in an open session's
    /// message ([`EntryMedia::id`], one with `video`), to play it;
    /// answered with [`ToPhone::MediaRange`]. `len` is at most
    /// [`MAX_CHUNK`].
    GetMedia {
        session: SessionRef,
        media: u64,
        offset: u64,
        len: u32,
    },
    /// Something to do, signed.
    Act {
        act: SignedAct,
    },
    Ping {
        n: u64,
    },
    /// The phone has [`ToPhone::Bye`] with [`ByeReason::Revoked`] and is
    /// erasing this Mac's cache, keys and pin: the only message besides
    /// `Hello` the Mac reads on a revoked connection (ADR 0026,
    /// D-1797200935). It proves the notice arrived, not what was erased.
    RevocationReceived {},
    /// One this side doesn't know, from a newer app: left unanswered.
    /// Never sent.
    #[serde(other)]
    Unknown,
}

/// From the Mac to the phone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToPhone {
    /// The answer to [`ToMac::Hello`]: the version chosen, the Mac's name,
    /// and what this device may do (all off while pairing). When the Mac
    /// speaks none of the app's versions, it's the Mac's own version and
    /// the connection closes, so the app can say which side is older:
    /// every version must be able to read this message.
    Welcome {
        protocol: u16,
        mac: String,
        scopes: Scopes,
    },
    /// Pairing approved on the Mac, with the scopes chosen there.
    Paired {
        scopes: Scopes,
    },
    /// The projects the device may see, with the agents that can start a
    /// session in each ([`crate::act::ActKind::NewSession`]): the open
    /// ones, then the other recent ones the Mac trusts, which it opens when
    /// a session starts there.
    Projects {
        projects: Vec<ProjectSummary>,
    },
    /// What OxIDE is asking before it does something for an agent or an
    /// MCP client ([`Ask`]), oldest first: the whole list whenever it
    /// changes. None are waiting until one is sent.
    Asks {
        asks: Vec<Ask>,
    },
    /// What the projects' Preview windows show: the whole list whenever it
    /// changes. None are shown until one is sent.
    Previews {
        previews: Vec<Preview>,
    },
    /// The next bytes of a picture asked for; none at all and `last` when
    /// it's gone (a newer one has taken its place).
    PictureChunk {
        picture: u64,
        #[serde(with = "crate::b64::chunk")]
        data: Vec<u8>,
        last: bool,
    },
    Sessions {
        sessions: Vec<SessionSummary>,
    },
    SessionChanged {
        summary: SessionSummary,
    },
    /// A page of an opened session's transcript, oldest first; `last` on
    /// the final page.
    Transcript {
        session: SessionRef,
        entries: Vec<Entry>,
        last: bool,
    },
    /// The files agents opened in the editor for the user to see, oldest
    /// first: the whole list whenever it changes. None until one is sent.
    Files {
        files: Vec<OpenedFile>,
    },
    /// A file asked for, as it was when it was opened.
    File {
        file: u64,
        /// The number of the text's first line, from 1.
        first_line: u32,
        /// `None`: it isn't text, or it's no longer listed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// There's more of it than this.
        truncated: bool,
    },
    /// A message's picture, shrunk, or a frame of its video (PNG or JPEG);
    /// empty when there's none (the file is gone, or can't be read).
    Thumbnail {
        session: SessionRef,
        media: u64,
        #[serde(with = "crate::b64::chunk")]
        data: Vec<u8>,
    },
    /// The bytes of a video asked for with [`ToMac::GetMedia`], from
    /// `offset`, and the whole file's `size`; fewer than asked at its end,
    /// none past it. `size` 0 and no bytes: it can't be had (the file is
    /// gone or unreadable, or it isn't a video of the session's).
    MediaRange {
        session: SessionRef,
        media: u64,
        offset: u64,
        size: u64,
        #[serde(with = "crate::b64::chunk")]
        data: Vec<u8>,
    },
    /// The models and modes an open session may be switched to
    /// ([`crate::act::ActKind::SetModel`], [`crate::act::ActKind::SetMode`]):
    /// both whenever either changes; `None`: not from a phone, or the agent
    /// has none.
    Choices {
        session: SessionRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<Choices>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<Choices>,
    },
    /// The prompts waiting in an open session for its agent to be done, the
    /// next first: the whole list whenever it changes. None are waiting
    /// until one is sent.
    Queue {
        session: SessionRef,
        prompts: Vec<QueuedPrompt>,
        /// How many more wait after these ([`MAX_QUEUED`]).
        more: u32,
    },
    /// An entry added to an open session, or one that changed (same `id`).
    Entry {
        session: SessionRef,
        entry: Entry,
    },
    /// A nonce for one act, valid for `valid_ms`.
    Nonce {
        #[serde(with = "crate::b64::fixed")]
        nonce: [u8; 16],
        valid_ms: u32,
    },
    ActDone {
        id: u64,
        /// The session a [`crate::act::ActKind::NewSession`] started, once
        /// its agent has opened it (its summary is sent before this).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionRef>,
    },
    ActRefused {
        id: u64,
        reason: Refusal,
    },
    /// The Mac is closing the connection (revoked, turned off, quitting).
    Bye {
        reason: ByeReason,
    },
    Pong {
        n: u64,
    },
    /// One this side doesn't know, from a newer OxIDE: skipped. Never sent.
    #[serde(other)]
    Unknown,
}

/// What a device may do (ADR 0026, Question 3). Which projects it sees is
/// the Mac's to apply, and isn't sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scopes {
    pub watch: bool,
    pub answer: bool,
    pub prompt: bool,
    pub modes: bool,
    pub always: bool,
}

impl Scopes {
    /// What a newly paired device gets unless the user changes it.
    pub const DEFAULT: Scopes = Scopes {
        watch: true,
        answer: true,
        prompt: true,
        modes: false,
        always: false,
    };
}

/// A session, by the Mac's opaque ids for its project and itself.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionRef {
    pub project: String,
    pub session: String,
}

/// What a session has of something to choose (its model, its mode) and
/// what a phone may choose instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// The one in use, and its name: not always among the options (a mode
    /// no phone may choose).
    pub current: String,
    pub name: String,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A prompt waiting for the agent to be done. What an id says never
/// changes (edited, it has another), so an act signed for it is for what
/// was shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedPrompt {
    pub id: u64,
    pub text: String,
    /// There's more of it than this: it can't be edited on the phone.
    pub truncated: bool,
    /// How many files, pictures and other things are attached to it.
    pub attached: u32,
}

/// An open project (a window on the Mac), by the Mac's opaque id for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSummary {
    pub id: String,
    pub name: String,
    /// The agents a new session may use here: those turned on that can
    /// start. Empty: none can.
    pub agents: Vec<AgentChoice>,
    /// Whether a new session may work in a git worktree of its own (the
    /// project is in a repository).
    pub worktrees: bool,
}

/// An agent, by the id [`crate::act::ActKind::NewSession`] names it with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentChoice {
    pub id: String,
    pub name: String,
}

/// A dialog OxIDE shows before it does something for an agent or an MCP
/// client (run a command, build, push), or while it can't yet (Safe Mode):
/// answered with [`crate::act::ActKind::AnswerAsk`]. What an id asks never
/// changes, so an answer signed for it is for what was shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub id: String,
    /// The project it's in, and its name.
    pub project: String,
    pub project_name: String,
    /// The session whose agent asked; `None` when it isn't known (an MCP
    /// client of its own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionRef>,
    pub title: String,
    /// Who wants what.
    pub text: String,
    /// What would be done, every character visible: each part's label and
    /// text ("Command", "cargo test").
    pub details: Vec<AskDetail>,
    /// The buttons that allow and refuse it; `None`: not from a phone, it
    /// waits for an answer on the Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refuse: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskDetail {
    pub label: String,
    pub text: String,
}

/// A file an agent or an MCP client opened in the editor, to ask for with
/// [`ToMac::GetFile`]. Opened again, it has another id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenedFile {
    pub id: u64,
    pub project: String,
    pub project_name: String,
    /// The session whose agent opened it; `None` when it isn't known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionRef>,
    /// In the project.
    pub path: String,
    /// The line it was opened at, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// What a project's Preview window shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub project: String,
    pub project_name: String,
    /// The file previewed, in the project.
    pub file: String,
    /// Its previews' names, and the one shown.
    pub previews: Vec<String>,
    pub selected: u32,
    /// The devices it can show on (none: one place only), and the one
    /// it's on (`None`: the first).
    pub devices: Vec<PreviewDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub dark: bool,
    pub state: PreviewState,
    /// The last picture made of it; it stays while the next is built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<PreviewPicture>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewDevice {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PreviewState {
    /// Not started.
    Idle {},
    /// Building or starting: the step.
    Working {
        step: String,
    },
    Ready {},
    /// Why it failed (a compile error, a crash).
    Failed {
        message: String,
    },
}

/// A picture to ask for with [`ToMac::GetPicture`]: its size in pixels and
/// in bytes. Another picture has another id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewPicture {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub size: u64,
}

impl Ask {
    /// Its texts' length in bytes, for [`MAX_ASK`].
    pub fn size(&self) -> usize {
        self.text.len()
            + self
                .details
                .iter()
                .map(|d| d.label.len() + d.text.len())
                .sum::<usize>()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: SessionRef,
    pub project_name: String,
    pub agent: String,
    pub title: String,
    pub state: SessionState,
    /// Permission cards and questions waiting for an answer.
    pub waiting: u32,
    /// Last change, in seconds since the Unix epoch.
    pub updated: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Idle,
    Working,
    /// Waiting for the user: a card, a question.
    Waiting,
    Failed,
}

/// One entry of a transcript, as the chat tab shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub body: EntryBody,
}

/// Texts here are untrusted (they come from the agent and what it read):
/// the app draws them without loading anything they name (ADR 0026, T7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EntryBody {
    User {
        /// What was typed, then a line naming its other attachments
        /// ([`split_attached`]).
        text: String,
        /// Its pictures and videos, which are files on the Mac.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        media: Vec<EntryMedia>,
    },
    Agent {
        markdown: String,
        /// Pictures and videos the agent showed (D-1797660549), files on
        /// the Mac as a message's are.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        media: Vec<EntryMedia>,
    },
    Thought {
        text: String,
    },
    Tool {
        title: String,
        /// What it does, for its icon and a folded run's summary.
        tool: ToolKind,
        status: ToolStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Diff {
        path: String,
        patch: String,
        /// The patch was cut to [`MAX_PATCH`].
        truncated: bool,
    },
    Permission {
        request: String,
        title: String,
        options: Vec<PermissionChoice>,
        /// The option chosen, once answered (here or on the phone).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered: Option<String>,
    },
    Question {
        request: String,
        title: String,
        /// Its fields, while it waits for an answer.
        fields: Vec<Field>,
        /// What was answered (or "Skipped"), once it was, here or on the
        /// phone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered: Option<String>,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    /// Context used and its size, in tokens.
    Usage {
        used: u64,
        size: u64,
    },
    /// Something OxIDE says, such as "Allowed from My iPhone".
    Notice {
        text: String,
    },
    /// A kind this side doesn't know, from a newer OxIDE. Never sent.
    #[serde(other)]
    Unknown,
}

/// `text` with the attachments that aren't shown as pictures named after it,
/// on a line of their own (📎 and each name as code), as a message keeps
/// them. [`split_attached`] undoes it.
pub fn with_attached(text: &str, names: &[String]) -> String {
    if names.is_empty() {
        return text.to_string();
    }
    let gap = if text.is_empty() { "" } else { "\n\n" };
    format!("{text}{gap}📎 `{}`", names.join("`, `"))
}

/// A message's text without its last line, when that names attachments
/// ([`with_attached`]), and those names.
pub fn split_attached(text: &str) -> (&str, Vec<String>) {
    let (before, line) = match text.rfind("\n\n") {
        Some(k) => (&text[..k], &text[k + 2..]),
        None => ("", text),
    };
    match line
        .strip_prefix("📎 `")
        .and_then(|l| l.strip_suffix('`'))
        .filter(|l| !l.is_empty() && !l.contains('\n'))
    {
        Some(names) => (before, names.split("`, `").map(str::to_string).collect()),
        None => (text, Vec::new()),
    }
}

/// A picture or video in a message, to ask for with
/// [`ToMac::GetThumbnail`]. The id is the same each time the Mac gives the
/// transcript, so the phone can keep what it got, until the file is shown
/// again changed: that's another picture, with another id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryMedia {
    pub id: u64,
    /// The file's name, never its path.
    pub name: String,
    pub video: bool,
}

/// What a tool call does, as the agent says (ACP's kinds, those the chat
/// tab shows alike being one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Read,
    /// Edits, deletes or moves files.
    Edit,
    Search,
    /// Runs a command.
    Execute,
    Fetch,
    Think,
    /// Launched a subagent.
    Subagent,
    /// Also any kind this side doesn't know.
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Pending,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionChoice {
    pub id: String,
    pub name: String,
    pub kind: ChoiceKind,
}

/// ACP's permission option kinds. `AllowAlways` needs the `always` scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoiceKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    /// The question.
    pub label: String,
    /// A word or two naming it ("Layout"), if the agent gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    pub kind: FieldKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldKind {
    Text {
        multiline: bool,
        /// Only a number answers it.
        number: bool,
    },
    Choice {
        options: Vec<ChoiceOption>,
        multiple: bool,
        /// An answer of the user's own is taken too ("Other"), sent as a
        /// value that's none of the options' labels.
        other: bool,
    },
}

/// One of a choice's options, answered by its label.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChoiceOption {
    pub label: String,
    /// What choosing it means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The agent recommends it.
    pub recommended: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanStep {
    pub text: String,
    pub status: StepStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    InProgress,
    Done,
}

/// Why the Mac didn't do an act.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Refusal {
    /// The device lacks the scope it needs.
    Scope {
        needed: crate::act::Scope,
    },
    /// Never from a phone, whatever its scopes (a mode that skips
    /// permissions, for one).
    NotAllowed {},
    BadSignature {},
    /// The nonce is unknown, used or expired: ask for another.
    StaleNonce {},
    UnknownSession {},
    /// The card or question was answered already, or never existed.
    UnknownRequest {},
    /// Too many acts too quickly.
    RateLimited {},
    /// The Mac's OxIDE is older than the app and doesn't know this act.
    Unsupported {},
    Failed {
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ByeReason {
    Revoked,
    TurnedOff,
    Quitting,
    PairingRefused,
    /// The phone broke the protocol.
    ProtocolError,
    Idle,
}

// --- Checks ---------------------------------------------------------------

fn invalid<T>(what: &str) -> Result<T, Error> {
    Err(Error::Invalid(what.to_string()))
}

/// Characters an identifier or a name may not hold: controls, and the
/// formatting characters that reorder or hide text.
fn deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200B}'..='\u{200F}' // zero-width, LRM, RLM
            | '\u{202A}'..='\u{202E}' // bidi embeddings and overrides
            | '\u{2060}'..='\u{2064}' // word joiner, invisible operators
            | '\u{2066}'..='\u{2069}' // bidi isolates
            | '\u{FEFF}')
}

pub(crate) fn check_id(s: &str, what: &str) -> Result<(), Error> {
    if s.is_empty() || s.len() > MAX_ID || s.chars().any(deceptive) {
        return invalid(what);
    }
    Ok(())
}

pub(crate) fn check_name(s: &str, what: &str) -> Result<(), Error> {
    if s.trim().is_empty() || s.chars().count() > MAX_NAME || s.chars().any(deceptive) {
        return invalid(what);
    }
    Ok(())
}

/// A picture's or video's media type: `image/…` or `video/…`.
pub(crate) fn check_media_type(s: &str) -> Result<(), Error> {
    let ok = s.len() <= MAX_ID
        && ["image/", "video/"].iter().any(|p| {
            s.strip_prefix(p).is_some_and(|sub| {
                !sub.is_empty()
                    && sub
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
            })
        });
    if !ok {
        return invalid("media type");
    }
    Ok(())
}

pub(crate) fn check_text(s: &str, max: usize, what: &str) -> Result<(), Error> {
    if s.len() > max || s.contains('\0') {
        return invalid(what);
    }
    Ok(())
}

pub(crate) fn check_len<T>(items: &[T], what: &str) -> Result<(), Error> {
    if items.len() > MAX_ITEMS {
        return invalid(what);
    }
    Ok(())
}

impl Validate for SessionRef {
    fn validate(&self) -> Result<(), Error> {
        check_id(&self.project, "project id")?;
        check_id(&self.session, "session id")
    }
}

impl Validate for OpenedFile {
    fn validate(&self) -> Result<(), Error> {
        check_id(&self.project, "project id")?;
        check_name(&self.project_name, "project name")?;
        if let Some(s) = &self.session {
            s.validate()?;
        }
        check_text(&self.path, MAX_TITLE, "file's path")
    }
}

impl Validate for Choices {
    fn validate(&self) -> Result<(), Error> {
        check_id(&self.current, "current choice")?;
        check_name(&self.name, "current choice's name")?;
        if self.options.len() > MAX_CHOICES {
            return invalid("choices");
        }
        for o in &self.options {
            check_id(&o.id, "choice's id")?;
            check_name(&o.name, "choice's name")?;
            if let Some(d) = &o.description {
                check_text(d, MAX_TITLE, "choice's description")?;
            }
        }
        Ok(())
    }
}

impl Validate for ProjectSummary {
    fn validate(&self) -> Result<(), Error> {
        check_id(&self.id, "project id")?;
        check_name(&self.name, "project name")?;
        check_len(&self.agents, "agents")?;
        for a in &self.agents {
            check_id(&a.id, "agent id")?;
            check_name(&a.name, "agent name")?;
        }
        Ok(())
    }
}

impl Validate for Preview {
    fn validate(&self) -> Result<(), Error> {
        check_id(&self.project, "project id")?;
        check_name(&self.project_name, "project name")?;
        check_text(&self.file, MAX_TITLE, "preview's file")?;
        if self.previews.len() > MAX_PREVIEW_NAMES || self.devices.len() > MAX_PREVIEW_NAMES {
            return invalid("preview's lists");
        }
        for n in &self.previews {
            check_name(n, "preview's name")?;
        }
        for d in &self.devices {
            check_id(&d.id, "device id")?;
            check_name(&d.name, "device's name")?;
        }
        if let Some(d) = &self.device {
            check_id(d, "device id")?;
        }
        match &self.state {
            PreviewState::Working { step } => check_text(step, MAX_TITLE, "preview's step")?,
            PreviewState::Failed { message } => {
                check_text(message, MAX_PREVIEW_ERROR, "preview's error")?
            }
            PreviewState::Idle {} | PreviewState::Ready {} => {}
        }
        match &self.picture {
            Some(p) if p.size == 0 || p.size > MAX_PICTURE => invalid("preview's picture"),
            _ => Ok(()),
        }
    }
}

impl Validate for Ask {
    fn validate(&self) -> Result<(), Error> {
        check_id(&self.id, "ask id")?;
        check_id(&self.project, "project id")?;
        check_name(&self.project_name, "project name")?;
        if let Some(s) = &self.session {
            s.validate()?;
        }
        check_text(&self.title, MAX_TITLE, "ask title")?;
        check_text(&self.text, MAX_ASK, "ask")?;
        check_len(&self.details, "ask's details")?;
        for d in &self.details {
            check_text(&d.label, MAX_TITLE, "detail's label")?;
            check_text(&d.text, MAX_ASK, "detail")?;
        }
        if self.size() > MAX_ASK {
            return invalid("ask's size");
        }
        for b in [&self.allow, &self.refuse].into_iter().flatten() {
            check_name(b, "ask's button")?;
        }
        Ok(())
    }
}

impl Validate for SessionSummary {
    fn validate(&self) -> Result<(), Error> {
        self.id.validate()?;
        check_name(&self.project_name, "project name")?;
        check_name(&self.agent, "agent name")?;
        check_text(&self.title, MAX_TITLE, "session title")
    }
}

impl Validate for Entry {
    fn validate(&self) -> Result<(), Error> {
        match &self.body {
            EntryBody::User { text, media }
            | EntryBody::Agent {
                markdown: text,
                media,
            } => {
                check_text(text, MAX_TEXT, "text")?;
                if media.len() > MAX_MESSAGE_MEDIA {
                    return invalid("message's media");
                }
                media
                    .iter()
                    .try_for_each(|m| check_name(&m.name, "file name"))
            }
            EntryBody::Thought { text } | EntryBody::Notice { text } => {
                check_text(text, MAX_TEXT, "text")
            }
            EntryBody::Tool { title, detail, .. } => {
                check_text(title, MAX_TITLE, "tool title")?;
                if let Some(d) = detail {
                    check_text(d, MAX_TEXT, "tool detail")?;
                }
                Ok(())
            }
            EntryBody::Diff { path, patch, .. } => {
                check_text(path, MAX_TITLE, "diff path")?;
                check_text(patch, MAX_PATCH, "patch")
            }
            EntryBody::Permission {
                request,
                title,
                options,
                answered,
            } => {
                check_id(request, "request id")?;
                check_text(title, MAX_TITLE, "permission title")?;
                if options.is_empty() {
                    return invalid("permission without options");
                }
                check_len(options, "options")?;
                for o in options {
                    check_id(&o.id, "option id")?;
                    check_text(&o.name, MAX_TITLE, "option name")?;
                }
                if let Some(a) = answered {
                    check_id(a, "answer")?;
                }
                Ok(())
            }
            EntryBody::Question {
                request,
                title,
                fields,
                answered,
            } => {
                check_id(request, "request id")?;
                check_text(title, MAX_TITLE, "question title")?;
                if let Some(a) = answered {
                    check_text(a, MAX_TITLE, "question's answer")?;
                }
                check_len(fields, "fields")?;
                for f in fields {
                    check_id(&f.id, "field id")?;
                    check_text(&f.label, MAX_TITLE, "field label")?;
                    if let Some(h) = &f.header {
                        check_text(h, MAX_TITLE, "field header")?;
                    }
                    if let FieldKind::Choice { options, .. } = &f.kind {
                        check_len(options, "choices")?;
                        for o in options {
                            check_text(&o.label, MAX_TITLE, "choice")?;
                            if let Some(d) = &o.description {
                                check_text(d, MAX_TITLE, "choice's description")?;
                            }
                        }
                    }
                }
                Ok(())
            }
            EntryBody::Plan { steps } => {
                check_len(steps, "plan")?;
                steps
                    .iter()
                    .try_for_each(|s| check_text(&s.text, MAX_TITLE, "plan step"))
            }
            EntryBody::Usage { .. } | EntryBody::Unknown => Ok(()),
        }
    }
}

impl Validate for ToMac {
    fn validate(&self) -> Result<(), Error> {
        match self {
            ToMac::Hello { min, max } => {
                if min > max || *min == 0 {
                    return invalid("version range");
                }
                Ok(())
            }
            ToMac::Pair { name, act_key, .. } => {
                check_name(name, "device name")?;
                crate::tls::point_of(act_key).map(|_| ())
            }
            ToMac::Open { session }
            | ToMac::Close { session }
            | ToMac::GetThumbnail { session, .. } => session.validate(),
            ToMac::GetMedia { session, len, .. } => {
                session.validate()?;
                if *len == 0 || *len as usize > MAX_CHUNK {
                    return invalid("a media range");
                }
                Ok(())
            }
            ToMac::Act { act } => act.act.validate(),
            ToMac::Upload {
                name,
                media_type,
                size,
                ..
            } => {
                check_name(name, "file name")?;
                check_media_type(media_type)?;
                if *size == 0 || *size > MAX_MEDIA {
                    return invalid("upload size");
                }
                Ok(())
            }
            ToMac::Chunk { data, .. } => {
                if data.is_empty() {
                    return invalid("an empty chunk");
                }
                Ok(())
            }
            ToMac::WatchPreviews { .. }
            | ToMac::GetPicture { .. }
            | ToMac::GetFile { .. }
            | ToMac::ListSessions {}
            | ToMac::NonceRequest {}
            | ToMac::Ping { .. }
            | ToMac::RevocationReceived {}
            | ToMac::Unknown => Ok(()),
        }
    }
}

impl Validate for ToPhone {
    fn validate(&self) -> Result<(), Error> {
        match self {
            ToPhone::Welcome { mac, .. } => check_name(mac, "Mac's name"),
            ToPhone::Projects { projects } => {
                check_len(projects, "projects")?;
                projects.iter().try_for_each(Validate::validate)
            }
            ToPhone::ActDone {
                session: Some(s), ..
            } => s.validate(),
            ToPhone::Sessions { sessions } => {
                check_len(sessions, "sessions")?;
                sessions.iter().try_for_each(Validate::validate)
            }
            ToPhone::Files { files } => {
                if files.len() > MAX_FILES {
                    return invalid("files");
                }
                files.iter().try_for_each(Validate::validate)
            }
            ToPhone::File { text, .. } => {
                check_text(text.as_deref().unwrap_or(""), MAX_FILE_TEXT, "file")
            }
            ToPhone::Choices {
                session,
                model,
                mode,
            } => {
                session.validate()?;
                [model, mode]
                    .into_iter()
                    .flatten()
                    .try_for_each(Validate::validate)
            }
            ToPhone::Queue {
                session, prompts, ..
            } => {
                session.validate()?;
                if prompts.len() > MAX_QUEUED
                    || prompts.iter().map(|p| p.text.len()).sum::<usize>() > MAX_QUEUE_TEXT
                {
                    return invalid("queue");
                }
                prompts
                    .iter()
                    .try_for_each(|p| check_text(&p.text, MAX_QUEUE_TEXT, "queued prompt"))
            }
            ToPhone::Previews { previews } => {
                if previews.len() > MAX_PREVIEWS {
                    return invalid("previews");
                }
                previews.iter().try_for_each(Validate::validate)
            }
            ToPhone::PictureChunk { data, last, .. } => {
                if data.is_empty() && !last {
                    return invalid("an empty chunk");
                }
                Ok(())
            }
            ToPhone::Asks { asks } => {
                if asks.len() > MAX_ASKS {
                    return invalid("asks");
                }
                asks.iter().try_for_each(Validate::validate)
            }
            ToPhone::Thumbnail { session, .. } => session.validate(),
            ToPhone::MediaRange {
                session,
                offset,
                size,
                data,
                ..
            } => {
                session.validate()?;
                let end = offset.checked_add(data.len() as u64);
                if data.len() > MAX_CHUNK || end.is_none_or(|end| !data.is_empty() && end > *size) {
                    return invalid("a media range");
                }
                Ok(())
            }
            ToPhone::SessionChanged { summary } => summary.validate(),
            ToPhone::Transcript {
                session, entries, ..
            } => {
                session.validate()?;
                check_len(entries, "entries")?;
                entries.iter().try_for_each(Validate::validate)
            }
            ToPhone::Entry { session, entry } => {
                session.validate()?;
                entry.validate()
            }
            ToPhone::ActRefused {
                reason: Refusal::Failed { message },
                ..
            } => check_text(message, MAX_TITLE, "refusal message"),
            ToPhone::Paired { .. }
            | ToPhone::Nonce { .. }
            | ToPhone::ActDone { .. }
            | ToPhone::ActRefused { .. }
            | ToPhone::Bye { .. }
            | ToPhone::Pong { .. }
            | ToPhone::Unknown => Ok(()),
        }
    }
}
