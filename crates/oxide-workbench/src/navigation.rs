//! Code navigation (D-082): where Go to Declaration / Implementation /
//! Type Declaration land, the chooser when there are several targets, and
//! the Back / Forward history (⌘[ / ⌘]).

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
}
