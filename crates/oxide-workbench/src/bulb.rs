//! The intention bulb (D-508), IntelliJ's: an icon on the caret's line in
//! the gutter when ⌥Enter has something there. Clicking it opens ⌥Enter.
//!
//! Once the caret has rested for `PAUSE` (after typing or moving), the
//! file's language's own intentions are found on a worker and the server
//! is asked for code actions (a request of the bulb's own, a newer one
//! cancelling the older); either finding something shows the bulb. A move
//! or an edit hides it until the next pause. One timed wake a pause, no
//! polling: idle stays idle.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::analysis::Analysis;
use crate::language::{IntentionContribution, file_ext};

/// How long the caret rests before the bulb asks.
const PAUSE: Duration = Duration::from_millis(300);

/// (editor, buffer version, caret char): what was asked about.
type At = (WidgetId, u64, usize);
/// The language's own intentions found for an [`At`]: whether any.
type Found = (At, bool);

pub struct Bulb {
    seen: Option<At>,
    changed: Instant,
    asked: Option<At>,
    native: Option<bool>,
    server: Option<bool>,
    /// The server offers a quick fix here: the red bulb (D-515).
    pub fix: bool,
    /// The bulb shown: editor and line.
    pub shown: Option<(WidgetId, usize)>,
    timer_due: Option<Instant>,
    found: (mpsc::Sender<Found>, mpsc::Receiver<Found>),
}

impl Default for Bulb {
    fn default() -> Self {
        Self {
            seen: None,
            changed: Instant::now(),
            asked: None,
            native: None,
            server: None,
            fix: false,
            shown: None,
            timer_due: None,
            found: mpsc::channel(),
        }
    }
}

impl Bulb {
    /// Follow the active editor's caret; ask once it rests. `fix_here`:
    /// the workbench has a quick fix of its own at the caret (D-631: a
    /// failed test's line), the red bulb then. Returns whether the bulb
    /// moved, appeared or went.
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        active: Option<(WidgetId, &Path)>,
        finders: &[IntentionContribution],
        list_open: bool,
        fix_here: bool,
        waker: Option<&Waker>,
    ) -> bool {
        let before = self.shown;
        let now = Instant::now();
        let Some((editor, path)) = active else {
            self.shown = None;
            return before != self.shown;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            self.shown = None;
            return before != self.shown;
        };
        let key: At = (editor, e.buffer.version(), e.buffer.caret());
        let line = e.buffer.char_to_line_col(key.2).0;
        if self.seen != Some(key) {
            self.seen = Some(key);
            self.changed = now;
            self.asked = None;
            self.native = None;
            self.server = None;
            self.fix = false;
            self.shown = None;
            let due = now + PAUSE;
            if let Some(w) = waker
                && self.timer_due.is_none_or(|t| t <= now)
            {
                self.timer_due = Some(due);
                let w = w.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(PAUSE);
                    w.wake();
                });
            }
        }
        // Answers for what was asked.
        while let Ok((at, any)) = self.found.1.try_recv() {
            if self.asked == Some(at) {
                self.native = Some(any);
            }
        }
        let ext = file_ext(path).unwrap_or_default();
        let finder = finders
            .iter()
            .find(|f| f.extensions.contains(&ext.as_str()));
        if let Some((ed, version, caret, actions)) = analysis.bulb_result.take()
            && self.asked == Some((ed, version, caret))
        {
            let hide = finder.map(|f| f.hide_kinds.as_slice()).unwrap_or(&[]);
            let entries = crate::intentions::merge(actions, Vec::new(), hide);
            self.fix = entries.iter().any(|e| {
                matches!(e, crate::intentions::Entry::Server(a)
                    if a.kind.as_deref().is_some_and(|k| k.starts_with("quickfix")))
            });
            self.server = Some(!entries.is_empty());
        }
        // Rested: ask.
        if self.asked.is_none() && !list_open {
            if now < self.changed + PAUSE {
                // A wake is on its way; if the timer was for an earlier
                // change, set another.
                if let Some(w) = waker
                    && self.timer_due.is_none_or(|t| t < self.changed + PAUSE)
                {
                    let due = self.changed + PAUSE;
                    self.timer_due = Some(due);
                    let w = w.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(due.saturating_duration_since(Instant::now()));
                        w.wake();
                    });
                }
            } else {
                self.asked = Some(key);
                let e = tree.get_mut_quiet::<EditorView>(editor).expect("checked");
                let rope = e.buffer.rope().clone();
                let sel = e.buffer.sel.range();
                let bytes = rope.char_to_byte(sel.start)..rope.char_to_byte(sel.end);
                match finder {
                    Some(f) => {
                        let find = f.find.clone();
                        let tx = self.found.0.clone();
                        let work = move || {
                            let any = !find(&rope.to_string(), bytes).is_empty();
                            let _ = tx.send((key, any));
                        };
                        match waker {
                            Some(w) => {
                                let w = w.clone();
                                std::thread::spawn(move || {
                                    work();
                                    w.wake();
                                });
                            }
                            None => work(),
                        }
                    }
                    None => self.native = Some(false),
                }
                if !analysis.code_actions_for_bulb(tree, editor) {
                    self.server = Some(false);
                }
                // Answers that came at once (tests).
                while let Ok((at, any)) = self.found.1.try_recv() {
                    if self.asked == Some(at) {
                        self.native = Some(any);
                    }
                }
            }
        }
        if self.asked == Some(key) && fix_here {
            self.fix = true;
        }
        if self.asked == Some(key)
            && (fix_here || self.native == Some(true) || self.server == Some(true))
        {
            self.shown = Some((editor, line));
        }
        before != self.shown
    }

    /// The bulb's line in `editor`, if it's showing there.
    pub fn line_in(&self, editor: WidgetId) -> Option<usize> {
        self.shown.filter(|(e, _)| *e == editor).map(|(_, l)| l)
    }
}
