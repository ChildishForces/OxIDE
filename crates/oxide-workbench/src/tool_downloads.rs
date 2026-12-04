//! Tools a language downloads for something other than its server (S25:
//! PlantUML, to draw diagrams), as the debugger's (S20): asked first, the
//! answer remembered per version (`consent.json`), fetched and checked on
//! a worker (D-463's downloads), and diagrams drawn again once it's there.

use std::cell::Cell;
use std::rc::Rc;

use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::language::{self, Consent, ServerDownload};
use crate::{Workbench, analysis, consent, downloads};

/// The tool being asked about or fetched: who wants it, it, and the
/// question's dialog while it's up.
#[derive(Default)]
pub struct ToolDownloads {
    current: Option<(String, ServerDownload)>,
    dialog: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    jobs: downloads::Downloads,
}

fn key(d: &ServerDownload) -> Consent {
    Consent {
        who: "OxIDE".into(),
        key: format!("download:{}", d.folder),
    }
}

impl Workbench {
    /// Each frame: the next tool asked for, asked about, fetched, and
    /// diagrams drawn again once it's in.
    pub(crate) fn run_tool_downloads(&mut self, tree: &mut WidgetTree) {
        use downloads::Status;
        if self.tools.current.is_none() {
            self.tools.current = language::next_tool_ask();
        }
        let Some((who, d)) = self.tools.current.clone() else {
            return;
        };
        if d.ready() {
            self.tools.current = None;
            language::diagrams_changed();
            return;
        }
        let url = d.file().map_or("", |f| f.url).to_string();
        let k = key(&d);
        if let Some((overlay, choice)) = &self.tools.dialog {
            let Some(c) = choice.take() else { return };
            tree.close_overlay(*overlay);
            self.tools.dialog = None;
            if c != 1 {
                // Not Now: asked again next time OxIDE starts.
                language::decline_tool(&d);
                self.tools.current = None;
                language::diagrams_changed();
                return;
            }
            let _ = consent::remember(&k, &url, true);
        }
        match consent::answer(&k, &url) {
            consent::Answer::Denied => {
                language::decline_tool(&d);
                self.tools.current = None;
                language::diagrams_changed();
            }
            consent::Answer::Unknown => {
                let host = url
                    .split("://")
                    .nth(1)
                    .and_then(|r| r.split('/').next())
                    .unwrap_or("")
                    .to_string();
                let bytes = d.file().map_or(0, |f| f.bytes);
                let lines = [
                    format!(
                        "{who} need {}. OxIDE downloads it ({}) from {host}, checks it, and keeps it in its own folder for next time.",
                        d.what,
                        analysis::size_text(bytes)
                    ),
                    "Nothing is installed elsewhere. Not Now asks again the next time OxIDE starts."
                        .to_string(),
                ];
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                let (overlay, choice) = oxide_ui::kit::widgets::Dialog::show(
                    tree,
                    &format!("Download {}?", d.what),
                    &refs,
                    &["Not Now", "Download"],
                    1,
                    0,
                );
                self.tools.dialog = Some((overlay, choice));
            }
            consent::Answer::Allowed => match self.tools.jobs.status(&d) {
                None => {
                    if let Some(w) = self.waker.clone() {
                        self.tools.jobs.start(&d, &w);
                        self.notice = Some(format!(
                            "Downloading {} ({}) for {who}…",
                            d.what,
                            analysis::size_text(d.file().map_or(0, |f| f.bytes))
                        ));
                    }
                }
                Some(Status::Running(_)) => {}
                Some(Status::Done) => {
                    self.tools.current = None;
                    self.notice = Some(format!("Downloaded {}", d.what));
                    language::diagrams_changed();
                }
                Some(Status::Failed(e)) => {
                    self.tools.current = None;
                    self.notice = Some(format!("Couldn't download {}: {e}", d.what));
                }
            },
        }
    }

    /// Each frame: previews drawn again when a diagram finished elsewhere.
    pub(crate) fn run_diagram_changes(&mut self) {
        let now = language::diagrams_generation();
        if now != self.diagrams_seen {
            self.diagrams_seen = now;
            self.editors.refresh_previews();
            for g in &mut self.other_groups {
                g.refresh_previews();
            }
        }
    }
}
