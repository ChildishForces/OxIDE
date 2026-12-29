//! A phone's view of this window's agent sessions, and its acts applied
//! through the chat tab's own paths (ADR 0026, milestones 3 and 4). The
//! workbench's `companion` module carries them to and from
//! `oxide-companion`; this side knows the chats.
//!
//! A phone may prompt or answer a session only while it's in a mode its
//! agent lists as still asking before running tools
//! (`AgentContribution::phone_modes`, D-1797201920), or in one it lists
//! as asking less (`phone_modes_ask_less`: Auto, Accept Edits) when the
//! phone has the Modes permission (D-1797353976), checked here, as the act
//! reaches the session. Stopping is always allowed.

use std::time::{Duration, Instant};

use oxide_companion_proto::act::{ActKind, FieldAnswer};
use oxide_companion_proto::msg::{
    self as remote, Choice, ChoiceKind, Choices, EntryBody, EntryMedia, MAX_CHOICES, MAX_ID,
    MAX_MESSAGE_MEDIA, MAX_PATCH, MAX_QUEUE_TEXT, MAX_QUEUED, MAX_TEXT, MAX_TITLE,
    PermissionChoice, PlanStep, QueuedPrompt, Refusal, Scopes, SessionState, StepStatus, ToolKind,
    ToolStatus,
};

use super::*;
use crate::companion::name_for_phones;

/// A message as a phone shows it: its text, and its pictures and videos
/// (kept as links to files on this Mac, which the phone can't open) to ask
/// for by id. Its other attachments, and pictures past the most a message
/// may list, are named on the line after the text.
fn phone_message(text: &str) -> EntryBody {
    let super::media::Message {
        text,
        media: files,
        files: mut named,
    } = super::media::message(text);
    named.extend(files.iter().skip(MAX_MESSAGE_MEDIA).map(|p| media_name(p)));
    let text = remote::with_attached(&text, &named);
    EntryBody::User {
        text: cut(&text, MAX_TEXT),
        media: phone_media(&files),
    }
}

/// A file's name as a phone is told it.
fn media_name(p: &Path) -> String {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
    name_for_phones(&name.unwrap_or_default())
}

/// Pictures and videos as a phone asks for them, as many as a message
/// lists.
fn phone_media(files: &[PathBuf]) -> Vec<EntryMedia> {
    files
        .iter()
        .take(MAX_MESSAGE_MEDIA)
        .map(|p| EntryMedia {
            id: super::media::phone_id(p),
            name: media_name(p),
            video: super::media::kind(p) == Some(super::media::Kind::Video),
        })
        .collect()
}

/// A prompt typed on a phone, its links to pictures and videos on this Mac
/// kept as text: a message's are sent to phones as pictures, and a phone
/// reads no files but those a session already has.
fn typed_on_phone(text: &str) -> String {
    if super::media::split(text).1.is_empty() {
        return text.to_string();
    }
    text.replace("](file://", "]\\(file://")
}

/// The least of a queued prompt's text a phone is given, in bytes, when
/// the queue is too long to give whole.
const QUEUED_CUT: usize = 1 << 10;

/// The queue as a phone shows it: each prompt whole while there's room for
/// the start of all those after it, else its own start; and how many more
/// wait than are listed.
fn phone_queue(queued: &[Queued]) -> (Vec<QueuedPrompt>, u32) {
    let listed = queued.len().min(MAX_QUEUED);
    let mut room = MAX_QUEUE_TEXT;
    let prompts = queued[..listed]
        .iter()
        .enumerate()
        .map(|(k, q)| {
            let whole = q.text.len() + (listed - k - 1) * QUEUED_CUT <= room;
            let text = cut(&q.text, if whole { usize::MAX } else { QUEUED_CUT });
            room -= text.len();
            QueuedPrompt {
                id: q.id,
                truncated: text.len() < q.text.len(),
                // The protocol's texts have none.
                text: text.replace('\0', ""),
                attached: q.attachments.len() as u32,
            }
        })
        .collect();
    (prompts, (queued.len() - listed) as u32)
}

/// A session as a phone lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteSession {
    /// The project it's of (this window's, or another's for an away chat).
    pub home: PathBuf,
    /// The agent's id for it.
    pub id: String,
    pub title: String,
    pub agent: String,
    pub state: SessionState,
    pub waiting: u32,
    /// Seconds since the epoch.
    pub updated: u64,
    /// Its log's version: the transcript changed when this moves.
    pub version: u64,
    /// The agent is still replaying it: what its log has is only a part.
    pub loading: bool,
}

/// How a session a phone started is getting on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteStart {
    /// The agent is starting, or opening the session.
    Starting,
    /// Open, with the agent's id for it.
    Open(String),
    /// It won't open, saying why.
    Failed(String),
}

/// A chat a phone opened that has no tab here (D-1797501492).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct NoTab {
    /// A phone acted on it: it's kept, so that whoever opens it here sees
    /// what was done and from which phone (the agent's replay doesn't say).
    acted: bool,
    /// When the last phone stopped reading it.
    left: Option<Instant>,
}

/// How long a session a phone only read is kept once no phone has it open:
/// coming back to it soon doesn't have its agent replay it again.
const KEEP_LEFT: Duration = Duration::from_secs(10 * 60);

/// Entry ids: a log entry's index, shifted, so one entry may become
/// several (a tool call and its diffs).
const SHIFT: u32 = 8;
/// The context's usage, last.
const USAGE_ID: u64 = u64::MAX >> 1;

fn is_error(e: &Entry) -> bool {
    matches!(e, Entry::Note { error: true, .. })
}

/// A request's id as the phone names it.
fn request_id(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `s` cut to at most `max` bytes, at a character boundary.
pub(crate) fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Whether `new` is `old` with entries only added or changed, so a phone
/// can be told of those alone; else it's sent whole.
pub(crate) fn grew(old: &[remote::Entry], new: &[remote::Entry]) -> bool {
    let ids: std::collections::HashSet<u64> = new.iter().map(|e| e.id).collect();
    old.iter().all(|e| ids.contains(&e.id))
}

/// What's in use and what `may` be chosen instead, for a phone; `None`
/// when nothing may. One whose id a phone couldn't send back is left out.
fn choices<'a>(
    current: &str,
    of: impl Iterator<Item = (&'a String, &'a String, Option<&'a str>)>,
    may: impl Fn(&str) -> bool,
) -> Option<Choices> {
    let mut name = None;
    let mut options = Vec::new();
    for (id, n, d) in of {
        if id == current {
            name = Some(name_for_phones(n));
        }
        if options.len() < MAX_CHOICES
            && may(id)
            && !id.is_empty()
            && id.len() <= MAX_ID
            && !id.chars().any(char::is_control)
        {
            options.push(Choice {
                id: id.clone(),
                name: name_for_phones(n),
                description: d.filter(|d| !d.is_empty()).map(|d| cut(d, MAX_TITLE)),
            });
        }
    }
    if options.is_empty() || current.is_empty() {
        return None;
    }
    Some(Choices {
        current: cut(current, MAX_ID),
        name: name.unwrap_or_else(|| name_for_phones(current)),
        options,
    })
}

fn choice_kind(kind: &str) -> ChoiceKind {
    match kind {
        "allow_always" => ChoiceKind::AllowAlways,
        "reject_once" => ChoiceKind::RejectOnce,
        "reject_always" => ChoiceKind::RejectAlways,
        _ => ChoiceKind::AllowOnce,
    }
}

/// A unified patch of `old` to `new`, two lines of context, cut to
/// [`MAX_PATCH`] (and whether it was).
fn patch(path: &str, old: &str, new: &str) -> (String, bool) {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut out = format!("--- {path}\n+++ {path}\n");
    for h in oxide_vcs::line_changes(old, new) {
        let before = h.old.start.saturating_sub(2);
        let after = (h.old.end + 2).min(a.len());
        let new_start = h.new.start.saturating_sub(h.old.start - before);
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            before + 1,
            after - before,
            new_start + 1,
            (after - before) - h.old.len() + h.new.len(),
        ));
        for l in &a[before..h.old.start] {
            out.push_str(&format!(" {l}\n"));
        }
        for l in &a[h.old.clone()] {
            out.push_str(&format!("-{l}\n"));
        }
        for l in &b[h.new.clone()] {
            out.push_str(&format!("+{l}\n"));
        }
        for l in &a[h.old.end..after] {
            out.push_str(&format!(" {l}\n"));
        }
        if out.len() > MAX_PATCH {
            break;
        }
    }
    let truncated = out.len() > MAX_PATCH;
    (cut(&out, MAX_PATCH), truncated)
}

/// ACP's kinds as the log counts them (`log::work`).
fn tool_kind(s: &str) -> ToolKind {
    match s {
        "read" => ToolKind::Read,
        "edit" | "delete" | "move" => ToolKind::Edit,
        "search" => ToolKind::Search,
        "execute" => ToolKind::Execute,
        "fetch" => ToolKind::Fetch,
        "think" => ToolKind::Think,
        _ => ToolKind::Other,
    }
}

fn tool_status(s: &str) -> ToolStatus {
    match s {
        "in_progress" => ToolStatus::Running,
        "completed" => ToolStatus::Done,
        "failed" => ToolStatus::Failed,
        _ => ToolStatus::Pending,
    }
}

fn step_status(s: &str) -> StepStatus {
    match s {
        "in_progress" => StepStatus::InProgress,
        "completed" => StepStatus::Done,
        _ => StepStatus::Pending,
    }
}

impl Chat {
    /// Questions and permissions waiting for an answer.
    fn waiting(&self) -> u32 {
        let cards = if self.working() {
            self.log
                .entries
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        Entry::Permission {
                            answered: None,
                            plan: false,
                            ..
                        }
                    )
                })
                .count()
        } else {
            0
        };
        (cards + self.asks.len() + self.plans.len()) as u32
    }

    /// The transcript as a phone shows it: every text untrusted (the app
    /// draws it loading nothing), each limited as the protocol says.
    fn remote_entries(&self) -> Vec<remote::Entry> {
        let mut out = Vec::with_capacity(self.log.entries.len() + 1);
        for (k, e) in self.log.entries.iter().enumerate() {
            let id = (k as u64) << SHIFT;
            let mut put =
                |sub: u64, body: EntryBody| out.push(remote::Entry { id: id + sub, body });
            match e {
                Entry::User { text, resumed, .. } => put(
                    0,
                    if *resumed {
                        EntryBody::Notice {
                            text: cut(text, MAX_TEXT),
                        }
                    } else {
                        phone_message(text)
                    },
                ),
                Entry::Agent { text } => put(
                    0,
                    EntryBody::Agent {
                        markdown: cut(text, MAX_TEXT),
                        media: Vec::new(),
                    },
                ),
                Entry::Thought { text, .. } => put(
                    0,
                    EntryBody::Thought {
                        text: cut(text, MAX_TEXT),
                    },
                ),
                Entry::Tool { call, .. } => {
                    let detail = call.output.clone().or_else(|| {
                        call.content.iter().find_map(|c| match c {
                            ToolContent::Text(t) | ToolContent::Terminal(t) => Some(t.clone()),
                            ToolContent::Diff { .. } => None,
                        })
                    });
                    put(
                        0,
                        EntryBody::Tool {
                            title: cut(&call.title, MAX_TITLE),
                            tool: if self.log.subagents.contains(&call.id) {
                                ToolKind::Subagent
                            } else {
                                tool_kind(&call.kind)
                            },
                            status: tool_status(&call.status),
                            detail: detail.map(|d| cut(&d, MAX_TEXT)),
                        },
                    );
                    let diffs = call.content.iter().filter_map(|c| match c {
                        ToolContent::Diff { path, old, new } => Some((path, old, new)),
                        _ => None,
                    });
                    for (n, (path, old, new)) in diffs.take((1 << SHIFT) - 1).enumerate() {
                        let path = cut(&path.to_string_lossy(), MAX_TITLE);
                        let (patch, truncated) = patch(&path, old.as_deref().unwrap_or(""), new);
                        put(
                            n as u64 + 1,
                            EntryBody::Diff {
                                path,
                                patch,
                                truncated,
                            },
                        );
                    }
                }
                Entry::Permission {
                    id: req,
                    title,
                    options,
                    answered,
                    ..
                } => {
                    // A plan to approve is read before its card.
                    if answered.is_none()
                        && let Some(p) = self.plans.iter().find(|p| p.id == *req)
                    {
                        put(
                            1,
                            EntryBody::Agent {
                                markdown: cut(&p.plan, MAX_TEXT),
                                media: Vec::new(),
                            },
                        );
                    }
                    put(
                        0,
                        EntryBody::Permission {
                            request: request_id(req),
                            title: cut(title, MAX_TITLE),
                            options: options
                                .iter()
                                .map(|o| PermissionChoice {
                                    id: o.id.clone(),
                                    name: cut(&o.name, MAX_TITLE),
                                    kind: choice_kind(&o.kind),
                                })
                                .collect(),
                            answered: answered.clone(),
                        },
                    )
                }
                Entry::Question {
                    id: req,
                    title,
                    answered,
                } => {
                    let fields = self
                        .asks
                        .iter()
                        .find(|(q, _)| q == req)
                        .map(|(_, qs)| qs.iter().map(|q| q.remote()).collect())
                        .unwrap_or_default();
                    put(
                        0,
                        EntryBody::Question {
                            request: request_id(req),
                            title: cut(title, MAX_TITLE),
                            fields,
                            answered: answered.as_deref().map(|a| cut(a, MAX_TITLE)),
                        },
                    );
                }
                Entry::Plan(steps) => put(
                    0,
                    EntryBody::Plan {
                        steps: steps
                            .iter()
                            .map(|s| PlanStep {
                                text: cut(&s.content, MAX_TITLE),
                                status: step_status(&s.status),
                            })
                            .collect(),
                    },
                ),
                Entry::Note { text, .. } => put(
                    0,
                    EntryBody::Notice {
                        text: cut(text, MAX_TEXT),
                    },
                ),
                Entry::Compaction { .. } => put(
                    0,
                    EntryBody::Notice {
                        text: "The agent compacted its context.".into(),
                    },
                ),
                Entry::Summary { text } => put(
                    0,
                    EntryBody::Agent {
                        markdown: cut(text, MAX_TEXT),
                        media: Vec::new(),
                    },
                ),
                // What the agent showed (D-1797660549): a message of
                // pictures, past as many as one lists named.
                Entry::Media { paths } => {
                    let named: Vec<String> = paths
                        .iter()
                        .skip(MAX_MESSAGE_MEDIA)
                        .map(|p| media_name(p))
                        .collect();
                    put(
                        0,
                        EntryBody::Agent {
                            markdown: cut(&remote::with_attached("", &named), MAX_TEXT),
                            media: phone_media(paths),
                        },
                    )
                }
            }
        }
        if let Some((used, size)) = self.usage {
            out.push(remote::Entry {
                id: USAGE_ID,
                body: EntryBody::Usage { used, size },
            });
        }
        out
    }
}

impl Agents {
    /// The open sessions a phone may list (those the agent has named).
    pub fn remote_sessions(&mut self) -> Vec<RemoteSession> {
        (0..self.chats.len())
            .filter_map(|i| {
                let state = match self.chats[i].state() {
                    ChatState::Idle => SessionState::Idle,
                    ChatState::Starting | ChatState::Working => SessionState::Working,
                    ChatState::NeedsInput => SessionState::Waiting,
                };
                let c = &self.chats[i];
                if c.record.id.is_empty() {
                    return None;
                }
                Some(RemoteSession {
                    home: c.home.clone().unwrap_or_else(|| self.root.clone()),
                    id: c.record.id.clone(),
                    title: cut(&c.record.title, MAX_TITLE),
                    agent: self.agents[c.agent].name.clone(),
                    state,
                    waiting: c.waiting(),
                    updated: c.record.updated,
                    version: c.log.version,
                    // Until it's there or won't be, saying why.
                    loading: c.loading
                        && !c.stopped
                        && !c.needs_sign_in
                        && !c.log.entries.iter().any(is_error),
                })
            })
            .collect()
    }

    /// Phones list this window's sessions, the other projects' included
    /// (a companion runs).
    pub fn set_for_phones(&mut self, on: bool) {
        self.for_phones = on;
    }

    /// Moves whenever what [`Agents::remote_records`] gives may have.
    pub fn records_rev(&self) -> u64 {
        self.records_rev
    }

    /// Every remembered session of this project and the other recent ones,
    /// open or not, as a phone lists a closed one: idle. Not those in an
    /// agent's own interface (a Terminal tab), which has no transcript to
    /// show, nor those of an agent OxIDE doesn't have.
    pub fn remote_records(&self) -> Vec<RemoteSession> {
        let own = std::iter::once((&self.root, &self.records));
        own.chain(self.others.iter().map(|(root, rs)| (root, rs)))
            .flat_map(|(root, rs)| rs.iter().map(move |r| (root, r)))
            .filter(|(_, r)| !r.terminal && !r.id.is_empty())
            .filter_map(|(root, r)| {
                Some(RemoteSession {
                    home: root.clone(),
                    id: r.id.clone(),
                    title: cut(&r.title, MAX_TITLE),
                    agent: self.agents[self.index_of(&r.agent)?].name.clone(),
                    state: SessionState::Idle,
                    waiting: 0,
                    updated: r.updated,
                    version: 0,
                    loading: false,
                })
            })
            .collect()
    }

    /// The other recent projects a phone may start a session in (those
    /// trusted whose folder is there), with whether each is in a Git
    /// repository; read again with the other projects' sessions, moving
    /// [`Agents::records_rev`].
    pub fn remote_projects(&self) -> &[super::RecentProject] {
        &self.recent_projects
    }

    /// The project `f` picks among this one and the other recent ones.
    pub fn root_by(&self, f: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        std::iter::once(&self.root)
            .chain(self.others.iter().map(|(p, _)| p))
            .find(|p| f(p))
            .cloned()
    }

    /// Opens the closed session `id` of project `root` for a phone that
    /// wants its transcript, and its agent replays it: without a tab
    /// (D-1797501492), or with `tab` in one behind the one shown, as a
    /// session a phone starts. Says why when it can't.
    pub fn remote_open(
        &mut self,
        tree: &mut WidgetTree,
        root: &Path,
        id: &str,
        tab: bool,
    ) -> Result<Vec<Effect>, String> {
        let away = (root != self.root).then_some(root);
        if self
            .chats
            .iter()
            .any(|c| c.home.as_deref() == away && c.record.id == id)
        {
            return Ok(Vec::new());
        }
        if self.held {
            return Err(
                "The project is open in Safe Mode on the Mac: trust it there to open this session."
                    .into(),
            );
        }
        let records = match away {
            None => Some(&self.records),
            Some(root) => self.others.iter().find(|(p, _)| p == root).map(|(_, r)| r),
        };
        let record = records
            .and_then(|rs| rs.iter().find(|r| r.id == id && !r.terminal))
            .cloned()
            .ok_or("This session isn't on the Mac any more.")?;
        let agent = self
            .index_of(&record.agent)
            .ok_or("OxIDE doesn't have this session's agent.")?;
        if let Err(why) = &self.agents[agent].command {
            return Err(format!("{} can't start: {why}", self.agents[agent].name));
        }
        let slot = self.slot_for(agent, away);
        let i = self.open_chat(tree, slot, record, true);
        if let Some(root) = away
            && !self.home_branches.contains_key(root)
        {
            self.ask_branch(root.to_path_buf());
        }
        self.panel_dirty = true;
        if tab {
            return Ok(vec![self.add_effect(i)]);
        }
        self.chats[i].no_tab = Some(NoTab::default());
        Ok(Vec::new())
    }

    /// Tabs, behind the one shown, for the chats that have none (the
    /// setting was changed).
    pub fn remote_give_tabs(&mut self) -> Vec<Effect> {
        (0..self.chats.len())
            .filter(|&i| self.chats[i].no_tab.is_some())
            .collect::<Vec<_>>()
            .into_iter()
            .map(|i| self.add_effect(i))
            .collect()
    }

    pub fn any_without_tab(&self) -> bool {
        self.chats.iter().any(|c| c.no_tab.is_some())
    }

    /// Whether the chat in `container` has no tab.
    pub fn has_no_tab(&self, container: WidgetId) -> bool {
        self.chats
            .iter()
            .any(|c| c.container == container && c.no_tab.is_some())
    }

    /// Lets go of the chats without a tab that phones only read, a while
    /// after the last one left (`reading`: whether a phone has project's
    /// session open). One that couldn't open goes at once, so opening it
    /// again tries again: no one here sees a tab to close. One a phone
    /// acted on, or that's at work, stays. Gives when to look again.
    pub fn release_left(
        &mut self,
        tree: &mut WidgetTree,
        now: Instant,
        reading: impl Fn(&Path, &str) -> bool,
    ) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut gone = Vec::new();
        for c in &mut self.chats {
            let Some(mut no_tab) = c.no_tab else {
                continue;
            };
            let idle = c.state() == ChatState::Idle;
            let home = c.home.as_deref().unwrap_or(&self.root);
            // What a replay has it doing isn't work to wait for.
            let busy = !c.queued.is_empty()
                || c.pending_ask.is_some()
                || !c.monitors.is_empty()
                || !(c.loading || idle);
            if no_tab.acted || busy || reading(home, &c.record.id) {
                no_tab.left = None;
                c.no_tab = Some(no_tab);
                continue;
            }
            let due = *no_tab.left.get_or_insert(now) + KEEP_LEFT;
            c.no_tab = Some(no_tab);
            let failed = c.session.is_none()
                && c.opening.is_none()
                && (c.needs_sign_in || c.log.entries.iter().any(is_error));
            if failed || now >= due {
                gone.push(c.container);
            } else {
                next = Some(next.map_or(due, |n| n.min(due)));
            }
        }
        if !gone.is_empty() {
            for w in gone {
                tree.remove(w);
            }
            self.chats.retain(|c| tree.contains(c.container));
            self.panel_dirty = true;
        }
        next
    }

    /// A phone acted on chat `i` ([`NoTab::acted`]).
    fn acted_on(&mut self, i: usize) {
        if let Some(t) = &mut self.chats[i].no_tab {
            t.acted = true;
        }
    }

    /// What session `id` offers a phone: its models, and those of its
    /// modes a phone may use (never one that skips permission requests).
    pub fn remote_choices(&self, id: &str) -> (Option<Choices>, Option<Choices>) {
        let Some(i) = self.remote_chat(id) else {
            return (None, None);
        };
        let c = &self.chats[i];
        let model = c
            .config
            .iter()
            .find(|o| o.category.as_deref() == Some("model"))
            .and_then(|o| {
                let of = o.choices.iter().map(|(v, n, d)| (v, n, d.as_deref()));
                choices(&o.current, of, |_| true)
            });
        let a = &self.agents[c.agent];
        let mode = c.modes.as_ref().and_then(|m| {
            let of = m.available.iter();
            choices(
                &m.current,
                of.map(|m| (&m.id, &m.name, m.description.as_deref())),
                |id| a.phone_modes.contains(&id) || a.phone_modes_ask_less.contains(&id),
            )
        });
        (model, mode)
    }

    /// The ids of the prompts waiting in session `id`, the next first. A
    /// prompt changed has another, so the queue changed only when these do.
    pub fn remote_queue_ids(&self, id: &str) -> Vec<u64> {
        self.remote_chat(id)
            .map(|i| self.chats[i].queued.iter().map(|q| q.id).collect())
            .unwrap_or_default()
    }

    /// The prompts waiting in session `id`, for a phone, and how many more
    /// there are than those.
    pub fn remote_queue(&self, id: &str) -> (Vec<QueuedPrompt>, u32) {
        self.remote_chat(id)
            .map(|i| phone_queue(&self.chats[i].queued))
            .unwrap_or_default()
    }

    /// The agents a phone may start a session with (id, name): those on
    /// that can start and list modes a phone may drive (an agent that
    /// lists none, a phone only watches).
    pub fn phone_agents(&self) -> Vec<(String, String)> {
        (0..self.agents.len())
            .filter(|&i| {
                let a = &self.agents[i];
                self.enabled[i] && a.command.is_ok() && !a.phone_modes.is_empty()
            })
            .map(|i| (self.agents[i].id.to_string(), self.agents[i].name.clone()))
            .collect()
    }

    /// A phone's new session with agent `id` in this window's project:
    /// its tab added behind the one shown (the Mac's user may be typing),
    /// a note saying where it came from. Gives the chat's container, to
    /// follow its start with [`Agents::remote_start`]. With `worktree` it
    /// works in a worktree made for it, as New Worktree in the chat does;
    /// if none can be made it doesn't start.
    pub fn remote_new_session(
        &mut self,
        tree: &mut WidgetTree,
        id: &str,
        worktree: bool,
        scopes: &Scopes,
        device: &str,
    ) -> Result<(WidgetId, Vec<Effect>), Refusal> {
        if !scopes.prompt {
            return Err(Refusal::Scope {
                needed: oxide_companion_proto::act::Scope::Prompt,
            });
        }
        let i = self.index_of(id).ok_or_else(|| Refusal::Failed {
            message: "OxIDE doesn't have that agent.".into(),
        })?;
        if !self.phone_agents().iter().any(|(a, _)| a == id) {
            let a = &self.agents[i];
            return Err(Refusal::Failed {
                message: if !self.enabled[i] {
                    format!("{} is off on the Mac.", a.name)
                } else if let Err(why) = &a.command {
                    format!("{} can't start: {why}", a.name)
                } else {
                    format!("{}'s sessions can only be watched from a phone.", a.name)
                },
            });
        }
        if worktree && !self.can_make_worktrees() {
            return Err(Refusal::Failed {
                message: "The project isn't in a Git repository, so it can't have a worktree."
                    .into(),
            });
        }
        let n = self.chats.len();
        let mut effects = self.open_new_session(tree, None, Some(i), true);
        if self.chats.len() == n {
            return Err(Refusal::Failed {
                message: "The session couldn't be opened.".into(),
            });
        }
        if worktree {
            // Before anything is in its log: the place is chosen only then.
            self.chats[n].needs_worktree = true;
            effects.extend(self.choose_place(n, 1));
        }
        let c = &mut self.chats[n];
        c.log.push(Entry::Note {
            text: format!("Started from {device}"),
            error: false,
        });
        Ok((c.container, effects))
    }

    /// How the session a phone started in chat `container` is getting on:
    /// open once the agent has named it, failed when the chat is gone or
    /// says why it can't open (the agent stopped, wants signing in).
    pub fn remote_start(&self, container: WidgetId) -> RemoteStart {
        let Some(c) = self.chats.iter().find(|c| c.container == container) else {
            return RemoteStart::Failed("The session was closed on the Mac.".into());
        };
        if !c.record.id.is_empty() {
            return RemoteStart::Open(c.record.id.clone());
        }
        let error = c.log.entries.iter().rev().find_map(|e| match e {
            Entry::Note { text, error: true } => Some(text.clone()),
            _ => None,
        });
        match error {
            Some(text) if c.session.is_none() && c.opening.is_none() => {
                RemoteStart::Failed(cut(&text, MAX_TITLE))
            }
            _ => RemoteStart::Starting,
        }
    }

    fn remote_chat(&self, id: &str) -> Option<usize> {
        self.chats
            .iter()
            .position(|c| !c.record.id.is_empty() && c.record.id == id)
    }

    /// A session's transcript as a phone shows it.
    pub fn remote_transcript(&self, id: &str) -> Option<Vec<remote::Entry>> {
        self.remote_chat(id).map(|i| self.chats[i].remote_entries())
    }

    /// The picture of `media`, a file in one of session `id`'s messages,
    /// made off this thread and given to `reply`; `false` (and `reply`
    /// dropped) when no message has it.
    pub fn remote_thumbnail(
        &self,
        id: &str,
        media: u64,
        reply: Box<dyn FnOnce(Option<Vec<u8>>) + Send>,
    ) -> bool {
        let Some(file) = self.remote_media(id, media) else {
            return false;
        };
        super::media::for_phone(file, reply);
        true
    }

    /// The file of `media`, a video in one of session `id`'s messages, for
    /// a phone to play: `None` when no message has it, or it isn't a
    /// video (only those are played; a picture's thumbnail is enough).
    pub fn remote_video(&self, id: &str, media: u64) -> Option<PathBuf> {
        self.remote_media(id, media)
            .filter(|p| super::media::kind(p) == Some(super::media::Kind::Video))
    }

    /// The file of `media` in one of session `id`'s messages.
    fn remote_media(&self, id: &str, media: u64) -> Option<PathBuf> {
        let i = self.remote_chat(id)?;
        self.chats[i].log.entries.iter().rev().find_map(|e| {
            let files = match e {
                Entry::User { text, .. } => super::media::split(text).1,
                Entry::Media { paths } => paths.clone(),
                _ => return None,
            };
            files
                .into_iter()
                .find(|p| super::media::phone_id(p) == media)
        })
    }

    /// Whether a phone with `scopes` may drive chat `i`: its session is
    /// in a mode its agent lists as asking before running tools, or in
    /// one it lists as asking less when the phone has the Modes
    /// permission. A session that reports no mode, or one the agent
    /// lists nowhere, fails closed.
    fn phone_may_drive(&self, i: usize, scopes: &Scopes) -> Result<(), Refusal> {
        let c = &self.chats[i];
        let mode = c.modes.as_ref().map(|m| m.current.as_str());
        self.phone_may_use(c.agent, mode, scopes)
    }

    /// Whether a phone with `scopes` may use `mode` of agent `agent`:
    /// `Scope { Modes }` when only the Modes permission would allow it,
    /// `NotAllowed` when nothing would.
    fn phone_may_use(
        &self,
        agent: usize,
        mode: Option<&str>,
        scopes: &Scopes,
    ) -> Result<(), Refusal> {
        let a = &self.agents[agent];
        match mode {
            Some(m) if a.phone_modes.contains(&m) => Ok(()),
            Some(m) if a.phone_modes_ask_less.contains(&m) => {
                if scopes.modes {
                    Ok(())
                } else {
                    Err(Refusal::Scope {
                        needed: oxide_companion_proto::act::Scope::Modes,
                    })
                }
            }
            _ => Err(Refusal::NotAllowed {}),
        }
    }

    /// Whether a phone with `scopes` may allow what session `id`'s agent
    /// asks OxIDE to do: in the modes it may answer a card in.
    pub fn phone_may_allow(&self, id: &str, scopes: &Scopes) -> Result<(), Refusal> {
        let i = self.remote_chat(id).ok_or(Refusal::UnknownSession {})?;
        self.phone_may_drive(i, scopes)
    }

    /// A note in session `id`'s transcript ("Allowed from My iPhone").
    pub fn remote_note(&mut self, id: &str, text: String) {
        if let Some(i) = self.remote_chat(id) {
            self.acted_on(i);
            self.chats[i].log.push(Entry::Note { text, error: false });
        }
    }

    /// The project session `id` is of (this window's, or an away chat's).
    pub fn remote_home(&self, id: &str) -> Option<PathBuf> {
        let i = self.remote_chat(id)?;
        Some(
            self.chats[i]
                .home
                .clone()
                .unwrap_or_else(|| self.root.clone()),
        )
    }

    /// Applies a phone's act to the session `id`, as the chat tab's own
    /// buttons would, and says so in its transcript ("Allowed from My
    /// iPhone"). `scopes` are the device's, checked again here.
    pub fn remote_act(
        &mut self,
        id: &str,
        act: &ActKind,
        scopes: &Scopes,
        device: &str,
    ) -> Result<(), Refusal> {
        self.remote_act_with(id, act, &[], scopes, device)
    }

    /// [`Agents::remote_act`], for a prompt with the pictures and videos
    /// the phone sent with it (`media`, kept by the companion), attached
    /// as files are (D-1137).
    pub fn remote_act_with(
        &mut self,
        id: &str,
        act: &ActKind,
        media: &[PathBuf],
        scopes: &Scopes,
        device: &str,
    ) -> Result<(), Refusal> {
        let i = self.remote_chat(id).ok_or(Refusal::UnknownSession {})?;
        let needed = act.scope();
        let has = match needed {
            oxide_companion_proto::act::Scope::Watch => scopes.watch,
            oxide_companion_proto::act::Scope::Answer => scopes.answer,
            oxide_companion_proto::act::Scope::Prompt => scopes.prompt,
            oxide_companion_proto::act::Scope::Modes => scopes.modes,
            oxide_companion_proto::act::Scope::Always => scopes.always,
        };
        if !has {
            return Err(Refusal::Scope { needed });
        }
        let c = &self.chats[i];
        // Its mode isn't known yet, so neither is what a phone may do.
        if c.modes.is_none() && (c.loading || c.opening.is_some()) {
            return Err(Refusal::Failed {
                message: "The session is still opening on the Mac. Try again in a moment.".into(),
            });
        }
        // Taking a prompt out has the agent do less, as stopping it does.
        let drives = !matches!(
            act,
            ActKind::Stop {} | ActKind::SetMode { .. } | ActKind::RemoveQueued { .. }
        );
        if drives {
            self.phone_may_drive(i, scopes)?;
        }
        let note = match act {
            ActKind::Stop {} => {
                self.chats[i].clicks.borrow_mut().push(ChatClick::Stop);
                format!("Stopped from {device}")
            }
            ActKind::Answer { request, option } => {
                self.remote_answer(i, request, option, scopes, device)?
            }
            ActKind::AnswerQuestion { request, answers } => {
                self.remote_question(i, request, Some(answers), device)?
            }
            ActKind::Decline { request } => self.remote_question(i, request, None, device)?,
            ActKind::Prompt { text, .. } => {
                let text = typed_on_phone(text);
                if media.is_empty() {
                    self.send_text(i, &text);
                } else {
                    let att = media.iter().cloned().map(Attachment::File).collect();
                    self.chats[i]
                        .clicks
                        .borrow_mut()
                        .push(ChatClick::SendWith(text, att));
                }
                format!("Sent from {device}")
            }
            // Applied here rather than as the row's clicks, which name a
            // prompt by its place: the queue may move before they run.
            ActKind::EditQueued { prompt, text } => {
                let k = self.queued_at(i, *prompt)?;
                let q = &mut self.chats[i].queued[k];
                q.text = typed_on_phone(text.trim_end());
                q.id = Queued::next_id();
                format!("Queued message edited from {device}")
            }
            ActKind::SendQueued { prompt } => {
                let k = self.queued_at(i, *prompt)?;
                self.send_queued_next(i, k);
                format!("Queued message sent now from {device}")
            }
            ActKind::RemoveQueued { prompt } => {
                let k = self.queued_at(i, *prompt)?;
                self.chats[i].queued.remove(k);
                format!("Queued message removed from {device}")
            }
            ActKind::SetModel { value } => {
                let c = &self.chats[i];
                let (k, name) = c
                    .config
                    .iter()
                    .find(|o| o.category.as_deref() == Some("model"))
                    .and_then(|o| {
                        let k = o.choices.iter().position(|(v, _, _)| v == value)?;
                        Some((k, o.choices[k].1.clone()))
                    })
                    .ok_or_else(|| Refusal::Failed {
                        message: "The agent doesn't offer that model.".into(),
                    })?;
                c.clicks.borrow_mut().push(ChatClick::Model(k));
                format!("Model set to {name} from {device}")
            }
            ActKind::SetMode { mode } => {
                let c = &self.chats[i];
                self.phone_may_use(c.agent, Some(mode), scopes)?;
                let (k, name) = c
                    .modes
                    .as_ref()
                    .and_then(|m| {
                        m.available
                            .iter()
                            .position(|x| x.id == *mode)
                            .map(|k| (k, m.available[k].name.clone()))
                    })
                    .ok_or_else(|| Refusal::Failed {
                        message: "The session doesn't have that mode.".into(),
                    })?;
                c.clicks.borrow_mut().push(ChatClick::Mode(k));
                format!("Mode set to {name} from {device}")
            }
            // Never comes this far: the companion refuses it.
            ActKind::Unknown => return Err(Refusal::Unsupported {}),
            // The workbench's (it has the tree, and its dialogs).
            ActKind::NewSession { .. }
            | ActKind::AnswerAsk { .. }
            | ActKind::ChangePreview { .. } => {
                return Err(Refusal::Failed {
                    message: "Not a session's act.".into(),
                });
            }
        };
        self.acted_on(i);
        self.chats[i].log.push(Entry::Note {
            text: note,
            error: false,
        });
        Ok(())
    }

    /// Where queued prompt `id` is in chat `i`'s queue now; refused once
    /// it's been sent, edited or removed.
    fn queued_at(&self, i: usize, id: u64) -> Result<usize, Refusal> {
        self.chats[i]
            .queued
            .iter()
            .position(|q| q.id == id)
            .ok_or(Refusal::UnknownRequest {})
    }

    /// A permission card answered with `option`: a plan's through its
    /// review, any other as its card's button does.
    fn remote_answer(
        &mut self,
        i: usize,
        request: &str,
        option: &str,
        scopes: &Scopes,
        device: &str,
    ) -> Result<String, Refusal> {
        let c = &self.chats[i];
        let (k, req, chosen, plan) = c
            .log
            .entries
            .iter()
            .enumerate()
            .find_map(|(k, e)| match e {
                Entry::Permission {
                    id,
                    options,
                    answered: None,
                    plan,
                    ..
                } if request_id(id) == request => Some((
                    k,
                    id.clone(),
                    options.iter().find(|o| o.id == option).cloned(),
                    *plan,
                )),
                _ => None,
            })
            .ok_or(Refusal::UnknownRequest {})?;
        let chosen = chosen.ok_or(Refusal::UnknownRequest {})?;
        if chosen.kind == "allow_always" && !scopes.always {
            return Err(Refusal::Scope {
                needed: oxide_companion_proto::act::Scope::Always,
            });
        }
        if plan {
            // The plan's review card goes with its request (sync_plan).
            let slot = self.chats[i].slot;
            let c = &mut self.chats[i];
            c.plans.retain(|p| p.id != req);
            mark_permission(&mut c.log, &req, &chosen.name);
            if let Some(client) = self.client(slot) {
                client.respond_permission(&req, Some(&chosen.id));
            }
        } else {
            self.chats[i]
                .clicks
                .borrow_mut()
                .push(ChatClick::Permission(
                    k,
                    chosen.id.clone(),
                    chosen.name.clone(),
                ));
        }
        Ok(format!("Answered “{}” from {device}", chosen.name))
    }

    /// A question answered (`Some`) or declined (`None`), as its card
    /// would: out of the queue (its card follows), into the log, to the
    /// agent.
    fn remote_question(
        &mut self,
        i: usize,
        request: &str,
        answers: Option<&Vec<FieldAnswer>>,
        device: &str,
    ) -> Result<String, Refusal> {
        let slot = self.chats[i].slot;
        let c = &mut self.chats[i];
        let pos = c
            .asks
            .iter()
            .position(|(id, _)| request_id(id) == request)
            .ok_or(Refusal::UnknownRequest {})?;
        let (answer, record) = match answers {
            Some(a) => {
                let (content, summary) = question::remote_answer(&c.asks[pos].1, a)
                    .map_err(|message| Refusal::Failed { message })?;
                (oxide_acp::ElicitAnswer::Accept(content), summary)
            }
            None => (oxide_acp::ElicitAnswer::Decline, "Skipped".to_string()),
        };
        let (id, _) = c.asks.remove(pos);
        mark_question(&mut c.log, &id, &record);
        if let Some(client) = self.client(slot) {
            client.respond_elicitation(&id, answer);
        }
        Ok(match answers {
            Some(_) => format!("Answered from {device}"),
            None => format!("Skipped from {device}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_shows_the_change_with_its_context() {
        let (p, cut) = patch("a.rs", "1\n2\n3\n4\n5\n", "1\n2\nthree\n4\n5\n");
        assert!(!cut);
        assert_eq!(
            p,
            "--- a.rs\n+++ a.rs\n@@ -1,5 +1,5 @@\n 1\n 2\n-3\n+three\n 4\n 5\n"
        );
        let (p, _) = patch("n.rs", "", "new\n");
        assert!(p.contains("+new\n"), "{p}");
    }

    #[test]
    fn a_long_patch_is_cut_and_says_so() {
        let new: String = (0..200_000).map(|i| format!("line {i}\n")).collect();
        let (p, cut) = patch("big", "", &new);
        assert!(cut);
        assert!(p.len() <= MAX_PATCH);
    }

    fn agents_with_chat(phone_modes: &'static [&'static str]) -> (WidgetTree, Agents) {
        let agent = AgentContribution {
            id: "fake",
            name: "Fake".into(),
            icon: None,
            command: Err("not run".into()),
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes,
            phone_modes_ask_less: &["auto"],
        };
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(std::env::temp_dir(), vec![agent], None);
        agents.new_session(&mut tree, Some(0));
        let c = &mut agents.chats[0];
        c.record.id = "s1".into();
        c.modes = Some(oxide_acp::Modes {
            current: "default".into(),
            available: ["default", "auto", "bypassPermissions"]
                .iter()
                .map(|m| oxide_acp::Mode {
                    id: m.to_string(),
                    name: m.to_string(),
                    description: None,
                })
                .collect(),
        });
        let option = |id: &str, kind: &str| PermissionOption {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
        };
        c.log.push(Entry::Permission {
            id: json!(7),
            title: "Run tests".into(),
            options: vec![
                option("yes", "allow_once"),
                option("always", "allow_always"),
                option("no", "reject_once"),
            ],
            answered: None,
            plan: false,
        });
        (tree, agents)
    }

    /// Acts reach the chat only with the device's scope, while the
    /// session is in a mode its agent lists as still asking (fail
    /// closed), and say where they came from.
    #[test]
    fn acts_need_their_scope_and_a_phone_safe_mode() {
        let all = Scopes {
            watch: true,
            answer: true,
            prompt: true,
            modes: true,
            always: true,
        };
        let answer = |option: &str| ActKind::Answer {
            request: "7".into(),
            option: option.into(),
        };
        // An agent listing no modes: phones only watch it.
        let (_t, mut agents) = agents_with_chat(&[]);
        assert_eq!(agents.remote_sessions().len(), 1);
        assert_eq!(
            agents.remote_act("s1", &answer("yes"), &all, "Phone"),
            Err(Refusal::NotAllowed {})
        );
        // Stopping is always allowed.
        assert_eq!(
            agents.remote_act("s1", &ActKind::Stop {}, &all, "Phone"),
            Ok(())
        );

        let (_t, mut agents) = agents_with_chat(&["default"]);
        assert_eq!(
            agents.remote_act("nope", &answer("yes"), &all, "Phone"),
            Err(Refusal::UnknownSession {})
        );
        assert_eq!(
            agents.remote_act(
                "s1",
                &answer("yes"),
                &Scopes {
                    answer: false,
                    ..Scopes::DEFAULT
                },
                "Phone"
            ),
            Err(Refusal::Scope {
                needed: oxide_companion_proto::act::Scope::Answer
            })
        );
        // Allow Always needs its own scope.
        assert_eq!(
            agents.remote_act("s1", &answer("always"), &Scopes::DEFAULT, "Phone"),
            Err(Refusal::Scope {
                needed: oxide_companion_proto::act::Scope::Always
            })
        );
        assert_eq!(
            agents.remote_act("s1", &answer("maybe"), &all, "Phone"),
            Err(Refusal::UnknownRequest {})
        );
        assert_eq!(agents.phone_may_allow("s1", &Scopes::DEFAULT), Ok(()));
        assert_eq!(
            agents.phone_may_allow("nope", &all),
            Err(Refusal::UnknownSession {})
        );
        // A mode that skips approvals is never one a phone switches to.
        assert_eq!(
            agents.remote_act(
                "s1",
                &ActKind::SetMode {
                    mode: "bypassPermissions".into()
                },
                &all,
                "Phone"
            ),
            Err(Refusal::NotAllowed {})
        );
        assert_eq!(
            agents.remote_act("s1", &answer("yes"), &all, "My iPhone"),
            Ok(())
        );
        assert!(matches!(
            agents.chats[0].clicks.borrow().last(),
            Some(ChatClick::Permission(_, id, _)) if id == "yes"
        ));
        assert!(agents.chats[0].log.entries.iter().any(|e| matches!(
            e,
            Entry::Note { text, .. } if text == "Answered “yes” from My iPhone"
        )));
        // Once the session is in a mode that skips approvals, the phone
        // can no longer drive it.
        agents.chats[0].modes.as_mut().unwrap().current = "bypassPermissions".into();
        assert_eq!(
            agents.remote_act(
                "s1",
                &ActKind::Prompt {
                    text: "go".into(),
                    media: Vec::new()
                },
                &all,
                "Phone"
            ),
            Err(Refusal::NotAllowed {})
        );
        assert_eq!(
            agents.phone_may_allow("s1", &all),
            Err(Refusal::NotAllowed {})
        );
        agents.chats[0].modes = None;
        assert_eq!(
            agents.remote_act(
                "s1",
                &ActKind::Prompt {
                    text: "go".into(),
                    media: Vec::new()
                },
                &all,
                "Phone"
            ),
            Err(Refusal::NotAllowed {})
        );
    }

    /// A phone's prompt with pictures sends them as attached files.
    #[test]
    fn a_prompts_pictures_are_attached_as_files() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        let shot = PathBuf::from("/data/media/ab/shot.png");
        let prompt = ActKind::Prompt {
            text: String::new(),
            media: vec![oxide_companion_proto::MediaRef { sha256: [1; 32] }],
        };
        assert_eq!(
            agents.remote_act_with(
                "s1",
                &prompt,
                std::slice::from_ref(&shot),
                &Scopes::DEFAULT,
                "Phone"
            ),
            Ok(())
        );
        assert!(matches!(
            agents.chats[0].clicks.borrow().last(),
            Some(ChatClick::SendWith(text, att))
                if text.is_empty() && att == &vec![Attachment::File(shot.clone())]
        ));
    }

    #[test]
    fn a_messages_pictures_are_listed_for_the_phone() {
        let list = |text: &str| match phone_message(text) {
            EntryBody::User { text, media } => (
                text,
                media
                    .into_iter()
                    .map(|m| (m.name, m.video))
                    .collect::<Vec<_>>(),
            ),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            list("Look\n\n[shot.png](file:///tmp/a/shot.png) [a.mov](file:///tmp/a.mov)"),
            (
                "Look".into(),
                vec![("shot.png".into(), false), ("a.mov".into(), true)]
            )
        );
        assert_eq!(list("No pictures"), ("No pictures".into(), vec![]));
        // Past the most a message lists, they're named.
        let many: String = (0..MAX_MESSAGE_MEDIA + 1)
            .map(|k| format!("[{k}.png](file:///tmp/{k}.png)\n"))
            .collect();
        let (text, media) = list(&many);
        assert_eq!(media.len(), MAX_MESSAGE_MEDIA);
        assert_eq!(text.trim(), format!("📎 `{MAX_MESSAGE_MEDIA}.png`"));
    }

    /// A message's picture is made for the phone by its id, and no file but
    /// a message's is.
    #[test]
    fn a_messages_picture_is_made_by_its_id() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        let dir = std::env::temp_dir().join(format!("oxide-phone-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("shot.png");
        image::RgbaImage::from_pixel(30, 20, image::Rgba([200, 30, 30, 255]))
            .save(&shot)
            .unwrap();
        agents.chats[0].log.push(Entry::User {
            text: format!("Look\n\n{}", super::super::media::link(&shot)),
            at: 0,
            done: None,
            resumed: false,
        });
        let id = super::super::media::phone_id(&shot);
        let (tx, rx) = std::sync::mpsc::channel();
        let reply = {
            let tx = tx.clone();
            Box::new(move |p: Option<Vec<u8>>| tx.send(p).unwrap())
        };
        assert!(agents.remote_thumbnail("s1", id, reply));
        let bytes = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap()
            .expect("a picture");
        assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 30);
        assert!(!agents.remote_thumbnail("s1", id + 1, Box::new(|_| ())));
        assert!(!agents.remote_thumbnail("gone", id, Box::new(|_| ())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A phone plays a video of a message's from its file, found by its
    /// id; never a picture's file, nor a file no message has.
    #[test]
    fn a_messages_video_is_found_by_its_id() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        let dir = std::env::temp_dir().join(format!("oxide-phone-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let clip = dir.join("clip.mov");
        let shot = dir.join("shot.png");
        std::fs::write(&clip, "not really a video").unwrap();
        std::fs::write(&shot, "nor a picture").unwrap();
        agents.chats[0].log.push(Entry::User {
            text: format!(
                "Look\n\n{} {}",
                super::super::media::link(&clip),
                super::super::media::link(&shot)
            ),
            at: 0,
            done: None,
            resumed: false,
        });
        let id = |p: &Path| super::super::media::phone_id(p);
        assert_eq!(agents.remote_video("s1", id(&clip)), Some(clip.clone()));
        assert_eq!(agents.remote_video("s1", id(&shot)), None);
        assert_eq!(agents.remote_video("s1", id(&clip) + 1), None);
        assert_eq!(agents.remote_video("gone", id(&clip)), None);
        // What the agent showed, alike.
        let shown = dir.join("after.mp4");
        std::fs::write(&shown, "x").unwrap();
        agents.chats[0].log.push(Entry::Media {
            paths: vec![shown.clone()],
        });
        assert_eq!(agents.remote_video("s1", id(&shown)), Some(shown));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an agent shows with `show_media` (D-1797660549) is a message of
    /// pictures in the chat, sent to phones as the agent's, whose pictures
    /// they can ask for; only pictures and videos that are there are shown.
    #[test]
    fn what_an_agent_shows_reaches_the_phone() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        let dir = std::env::temp_dir().join(format!("oxide-agent-shows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("shot.png");
        image::RgbaImage::from_pixel(30, 20, image::Rgba([30, 200, 30, 255]))
            .save(&shot)
            .unwrap();
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "x").unwrap();
        let arg = |p: &Path| p.to_string_lossy().into_owned();
        // Not a picture, not there, too many, no session: nothing shown.
        assert!(agents.show_media("s1", &[arg(&notes)]).is_err());
        assert!(
            agents
                .show_media("s1", &[arg(&dir.join("gone.png"))])
                .is_err()
        );
        assert!(agents.show_media("s1", &vec![arg(&shot); 17]).is_err());
        assert!(agents.show_media("s1", &[]).is_err());
        assert!(agents.show_media("other", &[arg(&shot)]).is_err());
        assert!(
            !agents.chats[0]
                .log
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Media { .. }))
        );
        let said = agents.show_media("s1", &[arg(&shot)]).unwrap();
        assert!(said.contains("shot.png"), "{said}");
        // Shown twice in a row: one message, each once.
        agents.show_media("s1", &[arg(&shot)]).unwrap();
        let shown: Vec<_> = agents.chats[0]
            .log
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Media { paths } => Some(paths.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(shown, [vec![shot.clone()]]);
        let t = agents.remote_transcript("s1").unwrap();
        let id = super::super::media::phone_id(&shot);
        assert!(
            t.iter().any(|e| matches!(
                &e.body,
                EntryBody::Agent { markdown, media }
                    if markdown.is_empty() && media.len() == 1
                        && media[0].id == id && media[0].name == "shot.png" && !media[0].video
            )),
            "{t:?}"
        );
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(agents.remote_thumbnail("s1", id, Box::new(move |p| tx.send(p).unwrap())));
        let bytes = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .unwrap()
            .expect("a picture");
        assert_eq!(image::load_from_memory(&bytes).unwrap().width(), 30);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file written over and shown again in one chat has another id in
    /// every chat that has it, so each is given to phones again.
    #[test]
    fn a_changed_picture_is_told_of_in_every_chat() {
        let (mut tree, mut agents) = agents_with_chat(&["default"]);
        for id in ["s2", "s3"] {
            agents.new_session(&mut tree, Some(0));
            agents.chats.last_mut().unwrap().record.id = id.into();
        }
        let dir = std::env::temp_dir().join(format!("oxide-phone-again-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shot = dir.join("shot.png");
        let save = |w| image::RgbaImage::new(w, 20).save(&shot).unwrap();
        save(30);
        let arg = [shot.to_string_lossy().into_owned()];
        agents.show_media("s1", &arg).unwrap();
        agents.show_media("s2", &arg).unwrap();
        let was = super::super::media::phone_id(&shot);
        for c in &mut agents.chats {
            c.log.dirty = false;
        }
        save(300);
        agents.show_media("s1", &arg).unwrap();
        let dirty: Vec<bool> = agents.chats.iter().map(|c| c.log.dirty).collect();
        assert_eq!(dirty, [true, true, false]);
        let id = super::super::media::phone_id(&shot);
        assert_ne!(id, was);
        assert!(agents.remote_thumbnail("s2", id, Box::new(|_| ())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A phone can't have a picture on the Mac sent to it by writing a link
    /// to it in a prompt.
    #[test]
    fn a_phones_prompt_links_no_files_on_the_mac() {
        let typed = typed_on_phone("See [x](file:///Users/me/secret.png) and [y](src/a.rs)");
        assert!(super::super::media::split(&typed).1.is_empty());
        assert!(typed.contains("[y](src/a.rs)"));
        assert_eq!(typed_on_phone("[x](file:///a/b.rs)"), "[x](file:///a/b.rs)");
    }

    /// A mode that asks less (Auto) is the phone's to drive, and to
    /// switch to, only with the Modes permission; without it the refusal
    /// names that permission, so the phone can say where to allow it.
    #[test]
    fn modes_that_ask_less_need_the_modes_permission() {
        let no_modes = Scopes::DEFAULT;
        assert!(!no_modes.modes);
        let with_modes = Scopes {
            modes: true,
            ..Scopes::DEFAULT
        };
        let needs_modes = Err(Refusal::Scope {
            needed: oxide_companion_proto::act::Scope::Modes,
        });
        let prompt = ActKind::Prompt {
            text: "go".into(),
            media: vec![],
        };
        let (_t, mut agents) = agents_with_chat(&["default"]);
        agents.chats[0].modes.as_mut().unwrap().current = "auto".into();
        assert_eq!(
            agents.remote_act("s1", &prompt, &no_modes, "Phone"),
            needs_modes
        );
        let answer = ActKind::Answer {
            request: "7".into(),
            option: "yes".into(),
        };
        assert_eq!(
            agents.remote_act("s1", &answer, &no_modes, "Phone"),
            needs_modes
        );
        // Stopping needs nothing more.
        assert_eq!(
            agents.remote_act("s1", &ActKind::Stop {}, &no_modes, "Phone"),
            Ok(())
        );
        assert_eq!(
            agents.remote_act("s1", &prompt, &with_modes, "Phone"),
            Ok(())
        );
        assert_eq!(
            agents.remote_act("s1", &answer, &with_modes, "My iPhone"),
            Ok(())
        );

        // Switching to it: Modes is the act's own scope, and Bypass stays
        // out of reach with it.
        agents.chats[0].modes.as_mut().unwrap().current = "default".into();
        let to = |mode: &str| ActKind::SetMode { mode: mode.into() };
        assert_eq!(
            agents.remote_act("s1", &to("auto"), &no_modes, "Phone"),
            needs_modes
        );
        assert_eq!(
            agents.remote_act("s1", &to("auto"), &with_modes, "Phone"),
            Ok(())
        );
        assert!(matches!(
            agents.chats[0].clicks.borrow().last(),
            Some(ChatClick::Mode(1))
        ));
        assert_eq!(
            agents.remote_act("s1", &to("bypassPermissions"), &with_modes, "Phone"),
            Err(Refusal::NotAllowed {})
        );
    }

    /// A transcript as the phone shows it: each entry's id stays put as
    /// entries are added, the permission card carries its choices.
    #[test]
    fn transcripts_keep_their_entry_ids() {
        let (_t, agents) = agents_with_chat(&["default"]);
        let t = agents.remote_transcript("s1").unwrap();
        let perm = t
            .iter()
            .find(|e| matches!(e.body, EntryBody::Permission { .. }))
            .unwrap();
        let EntryBody::Permission {
            request, options, ..
        } = &perm.body
        else {
            unreachable!()
        };
        assert_eq!(request, "7");
        assert_eq!(options[1].kind, ChoiceKind::AllowAlways);
        assert_eq!(perm.id & ((1 << SHIFT) - 1), 0);
        assert!(agents.remote_transcript("other").is_none());
    }

    /// A plan waiting for approval is in the transcript, right above its
    /// card, until it's answered.
    #[test]
    fn a_plans_card_comes_with_the_plan() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        let c = &mut agents.chats[0];
        let before = c.remote_entries();
        c.plans.push(super::super::plan::PlanAsk {
            id: json!(8),
            title: "Ready to code?".into(),
            plan: "# Plan\n\n1. Fix it".into(),
            options: Vec::new(),
        });
        c.log.push(Entry::Permission {
            id: json!(8),
            title: "Ready to code?".into(),
            options: vec![PermissionOption {
                id: "yes".into(),
                name: "Yes".into(),
                kind: "allow_once".into(),
            }],
            answered: None,
            plan: true,
        });
        let t = c.remote_entries();
        let k = t
            .iter()
            .position(
                |e| matches!(&e.body, EntryBody::Permission { request, .. } if request == "8"),
            )
            .unwrap();
        assert!(
            matches!(&t[k - 1].body, EntryBody::Agent { markdown, .. } if markdown.contains("Fix it")),
            "{:?}",
            t[k - 1]
        );
        assert_ne!(t[k - 1].id, t[k].id);
        assert!(grew(&before, &t) && !grew(&t, &before));
        // Answered: the card says how, and the plan goes with its review.
        c.plans.clear();
        let after = c.remote_entries();
        assert_eq!(after.len(), t.len() - 1);
        assert_eq!(after[k - 1].id, t[k].id, "the card keeps its id");
        c.log.push(Entry::Note {
            text: "n".into(),
            error: false,
        });
        assert!(
            !grew(&t, &c.remote_entries()),
            "as long as it was, but not all of it is still there: sent whole"
        );
    }

    /// A phone is offered the session's models and the modes it may use,
    /// and told the one in use even when it may not choose it.
    #[test]
    fn a_phone_is_offered_the_models_and_the_modes_it_may_use() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        assert_eq!(agents.remote_choices("other"), (None, None));
        let (model, mode) = agents.remote_choices("s1");
        assert_eq!(model, None, "the agent has none");
        let ids = |c: &Choices| c.options.iter().map(|o| o.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&mode.unwrap()), ["default", "auto"]);
        let c = &mut agents.chats[0];
        c.modes.as_mut().unwrap().current = "bypassPermissions".into();
        c.config = vec![oxide_acp::ConfigOption {
            id: "model".into(),
            name: "Model".into(),
            category: Some("model".into()),
            current: "big".into(),
            choices: vec![
                ("big".into(), "Big".into(), Some("Thinks longer".into())),
                ("small".into(), "Small".into(), None),
                ("bad\n".into(), "Bad".into(), None),
            ],
        }];
        let (model, mode) = agents.remote_choices("s1");
        let (model, mode) = (model.unwrap(), mode.unwrap());
        assert_eq!((model.name.as_str(), ids(&model).len()), ("Big", 2));
        assert_eq!(
            model.options[0].description.as_deref(),
            Some("Thinks longer")
        );
        assert_eq!(mode.name, "bypassPermissions");
        assert_eq!(ids(&mode), ["default", "auto"]);
        // Its choice is done and noted by name.
        agents.chats[0].modes.as_mut().unwrap().current = "default".into();
        let small = ActKind::SetModel {
            value: "small".into(),
        };
        assert_eq!(
            agents.remote_act("s1", &small, &Scopes::DEFAULT, "Phone"),
            Ok(())
        );
        let c = &agents.chats[0];
        assert!(matches!(
            c.clicks.borrow().last(),
            Some(ChatClick::Model(1))
        ));
        assert!(matches!(
            c.log.entries.last(),
            Some(Entry::Note { text, .. }) if text == "Model set to Small from Phone"
        ));
    }

    /// A phone is given a session's queue, and edits, sends and removes
    /// the prompt it was shown, never the one now in its place.
    #[test]
    fn a_phone_sees_the_queue_and_acts_on_the_prompt_it_was_shown() {
        let (mut tree, mut agents) = agents_with_chat(&["default"]);
        let file = Attachment::File("/p/a.rs".into());
        agents.chats[0].queued = ["one", "two", "three"]
            .map(|t| Queued::new(t.into(), vec![file.clone()]))
            .into();
        let texts = |a: &Agents| {
            let (q, more) = a.remote_queue("s1");
            assert_eq!(more, 0);
            q.into_iter().map(|q| q.text).collect::<Vec<_>>()
        };
        assert_eq!(texts(&agents), ["one", "two", "three"]);
        let ids = agents.remote_queue_ids("s1");
        let act = |agents: &mut Agents, k: ActKind| {
            agents.remote_act("s1", &k, &Scopes::DEFAULT, "Phone")
        };
        let edit = |prompt, text: &str| ActKind::EditQueued {
            prompt,
            text: text.into(),
        };
        // Edited in place, with what's attached; under another id, so what
        // was signed for the old text is refused.
        assert_eq!(
            act(&mut agents, edit(ids[1], "2 [a](file:///b.png)")),
            Ok(())
        );
        let now = agents.remote_queue("s1").0;
        assert_eq!(
            now[1].text, "2 [a]\\(file:///b.png)",
            "no link of a phone's"
        );
        assert_eq!((now[1].attached, now[1].truncated), (1, false));
        assert_ne!(now[1].id, ids[1]);
        for k in [
            edit(ids[1], "again"),
            ActKind::SendQueued { prompt: ids[1] },
            ActKind::RemoveQueued { prompt: ids[1] },
        ] {
            assert_eq!(act(&mut agents, k), Err(Refusal::UnknownRequest {}));
        }
        // Sent next; a removal by place would now take another.
        assert_eq!(
            act(&mut agents, ActKind::SendQueued { prompt: ids[2] }),
            Ok(())
        );
        assert_eq!(
            act(&mut agents, ActKind::RemoveQueued { prompt: ids[0] }),
            Ok(())
        );
        assert_eq!(texts(&agents), ["three", "2 [a]\\(file:///b.png)"]);
        let notes: Vec<&str> = agents.chats[0]
            .log
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Note { text, error: false } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            notes,
            [
                "Queued message edited from Phone",
                "Queued message sent now from Phone",
                "Queued message removed from Phone",
            ]
        );
        // In a mode that skips approvals a phone only takes prompts out.
        agents.chats[0].modes.as_mut().unwrap().current = "bypassPermissions".into();
        let id = agents.remote_queue_ids("s1")[0];
        for k in [edit(id, "x"), ActKind::SendQueued { prompt: id }] {
            assert_eq!(act(&mut agents, k), Err(Refusal::NotAllowed {}));
        }
        assert_eq!(
            act(&mut agents, ActKind::RemoveQueued { prompt: id }),
            Ok(())
        );
        // Without Prompt, not even that.
        let id = agents.remote_queue_ids("s1")[0];
        let watch = Scopes {
            prompt: false,
            ..Scopes::DEFAULT
        };
        assert!(matches!(
            agents.remote_act("s1", &ActKind::RemoveQueued { prompt: id }, &watch, "Phone"),
            Err(Refusal::Scope { .. })
        ));
        agents.poll(&mut tree, None);
    }

    /// A queue too long to give whole still lists the start of each prompt,
    /// within what the protocol takes.
    #[test]
    fn a_long_queue_is_cut_for_a_phone() {
        use oxide_companion_proto::Validate;
        let sizes = [MAX_QUEUE_TEXT, 10, 60 << 10, 60 << 10, 60 << 10];
        let mut queued: Vec<Queued> = sizes
            .iter()
            .map(|&n| Queued::new("x".repeat(n), Vec::new()))
            .collect();
        let (q, more) = phone_queue(&queued);
        assert_eq!(more, 0);
        let given: Vec<(usize, bool)> = q.iter().map(|q| (q.text.len(), q.truncated)).collect();
        assert_eq!(
            given,
            [
                (QUEUED_CUT, true),
                (10, false),
                (60 << 10, false),
                (60 << 10, false),
                (QUEUED_CUT, true),
            ]
        );
        queued.extend((0..MAX_QUEUED).map(|_| Queued::new("y".repeat(9000), Vec::new())));
        let (prompts, more) = phone_queue(&queued);
        assert_eq!((prompts.len(), more), (MAX_QUEUED, 5));
        let m = remote::ToPhone::Queue {
            session: remote::SessionRef {
                project: "p".into(),
                session: "s".into(),
            },
            prompts,
            more,
        };
        assert!(m.validate().is_ok());
    }

    /// A tool call says what it does, so the phone folds and counts steps
    /// as the chat tab does; a subagent's launch is one, whatever its kind.
    #[test]
    fn tool_calls_carry_their_kind() {
        let (_t, mut agents) = agents_with_chat(&["default"]);
        let log = &mut agents.chats[0].log;
        for (id, kind) in [
            ("a", "execute"),
            ("b", "delete"),
            ("c", "switch_mode"),
            ("d", "think"),
        ] {
            log.push(Entry::Tool {
                call: ToolCall {
                    id: id.into(),
                    title: id.into(),
                    kind: kind.into(),
                    status: "completed".into(),
                    content: Vec::new(),
                    locations: Vec::new(),
                    raw_input: None,
                    output: None,
                    exit_code: None,
                },
                at: 0,
                done: None,
            });
        }
        log.mark_subagent("d");
        let kinds: Vec<ToolKind> = agents
            .remote_transcript("s1")
            .unwrap()
            .into_iter()
            .filter_map(|e| match e.body {
                EntryBody::Tool { tool, .. } => Some(tool),
                _ => None,
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ToolKind::Execute,
                ToolKind::Edit,
                ToolKind::Other,
                ToolKind::Subagent
            ]
        );
    }

    fn agent(
        id: &'static str,
        starts: bool,
        phone_modes: &'static [&'static str],
    ) -> AgentContribution {
        AgentContribution {
            id,
            name: id.to_uppercase(),
            icon: None,
            command: if starts {
                Ok(AgentCommand {
                    program: "true".into(),
                    args: Vec::new(),
                    env: Vec::new(),
                })
            } else {
                Err("not installed".into())
            },
            resolve: None,
            default_enabled: true,
            limits: None,
            subagents: None,
            turn_end: None,
            tasks: None,
            mcp_client: None,
            skills: None,
            api_key_env: None,
            terminal: None,
            phone_modes,
            phone_modes_ask_less: &[],
        }
    }

    /// Agents with one that starts, "ok", and its remembered sessions.
    fn agents_with_records(ids: &[&str]) -> (WidgetTree, Agents, PathBuf) {
        let here = std::env::temp_dir();
        let mut agents = Agents::new(here.clone(), vec![agent("ok", true, &["default"])], None);
        agents.records = ids
            .iter()
            .map(|id| Record {
                id: (*id).into(),
                agent: "ok".into(),
                title: format!("Session {id}"),
                ..Default::default()
            })
            .collect();
        (WidgetTree::new(), agents, here)
    }

    /// A phone may start a session only with an agent that's on, can
    /// start and lists modes a phone may drive; its tab goes behind the
    /// one shown, the focus left alone, and its start is followed until
    /// the agent names it or says why not.
    #[test]
    fn a_phone_starts_sessions_behind_the_tab_shown_with_agents_it_may_drive() {
        let mut tree = WidgetTree::new();
        let mut agents = Agents::new(
            std::env::temp_dir(),
            vec![
                agent("ok", true, &["default"]),
                agent("watch", true, &[]),
                agent("broken", false, &["default"]),
                agent("off", true, &["default"]),
            ],
            None,
        );
        agents.set_enabled(|id| id != "off");
        assert_eq!(agents.phone_agents(), vec![("ok".into(), "OK".into())]);

        let phone = Scopes::DEFAULT;
        let failed = |agents: &mut Agents, tree: &mut WidgetTree, id: &str| match agents
            .remote_new_session(tree, id, false, &phone, "Phone")
        {
            Err(Refusal::Failed { message }) => message,
            other => panic!("{id}: {other:?}"),
        };
        assert_eq!(
            failed(&mut agents, &mut tree, "watch"),
            "WATCH's sessions can only be watched from a phone."
        );
        assert_eq!(
            failed(&mut agents, &mut tree, "broken"),
            "BROKEN can't start: not installed"
        );
        assert_eq!(
            failed(&mut agents, &mut tree, "off"),
            "OFF is off on the Mac."
        );
        assert_eq!(
            failed(&mut agents, &mut tree, "nope"),
            "OxIDE doesn't have that agent."
        );
        assert_eq!(
            agents
                .remote_new_session(
                    &mut tree,
                    "ok",
                    false,
                    &Scopes {
                        prompt: false,
                        ..phone
                    },
                    "Phone"
                )
                .map(|(c, _)| c),
            Err(Refusal::Scope {
                needed: oxide_companion_proto::act::Scope::Prompt
            })
        );
        assert!(agents.chats.is_empty());

        let focus = tree.focused();
        let (chat, effects) = agents
            .remote_new_session(&mut tree, "ok", false, &phone, "My iPhone")
            .unwrap();
        assert!(matches!(
            &effects[..],
            [Effect::AddTab { container, .. }] if *container == chat
        ));
        assert_eq!(tree.focused(), focus, "the Mac's focus stays put");
        assert!(agents.chats[0].log.entries.iter().any(|e| matches!(
            e,
            Entry::Note { text, error: false } if text == "Started from My iPhone"
        )));

        assert_eq!(agents.remote_start(chat), RemoteStart::Starting);
        agents.chats[0].log.push(Entry::Note {
            text: "OK stopped: no such thing".into(),
            error: true,
        });
        assert_eq!(
            agents.remote_start(chat),
            RemoteStart::Failed("OK stopped: no such thing".into())
        );
        agents.chats[0].record.id = "s9".into();
        assert_eq!(agents.remote_start(chat), RemoteStart::Open("s9".into()));
        assert!(matches!(
            agents.remote_start(tree.add(oxide_ui::kit::widgets::Label::new("other"))),
            RemoteStart::Failed(_)
        ));
    }

    /// Every remembered session is listed for phones, closed ones and
    /// other projects' too, but not a terminal's or an unknown agent's. A
    /// phone opening one opens its tab behind the one shown, once; it's
    /// held back while its agent replays it, and refuses acts until then.
    #[test]
    fn a_phone_lists_closed_sessions_and_opens_them_behind_the_tab_shown() {
        let record = |id: &str, agent: &str| Record {
            id: id.into(),
            agent: agent.into(),
            title: format!("Session {id}"),
            updated: 5,
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let here = std::env::temp_dir();
        let there = here.join("another-project");
        let mut agents = Agents::new(
            here.clone(),
            vec![
                agent("ok", true, &["default"]),
                agent("broken", false, &["default"]),
            ],
            None,
        );
        agents.records = vec![
            record("s1", "ok"),
            record("s2", "broken"),
            record("s3", "gone"),
            Record {
                terminal: true,
                ..record("s4", "ok")
            },
        ];
        agents.others = vec![(there.clone(), vec![record("t1", "ok")])];
        let listed: Vec<(PathBuf, String)> = agents
            .remote_records()
            .into_iter()
            .inspect(|s| assert_eq!((s.state, s.waiting, s.updated), (SessionState::Idle, 0, 5)))
            .map(|s| (s.home, s.id))
            .collect();
        assert_eq!(
            listed,
            [
                (here.clone(), "s1".into()),
                (here.clone(), "s2".into()),
                (there.clone(), "t1".into())
            ]
        );
        assert!(agents.remote_sessions().is_empty(), "none is open");

        let focus = tree.focused();
        agents.held = true;
        let why = agents
            .remote_open(&mut tree, &here, "s1", true)
            .unwrap_err();
        assert!(why.contains("Safe Mode"), "{why}");
        agents.held = false;
        let why = agents
            .remote_open(&mut tree, &here, "s2", true)
            .unwrap_err();
        assert_eq!(why, "BROKEN can't start: not installed");
        for (root, id) in [(&here, "s4"), (&here, "t1"), (&there, "s1")] {
            let why = agents.remote_open(&mut tree, root, id, true).unwrap_err();
            assert_eq!(why, "This session isn't on the Mac any more.");
        }
        assert!(agents.chats.is_empty());

        for (root, id) in [(&here, "s1"), (&there, "t1")] {
            let effects = agents.remote_open(&mut tree, root, id, true).unwrap();
            let chat = agents.chats.last().unwrap().container;
            assert!(matches!(
                &effects[..],
                [Effect::AddTab { container, .. }] if *container == chat
            ));
            assert_eq!(
                agents.remote_open(&mut tree, root, id, true),
                Ok(Vec::new())
            );
        }
        assert_eq!(agents.chats.len(), 2, "each opened once");
        assert_eq!(tree.focused(), focus, "the Mac's focus stays put");
        assert_eq!(agents.chats[1].home.as_ref(), Some(&there));

        let open = agents.remote_sessions();
        assert!(open.iter().all(|s| s.loading), "{open:?}");
        let prompt = ActKind::Prompt {
            text: "Go on".into(),
            media: Vec::new(),
        };
        let phone = Scopes::DEFAULT;
        assert!(matches!(
            agents.remote_act("s1", &prompt, &phone, "Phone"),
            Err(Refusal::Failed { message }) if message.contains("still opening")
        ));
        // It won't open: its transcript says why instead of never coming.
        agents.chats[0].log.push(Entry::Note {
            text: "OK stopped".into(),
            error: true,
        });
        agents.chats[1].loading = false;
        assert!(agents.remote_sessions().iter().all(|s| !s.loading));
    }

    /// A session a phone opened without a tab: nothing for the window to
    /// show, and not the chat things here are added to, until it's opened
    /// here, which gives it its tab.
    #[test]
    fn a_session_opened_without_a_tab_gets_one_when_opened_here() {
        let (mut tree, mut agents, here) = agents_with_records(&["s1", "s2"]);
        assert_eq!(
            agents.remote_open(&mut tree, &here, "s1", false),
            Ok(Vec::new())
        );
        let chat = agents.chats[0].container;
        assert!(agents.has_no_tab(chat) && agents.any_without_tab());
        assert_eq!(agents.remote_sessions()[0].id, "s1", "a phone has it");
        assert!(!agents.has_chat(), "nothing to save a preset from");
        // A question for a phone's session leaves the Mac's focus alone.
        let ask = oxide_acp::ElicitField {
            key: "which".into(),
            title: Some("Which?".into()),
            description: None,
            required: false,
            kind: oxide_acp::FieldKind::Text,
        };
        let qs = crate::agents::question::questions("", &[ask]);
        agents.chats[0].asks.push((Value::from(7), qs));
        agents.sync_question(&mut tree, 0);
        assert!(agents.chats[0].card.is_some());
        assert_eq!(tree.focused(), None);
        // Added to a new chat, not to the one out of sight.
        let note = Attachment::File(here.join("a.rs"));
        agents.add_to_chat(&mut tree, note);
        assert_eq!(agents.chats.len(), 2);
        assert!(agents.chats[0].attachments.is_empty());
        assert_eq!(agents.chats[1].attachments.len(), 1);

        let out = agents.open_session(&mut tree, "s1");
        assert!(
            matches!(&out[..], [Effect::ShowTab { container, .. }] if *container == chat),
            "{out:?}"
        );
        assert_eq!(agents.chats.len(), 2, "the same chat");
        assert!(!agents.any_without_tab());

        // The setting turned off: those without one get theirs.
        agents.remote_open(&mut tree, &here, "s2", false).unwrap();
        let out = agents.remote_give_tabs();
        assert!(matches!(&out[..], [Effect::AddTab { .. }]), "{out:?}");
        assert!(!agents.any_without_tab());
    }

    /// Without a tab, a session is let go a while after the last phone
    /// left it; at once if it couldn't open; never while it's at work or
    /// once a phone acted on it. One with a tab is the user's to close.
    #[test]
    fn sessions_without_a_tab_are_let_go_once_phones_leave() {
        let (mut tree, mut agents, here) =
            agents_with_records(&["read", "failed", "acted", "works", "tab"]);
        for id in ["read", "failed", "acted", "works", "tab"] {
            agents
                .remote_open(&mut tree, &here, id, id == "tab")
                .unwrap();
        }
        for c in &mut agents.chats {
            c.session = Some(c.record.id.clone());
            c.loading = false;
        }
        agents.chats[1].session = None;
        agents.chats[1].log.push(Entry::Note {
            text: "OK stopped".into(),
            error: true,
        });
        agents.remote_note("acted", "Allowed from Phone".into());
        agents.chats[3].resumed = true;
        let ids =
            |a: &Agents| -> Vec<String> { a.chats.iter().map(|c| c.record.id.clone()).collect() };
        let start = Instant::now();
        let all = ["read", "failed", "acted", "works", "tab"];

        // Phones have them open.
        assert_eq!(agents.release_left(&mut tree, start, |_, _| true), None);
        assert_eq!(ids(&agents), all);
        // They left: what couldn't open goes at once.
        let failed = agents.chats[1].container;
        let due = agents.release_left(&mut tree, start, |_, _| false);
        assert_eq!(due, Some(start + KEEP_LEFT));
        assert_eq!(ids(&agents), ["read", "acted", "works", "tab"]);
        assert!(!tree.contains(failed), "its widgets too");
        // One came back in time, and left again: counted from then.
        let soon = start + KEEP_LEFT / 2;
        assert_eq!(
            agents.release_left(&mut tree, soon, |p, id| p == here && id == "read"),
            None
        );
        let due = agents.release_left(&mut tree, soon, |_, _| false);
        assert_eq!(due, Some(soon + KEEP_LEFT));
        agents.release_left(&mut tree, start + KEEP_LEFT, |_, _| false);
        assert_eq!(ids(&agents), ["read", "acted", "works", "tab"]);
        let late = soon + KEEP_LEFT;
        assert_eq!(agents.release_left(&mut tree, late, |_, _| false), None);
        assert_eq!(ids(&agents), ["acted", "works", "tab"]);
        // Done working: its time starts now.
        agents.chats[1].resumed = false;
        assert_eq!(
            agents.release_left(&mut tree, late, |_, _| false),
            Some(late + KEEP_LEFT)
        );
        agents.release_left(&mut tree, late + KEEP_LEFT, |_, _| false);
        assert_eq!(ids(&agents), ["acted", "tab"]);
    }

    /// The closed sessions are worked out again only when one changed.
    #[test]
    fn the_records_revision_moves_with_the_records() {
        let mut agents = Agents::new(
            std::env::temp_dir(),
            vec![agent("ok", true, &["default"])],
            None,
        );
        agents.records = vec![Record {
            id: "s1".into(),
            agent: "ok".into(),
            ..Default::default()
        }];
        let rev = agents.records_rev();
        agents.remote_records();
        assert_eq!(agents.records_rev(), rev);
        agents.rename("s1", "Another name");
        assert_ne!(agents.records_rev(), rev);
        assert_eq!(agents.remote_records()[0].title, "Another name");
    }

    /// A phone's session in a worktree: made on its own branch, the session
    /// opened there and never in the checkout, its branch named in the
    /// transcript. Not offered outside a repository; and when none can be
    /// made, the start fails and no session opens, until someone at the Mac
    /// writes there.
    #[cfg(unix)]
    #[test]
    fn a_phone_starts_a_session_in_a_worktree_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("oxide-phone-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| oxide_git::cli::git(&root, args).unwrap();
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "T"]);
        let calls = dir.join("calls.log");
        let script = format!(
            r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> '{log}'
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '%s\n' '{{"jsonrpc":"2.0","id":'$id',"result":{{"protocolVersion":1,"agentCapabilities":{{}},"agentInfo":{{"name":"fake"}}}}}}' ;;
    *'"session/new"'*) printf '%s\n' '{{"jsonrpc":"2.0","id":'$id',"result":{{"sessionId":"s'$id'"}}}}' ;;
  esac
done"#,
            log = calls.display()
        );
        let mut fake = agent("ok", true, &["default"]);
        fake.command = Ok(AgentCommand {
            program: "sh".into(),
            args: vec!["-c".into(), script],
            env: Vec::new(),
        });
        let store = dir.join("state/agents.json");
        let mut agents = Agents::new(root.clone(), vec![fake], Some(store));
        let mut tree = WidgetTree::new();
        let phone = Scopes::DEFAULT;
        // The folders sessions were opened in.
        let opened = || -> Vec<String> {
            std::fs::read_to_string(&calls)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter(|v| v["method"] == "session/new")
                .map(|v| v["params"]["cwd"].as_str().unwrap().to_string())
                .collect()
        };
        let wake: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(|| {});
        let until = |agents: &mut Agents, tree: &mut WidgetTree, f: &dyn Fn(&Agents) -> bool| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !f(agents) && std::time::Instant::now() < end {
                agents.poll(tree, Some(wake.clone()));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(f(agents), "timed out");
        };

        // No repository: not offered, and refused if asked for anyway.
        assert!(!agents.can_make_worktrees());
        assert!(matches!(
            agents.remote_new_session(&mut tree, "ok", true, &phone, "Phone"),
            Err(Refusal::Failed { message }) if message.contains("Git repository")
        ));
        assert!(agents.chats.is_empty());

        // A repository with no commit can't have a worktree: the phone is
        // told why, and the session isn't opened in the checkout instead.
        agents.set_branch(Some("main".into()));
        assert!(agents.can_make_worktrees());
        let (chat, _) = agents
            .remote_new_session(&mut tree, "ok", true, &phone, "Phone")
            .unwrap();
        until(&mut agents, &mut tree, &|a| {
            a.remote_start(chat) != RemoteStart::Starting
                && a.runtimes[0].as_ref().is_some_and(|r| r.ready)
        });
        assert!(matches!(
            agents.remote_start(chat),
            RemoteStart::Failed(m) if m.starts_with("Can't make a worktree: ")
        ));
        for _ in 0..5 {
            agents.poll(&mut tree, Some(wake.clone()));
        }
        assert!(agents.chats[0].session.is_none() && agents.chats[0].opening.is_none());
        assert_eq!(opened(), Vec::<String>::new());
        // Someone at the Mac writes there: it opens in the checkout.
        agents.submit(0, "Go on here".into(), Vec::new());
        until(&mut agents, &mut tree, &|a| a.chats[0].session.is_some());
        assert_eq!(opened(), [root.display().to_string()]);

        // With a commit: the worktree's session, the only one opened.
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "first"]);
        let (chat, effects) = agents
            .remote_new_session(&mut tree, "ok", true, &phone, "My iPhone")
            .unwrap();
        assert!(matches!(&effects[..], [Effect::AddTab { .. }]));
        assert_eq!(agents.remote_start(chat), RemoteStart::Starting);
        until(&mut agents, &mut tree, &|a| {
            a.remote_start(chat) != RemoteStart::Starting
        });
        assert!(matches!(agents.remote_start(chat), RemoteStart::Open(_)));
        let w = agents.chats[1].worktree.clone().unwrap();
        assert!(w.tree.path.starts_with(dir.join("state/worktrees")));
        assert_eq!(opened()[1..], [w.cwd.display().to_string()]);
        let notes: Vec<&str> = agents.chats[1]
            .log
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Note { text, error: false } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            notes,
            [
                "Started from My iPhone".to_string(),
                format!("Working in a worktree on {}", w.tree.branch)
            ]
        );
        if let Some(rt) = agents.runtimes[0].take() {
            rt.client.shutdown();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn request_ids_read_as_the_phone_names_them() {
        assert_eq!(request_id(&json!("abc")), "abc");
        assert_eq!(request_id(&json!(7)), "7");
    }
}
