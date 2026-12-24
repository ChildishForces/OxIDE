//! A session's summary and commit message, written by its agent out of
//! sight (D-1077, the maintainer's choice): the session is forked, the fork asked,
//! its answer taken, and the fork deleted, so the agent knows why it made
//! its changes and the session's transcript and context stay as they
//! were. An agent that can't fork is asked in a new session instead,
//! given the changes (and, for a summary, the conversation). The Commit
//! window's Generate asks the default agent about its ticked changes the
//! same way.
//!
//! A hidden session may not change anything: its permission requests are
//! refused (it has no chat to ask in), its writes through OxIDE are
//! refused, its questions declined, and it's put in a mode that plans or
//! asks rather than edits when the agent has one.

use super::*;

/// What a hidden session is asked to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Summary,
    CommitMessage,
}

impl Ask {
    pub(super) fn what(self) -> &'static str {
        match self {
            Ask::Summary => "a summary",
            Ask::CommitMessage => "a commit message",
        }
    }
}

/// A hidden session at work.
pub(super) struct Side {
    /// Its agent's runtime (`Agents::runtimes`): the chat's for a fork.
    slot: usize,
    ask: Ask,
    /// The session it's about (its record's id), if one.
    about: Option<String>,
    /// The files a commit message is for (ticked in the Commit window).
    files: Vec<PathBuf>,
    /// Where it works.
    cwd: PathBuf,
    /// A new session still to be started once the agent is ready (not a
    /// fork).
    fresh: bool,
    opening: Option<RequestId>,
    session: Option<String>,
    turn: Option<RequestId>,
    /// What it's asked once it's open.
    prompt: String,
    /// Its answer so far.
    text: String,
}

/// The longest diff or conversation put in a prompt (characters).
const MAX_CONTEXT: usize = 60_000;

const NO_TOOLS: &str =
    "Don't use any tools, and don't change any files: answer from what you already know.";

/// What a fork of the session is asked.
fn fork_prompt(ask: Ask, files: &[String]) -> String {
    match ask {
        Ask::Summary => format!(
            "Summarize this session for someone catching up on it: what was asked, what was changed and why, and anything left open. Reply in Markdown, in under 200 words, with nothing before or after the summary. {NO_TOOLS}"
        ),
        Ask::CommitMessage => format!(
            "Write a git commit message for the changes made in this session{}. Reply with the message alone: a summary line under 72 characters in the imperative mood, a blank line, then a short body saying what changed and why, wrapped at 72 characters. No code fences or quotes around it. {NO_TOOLS}",
            if files.is_empty() {
                String::new()
            } else {
                format!(" (to {})", files.join(", "))
            }
        ),
    }
}

/// What a new session is asked, given the changes (a diff) and, for a
/// summary, the conversation.
fn fresh_prompt(ask: Ask, diff: &str, conversation: &str) -> String {
    let diff = cut(diff, MAX_CONTEXT);
    match ask {
        Ask::Summary => format!(
            "Summarize this coding session for someone catching up on it: what was asked, what was changed and why, and anything left open. Reply in Markdown, in under 200 words, with nothing before or after the summary. {NO_TOOLS}\n\nThe conversation:\n\n{}\n\nThe changes:\n\n```diff\n{diff}\n```",
            cut(conversation, MAX_CONTEXT / 2)
        ),
        Ask::CommitMessage => format!(
            "Write a git commit message for this diff. Reply with the message alone: a summary line under 72 characters in the imperative mood, a blank line, then a short body saying what changed and why, wrapped at 72 characters. No code fences or quotes around it. {NO_TOOLS}\n\n```diff\n{diff}\n```"
        ),
    }
}

/// `text` cut to `max` characters (on a character's boundary), saying so.
fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}\n… (cut short)", &text[..at]),
        None => text.to_string(),
    }
}

/// An answer as it's used: trimmed, without a code fence around it.
pub(super) fn cleaned(text: &str) -> String {
    let t = text.trim();
    let t = match t.strip_prefix("```") {
        Some(rest) => {
            // The fence's language word, then the body to the closing one.
            let body = rest.split_once('\n').map_or("", |(_, b)| b);
            body.trim_end().strip_suffix("```").unwrap_or(body)
        }
        None => t,
    };
    t.trim().to_string()
}

/// A mode for a hidden session: one that plans, asks or reads rather
/// than edits, if the agent has one.
fn quiet_mode(modes: &Modes) -> Option<String> {
    let quiet = |m: &oxide_acp::Mode| {
        let words = format!("{} {}", m.id, m.name).to_lowercase();
        ["plan", "ask", "read"].iter().any(|w| words.contains(w))
    };
    modes
        .available
        .iter()
        .find(|m| quiet(m))
        .map(|m| m.id.clone())
}

impl Agents {
    /// Ask session `id`'s agent for `ask` (its menu in Agent Sessions,
    /// its chat's ▾): opened first if it isn't.
    /// Another project's session (`project`, D-1084) is opened here.
    pub fn ask_session(
        &mut self,
        tree: &mut WidgetTree,
        project: Option<&Path>,
        id: &str,
        ask: Ask,
    ) -> Vec<Effect> {
        let home = project.filter(|p| *p != self.root).map(Path::to_path_buf);
        let find = |a: &Self| {
            a.chats
                .iter()
                .position(|c| c.home == home && c.record.id == id)
        };
        let mut out = Vec::new();
        if find(self).is_none() {
            out.extend(match &home {
                Some(root) => self.open_away(tree, root, id),
                None => self.open_session(tree, id),
            });
        }
        if let Some(i) = find(self) {
            out.extend(self.ask(i, ask));
        }
        out
    }

    /// Ask chat `i`'s agent for `ask`: now if its session is ready, else
    /// once it is.
    pub fn ask(&mut self, i: usize, ask: Ask) -> Vec<Effect> {
        let Some(c) = self.chats.get_mut(i) else {
            return Vec::new();
        };
        if c.record.terminal {
            return vec![Effect::Notice(
                "A terminal session's agent can't be asked from here".into(),
            )];
        }
        // The Commit window is this project's (D-1084).
        if ask == Ask::CommitMessage && c.home.is_some() {
            return vec![Effect::Notice(
                "Another project's session: write its commit message in its own window".into(),
            )];
        }
        if c.session.is_none() || c.opening.is_some() || c.loading {
            // One that couldn't open is tried again for this.
            c.pending_ask = Some(ask);
            self.try_again(i);
            return vec![Effect::Notice(format!(
                "Asking for {} once the session's ready…",
                ask.what()
            ))];
        }
        self.start_ask(i, ask)
    }

    /// The hidden session for chat `i`'s `ask`: a fork of it, else a new
    /// one given what it changed.
    fn start_ask(&mut self, i: usize, ask: Ask) -> Vec<Effect> {
        let a = self.chats[i].slot;
        let cwd = self.cwd_of(i);
        let Some(rt) = self.runtimes[a].as_ref().filter(|r| r.ready) else {
            self.chats[i].pending_ask = Some(ask);
            return Vec::new();
        };
        let c = &self.chats[i];
        let rel = |p: &Path| {
            p.strip_prefix(&cwd)
                .or_else(|_| p.strip_prefix(self.root_of(i)))
                .unwrap_or(p)
                .display()
                .to_string()
        };
        let files: Vec<String> = c.record.files.iter().map(|f| rel(&f.path)).collect();
        if ask == Ask::CommitMessage && files.is_empty() && c.changes.is_empty() {
            return vec![Effect::Notice(
                "The session hasn't changed any files to commit".into(),
            )];
        }
        let fork = rt.fork_session.then_some(()).and(c.session.clone());
        let (opening, prompt, fresh) = match fork {
            Some(session) => (
                Some(rt.client.fork_session(&session, &cwd)),
                fork_prompt(ask, &files),
                false,
            ),
            None => {
                let diff: String = c
                    .changes
                    .iter()
                    .map(|ch| {
                        let first = ch.steps.first().and_then(|s| s.0.as_deref());
                        let last = ch.steps.last().map(|s| s.1.as_str());
                        oxide_git::patch::unified_text(&rel(&ch.path), first, last)
                    })
                    .collect();
                let conversation: String = c
                    .log
                    .entries
                    .iter()
                    .filter_map(|e| match e {
                        Entry::User {
                            text,
                            resumed: false,
                            ..
                        } => Some(format!("User: {text}\n\n")),
                        Entry::Agent { text } if !text.trim().is_empty() => {
                            Some(format!("Agent: {text}\n\n"))
                        }
                        _ => None,
                    })
                    .collect();
                (
                    Some(rt.client.new_session(&cwd)),
                    fresh_prompt(ask, &diff, &conversation),
                    false,
                )
            }
        };
        let name = self.agents[self.agent_of(a)].name.clone();
        let about = Some(c.record.id.clone()).filter(|id| !id.is_empty());
        let paths = c.record.files.iter().map(|f| f.path.clone()).collect();
        self.sides.push(Side {
            slot: a,
            ask,
            about,
            files: paths,
            cwd,
            fresh,
            opening,
            session: None,
            turn: None,
            prompt,
            text: String::new(),
        });
        vec![Effect::Notice(format!("Asking {name} for {}…", ask.what()))]
    }

    /// A commit message for `diff` (the Commit window's ticked `files`),
    /// from the default agent in a hidden session of its own.
    pub fn generate_commit_message(&mut self, diff: &str, files: Vec<PathBuf>) -> Vec<Effect> {
        if diff.trim().is_empty() {
            return vec![Effect::Notice(
                "Tick the changes to write a commit message for".into(),
            )];
        }
        let Some(a) = self.default_agent() else {
            return vec![Effect::Notice(
                "No coding agent can start (Settings ▸ Tools ▸ AI Agents)".into(),
            )];
        };
        if self
            .sides
            .iter()
            .any(|s| s.ask == Ask::CommitMessage && s.about.is_none())
        {
            return vec![Effect::Notice("A commit message is being written".into())];
        }
        self.sides.push(Side {
            slot: a,
            ask: Ask::CommitMessage,
            about: None,
            files,
            cwd: self.root.clone(),
            fresh: true,
            opening: None,
            session: None,
            turn: None,
            prompt: fresh_prompt(Ask::CommitMessage, diff, ""),
            text: String::new(),
        });
        vec![Effect::Notice(format!(
            "Asking {} for a commit message…",
            self.agents[a].name
        ))]
    }

    /// Whether a hidden session is at work (the Commit window's Generate
    /// spins meanwhile).
    pub fn writing_commit_message(&self) -> bool {
        self.sides
            .iter()
            .any(|s| s.ask == Ask::CommitMessage && s.about.is_none())
    }

    /// An agent added at `at`: the runtimes from there on move up one.
    pub(super) fn shift_sides(&mut self, at: usize) {
        for s in self.sides.iter_mut().filter(|s| s.slot >= at) {
            s.slot += 1;
        }
    }

    /// Whether runtime `a` is wanted for a hidden session.
    pub(super) fn sides_want(&self, a: usize) -> bool {
        self.sides.iter().any(|s| s.slot == a)
    }

    /// Each poll: asks waiting for their chat's session, and new hidden
    /// sessions waiting for their agent.
    pub(super) fn run_asks(&mut self) -> Vec<Effect> {
        let mut out = Vec::new();
        for i in 0..self.chats.len() {
            let c = &self.chats[i];
            let ready = self.runtimes[c.slot].as_ref().is_some_and(|r| r.ready);
            if c.pending_ask.is_some()
                && ready
                && c.session.is_some()
                && c.opening.is_none()
                && !c.loading
            {
                let ask = self.chats[i].pending_ask.take().expect("just seen");
                out.extend(self.start_ask(i, ask));
            }
        }
        for s in &mut self.sides {
            if s.fresh
                && let Some(rt) = self.runtimes[s.slot].as_ref().filter(|r| r.ready)
            {
                s.fresh = false;
                s.opening = Some(rt.client.new_session(&s.cwd));
            }
        }
        // An agent that couldn't start: its asks go.
        let mut gone = Vec::new();
        for (k, s) in self.sides.iter().enumerate() {
            if self.agents[self.agent_of(s.slot)].command.is_err() {
                gone.push(k);
            }
        }
        for k in gone.into_iter().rev() {
            let s = self.sides.remove(k);
            out.push(Effect::Notice(format!(
                "{} can't start to write {}",
                self.agents[self.agent_of(s.slot)].name,
                s.ask.what()
            )));
        }
        out
    }

    /// Which hidden session `session` is, of agent `a`.
    pub(super) fn side_of(&self, a: usize, session: &str) -> Option<usize> {
        self.sides
            .iter()
            .position(|s| s.slot == a && s.session.as_deref() == Some(session))
    }

    /// A hidden session opened (`request` answered): put in a quiet mode
    /// if the agent has one, then asked. False if it isn't one.
    pub(super) fn side_opened(
        &mut self,
        a: usize,
        request: RequestId,
        session: Option<String>,
        modes: Option<&Modes>,
    ) -> Option<Vec<Effect>> {
        let k = self
            .sides
            .iter()
            .position(|s| s.slot == a && s.opening == Some(request))?;
        let Some(id) = session else {
            let s = self.sides.remove(k);
            return Some(vec![Effect::Notice(format!(
                "{} didn't open a session to write {}",
                self.agents[self.agent_of(a)].name,
                s.ask.what()
            ))]);
        };
        let client = &self.runtimes[a].as_ref()?.client;
        if let Some(m) = modes.and_then(quiet_mode) {
            client.set_mode(&id, &m);
        }
        let s = &mut self.sides[k];
        s.opening = None;
        s.turn = Some(client.prompt(&id, &s.prompt));
        s.session = Some(id);
        Some(Vec::new())
    }

    /// An update of hidden session `k`: its answer as it comes.
    pub(super) fn side_update(&mut self, k: usize, u: SessionUpdate) {
        let s = &mut self.sides[k];
        // Not what a fork may replay of its history before it's asked.
        if s.turn.is_none() {
            return;
        }
        if let SessionUpdate::AgentChunk(t) = u {
            s.text.push_str(&t);
        }
    }

    /// Whether `request` is a hidden session's (opening or asked).
    pub(super) fn side_request(&self, a: usize, request: RequestId) -> Option<usize> {
        self.sides
            .iter()
            .position(|s| s.slot == a && (s.opening == Some(request) || s.turn == Some(request)))
    }

    /// Hidden session `k` failed (`message`): gone, saying so.
    pub(super) fn side_failed(&mut self, k: usize, message: &str) -> Vec<Effect> {
        let s = self.sides.remove(k);
        self.forget_side(&s);
        vec![Effect::Notice(format!(
            "{} couldn't write {}: {message}",
            self.agents[self.agent_of(s.slot)].name,
            s.ask.what()
        ))]
    }

    /// Hidden session `k` answered: its answer used, the session deleted.
    pub(super) fn side_done(&mut self, k: usize) -> Vec<Effect> {
        let s = self.sides.remove(k);
        self.forget_side(&s);
        let text = cleaned(&s.text);
        let name = self.agents[self.agent_of(s.slot)].name.clone();
        if text.is_empty() {
            return vec![Effect::Notice(format!(
                "{name} gave no {}",
                &s.ask.what()[2..]
            ))];
        }
        match s.ask {
            Ask::Summary => {
                if let Some(id) = &s.about {
                    for r in self.records.iter_mut().filter(|r| r.id == *id) {
                        r.summary = Some(text.clone());
                    }
                    let open: Vec<usize> = (0..self.chats.len())
                        .filter(|&i| self.chats[i].record.id == *id)
                        .collect();
                    for &i in &open {
                        let c = &mut self.chats[i];
                        c.record.summary = Some(text.clone());
                        c.log.push(Entry::Summary { text: text.clone() });
                    }
                    self.save();
                    // An away chat's goes to its project's file (D-1084).
                    for i in open {
                        if self.chats[i].home.is_some() {
                            self.keep(i);
                        }
                    }
                }
                vec![Effect::Notice(format!("{name} summed up the session"))]
            }
            Ask::CommitMessage => vec![Effect::CommitMessage {
                message: text,
                files: s.files,
            }],
        }
    }

    /// A hidden session done with: deleted from the agent if it can.
    fn forget_side(&self, s: &Side) {
        if let (Some(id), Some(rt)) = (&s.session, self.runtimes[s.slot].as_ref())
            && rt.delete_session
        {
            rt.client.delete_session(id);
        }
    }

    /// Agent `a` stopped: its hidden sessions go.
    pub(super) fn sides_ended(&mut self, a: usize) -> Vec<Effect> {
        let mut out = Vec::new();
        while let Some(k) = self.sides.iter().position(|s| s.slot == a) {
            let s = self.sides.remove(k);
            out.push(Effect::Notice(format!(
                "{} stopped before writing {}",
                self.agents[self.agent_of(a)].name,
                s.ask.what()
            )));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_cleaned_and_prompts_cut() {
        assert_eq!(cleaned("  Fix it\n\nBody.\n"), "Fix it\n\nBody.");
        assert_eq!(cleaned("```text\nFix it\n\nBody.\n```"), "Fix it\n\nBody.");
        assert_eq!(cleaned("```\nFix it\n```\n"), "Fix it");
        let long = "é".repeat(MAX_CONTEXT + 5);
        let p = fresh_prompt(Ask::CommitMessage, &long, "");
        assert!(p.contains("(cut short)"));
        assert!(fork_prompt(Ask::CommitMessage, &["a.rs".into()]).contains("(to a.rs)"));
        let modes = Modes {
            current: "default".into(),
            available: vec![
                oxide_acp::Mode {
                    id: "default".into(),
                    name: "Default".into(),
                    description: None,
                },
                oxide_acp::Mode {
                    id: "x".into(),
                    name: "Plan Mode".into(),
                    description: None,
                },
            ],
        };
        assert_eq!(quiet_mode(&modes).as_deref(), Some("x"));
    }
}
