//! A titled list in a popup (D-251), for Recent Files (⌘E) and Show All
//! Bookmarks (⌘F3), as IntelliJ's: a row per item, its icon, its name and
//! something muted after it (a folder, a line of code); type to search in
//! it (the tree view's speed search), Enter or a double-click chooses.

use std::cell::Cell;
use std::rc::Rc;

use oxide_render::SpanStyle;
use oxide_ui::kit::widgets::{Label, Panel, Popup};
use oxide_ui::kit::{OverlayOptions, Placement, WidgetId, WidgetTree, taffy};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};

/// A row: its name, the muted text after it, its icon.
pub struct Row {
    pub name: String,
    pub detail: String,
    pub icon: Option<oxide_render::Icon>,
}

/// An open list: its overlay, and the row chosen (by index), once.
pub struct ListPopup {
    overlay: WidgetId,
    list: WidgetId,
    /// Rows' names as the list has them (their paths in it).
    names: Rc<[String]>,
    chosen: Rc<Cell<Option<usize>>>,
}

const W: f32 = 520.0;
/// Rows shown before it scrolls.
const MAX_ROWS: usize = 16;

impl ListPopup {
    /// Show `rows` under `title`, near the top of a `window_width` window,
    /// `selected` selected and the list focused.
    pub fn show(
        tree: &mut WidgetTree,
        title: &str,
        rows: Vec<Row>,
        selected: usize,
        window_width: f32,
    ) -> Self {
        let mut nodes = vec![Node {
            name: "".into(),
            parent: 0,
            children: (1..=rows.len() as u32).collect(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }];
        let mut names: Vec<String> = Vec::new();
        let mut icons = vec![None];
        let mut spans = vec![None];
        for r in &rows {
            let name = if r.detail.is_empty() {
                r.name.clone()
            } else {
                format!("{}  {}", r.name, r.detail)
            };
            let muted = r.name.len()..name.len();
            names.push(name.clone());
            nodes.push(Node {
                name: name.into(),
                parent: 0,
                children: Vec::new(),
                is_dir: false,
                depth: 1,
                kind: None,
                unloaded: false,
                member: None,
                nested: false,
            });
            icons.push(r.icon.clone());
            spans.push((!muted.is_empty()).then(|| {
                vec![(
                    muted,
                    SpanStyle {
                        color: theme::TEXT_MUTED.get(),
                        ..SpanStyle::default()
                    },
                )]
            }));
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut view = TreeView::new(FileTree {
            root: Default::default(),
            nodes,
            mounts: Vec::new(),
        })
        .on_open_node(move |_, n| {
            if n > 0 {
                c.set(Some(n as usize - 1));
            }
        });
        view.set_hide_root(true);
        view.set_node_icons(icons);
        view.set_node_spans(spans);
        view.expand_all();
        if !rows.is_empty() {
            view.select_node(selected.min(rows.len() - 1) as u32 + 1);
        }
        let h =
            6.0 * 3.0 + 18.0 + oxide_ui::tree::row_height() * rows.len().clamp(1, MAX_ROWS) as f32;
        let x = ((window_width - W) / 2.0).max(0.0).round();
        let overlay = tree.show_overlay(
            Popup::default(),
            oxide_render::Rect::new(x, 80.0, W, 0.0),
            OverlayOptions {
                placement: Placement::Below,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let pad = taffy::LengthPercentage::length(6.0);
        let column = tree.add_child(
            overlay,
            Panel::new(taffy::Style {
                flex_direction: taffy::FlexDirection::Column,
                size: taffy::Size {
                    width: taffy::Dimension::length(W),
                    height: taffy::Dimension::length(h),
                },
                padding: taffy::Rect {
                    left: pad,
                    right: pad,
                    top: pad,
                    bottom: pad,
                },
                gap: taffy::Size {
                    width: pad,
                    height: pad,
                },
                ..Default::default()
            }),
        );
        tree.add_child(column, Label::new(title).bold());
        let list = tree.add_child(column, view);
        tree.set_focus(Some(list));
        Self {
            overlay,
            list,
            names: names.into(),
            chosen,
        }
    }

    /// The row chosen, once (the popup closes); `Err` once it's gone
    /// without a choice (Escape, a click outside).
    pub fn take(&mut self, tree: &mut WidgetTree) -> Result<Option<usize>, ()> {
        if let Some(i) = self.chosen.take() {
            tree.close_overlay(self.overlay);
            return Ok(Some(i));
        }
        if tree.is_overlay(self.overlay) {
            Ok(None)
        } else {
            Err(())
        }
    }

    /// Rows' background tints (file colours by scope, S19): `f` is asked
    /// for each row by its index.
    pub fn set_tints(
        &self,
        tree: &mut WidgetTree,
        f: impl Fn(usize) -> Option<oxide_render::Color> + 'static,
    ) {
        let Some(view) = tree.get_mut::<TreeView>(self.list) else {
            return;
        };
        // A row's path in the list is its name.
        let names = self.names.clone();
        view.set_tints(Some(Rc::new(move |path: &str, _| {
            names.iter().position(|n| n == path).and_then(&f)
        })));
    }

    pub fn close(&self, tree: &mut WidgetTree) {
        tree.close_overlay(self.overlay);
    }
}
