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

use oxide_companion_proto::act::{ActKind, FieldAnswer};
use oxide_companion_proto::msg::{
    self as remote, ChoiceKind, EntryBody, MAX_PATCH, MAX_TEXT, MAX_TITLE, PermissionChoice,
    PlanStep, Refusal, Scopes, SessionState, StepStatus, ToolStatus,
};

use super::*;

/// An open session as a phone lists it.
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
}

/// Entry ids: a log entry's index, shifted, so one entry may become
/// several (a tool call and its diffs).
const SHIFT: u32 = 8;
/// The context's usage, last.
const USAGE_ID: u64 = u64::MAX >> 1;

/// A request's id as the phone names it.
fn request_id(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `s` cut to at most `max` bytes, at a character boundary.
fn cut(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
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
    for h in oxide_git::diff::line_changes(old, new) {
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
                        EntryBody::User {
                            text: cut(text, MAX_TEXT),
                        }
                    },
                ),
                Entry::Agent { text } => put(
                    0,
                    EntryBody::Agent {
                        markdown: cut(text, MAX_TEXT),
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
                } => put(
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
                ),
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
                            answered: answered.is_some(),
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
                    },
                ),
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
                })
            })
            .collect()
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
        let drives = !matches!(act, ActKind::Stop {} | ActKind::SetMode { .. });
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
            ActKind::Prompt { text } => {
                self.send_text(i, text);
                format!("Sent from {device}")
            }
            ActKind::SetModel { value } => {
                let c = &self.chats[i];
                let k = c
                    .config
                    .iter()
                    .find(|o| o.category.as_deref() == Some("model"))
                    .and_then(|o| o.choices.iter().position(|(v, _, _)| v == value))
                    .ok_or_else(|| Refusal::Failed {
                        message: "The agent doesn't offer that model.".into(),
                    })?;
                c.clicks.borrow_mut().push(ChatClick::Model(k));
                format!("Model set to {value} from {device}")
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
            // The workbench opens sessions (it has the tree).
            ActKind::NewSession { .. } => {
                return Err(Refusal::Failed {
                    message: "Not a session's act.".into(),
                });
            }
        };
        self.chats[i].log.push(Entry::Note {
            text: note,
            error: false,
        });
        Ok(())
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
            agents.remote_act("s1", &ActKind::Prompt { text: "go".into() }, &all, "Phone"),
            Err(Refusal::NotAllowed {})
        );
        agents.chats[0].modes = None;
        assert_eq!(
            agents.remote_act("s1", &ActKind::Prompt { text: "go".into() }, &all, "Phone"),
            Err(Refusal::NotAllowed {})
        );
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
        let prompt = ActKind::Prompt { text: "go".into() };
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

    #[test]
    fn request_ids_read_as_the_phone_names_them() {
        assert_eq!(request_id(&json!("abc")), "abc");
        assert_eq!(request_id(&json!(7)), "7");
    }
}
