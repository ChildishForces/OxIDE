//! Alert sounds for events (D-377): an agent finishing its queue, asking
//! for permission, its plan ready for review or a question for you
//! (D-454), a run or tests ending, the debugger stopping.
//! Each event has a sound setting (Appearance & Behavior ▸ Sounds); the
//! choices are the system's sounds (`oxide_ui::system_sounds`). Where an
//! event happens it calls [`event`]; the workbench plays what's set on its
//! next frame ([`Sounds::play_pending`]), on the UI thread, without waiting.

use std::cell::RefCell;
use std::path::Path;

use crate::settings::{SettingDef, Settings};

/// What can make a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundEvent {
    /// A coding agent finished its turn with nothing left in its queue.
    AgentFinished,
    /// A coding agent asks for permission (a tool call to allow).
    AgentNeedsInput,
    /// A coding agent's plan is ready for review (D-454; leaving plan mode,
    /// D-323).
    AgentPlanReady,
    /// A coding agent asks a question (D-454; an elicitation, D-322).
    AgentQuestion,
    /// A run ended with exit code 0.
    RunSucceeded,
    /// A run ended with another code.
    RunFailed,
    /// A test run ended with every test passing.
    TestsPassed,
    /// A test run ended with failures.
    TestsFailed,
    /// The debugger stopped at a breakpoint or an exception (not a step).
    DebuggerStopped,
    /// The caret came to a line with an error, a warning, a breakpoint,
    /// a change since the last commit, or a folded region (S21,
    /// IntelliJ's line status sounds).
    LineError,
    LineWarning,
    LineBreakpoint,
    LineChange,
    LineFold,
    /// A notification was shown: an error, a warning, or for information
    /// (S21).
    NotificationError,
    NotificationWarning,
    NotificationInfo,
}

impl SoundEvent {
    pub const ALL: [SoundEvent; 17] = [
        SoundEvent::AgentFinished,
        SoundEvent::AgentNeedsInput,
        SoundEvent::AgentPlanReady,
        SoundEvent::AgentQuestion,
        SoundEvent::RunSucceeded,
        SoundEvent::RunFailed,
        SoundEvent::TestsPassed,
        SoundEvent::TestsFailed,
        SoundEvent::DebuggerStopped,
        SoundEvent::LineError,
        SoundEvent::LineWarning,
        SoundEvent::LineBreakpoint,
        SoundEvent::LineChange,
        SoundEvent::LineFold,
        SoundEvent::NotificationError,
        SoundEvent::NotificationWarning,
        SoundEvent::NotificationInfo,
    ];

    /// About the caret's line: played while working in the window too.
    pub fn is_line(self) -> bool {
        matches!(
            self,
            SoundEvent::LineError
                | SoundEvent::LineWarning
                | SoundEvent::LineBreakpoint
                | SoundEvent::LineChange
                | SoundEvent::LineFold
        )
    }

    /// Its setting's key.
    pub fn key(self) -> &'static str {
        match self {
            SoundEvent::AgentFinished => "sounds.agent_finished",
            // Its key from before D-454, when it covered plans and
            // questions too: a sound chosen then is kept.
            SoundEvent::AgentNeedsInput => "sounds.agent_needs_input",
            SoundEvent::AgentPlanReady => "sounds.agent_plan_ready",
            SoundEvent::AgentQuestion => "sounds.agent_question",
            SoundEvent::RunSucceeded => "sounds.run_succeeded",
            SoundEvent::RunFailed => "sounds.run_failed",
            SoundEvent::TestsPassed => "sounds.tests_passed",
            SoundEvent::TestsFailed => "sounds.tests_failed",
            SoundEvent::DebuggerStopped => "sounds.debugger_stopped",
            SoundEvent::LineError => "sounds.line_error",
            SoundEvent::LineWarning => "sounds.line_warning",
            SoundEvent::LineBreakpoint => "sounds.line_breakpoint",
            SoundEvent::LineChange => "sounds.line_change",
            SoundEvent::LineFold => "sounds.line_fold",
            SoundEvent::NotificationError => "sounds.notification_error",
            SoundEvent::NotificationWarning => "sounds.notification_warning",
            SoundEvent::NotificationInfo => "sounds.notification_info",
        }
    }

    /// What it plays by default: nothing, or the permission requests'
    /// sound for the events split from them (D-454), so a sound chosen for
    /// those before still plays for plans and questions.
    fn default(self) -> &'static str {
        match self {
            SoundEvent::AgentPlanReady | SoundEvent::AgentQuestion => SAME_AS_PERMISSION,
            _ => NONE,
        }
    }

    fn title(self) -> &'static str {
        match self {
            SoundEvent::AgentFinished => "AI agent finished its queue",
            SoundEvent::AgentNeedsInput => "AI agent asks for permission",
            SoundEvent::AgentPlanReady => "AI agent's plan is ready for review",
            SoundEvent::AgentQuestion => "AI agent asks a question",
            SoundEvent::RunSucceeded => "Run finished",
            SoundEvent::RunFailed => "Run failed",
            SoundEvent::TestsPassed => "Tests passed",
            SoundEvent::TestsFailed => "Tests failed",
            SoundEvent::DebuggerStopped => "Debugger stopped at a breakpoint or exception",
            SoundEvent::LineError => "The caret's line has an error",
            SoundEvent::LineWarning => "The caret's line has a warning",
            SoundEvent::LineBreakpoint => "The caret's line has a breakpoint",
            SoundEvent::LineChange => "The caret's line has a change",
            SoundEvent::LineFold => "The caret's line is a folded region",
            SoundEvent::NotificationError => "An error notification",
            SoundEvent::NotificationWarning => "A warning notification",
            SoundEvent::NotificationInfo => "Another notification",
        }
    }

    /// Its section on the Sounds page.
    fn section(self) -> &'static str {
        if self.is_line() {
            "Line status: play a sound when"
        } else {
            "Play a sound when"
        }
    }
}

pub const PAGE: &str = "Appearance & Behavior/Sounds";
pub const VOLUME: &str = "sounds.volume";
pub const ONLY_IN_BACKGROUND: &str = "sounds.only_in_background";
/// No sound (a computed choice's value can't be empty).
pub const NONE: &str = "none";
/// The permission requests' sound (D-454): plans' and questions' default.
pub const SAME_AS_PERMISSION: &str = "same_as_permission";

/// The choices: none, then the system's sounds (value: the file).
fn choices(_project: Option<&Path>) -> Vec<(String, String)> {
    std::iter::once((NONE.to_string(), "None".to_string()))
        .chain(sounds())
        .collect()
}

/// A plan's or a question's choices (D-454): the permission requests'
/// sound first, then as any event's.
fn choices_or_same(project: Option<&Path>) -> Vec<(String, String)> {
    std::iter::once((
        SAME_AS_PERMISSION.to_string(),
        "Same as permission requests".to_string(),
    ))
    .chain(choices(project))
    .collect()
}

/// The system's sounds (value: the file).
fn sounds() -> impl Iterator<Item = (String, String)> {
    oxide_ui::system_sounds()
        .into_iter()
        .map(|(p, name)| (p.to_string_lossy().into_owned(), name))
}

/// The settings: a sound for each event, the volume, and whether to play
/// only while OxIDE is in the background.
pub fn settings() -> Vec<SettingDef> {
    let mut defs: Vec<SettingDef> = SoundEvent::ALL
        .iter()
        .map(|e| {
            let options = if e.default() == SAME_AS_PERMISSION {
                choices_or_same
            } else {
                choices
            };
            SettingDef::choice_with(e.key(), e.title(), PAGE, options, e.default())
                .section(e.section())
        })
        .collect();
    defs[0] = defs[0]
        .clone()
        .help("Choosing a sound plays it. Your own sounds go in ~/Library/Sounds.");
    defs.push(SettingDef::int(VOLUME, "Volume (%)", PAGE, 70, 0, 100).section("Options"));
    defs.push(
        SettingDef::bool(
            ONLY_IN_BACKGROUND,
            "Only while OxIDE is in the background",
            PAGE,
            false,
        )
        .help("No sounds while you're working in OxIDE's window.")
        .section("Options"),
    );
    defs
}

/// Whether a setting's value names a sound.
fn is_sound(value: &str) -> bool {
    !value.is_empty() && value != NONE && value != SAME_AS_PERMISSION
}

/// Screen reader support (D-916), on the Accessibility page; and whether
/// to offer it when a screen reader runs.
pub const SCREEN_READERS: &str = "accessibility.screen_readers";
pub const OFFER_SCREEN_READERS: &str = "accessibility.offer_screen_readers";

/// What `e` plays once screen reader support is turned on, where no sound
/// was chosen (IntelliJ turns sounds on with it): a system sound by name.
/// Plans and questions follow permission requests.
fn screen_reader_sound(e: SoundEvent) -> Option<&'static str> {
    match e {
        SoundEvent::RunSucceeded | SoundEvent::TestsPassed => Some("Glass"),
        SoundEvent::RunFailed | SoundEvent::TestsFailed => Some("Basso"),
        SoundEvent::DebuggerStopped => Some("Ping"),
        SoundEvent::AgentFinished => Some("Hero"),
        SoundEvent::AgentNeedsInput => Some("Tink"),
        SoundEvent::LineError => Some("Basso"),
        SoundEvent::LineWarning => Some("Funk"),
        SoundEvent::LineBreakpoint => Some("Pop"),
        SoundEvent::LineChange => Some("Tink"),
        SoundEvent::LineFold => Some("Morse"),
        SoundEvent::AgentPlanReady
        | SoundEvent::AgentQuestion
        | SoundEvent::NotificationError
        | SoundEvent::NotificationWarning
        | SoundEvent::NotificationInfo => None,
    }
}

/// Screen reader support was just turned on (D-916): every event without
/// a sound chosen gets one, from `sounds` (the system's: file, name).
/// Each can be set back to None on the Sounds page. Whether any changed.
pub fn turn_on_for_screen_readers(
    settings: &mut Settings,
    sounds: &[(std::path::PathBuf, String)],
) -> bool {
    use crate::settings::Scope;
    let mut changed = false;
    for e in SoundEvent::ALL {
        let Some(name) = screen_reader_sound(e) else {
            continue;
        };
        if is_sound(&settings.text(e.key())) {
            continue;
        }
        if let Some((p, _)) = sounds.iter().find(|(_, n)| n == name) {
            changed |= settings.set(
                e.key(),
                Some(serde_json::Value::from(p.to_string_lossy().into_owned())),
                Scope::Global,
            );
        }
    }
    changed
}

/// The sound `e` plays as `settings` say: its own, or the permission
/// requests' where it's set to theirs (D-454).
fn sound_of(settings: &Settings, e: SoundEvent) -> String {
    let v = settings.text(e.key());
    if v == SAME_AS_PERMISSION {
        settings.text(SoundEvent::AgentNeedsInput.key())
    } else {
        v
    }
}

thread_local! {
    static PENDING: RefCell<Vec<SoundEvent>> = const { RefCell::new(Vec::new()) };
}

/// `e` happened: its sound plays on the next frame (once, however many
/// times it happens before then).
pub fn event(e: SoundEvent) {
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        if !p.contains(&e) {
            p.push(e);
        }
    });
}

/// The events since the last call.
fn take() -> Vec<SoundEvent> {
    PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()))
}

/// Plays the events' sounds, and previews a sound as it's chosen in
/// Settings.
#[derive(Default)]
pub struct Sounds {
    /// The Settings draft's sounds as last seen (to preview a change).
    draft_seen: Option<(u64, Vec<String>)>,
}

impl Sounds {
    /// Play what's pending as `settings` say (`focused`: the window is in
    /// front).
    pub fn play_pending(&mut self, settings: &Settings, focused: bool) {
        let mut events = take();
        // Line status sounds are for working in the window.
        if focused && settings.bool(ONLY_IN_BACKGROUND) {
            events.retain(|e| e.is_line());
        }
        if events.is_empty() {
            return;
        }
        let volume = settings.int(VOLUME) as f32 / 100.0;
        // One sound a frame: the first event's that has one.
        if let Some(file) = events
            .iter()
            .map(|e| sound_of(settings, *e))
            .find(|f| is_sound(f))
        {
            oxide_ui::play_sound(Path::new(&file), volume);
        }
    }

    /// The Settings window's draft: a sound just chosen plays.
    pub fn preview(&mut self, draft: &Settings) {
        let version = draft.version();
        if self.draft_seen.as_ref().is_some_and(|(v, _)| *v == version) {
            return;
        }
        let now: Vec<String> = SoundEvent::ALL
            .iter()
            .map(|e| sound_of(draft, *e))
            .collect();
        if let Some((_, before)) = &self.draft_seen
            && let Some(file) = now
                .iter()
                .zip(before)
                .find(|(a, b)| a != b && is_sound(a))
                .map(|(a, _)| a)
        {
            oxide_ui::play_sound(Path::new(file), draft.int(VOLUME) as f32 / 100.0);
        }
        self.draft_seen = Some((version, now));
    }

    /// The Settings window closed: the next draft starts fresh.
    pub fn forget_draft(&mut self) {
        self.draft_seen = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_queue_once_each() {
        take();
        event(SoundEvent::AgentFinished);
        event(SoundEvent::AgentFinished);
        event(SoundEvent::TestsFailed);
        assert_eq!(take(), [SoundEvent::AgentFinished, SoundEvent::TestsFailed]);
        assert!(take().is_empty());
    }

    /// Line status sounds (S21) play while working in the window, even
    /// with "only in the background"; others wait for it.
    #[test]
    fn line_sounds_play_in_front() {
        take();
        assert!(SoundEvent::LineError.is_line() && !SoundEvent::NotificationError.is_line());
        let mut s = Settings::new(settings());
        s.set(
            ONLY_IN_BACKGROUND,
            Some(true.into()),
            crate::settings::Scope::Global,
        );
        event(SoundEvent::NotificationInfo);
        event(SoundEvent::LineFold);
        let mut events = take();
        events.retain(|e| e.is_line());
        assert_eq!(events, [SoundEvent::LineFold]);
        let sections: Vec<&str> = settings()
            .into_iter()
            .filter(|d| d.key.starts_with("sounds.line_"))
            .map(|d| d.section)
            .collect();
        assert_eq!(sections.len(), 5);
        assert!(sections.iter().all(|s| s.starts_with("Line status")));
    }

    #[test]
    fn a_setting_for_each_event() {
        let s = Settings::new(settings());
        for e in SoundEvent::ALL {
            assert_eq!(s.text(e.key()), e.default(), "{e:?}");
            assert!(!is_sound(&sound_of(&s, e)), "{e:?} is silent by default");
        }
        assert_eq!(s.int(VOLUME), 70);
        assert!(!s.bool(ONLY_IN_BACKGROUND));
    }

    /// Turning on screen reader support (D-916) gives events without a
    /// sound one; a chosen one stays.
    #[test]
    fn screen_reader_support_turns_sounds_on() {
        let mut defs = settings();
        defs.extend(crate::settings::platform());
        let mut s = Settings::new(defs);
        let ping = "/System/Library/Sounds/Ping.aiff";
        s.set(
            SoundEvent::RunFailed.key(),
            Some(serde_json::Value::from(ping)),
            crate::settings::Scope::Global,
        );
        let sounds: Vec<(std::path::PathBuf, String)> = ["Glass", "Basso", "Ping", "Hero", "Tink"]
            .iter()
            .map(|n| (format!("/S/{n}.aiff").into(), n.to_string()))
            .collect();
        assert!(turn_on_for_screen_readers(&mut s, &sounds));
        assert_eq!(sound_of(&s, SoundEvent::TestsPassed), "/S/Glass.aiff");
        assert_eq!(sound_of(&s, SoundEvent::RunFailed), ping);
        assert_eq!(sound_of(&s, SoundEvent::DebuggerStopped), "/S/Ping.aiff");
        // Plans follow permission requests.
        assert_eq!(sound_of(&s, SoundEvent::AgentPlanReady), "/S/Tink.aiff");
        assert!(!turn_on_for_screen_readers(&mut s, &sounds), "once");
    }

    /// Plans and questions (D-454) play the permission requests' sound
    /// until given their own (or none).
    #[test]
    fn plans_and_questions_follow_permission_requests_until_set() {
        let mut s = Settings::new(settings());
        let ping = "/System/Library/Sounds/Ping.aiff";
        s.set(
            SoundEvent::AgentNeedsInput.key(),
            Some(serde_json::Value::from(ping)),
            crate::settings::Scope::Global,
        );
        assert_eq!(sound_of(&s, SoundEvent::AgentPlanReady), ping);
        assert_eq!(sound_of(&s, SoundEvent::AgentQuestion), ping);
        s.set(
            SoundEvent::AgentQuestion.key(),
            Some(serde_json::Value::from(NONE)),
            crate::settings::Scope::Global,
        );
        assert!(!is_sound(&sound_of(&s, SoundEvent::AgentQuestion)));
        assert_eq!(sound_of(&s, SoundEvent::AgentPlanReady), ping);
    }

    /// The system's sounds are offered and play (silently here).
    #[cfg(target_os = "macos")]
    #[test]
    fn system_sounds_play() {
        let all = choices(None);
        assert_eq!(all[0].1, "None");
        let ping = all
            .iter()
            .find(|(_, n)| n == "Messages: Received")
            .or_else(|| all.iter().find(|(_, n)| n == "Ping"))
            .expect("a system sound");
        assert!(oxide_ui::play_sound(Path::new(&ping.0), 0.0));
        assert!(!oxide_ui::play_sound(Path::new("/nonexistent.aiff"), 0.0));
    }
}
