//! The Git window's Console (D-428), IntelliJ's: each `git` command OxIDE
//! ran (`oxide_git::console`), when and where, and what git answered,
//! oldest first, newest at the bottom, in the Run and Build windows'
//! console editor (selectable, copyable). It follows new commands while
//! it's scrolled to the end. A toolbar on its left: Soft-Wrap, Scroll to
//! End and Clear All, as the Build window's console's (D-1056).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use oxide_ui::kit::taffy::{FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{IconBar, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::console::{ConsoleDoc, ConsoleStyles, Kind};
use oxide_terminal::LinkTarget;

/// The toolbar's buttons.
pub const SOFT_WRAP: usize = 0;
pub const SCROLL_TO_END: usize = 1;
pub const CLEAR_ALL: usize = 2;

/// Shown while there's nothing yet.
const EMPTY: &str = "Git commands OxIDE runs show here";

/// `at` as the local time of day, `HH:MM:SS.mmm` (IntelliJ's console),
/// from seconds since the epoch and the zone's offset (seconds east).
pub fn clock(at: SystemTime, offset: i64) -> String {
    let d = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = d.as_secs() as i64 + offset;
    let day = secs.rem_euclid(86_400);
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        day / 3600,
        day % 3600 / 60,
        day % 60,
        d.subsec_millis()
    )
}

/// The lines for `entries`, each with its kind: a command line (the
/// console's text colour), then its output (grey, or red when the command
/// failed).
fn lines_of(entries: &[oxide_git::console::Entry], offset: i64) -> Vec<(Kind, String)> {
    let mut out = Vec::new();
    for e in entries {
        let dir = e.dir.file_name().map_or_else(
            || e.dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        out.push((
            Kind::Out,
            format!("{}: [{dir}] {}", clock(e.at, offset), e.command),
        ));
        let kind = if e.ok { Kind::System } else { Kind::Err };
        for l in e.output.lines() {
            out.push((kind, l.to_string()));
        }
    }
    out
}

/// What identifies an entry already written (entries have no id).
type Mark = (SystemTime, PathBuf, String);

fn mark(e: &oxide_git::console::Entry) -> Mark {
    (e.at, e.dir.clone(), e.command.clone())
}

/// The console's document and what's been written to it; the toolbar's
/// clicks.
pub struct GitConsole {
    pub doc: Rc<RefCell<ConsoleDoc>>,
    clicks: Rc<RefCell<Vec<usize>>>,
    /// The `oxide_git::console` generation written.
    generation: Cell<u64>,
    /// The last entry written: newer ones are appended after it.
    last: RefCell<Option<Mark>>,
    /// The document holds `EMPTY`, not commands.
    placeholder: Cell<bool>,
    /// The editor's styles: its links, resolved in the repository.
    styles: RefCell<Option<Rc<ConsoleStyles>>>,
}

impl Default for GitConsole {
    fn default() -> Self {
        Self {
            doc: Rc::default(),
            clicks: Rc::default(),
            generation: Cell::new(u64::MAX),
            last: RefCell::default(),
            placeholder: Cell::new(false),
            styles: RefCell::default(),
        }
    }
}

impl GitConsole {
    /// Catch the document up with `entries` (generation `g`): only the
    /// new ones appended, or everything again after a Clear All (the last
    /// one written is gone). Whether it changed.
    fn catch_up(&self, g: u64, entries: &[oxide_git::console::Entry], offset: i64) -> bool {
        if g == self.generation.get() {
            return false;
        }
        self.generation.set(g);
        let last = self.last.borrow().clone();
        let from = match &last {
            None => Some(0),
            Some(m) => entries.iter().rposition(|e| mark(e) == *m).map(|i| i + 1),
        };
        let mut doc = self.doc.borrow_mut();
        let from = match from {
            Some(f) if !self.placeholder.get() => f,
            _ => {
                doc.clear();
                self.placeholder.set(false);
                0
            }
        };
        if entries.is_empty() {
            doc.write(EMPTY, Kind::System);
            self.placeholder.set(true);
            *self.last.borrow_mut() = None;
            return true;
        }
        let new = &entries[from..];
        if new.is_empty() {
            return false;
        }
        for (kind, line) in lines_of(new, offset) {
            doc.write(&format!("{line}\n"), kind);
        }
        *self.last.borrow_mut() = new.last().map(mark);
        true
    }

    /// Follow `oxide_git::console` into the editor (keeping to its end if
    /// it was there), and run the toolbar's clicks. Links clicked: a web
    /// page opens; the files, with where in them (0-based), returned to
    /// open.
    pub fn sync(
        &self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        bar: WidgetId,
        offset: i64,
    ) -> Vec<(PathBuf, Option<(u32, u32)>)> {
        let mut open = Vec::new();
        let clicked: Vec<(String, usize)> = tree
            .get_mut_quiet::<oxide_editor::EditorView>(editor)
            .map(|e| {
                e.take_clicks()
                    .into_iter()
                    .map(|at| {
                        let (line, col) = e.buffer.char_to_line_col(at);
                        (e.buffer.line(line).to_string(), col)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some(styles) = self.styles.borrow().as_ref() {
            for (line, col) in clicked {
                match styles.link_at(&line, col) {
                    Some(LinkTarget::Url(u)) => {
                        oxide_ui::open_url(&u);
                    }
                    Some(LinkTarget::File { path, line, col }) => open.push((
                        styles.resolve(&path),
                        line.map(|l| (l.saturating_sub(1), col.unwrap_or(1).saturating_sub(1))),
                    )),
                    None => {}
                }
            }
        }
        for c in std::mem::take(&mut *self.clicks.borrow_mut()) {
            match c {
                SOFT_WRAP => {
                    let on = tree
                        .get_mut_quiet::<oxide_editor::EditorView>(editor)
                        .map(|e| {
                            let on = !e.soft_wrap();
                            e.set_soft_wrap(on);
                            on
                        })
                        .unwrap_or(false);
                    let f = tree.frame(editor);
                    tree.invalidate(f);
                    tree.set_needs_layout();
                    if let Some(r) = tree
                        .get_mut_quiet::<IconBar>(bar)
                        .and_then(|b| b.set_on(SOFT_WRAP, on))
                    {
                        tree.invalidate(r);
                    }
                }
                SCROLL_TO_END => crate::run::scroll_to_end(tree, editor),
                CLEAR_ALL => oxide_git::console::clear(),
                _ => {}
            }
        }
        let g = oxide_git::console::generation();
        if g != self.generation.get() && self.catch_up(g, &oxide_git::console::entries(), offset) {
            crate::run::show_changes(tree, editor, &self.doc);
        }
        open
    }
}

/// The Console page: a toolbar beside the console editor, with a
/// hairline between them; relative paths in it are `root`'s. Returns the
/// page, the editor and the toolbar.
pub fn page(
    tree: &mut WidgetTree,
    console: &GitConsole,
    root: PathBuf,
) -> (WidgetId, WidgetId, WidgetId) {
    let page = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Row,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }));
    let c = console.clicks.clone();
    let bar_box = crate::log::toolbar_box(tree, page);
    let bar = tree.add_child(
        bar_box,
        IconBar::new(vec![
            (oxide_ui::icons::soft_wrap().clone(), "Soft-Wrap".into()),
            (
                oxide_ui::icons::general_scroll_down().clone(),
                "Scroll to End".into(),
            ),
            (
                oxide_ui::icons::general_delete().clone(),
                "Clear All".into(),
            ),
        ])
        .vertical()
        .small_hover()
        .groups(&[2, 1])
        .on_click(move |_, i| c.borrow_mut().push(i)),
    );
    crate::build::hairline(tree, page, true);
    let output = tree.add_child(
        page,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }),
    );
    let styles = Rc::new(ConsoleStyles::new(console.doc.clone(), root));
    *console.styles.borrow_mut() = Some(styles.clone());
    let editor = crate::run::console_editor(tree, output, styles);
    (page, editor, bar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A command's line has its time of day, its folder and the command;
    /// its output follows, in the error colour when it failed.
    #[test]
    fn commands_and_their_output_make_lines() {
        let at = UNIX_EPOCH + Duration::from_millis(3_723_045);
        assert_eq!(clock(at, 0), "01:02:03.045");
        assert_eq!(clock(at, 3600), "02:02:03.045");
        let entries = vec![oxide_git::console::Entry {
            at,
            dir: "/home/me/repo".into(),
            command: "git push".into(),
            output: "rejected\nhint: pull first".into(),
            ok: false,
        }];
        let l = lines_of(&entries, 0);
        assert_eq!(l[0], (Kind::Out, "01:02:03.045: [repo] git push".into()));
        assert_eq!(l[1], (Kind::Err, "rejected".into()));
        assert_eq!(l.len(), 3);
    }

    fn entry(secs: u64, command: &str) -> oxide_git::console::Entry {
        oxide_git::console::Entry {
            at: UNIX_EPOCH + Duration::from_secs(secs),
            dir: "/r".into(),
            command: command.into(),
            output: "ok".into(),
            ok: true,
        }
    }

    /// Nothing yet: a note. Commands: the note goes, and each new one is
    /// appended (the oldest dropped upstream don't matter); a Clear All:
    /// the note again.
    #[test]
    fn the_document_follows_the_commands() {
        let c = GitConsole::default();
        let text = |c: &GitConsole| c.doc.borrow().text_from(0);
        assert!(c.catch_up(1, &[], 0));
        assert_eq!(text(&c), EMPTY);
        let mut entries = vec![entry(1, "git status"), entry(2, "git log")];
        assert!(c.catch_up(2, &entries, 0));
        let both = "00:00:01.000: [r] git status\nok\n00:00:02.000: [r] git log\nok\n";
        assert_eq!(text(&c), both);
        assert!(!c.catch_up(2, &entries, 0), "the same generation");
        // The oldest dropped upstream, a new one run: appended.
        entries.remove(0);
        entries.push(entry(3, "git fetch"));
        c.doc.borrow_mut().take_change();
        assert!(c.catch_up(3, &entries, 0));
        assert_eq!(text(&c), format!("{both}00:00:03.000: [r] git fetch\nok\n"));
        // Only the new command's lines changed.
        assert_eq!(c.doc.borrow_mut().take_change(), Some((0, 4)));
        assert!(c.catch_up(4, &[], 0));
        assert_eq!(text(&c), EMPTY);
    }
}
