//! Find in Files (⌘⇧F, D-116): a popup with the query and its options at
//! the top of the window; results, grouped by file, in the Find tool
//! window (as IntelliJ's "Open in Find Window"). Searching runs on a
//! background thread as you type; a newer query cancels an older one.
//! Open editors' text is searched, not the disk's.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use oxide_render::Rect;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Popup, TextField, Toggle};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
    actions,
};
use oxide_ui::theme;

use crate::find::Query;
use crate::usages::Usage;

/// The most matches listed.
const MAX_MATCHES: usize = 5_000;
/// Files bigger than this are skipped (generated or data files).
const MAX_FILE: u64 = 2 * 1024 * 1024;

#[derive(Default)]
struct Shared {
    query: Query,
    /// Enter: show the results and close; Escape: close.
    close: Option<bool>,
}

/// The popup's content: Enter and Escape from the field close it.
struct FifBox {
    shared: Rc<RefCell<Shared>>,
}

impl Widget for FifBox {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: LengthPercentage::length(8.0),
                height: LengthPercentage::length(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(10.0),
                right: LengthPercentage::length(10.0),
                top: LengthPercentage::length(8.0),
                bottom: LengthPercentage::length(8.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(640.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::INSERT_NEWLINE {
            self.shared.borrow_mut().close = Some(true);
        } else if *action == actions::CANCEL {
            self.shared.borrow_mut().close = Some(false);
        } else {
            return false;
        }
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [actions::INSERT_NEWLINE, actions::CANCEL].contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Search);
        cx.node.set_label("Find in Files");
    }

    oxide_ui::impl_as_any!();
}

/// A search in flight: its results come in batches; dropping `cancel`'s
/// flag stops it.
struct Job {
    rx: Receiver<Batch>,
    cancel: Arc<AtomicBool>,
}

enum Batch {
    Found(Vec<Usage>),
    Done { files: usize, error: Option<String> },
}

#[derive(Default)]
pub struct FindInFiles {
    shared: Rc<RefCell<Shared>>,
    /// The popup, its field and its status label.
    popup: Option<(WidgetId, WidgetId, WidgetId)>,
    job: Option<Job>,
    /// The query being (or last) searched.
    searched: Option<Query>,
    results: Vec<Usage>,
    status: String,
    /// Results changed since they were last shown.
    dirty: bool,
}

/// What the workbench asks of the tool window after a frame.
pub enum Outcome {
    /// Nothing to do.
    None,
    /// Show the results (title name, usages).
    Show(String, Vec<Usage>),
    /// Show them and focus the list (Enter).
    ShowAndFocus(String, Vec<Usage>),
}

impl FindInFiles {
    /// The popup is open, a search is running, or results wait to show.
    pub fn busy(&self) -> bool {
        self.popup.is_some() || self.job.is_some() || self.dirty
    }

    /// ⌘⇧F: the popup at the top of the window, seeded with `seed`.
    pub fn open(&mut self, tree: &mut WidgetTree, window_w: f32, seed: Option<String>) {
        self.close(tree);
        if let Some(seed) = seed.filter(|s| !s.is_empty() && !s.contains('\n')) {
            self.shared.borrow_mut().query.text = seed;
        }
        let w = 640.0;
        let anchor = Rect::new(((window_w - w) / 2.0).max(0.0), 56.0, w, 0.0);
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
            },
        );
        let body = tree.add_child(
            popup,
            FifBox {
                shared: self.shared.clone(),
            },
        );
        tree.add_child(body, Label::new("Find in Files").size(12.0));
        let s = self.shared.clone();
        let mut field = TextField::new("Text to find")
            .width(300.0)
            .on_change(move |_, t| {
                s.borrow_mut().query.text = t.to_string();
            });
        field.set_text(self.shared.borrow().query.text.clone());
        let field = tree.add_child(body, field);
        let q = self.shared.borrow().query.clone();
        let opt = |title: &str, on: bool, set: fn(&mut Query, bool)| {
            let s = self.shared.clone();
            Toggle::new(title, on).on_change(move |_, v| set(&mut s.borrow_mut().query, v))
        };
        tree.add_child(body, opt("Cc", q.case, |q, v| q.case = v));
        tree.add_child(body, opt("W", q.words, |q, v| q.words = v));
        tree.add_child(body, opt(".*", q.regex, |q, v| q.regex = v));
        let status = tree.add_child(body, Label::new("").color(theme::TEXT_MUTED).size(12.0));
        tree.set_focus(Some(field));
        self.popup = Some((popup, field, status));
        // Re-show what's there, then search afresh.
        self.searched = None;
    }

    fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.popup.take() {
            tree.close_overlay(popup);
        }
    }

    /// Start searching `files` for `query` (`open` holds open editors'
    /// text). `wake` is called when a batch is ready.
    fn start(
        &mut self,
        query: Query,
        files: Vec<PathBuf>,
        open: HashMap<PathBuf, String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        if let Some(j) = self.job.take() {
            j.cancel.store(true, Ordering::Relaxed);
        }
        self.results.clear();
        self.dirty = true;
        self.status = String::new();
        if query.text.is_empty() {
            return;
        }
        let re = match query.regex() {
            Ok(re) => re,
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let _ = std::thread::Builder::new()
            .name("find-in-files".into())
            .spawn(move || {
                let (mut found, mut files_hit, mut total) = (Vec::new(), 0usize, 0usize);
                for path in files {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let text = match open.get(&path) {
                        Some(t) => t.clone(),
                        None => {
                            if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_FILE) {
                                continue;
                            }
                            // UTF-8 or UTF-16 (D-150).
                            match oxide_text::read_text(&path) {
                                Ok((t, _)) => t,
                                Err(_) => continue, // binary
                            }
                        }
                    };
                    let before = total;
                    for (n, line) in text.lines().enumerate() {
                        for m in re.find_iter(line).filter(|m| !m.is_empty()) {
                            let col = |b: usize| line[..b].encode_utf16().count() as u32;
                            found.push(Usage {
                                path: path.clone(),
                                line: n as u32,
                                start: col(m.start()),
                                end: col(m.end()),
                            });
                            total += 1;
                            if total >= MAX_MATCHES {
                                break;
                            }
                        }
                        if total >= MAX_MATCHES {
                            break;
                        }
                    }
                    if total > before {
                        files_hit += 1;
                        if found.len() >= 200 {
                            let _ = tx.send(Batch::Found(std::mem::take(&mut found)));
                            wake();
                        }
                    }
                    if total >= MAX_MATCHES {
                        break;
                    }
                }
                let _ = tx.send(Batch::Found(found));
                let _ = tx.send(Batch::Done {
                    files: files_hit,
                    error: None,
                });
                wake();
            });
        self.job = Some(Job { rx, cancel });
    }

    /// Each frame: start a search when the query changed, collect results,
    /// and close on Enter / Escape. `files` lists the project (None while
    /// it's being indexed); `open_text` gives open editors' text.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        files: Option<Vec<PathBuf>>,
        open_text: &dyn Fn() -> HashMap<PathBuf, String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Outcome {
        let query = self.shared.borrow().query.clone();
        if self.popup.is_some() && self.searched.as_ref() != Some(&query) {
            match files {
                Some(files) => {
                    self.start(query.clone(), files, open_text(), wake);
                    self.searched = Some(query.clone());
                }
                None => self.status = "Indexing…".into(),
            }
        }
        if let Some(job) = &self.job {
            while let Ok(b) = job.rx.try_recv() {
                match b {
                    Batch::Found(f) => {
                        if !f.is_empty() {
                            self.results.extend(f);
                            self.dirty = true;
                        }
                    }
                    Batch::Done { files, error } => {
                        let n = self.results.len();
                        self.status = error.unwrap_or_else(|| {
                            let more = if n >= MAX_MATCHES { "+" } else { "" };
                            format!(
                                "{n}{more} match{} in {files} file{}",
                                if n == 1 { "" } else { "es" },
                                if files == 1 { "" } else { "s" }
                            )
                        });
                        self.job = None;
                        break;
                    }
                }
            }
        }
        if let Some((_, _, status)) = self.popup {
            crate::set_label(tree, status, self.status.clone());
        }
        let close = self.shared.borrow_mut().close.take();
        let popup_gone = self.popup.is_some_and(|(p, ..)| !tree.is_overlay(p));
        if close.is_some() || popup_gone {
            self.close(tree);
        }
        let title = format!("'{}'", query.text);
        if close == Some(true) {
            self.dirty = false;
            return Outcome::ShowAndFocus(title, self.results.clone());
        }
        if self.dirty && !query.text.is_empty() && self.job.is_none() {
            self.dirty = false;
            return Outcome::Show(title, self.results.clone());
        }
        Outcome::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_files_and_open_text_in_the_background() {
        let dir = std::env::temp_dir().join(format!("oxide-fif-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "alpha beta\nbeta alpha\n").unwrap();
        std::fs::write(dir.join("b.txt"), "gamma\n").unwrap();
        std::fs::write(dir.join("c.bin"), [0xff, 0xfe, 0x00]).unwrap();
        let files = vec![dir.join("a.txt"), dir.join("b.txt"), dir.join("c.bin")];
        // b.txt is open with unsaved text.
        let open: HashMap<PathBuf, String> = [(dir.join("b.txt"), "alpha é alpha\n".into())].into();
        let mut f = FindInFiles::default();
        f.start(
            Query {
                text: "alpha".into(),
                ..Default::default()
            },
            files,
            open,
            Arc::new(|| {}),
        );
        let job = f.job.take().unwrap();
        let mut got = Vec::new();
        let mut files_hit = 0;
        while let Ok(b) = job.rx.recv() {
            match b {
                Batch::Found(u) => got.extend(u),
                Batch::Done { files, .. } => {
                    files_hit = files;
                    break;
                }
            }
        }
        assert_eq!(files_hit, 2);
        let mut cols: Vec<(String, u32, u32)> = got
            .iter()
            .map(|u| {
                (
                    u.path.file_name().unwrap().to_string_lossy().into(),
                    u.line,
                    u.start,
                )
            })
            .collect();
        cols.sort();
        assert_eq!(
            cols,
            [
                ("a.txt".into(), 0, 0),
                ("a.txt".into(), 1, 5),
                ("b.txt".into(), 0, 0),
                ("b.txt".into(), 0, 8),
            ],
            "the open (unsaved) text of b.txt, UTF-16 columns"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
