//! Alert sounds for events (D-377): an agent finishing its queue or
//! asking for something, a run or tests ending, the debugger stopping.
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
    /// A coding agent asks for permission or an answer.
    AgentNeedsInput,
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
}

impl SoundEvent {
    pub const ALL: [SoundEvent; 7] = [
        SoundEvent::AgentFinished,
        SoundEvent::AgentNeedsInput,
        SoundEvent::RunSucceeded,
        SoundEvent::RunFailed,
        SoundEvent::TestsPassed,
        SoundEvent::TestsFailed,
        SoundEvent::DebuggerStopped,
    ];

    /// Its setting's key.
    pub fn key(self) -> &'static str {
        match self {
            SoundEvent::AgentFinished => "sounds.agent_finished",
            SoundEvent::AgentNeedsInput => "sounds.agent_needs_input",
            SoundEvent::RunSucceeded => "sounds.run_succeeded",
            SoundEvent::RunFailed => "sounds.run_failed",
            SoundEvent::TestsPassed => "sounds.tests_passed",
            SoundEvent::TestsFailed => "sounds.tests_failed",
            SoundEvent::DebuggerStopped => "sounds.debugger_stopped",
        }
    }

    fn title(self) -> &'static str {
        match self {
            SoundEvent::AgentFinished => "AI agent finished its queue",
            SoundEvent::AgentNeedsInput => "AI agent needs input",
            SoundEvent::RunSucceeded => "Run finished",
            SoundEvent::RunFailed => "Run failed",
            SoundEvent::TestsPassed => "Tests passed",
            SoundEvent::TestsFailed => "Tests failed",
            SoundEvent::DebuggerStopped => "Debugger stopped at a breakpoint or exception",
        }
    }
}

pub const PAGE: &str = "Appearance & Behavior/Sounds";
pub const VOLUME: &str = "sounds.volume";
pub const ONLY_IN_BACKGROUND: &str = "sounds.only_in_background";
/// No sound (a computed choice's value can't be empty).
pub const NONE: &str = "none";

/// The choices: none, then the system's sounds (value: the file).
fn choices(_project: Option<&Path>) -> Vec<(String, String)> {
    std::iter::once((NONE.to_string(), "None".to_string()))
        .chain(
            oxide_ui::system_sounds()
                .into_iter()
                .map(|(p, name)| (p.to_string_lossy().into_owned(), name)),
        )
        .collect()
}

/// The settings: a sound for each event, the volume, and whether to play
/// only while OxIDE is in the background.
pub fn settings() -> Vec<SettingDef> {
    let mut defs: Vec<SettingDef> = SoundEvent::ALL
        .iter()
        .map(|e| {
            SettingDef::choice_with(e.key(), e.title(), PAGE, choices, NONE)
                .section("Play a sound when")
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
    !value.is_empty() && value != NONE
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
        let events = take();
        if events.is_empty() || (focused && settings.bool(ONLY_IN_BACKGROUND)) {
            return;
        }
        let volume = settings.int(VOLUME) as f32 / 100.0;
        // One sound a frame: the first event's that has one.
        if let Some(file) = events
            .iter()
            .map(|e| settings.text(e.key()))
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
            .map(|e| draft.text(e.key()))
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

    #[test]
    fn a_setting_for_each_event() {
        let s = Settings::new(settings());
        for e in SoundEvent::ALL {
            assert_eq!(s.text(e.key()), NONE, "{e:?} is silent by default");
        }
        assert_eq!(s.int(VOLUME), 70);
        assert!(!s.bool(ONLY_IN_BACKGROUND));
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
