//! Inspections and actions contributed as code (ADR 0018, D-380): a
//! plugin's, run on worker threads. The workbench doesn't know where they
//! come from: a plugin's WASM component, or built-in Rust.
//!
//! - An **inspection** looks at a file's text and returns problems; they
//!   show as squiggles and in the Problems view, with a language server's.
//!   The active file is inspected when it opens and after edits pause.
//! - An **action** runs on the active file (its text and selection) and
//!   returns edits, applied as one undo step, and a message.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_ui::kit::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    WeakWarning,
}

/// A problem found: `bytes` in the file's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub bytes: Range<usize>,
    pub severity: Severity,
    pub message: String,
}

pub type InspectFn = Arc<dyn Fn(&Path, &str) -> Result<Vec<Problem>, String> + Send + Sync>;

pub struct InspectionContribution {
    /// Shown with its problems (their source).
    pub name: String,
    /// The files it looks at (all, if empty).
    pub extensions: Vec<String>,
    pub inspect: InspectFn,
}

/// What an action runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionContext {
    pub path: PathBuf,
    pub text: String,
    /// Bytes.
    pub selection: Range<usize>,
}

/// What it did: edits (bytes, in the text it was given) and a message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionOutcome {
    pub edits: Vec<(Range<usize>, String)>,
    pub message: Option<String>,
}

pub type ActionFn = Arc<dyn Fn(ActionContext) -> Result<ActionOutcome, String> + Send + Sync>;

/// Which menu shows an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPlace {
    Code,
    Edit,
    None,
}

pub struct ActionContribution {
    pub action: Action,
    pub title: String,
    /// As the keymap writes them (`cmd+alt+s`).
    pub keys: Option<String>,
    pub menu: MenuPlace,
    /// The files it applies to (all, if empty).
    pub extensions: Vec<String>,
    pub run: ActionFn,
}

/// Everything contributed as code.
#[derive(Default)]
pub struct Extensions {
    pub inspections: Vec<InspectionContribution>,
    pub actions: Vec<ActionContribution>,
}

fn applies(extensions: &[String], path: &Path) -> bool {
    extensions.is_empty()
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| extensions.iter().any(|x| x == e))
}

impl ActionContribution {
    pub fn applies_to(&self, path: &Path) -> bool {
        applies(&self.extensions, path)
    }
}

/// How long typing must pause before the file is inspected again.
pub const INSPECT_AFTER: Duration = Duration::from_millis(400);

/// Inspections' results for a file: the version of the text they're for,
/// and (inspection name, problem) pairs.
pub type Inspected = (u64, Vec<(String, Problem)>);

/// A finished action: the file, its text version, and what came back.
pub type Acted = (PathBuf, u64, Result<ActionOutcome, String>);

/// A file's inspection state.
struct File {
    /// The text version last seen, and when it was first seen.
    seen: u64,
    changed: Instant,
    /// The version last inspected (or found to need none).
    sent: Option<u64>,
}

/// Runs inspections and actions off the UI thread; results come back
/// through shared slots and a wake.
#[derive(Default)]
pub struct Runner {
    files: std::collections::HashMap<PathBuf, File>,
    busy: Arc<Mutex<bool>>,
    /// Finished inspections: (path, version, problems).
    pub inspected: Arc<Mutex<Vec<(PathBuf, Inspected)>>>,
    /// A finished action: (path, version, outcome).
    pub acted: Arc<Mutex<Vec<Acted>>>,
}

impl Runner {
    /// The active file is at `version`: inspect it if that's new and
    /// typing has paused (a file just opened goes at once), and no
    /// inspection is running. Returns when to look again, if waiting.
    pub fn maybe_inspect(
        &mut self,
        ext: &Arc<Extensions>,
        path: &Path,
        version: u64,
        text: impl FnOnce() -> String,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Instant> {
        let now = Instant::now();
        let f = self.files.entry(path.to_path_buf()).or_insert(File {
            seen: version,
            changed: now.checked_sub(INSPECT_AFTER).unwrap_or(now),
            sent: None,
        });
        if f.seen != version {
            f.seen = version;
            f.changed = now;
        }
        if f.sent == Some(version) {
            return None;
        }
        if !ext.inspections.iter().any(|i| applies(&i.extensions, path)) {
            f.sent = Some(version);
            return None;
        }
        let due = f.changed + INSPECT_AFTER;
        if now < due {
            return Some(due);
        }
        if *self.busy.lock().unwrap_or_else(|e| e.into_inner()) {
            return Some(now + Duration::from_millis(100));
        }
        f.sent = Some(version);
        *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let (ext, path, text) = (ext.clone(), path.to_path_buf(), text());
        let (busy, out) = (self.busy.clone(), self.inspected.clone());
        std::thread::Builder::new()
            .name("inspections".into())
            .spawn(move || {
                let mut found = Vec::new();
                for i in ext
                    .inspections
                    .iter()
                    .filter(|i| applies(&i.extensions, &path))
                {
                    match (i.inspect)(&path, &text) {
                        Ok(ps) => found.extend(ps.into_iter().map(|p| (i.name.clone(), p))),
                        Err(e) => eprintln!("inspection {}: {e}", i.name),
                    }
                }
                if let Ok(mut o) = out.lock() {
                    o.push((path, (version, found)));
                }
                *busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
                wake();
            })
            .ok();
        None
    }

    /// Files no longer open: forgotten.
    pub fn keep_only(&mut self, open: &[&Path]) {
        self.files.retain(|p, _| open.contains(&p.as_path()));
    }

    /// Run `action` on `context` (the file at `version`).
    pub fn run_action(
        &self,
        action: &ActionContribution,
        context: ActionContext,
        version: u64,
        wake: impl Fn() + Send + 'static,
    ) {
        let (run, out) = (action.run.clone(), self.acted.clone());
        std::thread::Builder::new()
            .name("plugin action".into())
            .spawn(move || {
                let path = context.path.clone();
                let r = run(context);
                if let Ok(mut o) = out.lock() {
                    o.push((path, version, r));
                }
                wake();
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo_inspection() -> Arc<Extensions> {
        Arc::new(Extensions {
            inspections: vec![InspectionContribution {
                name: "TODOs".into(),
                extensions: vec!["txt".into()],
                inspect: Arc::new(|_, text| {
                    Ok(text
                        .match_indices("TODO")
                        .map(|(i, m)| Problem {
                            bytes: i..i + m.len(),
                            severity: Severity::WeakWarning,
                            message: "A TODO".into(),
                        })
                        .collect())
                }),
            }],
            actions: Vec::new(),
        })
    }

    fn wait_for<T>(slot: &Arc<Mutex<Vec<T>>>) -> Vec<T> {
        for _ in 0..200 {
            let got: Vec<T> = slot.lock().unwrap().drain(..).collect();
            if !got.is_empty() {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing came back");
    }

    /// A new file is inspected at once; edits wait for a pause; other
    /// files' extensions are left alone.
    #[test]
    fn inspections_run_off_the_ui_thread() {
        let ext = todo_inspection();
        let mut r = Runner::default();
        let p = Path::new("/p/a.txt");
        assert_eq!(r.maybe_inspect(&ext, p, 1, || "x TODO".into(), || {}), None);
        let got = wait_for(&r.inspected);
        assert_eq!(got[0].1.0, 1);
        assert_eq!(got[0].1.1[0].1.bytes, 2..6);
        // An edit: not until the pause.
        assert!(
            r.maybe_inspect(&ext, p, 2, || "TODO".into(), || {})
                .is_some()
        );
        assert!(
            r.maybe_inspect(&ext, p, 3, || "TODO".into(), || {})
                .is_some()
        );
        // Another kind of file: nothing.
        assert_eq!(
            r.maybe_inspect(&ext, Path::new("/p/a.rs"), 1, || "TODO".into(), || {}),
            None
        );
        assert!(r.inspected.lock().unwrap().is_empty());
    }

    #[test]
    fn actions_run_and_report() {
        let a = ActionContribution {
            action: Action::new("plugin.test.upper"),
            title: "Upper".into(),
            keys: None,
            menu: MenuPlace::Code,
            extensions: Vec::new(),
            run: Arc::new(|c| {
                Ok(ActionOutcome {
                    edits: vec![(c.selection.clone(), c.text[c.selection].to_uppercase())],
                    message: None,
                })
            }),
        };
        let r = Runner::default();
        r.run_action(
            &a,
            ActionContext {
                path: "/p/a.txt".into(),
                text: "hello".into(),
                selection: 0..2,
            },
            7,
            || {},
        );
        let got = wait_for(&r.acted);
        assert_eq!(got[0].1, 7);
        assert_eq!(got[0].2.as_ref().unwrap().edits, [(0..2, "HE".to_string())]);
    }
}
