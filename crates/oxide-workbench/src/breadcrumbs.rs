//! Breadcrumbs (D-143, D-145), IntelliJ's navigation bar in the status
//! bar: the project, the folders and the file, then the symbols around the
//! caret (`mod api` › `impl Display for Todo` › `fmt()`), separated by
//! chevrons. Clicking a crumb lists what's inside it in a popup, as
//! IntelliJ's does: a folder's files and folders (choosing a folder lists
//! that one in turn), a file's top-level symbols, a symbol's members. A
//! symbol with nothing inside goes straight to its line. When the path is
//! wider than the bar, crumbs collapse from the left behind `…`. It
//! repaints only when what it shows changes or the mouse moves between
//! crumbs.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList, ui_style};
use oxide_ui::kit::{
    AccessCx, DrawCx, Event, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree,
};
use oxide_ui::theme;

/// What a crumb (or a popup row) stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Folder(PathBuf),
    File(PathBuf),
    /// A symbol in the active editor: its line, and its start byte (to
    /// list what's inside it).
    Symbol {
        line: usize,
        start: usize,
    },
}

/// One crumb: its text, an icon, and what it stands for.
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    pub text: String,
    pub icon: Option<Icon>,
    pub target: Target,
}

// Sizes measured from RustRover's status bar at 1× (D-148): 20 px pills
// (radius 3), 12 px icons 6 px before the text, 6/5 px padding, and a
// 14 px slot for each chevron between pills.
const ICON: f32 = 12.0;
const ICON_GAP: f32 = 6.0;
const CHEVRON: f32 = 14.0;
const CHEVRON_ICON: f32 = 12.0;
const PAD: f32 = 6.0;
const PAD_RIGHT: f32 = 5.0;
pub const PILL: f32 = 20.0;
const PILL_RADIUS: f32 = 3.0;
/// Rows in a crumb's popup before it scrolls.
const POPUP_ROWS: usize = 16;

pub struct Breadcrumbs {
    crumbs: Vec<Crumb>,
    shaped: Vec<Option<(f32, ShapedLine)>>,
    ellipsis: Option<(f32, ShapedLine)>,
    /// Each crumb's x range (window px), as last drawn; empty for crumbs
    /// collapsed behind `…`.
    spans: Vec<(f32, f32)>,
    /// The bar's vertical extent, as last drawn.
    rows: (f32, f32),
    /// The `…` standing for collapsed crumbs (x range), and the first
    /// crumb shown after it (S23: its tooltip lists them).
    ellipsis_span: Option<(f32, f32, usize)>,
    hover: Option<usize>,
    /// Clicked crumbs, for the owner.
    pub clicks: Rc<RefCell<Vec<usize>>>,
}

impl Breadcrumbs {
    pub fn new(clicks: Rc<RefCell<Vec<usize>>>) -> Self {
        Self {
            crumbs: Vec::new(),
            shaped: Vec::new(),
            ellipsis: None,
            spans: Vec::new(),
            rows: (0.0, 0.0),
            ellipsis_span: None,
            hover: None,
            clicks,
        }
    }

    pub fn crumbs(&self) -> &[Crumb] {
        &self.crumbs
    }

    /// Replace the crumbs; returns whether anything changed (repaint it
    /// through `get_mut`).
    pub fn set_crumbs(&mut self, crumbs: Vec<Crumb>) -> bool {
        if crumbs == self.crumbs {
            return false;
        }
        self.shaped = vec![None; crumbs.len()];
        self.crumbs = crumbs;
        self.hover = None;
        true
    }

    /// Where crumb `i` was drawn (window px), to show its popup against.
    pub fn crumb_rect(&self, i: usize) -> Option<Rect> {
        let &(a, b) = self.spans.get(i)?;
        (b > a).then(|| Rect::new(a, self.rows.0, b - a, self.rows.1))
    }

    /// Each crumb shown: where it was drawn and its text (for keyboard
    /// focus, D-915).
    pub fn items(&self) -> Vec<(Rect, String)> {
        (0..self.crumbs.len())
            .filter_map(|i| Some((self.crumb_rect(i)?, self.crumbs[i].text.clone())))
            .collect()
    }

    fn at(&self, x: f32) -> Option<usize> {
        self.spans.iter().position(|&(a, b)| x >= a && x < b)
    }

    fn shape(&mut self, cx: &mut DrawCx, i: usize) -> ShapedLine {
        let s = cx.scale;
        if let Some((sc, l)) = &self.shaped[i]
            && *sc == s
        {
            return l.clone();
        }
        let color = if i + 1 == self.crumbs.len() {
            theme::UI_TEXT
        } else {
            theme::UI_TEXT_SECONDARY
        };
        let l = cx
            .text
            .shape_line(&self.crumbs[i].text, &[], color.get(), &ui_style(12.0), s);
        self.shaped[i] = Some((s, l.clone()));
        l
    }

    /// Crumb `i`'s width: padding, icon, text.
    fn width(&self, line: &ShapedLine, i: usize, scale: f32) -> f32 {
        let icon_w = if self.crumbs[i].icon.is_some() {
            ICON + ICON_GAP
        } else {
            0.0
        };
        PAD + icon_w + line.width / scale + PAD_RIGHT
    }
}

/// The first crumb to show so the rest fit in `room` (the last always
/// shows): 0 if all fit, else the first after those collapsed behind `…`
/// (`ellipsis` wide, plus its chevron).
fn first_shown(widths: &[f32], room: f32, ellipsis: f32) -> usize {
    let total = |from: usize| -> f32 {
        widths[from..].iter().sum::<f32>()
            + (widths.len() - from).saturating_sub(1) as f32 * CHEVRON
    };
    if widths.is_empty() || total(0) <= room {
        return 0;
    }
    (1..widths.len())
        .find(|&from| ellipsis + CHEVRON + total(from) <= room)
        .unwrap_or(widths.len() - 1)
}

impl Widget for Breadcrumbs {
    /// A crumb's popup hangs from it: a click on the crumb only closes it
    /// (D-1132).
    fn is_dropdown_button(&self, _frame: Rect, anchor: Rect) -> bool {
        self.items()
            .iter()
            .any(|&(r, _)| oxide_ui::kit::same_rect(r, anchor))
    }

    /// A crumb's whole text (S23: one cut short shows it); the `…`, the
    /// crumbs it stands for.
    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        if let Some((a, b, first)) = self.ellipsis_span
            && pos.0 >= a
            && pos.0 < b
        {
            return Some(
                self.crumbs[..first]
                    .iter()
                    .map(|c| c.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" › "),
            );
        }
        let i = self.at(pos.0)?;
        Some(self.crumbs.get(i)?.text.clone())
    }

    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.iter_mut().for_each(|s| *s = None);
        self.ellipsis = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::auto(),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::auto(),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        }
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        self.rows = (b.y, b.h);
        let n = self.crumbs.len();
        let lines: Vec<ShapedLine> = (0..n).map(|i| self.shape(cx, i)).collect();
        let widths: Vec<f32> = (0..n).map(|i| self.width(&lines[i], i, s)).collect();
        let ellipsis = match &self.ellipsis {
            Some((sc, l)) if *sc == s => l.clone(),
            _ => {
                let l = cx.text.shape_line(
                    "…",
                    &[],
                    theme::UI_TEXT_SECONDARY.get(),
                    &ui_style(12.0),
                    s,
                );
                self.ellipsis = Some((s, l.clone()));
                l
            }
        };
        let ellipsis_w = PAD + ellipsis.width / s + PAD_RIGHT;
        let first = first_shown(&widths, b.w, ellipsis_w);
        let chevron = |cx: &mut DrawCx, x: f32| {
            let y = b.y + (b.h - CHEVRON_ICON) / 2.0;
            let x = x + (CHEVRON - CHEVRON_ICON) / 2.0;
            cx.text.paint_icon(
                cx.scene,
                oxide_ui::icons::chevron_right(),
                ((x * s).round() / s, (y * s).round() / s),
                CHEVRON_ICON,
                0.8,
            );
        };
        let mut x = b.x;
        self.spans = vec![(0.0, 0.0); n];
        self.ellipsis_span = (first > 0).then_some((b.x, b.x + ellipsis_w, first));
        if first > 0 {
            let y = b.y + (b.h - ellipsis.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, &ellipsis, (((x + PAD) * s).round() / s, y));
            x += ellipsis_w;
            chevron(cx, x);
            x += CHEVRON;
        }
        for i in first..n {
            let w = widths[i];
            if self.hover == Some(i) {
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(x, b.y + ((b.h - PILL) / 2.0).floor(), w, PILL),
                        oxide_ui::theme::FILL_HOVER.get(),
                    )
                    .rounded(PILL_RADIUS),
                );
            }
            let mut tx = x + PAD;
            if let Some(icon) = &self.crumbs[i].icon {
                let y = b.y + (b.h - ICON) / 2.0;
                cx.text.paint_icon(
                    cx.scene,
                    icon,
                    ((tx * s).round() / s, (y * s).round() / s),
                    ICON,
                    1.0,
                );
                tx += ICON + ICON_GAP;
            }
            let line = &lines[i];
            let y = b.y + (b.h - line.height / s) / 2.0;
            cx.text
                .paint_line(cx.scene, line, ((tx * s).round() / s, y));
            self.spans[i] = (x, x + w);
            x += w;
            if i + 1 < n {
                chevron(cx, x);
                x += CHEVRON;
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseMoved { pos } => {
                let hover = self.at(pos.0);
                if hover != self.hover {
                    self.hover = hover;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = self.at(pos.0) {
                    self.clicks.borrow_mut().push(i);
                    cx.set_needs_display();
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Navigation);
        let path: Vec<&str> = self.crumbs.iter().map(|c| c.text.as_str()).collect();
        cx.node.set_label(path.join(" › "));
    }

    oxide_ui::impl_as_any!();
}

/// A crumb's popup: what's inside it, one row each.
#[derive(Default)]
pub struct CrumbPopup {
    /// The popup, its rows' targets, the row chosen, and the rect it's
    /// shown against (a folder chosen lists its contents in the same
    /// place).
    open: Option<Open>,
    /// Shown below its crumb (S21: the navigation bar at the top),
    /// else above (in the status bar).
    pub below: bool,
}

type Open = (WidgetId, Vec<Target>, Rc<Cell<Option<usize>>>, Rect);

impl CrumbPopup {
    /// List `rows` above `anchor`, with `selected` highlighted.
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        rows: Vec<(Crumb, Target)>,
        selected: Option<usize>,
    ) {
        self.close(tree);
        if rows.is_empty() {
            return;
        }
        let items = rows
            .iter()
            .map(|(c, _)| PopupItem {
                label: c.text.clone(),
                icon: c.icon.clone(),
                ..Default::default()
            })
            .collect();
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                placement: if self.below {
                    Placement::Below
                } else {
                    Placement::Above
                },
                takes_keys_first: true,
                ..Default::default()
            },
        );
        // A dropdown: scaling and fading in and out (D-1139).
        tree.animate_overlay(popup);
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(items, 0)
            .ui_font()
            .max_rows(POPUP_ROWS)
            .on_accept(move |_, i| c.set(Some(i)));
        if let Some(i) = selected {
            list.set_selected(i);
        }
        list.overlay = Some(popup);
        tree.add_child(popup, list);
        let targets = rows.into_iter().map(|(_, t)| t).collect();
        self.open = Some((popup, targets, chosen, anchor));
    }

    /// The row chosen, once (the popup closes), with the rect it was
    /// shown against.
    pub fn chosen(&mut self, tree: &mut WidgetTree) -> Option<(Target, Rect)> {
        let (popup, targets, chosen, anchor) = self.open.as_ref()?;
        if let Some(i) = chosen.get() {
            let picked = targets.get(i).cloned().map(|t| (t, *anchor));
            let popup = *popup;
            self.open = None;
            tree.close_overlay(popup);
            return picked;
        }
        if !tree.is_overlay(*popup) {
            self.open = None; // dismissed
        }
        None
    }

    #[cfg(test)]
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths_collapse_from_the_left() {
        let w = [50.0, 40.0, 60.0, 30.0];
        // 180 + 3 chevrons of 14 = 222.
        assert_eq!(first_shown(&w, 222.0, 20.0), 0);
        assert_eq!(first_shown(&w, 221.0, 20.0), 1);
        // Without the first: 20 + 14 + 130 + 28 = 192.
        assert_eq!(first_shown(&w, 200.0, 20.0), 1);
        assert_eq!(first_shown(&w, 150.0, 20.0), 2);
        // Never past the last.
        assert_eq!(first_shown(&w, 10.0, 20.0), 3);
    }

    /// Tooltips (S23): a crumb's text; the `…`, the crumbs it hides.
    #[test]
    fn crumbs_and_the_ellipsis_have_tooltips() {
        use oxide_ui::kit::widgets::Panel;
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let strip = tree.add_child(
            root,
            Panel::new(Style {
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(220.0),
                    height: Dimension::length(24.0),
                },
                ..Default::default()
            }),
        );
        let id = tree.add_child(strip, Breadcrumbs::new(Rc::default()));
        let crumb = |t: &str| Crumb {
            text: t.into(),
            icon: None,
            target: Target::Symbol { line: 0, start: 0 },
        };
        tree.get_mut::<Breadcrumbs>(id).unwrap().set_crumbs(vec![
            crumb("mod networking_layer"),
            crumb("impl Display for Connection"),
            crumb("fmt()"),
        ]);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((400.0, 100.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let b = tree.get_mut_quiet::<Breadcrumbs>(id).unwrap();
        let (a, _, first) = b.ellipsis_span.expect("collapsed");
        assert!(first >= 1);
        let hidden = b.tooltip((a + 2.0, 12.0)).unwrap();
        assert!(hidden.starts_with("mod networking_layer"), "{hidden}");
        let last = b.crumb_rect(2).unwrap();
        assert_eq!(b.tooltip((last.x + 4.0, 12.0)).as_deref(), Some("fmt()"));
    }
}
