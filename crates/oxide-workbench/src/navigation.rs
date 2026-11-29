//! Code navigation (D-082): where Go to Declaration / Implementation /
//! Type Declaration land, the chooser when there are several targets, the
//! Back / Forward history (⌘[ / ⌘]), and where you edited (Last Edit
//! Location, ⇧⌘⌫, D-585).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_lsp::{Location, uri_to_path};
use oxide_render::Rect;
use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList};
use oxide_ui::kit::{OverlayOptions, WidgetId, WidgetTree};

/// How many places Back remembers.
const HISTORY: usize = 100;
/// How many places you edited are remembered (D-585).
const EDITS: usize = 100;
/// An edit within this many lines of the last one, in its file, moves
/// that place rather than adding one (IntelliJ merges nearby changes).
const NEAR: u32 = 2;

/// A place to go back to: a file and an LSP position (line, UTF-16
/// column).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub line: u32,
    pub column: u32,
}

impl Place {
    /// Where `editor`'s caret is in `path`.
    pub fn of(tree: &mut WidgetTree, editor: WidgetId, path: &Path) -> Option<Self> {
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let (line, column) = e.buffer.utf16_position(e.buffer.caret());
        Some(Self {
            path: path.to_path_buf(),
            line,
            column,
        })
    }

    pub fn from_location(l: &Location) -> Option<Self> {
        Some(Self {
            path: uri_to_path(&l.uri)?,
            line: l.range.start.line,
            column: l.range.start.character,
        })
    }
}

/// The open chooser: popup, targets, and the index chosen.
type Chooser = (WidgetId, Vec<Place>, Rc<Cell<Option<usize>>>);

#[derive(Default)]
pub struct Navigation {
    back: Vec<Place>,
    forward: Vec<Place>,
    /// Where you edited, oldest first (D-585).
    edits: Vec<Place>,
    /// Last Edit Location's place in `edits` while you walk them (until
    /// the next edit).
    edit_at: Option<usize>,
    /// The "choose a target" popup: popup id, its targets, and the choice.
    chooser: Option<Chooser>,
}

impl Navigation {
    /// About to jump away from `from`: remember it for Back.
    pub fn leaving(&mut self, from: Option<Place>) {
        if let Some(p) = from
            && self.back.last() != Some(&p)
        {
            self.back.push(p);
            if self.back.len() > HISTORY {
                self.back.remove(0);
            }
        }
        self.forward.clear();
    }

    /// Back from `here`: the place to go to.
    pub fn back(&mut self, here: Option<Place>) -> Option<Place> {
        let to = self.back.pop()?;
        self.forward.extend(here);
        Some(to)
    }

    /// Forward from `here`.
    pub fn forward(&mut self, here: Option<Place>) -> Option<Place> {
        let to = self.forward.pop()?;
        self.back.extend(here);
        Some(to)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// You edited at `p` (D-585): a new place, or the last one moved
    /// there if it's near it in the same file.
    pub fn edited(&mut self, p: Place) {
        self.edit_at = None;
        if let Some(last) = self.edits.last_mut()
            && last.path == p.path
            && last.line.abs_diff(p.line) <= NEAR
        {
            *last = p;
            return;
        }
        self.edits.push(p);
        if self.edits.len() > EDITS {
            self.edits.remove(0);
        }
    }

    /// Last Edit Location (⇧⌘⌫): the latest place you edited, skipping
    /// one on `here`'s line; pressed again, the one before, and so on.
    pub fn last_edit(&mut self, here: Option<&Place>) -> Option<Place> {
        let first = self.edit_at.is_none();
        let mut i = self.edit_at.unwrap_or(self.edits.len());
        while i > 0 {
            i -= 1;
            let p = &self.edits[i];
            if first && here.is_some_and(|h| h.path == p.path && h.line == p.line) {
                continue;
            }
            self.edit_at = Some(i);
            return Some(p.clone());
        }
        None
    }

    /// Next Edit Location: back towards the latest, after Last Edit
    /// Location.
    pub fn next_edit(&mut self) -> Option<Place> {
        let i = self.edit_at? + 1;
        let p = self.edits.get(i)?.clone();
        self.edit_at = Some(i);
        Some(p)
    }

    /// Recent Locations (⇧⌘E, D-587): the places you went and edited,
    /// newest first, one per file and line; only edited ones if
    /// `changed_only`.
    pub fn recent_places(&self, changed_only: bool) -> Vec<Place> {
        let mut all: Vec<&Place> = self.edits.iter().collect();
        if !changed_only {
            // Visited places interleave by age only roughly (two lists);
            // edits, the likelier target, first.
            all.extend(self.back.iter());
            all.extend(self.forward.iter());
        }
        let mut seen = std::collections::HashSet::new();
        let edits = self.edits.len();
        let mut out = Vec::new();
        // Edits newest first, then the others newest first.
        for p in all[..edits].iter().rev().chain(all[edits..].iter().rev()) {
            if seen.insert((p.path.clone(), p.line)) {
                out.push((*p).clone());
            }
        }
        out
    }

    pub fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    pub fn can_go_to_next_edit(&self) -> bool {
        self.edit_at.is_some_and(|i| i + 1 < self.edits.len())
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Several targets: list them under the caret (`anchor`), each with
    /// its line of code and `file:line`. `root` shortens paths.
    pub fn choose(
        &mut self,
        tree: &mut WidgetTree,
        targets: Vec<Place>,
        anchor: Rect,
        root: &Path,
    ) {
        self.close(tree);
        let items = targets
            .iter()
            .map(|p| {
                let code = oxide_text::read_text(&p.path)
                    .ok()
                    .and_then(|(t, _)| t.lines().nth(p.line as usize).map(|l| l.trim().to_string()))
                    .unwrap_or_default();
                let rel = p.path.strip_prefix(root).unwrap_or(&p.path);
                PopupItem {
                    label: code,
                    detail: format!("{}:{}", rel.display(), p.line + 1),
                    ..Default::default()
                }
            })
            .collect();
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(items, 0).on_accept(move |_, i| c.set(Some(i)));
        list.overlay = Some(popup);
        tree.add_child(popup, list);
        self.chooser = Some((popup, targets, chosen));
    }

    /// The target chosen in the chooser, once (closing it).
    pub fn chosen(&mut self, tree: &mut WidgetTree) -> Option<Place> {
        let (popup, targets, chosen) = self.chooser.as_ref()?;
        if let Some(i) = chosen.get() {
            let place = targets.get(i).cloned();
            let popup = *popup;
            self.chooser = None;
            tree.close_overlay(popup);
            return place;
        }
        if !tree.is_overlay(*popup) {
            self.chooser = None; // dismissed
        }
        None
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.chooser.take() {
            tree.close_overlay(popup);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: u32) -> Option<Place> {
        Some(Place {
            path: "/p/a.rs".into(),
            line,
            column: 0,
        })
    }

    #[test]
    fn back_and_forward_walk_the_history() {
        let mut n = Navigation::default();
        n.leaving(at(1)); // jumped from 1 to 5
        n.leaving(at(5)); // from 5 to 9
        assert_eq!(n.back(at(9)), at(5));
        assert_eq!(n.back(at(5)), at(1));
        assert_eq!(n.back(at(1)), None);
        assert_eq!(n.forward(at(1)), at(5));
        assert_eq!(n.forward(at(5)), at(9));
        assert!(!n.can_go_forward());
        // A new jump drops the forward history.
        n.back(at(9));
        n.leaving(at(5));
        assert!(!n.can_go_forward());
        assert!(n.can_go_back());
    }

    /// Last Edit Location (D-585): latest first, nearby edits merged, the
    /// caret's own line skipped, Next going back towards the latest.
    #[test]
    fn edit_locations_walk_back_and_forth() {
        let mut n = Navigation::default();
        assert_eq!(n.last_edit(at(0).as_ref()), None);
        n.edited(at(10).unwrap());
        n.edited(at(11).unwrap()); // near 10: moves it
        n.edited(at(40).unwrap());
        n.edited(at(80).unwrap());
        // On line 80 already: the one before.
        assert_eq!(n.last_edit(at(80).as_ref()), at(40));
        assert_eq!(n.last_edit(at(40).as_ref()), at(11));
        assert_eq!(n.last_edit(at(11).as_ref()), None);
        assert_eq!(n.next_edit(), at(40));
        assert_eq!(n.next_edit(), at(80));
        assert_eq!(n.next_edit(), None);
        // A new edit starts again from the latest.
        n.edited(at(200).unwrap());
        assert_eq!(n.last_edit(at(0).as_ref()), at(200));
        assert!(!n.can_go_to_next_edit());
    }

    /// Recent Locations (D-587): edits newest first, then places visited,
    /// each file and line once; changed only, the edits.
    #[test]
    fn recent_places_edits_first() {
        let mut n = Navigation::default();
        n.leaving(at(5));
        n.edited(at(20).unwrap());
        n.edited(at(50).unwrap());
        n.leaving(at(50));
        assert_eq!(
            n.recent_places(false),
            [at(50).unwrap(), at(20).unwrap(), at(5).unwrap()]
        );
        assert_eq!(n.recent_places(true), [at(50).unwrap(), at(20).unwrap()]);
    }
}
