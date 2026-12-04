//! The Documentation tool window (S23, IntelliJ's): Quick Documentation
//! docked on the right instead of in a popup. While it's open, Quick
//! Documentation shows there; pressing it again while its popup is up
//! moves the popup's documentation into the window. With **Auto-Update
//! from Source** on (its header's switch, kept as a setting), it follows
//! the caret: once the caret has rested on a new place for a moment, it
//! shows the documentation of what's there, keeping the last when there's
//! none. Links in it work as the popup's do.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_render::Rect;
use oxide_ui::kit::widgets::{DocPopup, Panel, ScrollView};
use oxide_ui::kit::{Action, WidgetId, WidgetTree, taffy};

use crate::{Anchor, ToolWindow, Workbench};

/// The tool window's toggle.
pub const TOGGLE: &str = "toolwindow.documentation";

/// Its header's switch, and the setting that keeps it.
pub const AUTO_UPDATE: Action = Action::new("documentation.autoUpdate");
pub const AUTO_UPDATE_KEY: &str = "documentation.auto_update";

/// How long the caret rests before the window asks about where it is (a
/// debounce, not motion).
const SETTLE: Duration = Duration::from_millis(300);

/// What the window shows before anything else.
const EMPTY: &str = "*Place the caret on a name to see its documentation here.*";

#[derive(Default)]
pub struct DocumentationWindow {
    view: Rc<Cell<Option<WidgetId>>>,
    scroll: Rc<Cell<Option<WidgetId>>>,
    links: Rc<RefCell<Vec<String>>>,
    /// Where the caret was when last looked at: editor, text version, caret.
    seen: Option<(WidgetId, u64, usize)>,
    /// When to ask about it.
    due: Option<Instant>,
    /// What it shows (Markdown), once something has been shown.
    pub shown: Option<String>,
}

impl DocumentationWindow {
    pub fn tool_window(&self) -> ToolWindow {
        let (view, scroll, links) = (self.view.clone(), self.scroll.clone(), self.links.clone());
        ToolWindow {
            controls: crate::Controls {
                custom: vec![crate::ToolControl {
                    icon: oxide_ui::icons::locate().clone(),
                    title: "Auto-Update from Source".into(),
                    action: AUTO_UPDATE,
                }],
                ..Default::default()
            },
            id: "documentation".into(),
            title: "Documentation".into(),
            anchor: Anchor::Right,
            icon: Some(oxide_ui::icons::doc_read().clone()),
            stripe_label: "D".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let host = tree.add(Panel::new(taffy::Style {
                    flex_direction: taffy::FlexDirection::Column,
                    flex_grow: 1.0,
                    size: taffy::Size {
                        width: taffy::Dimension::percent(1.0),
                        height: taffy::Dimension::percent(1.0),
                    },
                    min_size: taffy::Size {
                        width: taffy::LengthPercentageAuto::length(0.0),
                        height: taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let pad = taffy::LengthPercentage::length(12.0);
                let (s, doc) = oxide_ui::kit::widgets::scroll_view(
                    tree,
                    host,
                    taffy::Style {
                        padding: taffy::Rect {
                            left: pad,
                            right: pad,
                            top: pad,
                            bottom: pad,
                        },
                        ..Default::default()
                    },
                );
                // A hairline under the header once it's scrolled (D-1042), as
                // the other windows' trees and scroll views have.
                if let Some(v) = tree.get_mut_quiet::<ScrollView>(s) {
                    v.set_top_hairline(true);
                }
                let l = links.clone();
                let id = tree.add_child(
                    doc,
                    DocPopup::embedded(EMPTY, None)
                        .on_link(move |u: &str| l.borrow_mut().push(u.to_string())),
                );
                view.set(Some(id));
                scroll.set(Some(s));
                host
            }),
        }
    }

    /// Whether it's on screen (docked and shown, or floating).
    pub fn is_showing(&self, tree: &WidgetTree) -> bool {
        self.view.get().is_some_and(|v| tree.frame(v).w > 0.0)
    }

    /// Its scroll view, once built.
    #[cfg(test)]
    pub fn scroll_view(&self) -> Option<WidgetId> {
        self.scroll.get()
    }

    /// Show `markdown`, from the top.
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        markdown: &str,
        styler: &oxide_ui::kit::widgets::CodeStyler,
    ) {
        let Some(view) = self.view.get() else { return };
        if self.shown.as_deref() == Some(markdown) {
            return;
        }
        self.shown = Some(markdown.to_string());
        if let Some(d) = tree.get_mut::<DocPopup>(view) {
            d.set_markdown(markdown, Some(styler));
        }
        if let Some(s) = self.scroll.get() {
            ScrollView::scroll_to_y(tree, s, 0.0);
        }
        tree.set_needs_layout();
    }
}

impl Workbench {
    /// Each frame: follow the caret (asking once it has settled), show
    /// answers, and pass clicked links on.
    pub(crate) fn sync_documentation_window(&mut self, tree: &mut WidgetTree) {
        let links: Vec<String> = self.documentation.links.borrow_mut().drain(..).collect();
        for url in links {
            self.hover.open_link(url);
        }
        if let Some(answer) = self.hover.docked.take() {
            match answer {
                Some(md) => {
                    let styler = self.syntax.code_styler();
                    self.documentation.show(tree, &md, &styler);
                }
                None => {
                    if self.documentation.shown.is_none() {
                        self.notice = Some("No documentation found".into());
                    }
                }
            }
        }
        if !self.settings.bool(AUTO_UPDATE_KEY) || !self.documentation.is_showing(tree) {
            self.documentation.due = None;
            return;
        }
        let Some(editor) = self.editors.active().map(|d| d.editor) else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let now = (editor, e.buffer.version(), e.buffer.caret());
        if self.documentation.seen != Some(now) {
            self.documentation.seen = Some(now);
            let due = Instant::now() + SETTLE;
            self.documentation.due = Some(due);
            // Wake then, in case nothing else does.
            if let Some(v) = self.documentation.view.get() {
                let f = tree.frame(v);
                tree.invalidate_at(Rect::new(f.x, f.y, 1.0, 1.0), due);
            }
            return;
        }
        if let Some(due) = self.documentation.due
            && Instant::now() >= due
        {
            self.documentation.due = None;
            self.hover.window_doc(editor);
        }
    }

    /// Quick Documentation (F1): into the window when it's showing, or the
    /// popup's documentation moved there when it's already up (pressed
    /// twice), else the popup.
    pub(crate) fn quick_documentation(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        if self.documentation.is_showing(tree) {
            self.hover.window_doc(editor);
            return;
        }
        if let Some(md) = self.hover.take_caret_popup(tree) {
            self.show_tool_window(tree, &Action::new(TOGGLE), false);
            let styler = self.syntax.code_styler();
            self.documentation.show(tree, &md, &styler);
            return;
        }
        self.hover.quick_doc(editor);
    }

    /// The header's switch shown as set.
    pub(crate) fn sync_documentation_switch(&mut self, tree: &mut WidgetTree) {
        let on = self.settings.bool(AUTO_UPDATE_KEY);
        let Some((_, _, kinds, bars)) = self
            .tool_controls
            .iter()
            .find(|(action, ..)| action.as_str() == TOGGLE)
        else {
            return;
        };
        for (k, kind) in kinds.iter().enumerate() {
            if !matches!(kind, crate::ControlKind::Custom(a) if *a == AUTO_UPDATE) {
                continue;
            }
            if let Some(&bar) = bars.get(k)
                && let Some(b) = tree.get_mut_quiet::<oxide_ui::kit::widgets::IconBar>(bar)
                && let Some(r) = b.set_on(0, on)
            {
                tree.invalidate(r);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn documentation_settle_now(&mut self) {
        if self.documentation.due.is_some() {
            self.documentation.due = Some(Instant::now());
        }
    }

    #[cfg(test)]
    pub(crate) fn documentation_text(&self, tree: &mut WidgetTree) -> Option<String> {
        let v = self.documentation.view.get()?;
        tree.get_mut_quiet::<DocPopup>(v).map(|d| d.plain_text())
    }
}
