//! Around a session's log (D-264), after OpenIDEA's:
//!
//! - **The Changes sidebar** at the chat's right: "Changes · N files",
//!   Rollback All and Hide; Whole Session or Last Turn; "Since the session
//!   started +a −r"; then each file changed, its name coloured by what
//!   happened to it (added green, modified blue), its folder muted, its
//!   lines added and removed at the right. Double-click shows its diff, the
//!   menu also rolls it back. It shows once there are changes, unless
//!   hidden; Review Code in the header shows or hides it. Its width is the
//!   split's, dragged.
//! - **The meters** under the composer: the context used ("24k/1M", a bar,
//!   "2%"), the account's limits the agent reports ("5h", a bar, "46%"),
//!   the session's cost if given, and the time the agent has worked.
//! - **The pills** above the composer: "2 References", "1 Artifact", each
//!   opening a menu of what the session pointed at, and "1 Monitor", the
//!   commands the agent watches in the background.

use oxide_render::Quad;
use oxide_ui::kit::widgets::{SplitOptions, set_pane_visible};

use super::log::{Asset, MUTED, SUBTLE};
use super::*;

/// The sidebar's width when it first shows (OpenIDEA's 280 px).
const PANE_WIDTH: f32 = 280.0;
/// A file's name, by what happened to it (OpenIDEA's VCS colours).
const NEW_FILE: oxide_ui::theme::Token = oxide_ui::theme::AGENT_FILE_NEW;
const MODIFIED: oxide_ui::theme::Token = oxide_ui::theme::AGENT_FILE_MODIFIED;

/// The sidebar's widgets.
pub(super) struct ChangesPane {
    pub split: WidgetId,
    /// Accept (a worktree's changes into your checkout, D-267).
    pub accept: WidgetId,
    pub count: WidgetId,
    pub modes: WidgetId,
    /// The modes' segmented control (D-302).
    pub mode_control: WidgetId,
    pub summary: WidgetId,
    pub list: WidgetId,
    pub empty: WidgetId,
}

/// The chat's conversation (`conv`) beside the Changes sidebar, in
/// `container`; the sidebar hidden until there are changes.
pub(super) fn changes_pane(
    tree: &mut WidgetTree,
    container: WidgetId,
    conv: WidgetId,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> ChangesPane {
    let pane = tree.add(
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        })
        .background(theme::BG),
    );
    let pad = LengthPercentage::length;
    let header = tree.add_child(
        pane,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                // The chat header's height (D-303).
                height: Dimension::length(HEADER_H),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(10.0),
                right: pad(4.0),
                top: pad(0.0),
                bottom: pad(0.0),
            },
            ..row_style(6.0)
        }),
    );
    tree.add_child(header, Label::new("Changes").color(theme::UI_TEXT).bold());
    let count = tree.add_child(header, Label::new("").color(MUTED));
    tree.add_child(header, Panel::new(spacer()));
    let a = clicks.clone();
    let accept = tree.add_child(
        header,
        IconBar::new(vec![(
            oxide_ui::icons::test_passed().clone(),
            "Accept Changes into Your Checkout…".into(),
        )])
        .on_click(move |_, _| a.borrow_mut().push(ChatClick::Accept)),
    );
    tree.set_hidden(accept, true);
    let c = clicks.clone();
    tree.add_child(
        header,
        IconBar::new(vec![
            // Refresh (D-292): git asked again for a worktree; a session's
            // edits checked against the files.
            (oxide_ui::icons::refresh().clone(), "Refresh".into()),
            (
                oxide_ui::icons::vcs_revert().clone(),
                "Rollback All Changes…".into(),
            ),
            (oxide_ui::icons::hide().clone(), "Hide Changes".into()),
        ])
        .on_click(move |_, i| {
            c.borrow_mut().push(match i {
                0 => ChatClick::RefreshChanges,
                1 => ChatClick::RollbackAll,
                _ => ChatClick::TogglePane,
            })
        }),
    );
    // Divided from what's under it by a hairline, as the chat's header
    // (D-302).
    tree.add_child(pane, oxide_ui::kit::widgets::Hairline(theme::SHELL.into()));
    // Whole Session | Last Turn, as Air's (D-302): a segmented control the
    // pane's width, its fill sliding to the chosen one.
    let modes = tree.add_child(
        pane,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(8.0),
                bottom: pad(2.0),
            },
            ..Default::default()
        }),
    );
    let m = clicks.clone();
    let mode_control = tree.add_child(
        modes,
        oxide_ui::kit::widgets::SegmentedControl::new(
            vec!["Whole Session".into(), "Last Turn".into()],
            0,
        )
        .on_change(move |_, k| m.borrow_mut().push(ChatClick::ChangesMode(k == 1))),
    );
    let summary = tree.add_child(
        pane,
        Label::new("").color(SUBTLE).size(12.0).with_style(Style {
            margin: oxide_ui::kit::taffy::Rect {
                left: LengthPercentageAuto::length(10.0),
                right: LengthPercentageAuto::length(10.0),
                top: LengthPercentageAuto::length(4.0),
                bottom: LengthPercentageAuto::length(4.0),
            },
            ..Default::default()
        }),
    );
    let (o, m) = (clicks.clone(), clicks.clone());
    let mut list = TreeView::new(FileTree {
        root: Default::default(),
        nodes: vec![root_node(Vec::new())],
        mounts: Vec::new(),
    })
    .on_open_node(move |_, n| {
        if n > 0 {
            o.borrow_mut().push(ChatClick::ReviewFile(n as usize - 1));
        }
    })
    .on_menu(move |_, _, at| m.borrow_mut().push(ChatClick::FileMenu(at)));
    list.set_hide_root(true);
    list.set_detail_colors(vec![Some(ADDED.into()), Some(REMOVED.into())]);
    let list = tree.add_child(pane, list);
    let empty = tree.add_child(
        pane,
        Label::new("No changes yet")
            .color(SUBTLE)
            .size(12.0)
            .with_style(Style {
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(10.0),
                    right: LengthPercentageAuto::length(10.0),
                    top: LengthPercentageAuto::length(8.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
    );
    let split = split(
        tree,
        container,
        conv,
        pane,
        SplitOptions {
            line: theme::SHELL.into(),
            grab: 6.0,
            min: 200.0,
            ..SplitOptions::new(
                oxide_ui::kit::widgets::Axis::Horizontal,
                oxide_ui::kit::widgets::Side::Trailing,
                PANE_WIDTH,
            )
        },
    );
    set_pane_visible(tree, split, false, false);
    ChangesPane {
        split,
        accept,
        count,
        modes,
        mode_control,
        summary,
        list,
        empty,
    }
}

/// The changes the sidebar lists: the whole session's, or only the last
/// turn's (edits made since its message), each file with its edits.
pub(super) fn listed(changes: &[Change], last_turn: bool) -> Vec<(PathBuf, Vec<Step>)> {
    let latest = changes
        .iter()
        .flat_map(|c| c.turns.iter().copied())
        .max()
        .unwrap_or(0);
    changes
        .iter()
        .filter_map(|c| {
            let steps: Vec<Step> = c
                .steps
                .iter()
                .zip(&c.turns)
                .filter(|(_, t)| !last_turn || **t == latest)
                .map(|(s, _)| s.clone())
                .collect();
            (!steps.is_empty()).then(|| (c.path.clone(), steps))
        })
        .collect()
}

/// A file's columns: its lines added and removed; a new file's only its
/// added (it can't have lost any: no "−0", D-368). The column stays,
/// empty, so the others line up.
fn line_counts(added: usize, removed: usize, new: bool) -> Vec<String> {
    vec![
        format!("+{added}"),
        if new {
            String::new()
        } else {
            format!("\u{2212}{removed}")
        },
    ]
}

/// A file's lines added and removed over its edits.
pub(super) fn step_counts(steps: &[Step]) -> (usize, usize) {
    steps.iter().fold((0, 0), |(a, r), (old, new)| {
        let (x, y) = log::diff_counts(old.as_deref().unwrap_or(""), new);
        (a + x, r + y)
    })
}

/// The sidebar kept current: its count, its mode buttons, its summary and
/// its list. `sig` is what it shows (rebuilt only when that changes).
pub(super) fn sync_changes(
    tree: &mut WidgetTree,
    p: &ChangesPane,
    files: &[(PathBuf, Vec<Step>)],
    total_files: usize,
    last_turn: bool,
    root: &Path,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) {
    if let Some(l) = tree.get_mut::<Label>(p.count) {
        l.set_text(match total_files {
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        });
    }
    // Whole Session | Last Turn: the control follows the mode (its fill
    // slides; D-302).
    let _ = clicks;
    if let Some(m) = tree.get_mut_quiet::<oxide_ui::kit::widgets::SegmentedControl>(p.mode_control)
        && m.set_selected(usize::from(last_turn))
    {
        let f = tree.frame(p.mode_control);
        tree.invalidate(f);
    }
    let (added, removed) = files.iter().fold((0, 0), |(a, r), (_, steps)| {
        let (x, y) = step_counts(steps);
        (a + x, r + y)
    });
    if let Some(l) = tree.get_mut::<Label>(p.summary) {
        let since = if last_turn {
            "Since the last turn started"
        } else {
            "Since the session started"
        };
        l.set_text(format!("{since}  +{added} \u{2212}{removed}"));
    }
    tree.set_hidden(p.empty, !files.is_empty());
    if let Some(l) = tree.get_mut::<Label>(p.empty) {
        l.set_text(if last_turn {
            "The last turn changed no files"
        } else {
            "No changes yet"
        });
    }
    // One row a file: its name (coloured), its folder (muted); its lines.
    let mut nodes = vec![root_node((1..=files.len() as u32).collect())];
    let mut spans = vec![None];
    let mut details = vec![None];
    let mut icons = vec![None];
    for (path, steps) in files {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let folder = path
            .parent()
            .and_then(|d| d.strip_prefix(root).ok())
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let made = steps.first().is_some_and(|s| s.0.is_none());
        let color = if made { NEW_FILE } else { MODIFIED };
        let label = if folder.is_empty() {
            name.clone()
        } else {
            format!("{name}  {folder}")
        };
        spans.push(Some(vec![
            (
                0..name.len(),
                oxide_render::SpanStyle {
                    color: color.get(),
                    ..Default::default()
                },
            ),
            (
                name.len()..label.len(),
                oxide_render::SpanStyle {
                    color: SUBTLE.get(),
                    ..Default::default()
                },
            ),
        ]));
        nodes.push(Node {
            name: label.into(),
            parent: 0,
            children: Vec::new(),
            is_dir: false,
            depth: 1,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        let (a, r) = step_counts(steps);
        details.push(Some(line_counts(a, r, made)));
        icons.push(Some(crate::language::icon_for_name(&[], &name)));
    }
    if let Some(v) = tree.get_mut::<TreeView>(p.list) {
        v.set_tree(FileTree {
            root: root.to_path_buf(),
            nodes,
            mounts: Vec::new(),
        });
        v.set_node_icons(icons);
        v.set_node_spans(spans);
        v.set_node_details(details);
        v.expand_all();
    }
    tree.set_needs_layout();
}

/// The sidebar for a worktree (D-267), from git, as OpenIDEA's grouped
/// view: "Uncommitted" with its files, "Committed" with each commit and its
/// files; each file's name coloured by its status, its folder muted, its
/// lines at the right. Returns each row's file (by node, the root left
/// out; `None` for a group or a commit), for its clicks.
pub(super) fn sync_git(
    tree: &mut WidgetTree,
    p: &ChangesPane,
    g: &oxide_git::worktree::Changes,
    w: &SessionWorktree,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) -> Vec<Option<PathBuf>> {
    let _ = clicks;
    tree.set_hidden(p.accept, false);
    tree.set_hidden(p.modes, true);
    tree.set_hidden(p.empty, !g.uncommitted.is_empty() || !g.commits.is_empty());
    let files: usize = g.uncommitted.len() + g.commits.iter().map(|c| c.files.len()).sum::<usize>();
    if let Some(l) = tree.get_mut::<Label>(p.count) {
        l.set_text(match files {
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        });
    }
    let all = g
        .uncommitted
        .iter()
        .chain(g.commits.iter().flat_map(|c| &c.files));
    let (added, removed) = all.fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
    let base: String = w.tree.base.chars().take(7).collect();
    if let Some(l) = tree.get_mut::<Label>(p.summary) {
        l.set_text(format!(
            "{} vs {base}  +{added} \u{2212}{removed}",
            w.tree.branch
        ));
    }
    if let Some(l) = tree.get_mut::<Label>(p.empty) {
        l.set_text("No changes yet");
    }
    let mut nodes = vec![root_node(Vec::new())];
    let mut spans = vec![None];
    let mut details = vec![None];
    let mut icons: Vec<Option<Icon>> = vec![None];
    let mut iconless = vec![false];
    let mut rows: Vec<Option<PathBuf>> = Vec::new();
    // A node, its parent and depth; returns its id.
    let push = |nodes: &mut Vec<Node>, name: String, parent: u32, depth: u16, dir: bool| {
        let id = nodes.len() as u32;
        nodes.push(Node {
            name: name.into(),
            parent,
            children: Vec::new(),
            is_dir: dir,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        nodes[parent as usize].children.push(id);
        id
    };
    let file_row = |f: &oxide_git::worktree::FileChange| {
        let name = f
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let folder = f
            .path
            .parent()
            .map(|d| d.display().to_string())
            .unwrap_or_default();
        let color = match f.status {
            'A' => NEW_FILE,
            'D' => oxide_ui::theme::AGENT_FILE_DELETED,
            _ => MODIFIED,
        };
        let label = if folder.is_empty() {
            name.clone()
        } else {
            format!("{name}  {folder}")
        };
        let span = vec![
            (
                0..name.len(),
                oxide_render::SpanStyle {
                    color: color.get(),
                    ..Default::default()
                },
            ),
            (
                name.len()..label.len(),
                oxide_render::SpanStyle {
                    color: SUBTLE.get(),
                    ..Default::default()
                },
            ),
        ];
        (label, span, crate::language::icon_for_name(&[], &name))
    };
    let counts = |fs: &[oxide_git::worktree::FileChange]| {
        let (a, r) = fs
            .iter()
            .fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
        Some(vec![format!("+{a}"), format!("\u{2212}{r}")])
    };
    let add_files = |nodes: &mut Vec<Node>,
                     parent: u32,
                     depth: u16,
                     fs: &[oxide_git::worktree::FileChange],
                     spans: &mut Vec<_>,
                     details: &mut Vec<_>,
                     icons: &mut Vec<Option<Icon>>,
                     iconless: &mut Vec<bool>,
                     rows: &mut Vec<Option<PathBuf>>| {
        for f in fs {
            let (label, span, icon) = file_row(f);
            push(nodes, label, parent, depth, false);
            spans.push(Some(span));
            details.push(Some(line_counts(f.added, f.removed, f.status == 'A')));
            icons.push(Some(icon));
            iconless.push(false);
            rows.push(Some(f.path.clone()));
        }
    };
    if !g.uncommitted.is_empty() {
        let n = g.uncommitted.len();
        let id = push(
            &mut nodes,
            format!("Uncommitted  {n} file{}", if n == 1 { "" } else { "s" }),
            0,
            1,
            true,
        );
        let _ = id;
        spans.push(None);
        details.push(counts(&g.uncommitted));
        icons.push(None);
        iconless.push(true);
        rows.push(None);
        add_files(
            &mut nodes,
            id,
            2,
            &g.uncommitted,
            &mut spans,
            &mut details,
            &mut icons,
            &mut iconless,
            &mut rows,
        );
    }
    if !g.commits.is_empty() {
        let n = g.commits.len();
        let group = push(
            &mut nodes,
            format!("Committed  {n} commit{}", if n == 1 { "" } else { "s" }),
            0,
            1,
            true,
        );
        spans.push(None);
        let all: Vec<oxide_git::worktree::FileChange> =
            g.commits.iter().flat_map(|c| c.files.clone()).collect();
        details.push(counts(&all));
        icons.push(None);
        iconless.push(true);
        rows.push(None);
        for c in &g.commits {
            let short: String = c.id.chars().take(7).collect();
            let id = push(
                &mut nodes,
                format!("{short}  {}", c.summary),
                group,
                2,
                true,
            );
            spans.push(Some(vec![(
                0..short.len(),
                oxide_render::SpanStyle {
                    color: SUBTLE.get(),
                    ..Default::default()
                },
            )]));
            details.push(counts(&c.files));
            icons.push(Some(oxide_ui::icons::vcs_branch().clone()));
            iconless.push(false);
            rows.push(None);
            add_files(
                &mut nodes,
                id,
                3,
                &c.files,
                &mut spans,
                &mut details,
                &mut icons,
                &mut iconless,
                &mut rows,
            );
        }
    }
    if let Some(v) = tree.get_mut::<TreeView>(p.list) {
        v.set_tree(FileTree {
            root: w.tree.path.clone(),
            nodes,
            mounts: Vec::new(),
        });
        v.set_node_icons(icons);
        v.set_node_spans(spans);
        v.set_node_details(details);
        v.set_iconless(iconless);
        v.expand_all();
    }
    tree.set_needs_layout();
    rows
}

/// Show or hide the sidebar (sliding).
pub(super) fn show_pane(tree: &mut WidgetTree, p: &ChangesPane, show: bool) {
    if oxide_ui::kit::widgets::is_pane_visible(tree, p.split) != show {
        set_pane_visible(tree, p.split, show, true);
    }
}

// ── Meters ───────────────────────────────────────────────────────────

/// A meter under the composer: a label, a 36×4 bar (if it has a
/// fraction) and a value (OpenIDEA's: muted, no colour thresholds).
pub(super) struct Meter {
    label: String,
    fraction: Option<f32>,
    value: String,
    /// What it measures, in full: its tooltip (D-265) and its name.
    what: String,
    /// A click on it (the context meter's menu).
    on_click: Option<Box<dyn FnMut()>>,
}

const BAR_W: f32 = 36.0;
const BAR_H: f32 = 4.0;
const GAP: f32 = 5.0;

impl Meter {
    pub fn new(label: &str, fraction: Option<f32>, value: &str, what: &str) -> Self {
        Self {
            label: label.into(),
            fraction,
            value: value.into(),
            what: what.into(),
            on_click: None,
        }
    }

    pub fn on_click(mut self, f: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }

    /// Whether a click does something (the context meter).
    pub fn clickable(&self) -> bool {
        self.on_click.is_some()
    }

    /// New readings, in place (D-278): the same widget, so a tooltip
    /// showing for it stays put. True if anything changed.
    pub fn set(&mut self, label: &str, fraction: Option<f32>, value: &str, what: &str) -> bool {
        if self.label == label
            && self.fraction == fraction
            && self.value == value
            && self.what == what
        {
            return false;
        }
        self.label = label.into();
        self.fraction = fraction;
        self.value = value.into();
        self.what = what.into();
        true
    }

    fn parts(&self) -> Vec<&str> {
        [self.label.as_str(), self.value.as_str()]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect()
    }
}

impl Widget for Meter {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let style = oxide_ui::kit::widgets::ui_style(12.0);
        let texts: f32 = self
            .parts()
            .iter()
            .map(|t| {
                cx.text
                    .shape_line(t, &[], MUTED.get(), &style, cx.scale)
                    .width
                    / cx.scale
            })
            .sum();
        let n = self.parts().len() + usize::from(self.fraction.is_some());
        let bar = if self.fraction.is_some() { BAR_W } else { 0.0 };
        (texts + bar + GAP * n.saturating_sub(1) as f32, 22.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = oxide_ui::kit::widgets::ui_style(12.0);
        let mut x = b.x;
        let text = |cx: &mut DrawCx, t: &str, x: &mut f32| {
            if t.is_empty() {
                return;
            }
            let l = cx.text.shape_line(t, &[], SUBTLE.get(), &style, s);
            let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &l, (*x, y));
            *x += l.width / s + GAP;
        };
        // The bar first, then what it is and how full (D-272).
        if let Some(f) = self.fraction {
            let y = (b.y + (b.h - BAR_H) / 2.0).round();
            let track = Rect::new(x, y, BAR_W, BAR_H);
            cx.scene
                .quad(Quad::fill(track, oxide_ui::theme::FILL.get()).rounded(BAR_H / 2.0));
            let w = (BAR_W * f.clamp(0.0, 1.0)).max(if f > 0.0 { BAR_H } else { 0.0 });
            if w > 0.0 {
                cx.scene
                    .quad(Quad::fill(Rect::new(x, y, w, BAR_H), MUTED.get()).rounded(BAR_H / 2.0));
            }
            x += BAR_W + GAP;
        }
        text(cx, &self.label.clone(), &mut x);
        text(cx, &self.value.clone(), &mut x);
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some(self.what.clone())
    }

    fn event(&mut self, cx: &mut oxide_ui::kit::EventCx, event: &oxide_ui::kit::Event) -> bool {
        let Some(f) = &mut self.on_click else {
            return false;
        };
        match event {
            oxide_ui::kit::Event::MouseDown { .. } => {
                f();
                true
            }
            oxide_ui::kit::Event::MouseUp { .. } => true,
            oxide_ui::kit::Event::MouseEntered | oxide_ui::kit::Event::MouseMoved { .. } => {
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Pointer);
                }
                false
            }
            oxide_ui::kit::Event::MouseExited => {
                if let Some(w) = cx.window() {
                    w.set_cursor(winit::window::CursorIcon::Default);
                }
                false
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Meter);
        cx.node.set_label(self.what.clone());
        cx.node.set_value(self.value.clone());
        if let Some(f) = self.fraction {
            cx.node.set_numeric_value(f64::from(f * 100.0));
        }
    }

    oxide_ui::impl_as_any!();
}

/// Tokens as OpenIDEA shows them: 850, 83.1k, 167k, 1M, 1.5M.
pub(super) fn tokens(n: u64) -> String {
    let trim = |v: f64| {
        let s = format!("{v:.1}");
        s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
    };
    match n {
        0..1000 => n.to_string(),
        1000..100_000 => format!("{}k", trim(n as f64 / 1000.0)),
        100_000..1_000_000 => format!("{}k", n / 1000),
        _ => format!("{}M", trim(n as f64 / 1_000_000.0)),
    }
}

/// How long until `at` (seconds since the epoch), as OpenIDEA counts down:
/// "45m", "2h 51m", "5d 3h".
pub(super) fn until(at: u64) -> String {
    let left = at.saturating_sub(now());
    let (d, h, m) = (left / 86_400, left % 86_400 / 3600, left % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{}m", m.max(1)),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h"),
    }
}

/// The meters to show: (label, fraction, value, its tooltip).
pub(super) fn meters(
    usage: Option<(u64, u64)>,
    limits: Option<&Vec<Limit>>,
    cost: Option<&(f64, String)>,
    work_ms: u64,
) -> Vec<(String, Option<f32>, String, String)> {
    let mut out = Vec::new();
    if let Some((used, size)) = usage.filter(|u| u.1 > 0) {
        let pct = (used * 100 / size).min(100);
        out.push((
            String::new(),
            Some(used as f32 / size as f32),
            format!("{pct}%"),
            format!(
                "Context window: {} of {} tokens used. Click for its usage or to compact.",
                tokens(used),
                tokens(size)
            ),
        ));
    }
    for l in limits.into_iter().flatten() {
        out.push((
            l.short.clone(),
            Some(l.used / 100.0),
            format!("{}%", l.used.round() as u32),
            match l.resets {
                Some(at) => format!(
                    "{}: {}% used, resets in {}",
                    l.name,
                    l.used.round() as u32,
                    until(at)
                ),
                None => format!("{}: {}% used", l.name, l.used.round() as u32),
            },
        ));
    }
    if let Some((amount, currency)) = cost {
        let sign = if currency == "USD" { "$" } else { "" };
        out.push((
            String::new(),
            None,
            format!("{sign}{amount:.2}"),
            "What this session has cost".to_string(),
        ));
    }
    if work_ms >= 1000 {
        out.push((
            String::new(),
            None,
            log::duration(work_ms / 1000 * 1000),
            "Time the agent spent on this session".to_string(),
        ));
    }
    out
}

// ── Pills ────────────────────────────────────────────────────────────

/// "2 References", "1 Artifact" and "1 Monitor" pills (each opening its
/// menu), rebuilt into `row`; hidden with none.
pub(super) fn sync_pills(
    tree: &mut WidgetTree,
    row: WidgetId,
    assets: &[Asset],
    monitors: usize,
    clicks: &Rc<RefCell<Vec<ChatClick>>>,
) {
    for w in tree.children(row).to_vec() {
        tree.remove(w);
    }
    let refs = assets.iter().filter(|a| a.is_reference()).count();
    let arts = assets.len() - refs;
    for (click, n, one, many, icon) in [
        (
            ChatClick::Assets(true),
            refs,
            "1 Reference",
            "References",
            oxide_ui::icons::bookmark(),
        ),
        (
            ChatClick::Assets(false),
            arts,
            "1 Artifact",
            "Artifacts",
            oxide_ui::icons::archive(),
        ),
        (
            ChatClick::Monitors,
            monitors,
            "1 Monitor",
            "Monitors",
            oxide_ui::icons::general_show(),
        ),
    ] {
        if n == 0 {
            continue;
        }
        let title = if n == 1 {
            one.to_string()
        } else {
            format!("{n} {many}")
        };
        let c = clicks.clone();
        tree.add_child(
            row,
            Pill::new(icon.clone(), title, move || {
                c.borrow_mut().push(click.clone())
            }),
        );
    }
    tree.set_hidden(row, refs + arts + monitors == 0);
    tree.set_needs_layout();
}

/// The Monitors menu's rows: each monitor by what it watches for (its
/// command when it says nothing), oldest first.
pub(super) fn monitor_items(monitors: &[Monitor]) -> Vec<AssetItem> {
    monitors
        .iter()
        .map(|m| AssetItem {
            section: "Monitors".into(),
            label: if m.description.trim().is_empty() {
                m.command.clone()
            } else {
                m.description.clone()
            },
            target: AssetTarget::Monitor {
                id: m.id.clone(),
                command: m.command.clone(),
            },
        })
        .collect()
}

/// The menu's rows for the references or the artifacts: sections ("Issues",
/// "Websites", "Files"…) and their items.
pub(super) fn asset_items(
    assets: &[Asset],
    refs: bool,
    root: &Path,
    titles: &std::collections::HashMap<String, Option<(String, String)>>,
) -> Vec<AssetItem> {
    let mut out: Vec<AssetItem> = assets
        .iter()
        .filter(|a| a.is_reference() == refs)
        .map(|a| match a {
            Asset::Reference { kind, label, url } => AssetItem {
                section: match *kind {
                    "Issue" => "Issues",
                    "Commit" => "Commits",
                    "Discussion" => "Discussions",
                    _ => "Pull Requests",
                }
                .to_string(),
                // With its title and state once `gh` told them (D-265).
                label: match titles.get(url).cloned().flatten() {
                    Some((title, state)) if state.is_empty() => {
                        format!("{kind} {label} · {title}")
                    }
                    Some((title, state)) => format!("{kind} {label} · {title} ({state})"),
                    None => format!("{kind} {label}"),
                },
                target: AssetTarget::Url(url.clone()),
            },
            Asset::Website { label, url } => AssetItem {
                section: "Websites".into(),
                label: label.clone(),
                target: AssetTarget::Url(url.clone()),
            },
            Asset::File(p) => AssetItem {
                section: "Files".into(),
                label: p.strip_prefix(root).unwrap_or(p).display().to_string(),
                target: AssetTarget::File(p.clone()),
            },
        })
        .collect();
    out.sort_by_key(|i| i.section.clone());
    out
}

/// A pill above the prompt that opens a menu ("1 Reference ▾", "71
/// Artifacts ▾"), as Air's (D-288): at rest only a faint 1 px outline and
/// muted text; hovered, filled, its outline lighter and its text bright.
/// The icon and ▾ stay as they are.
pub(super) struct Pill {
    icon: Icon,
    title: String,
    on_click: Box<dyn FnMut()>,
    /// The title shaped muted (at rest) and bright (hovered), per scale.
    shaped: Option<(f32, oxide_render::ShapedLine, oxide_render::ShapedLine)>,
}

/// A pill's outline at rest, its fill and outline hovered, its text's
/// colours (measured from Air's).
const PILL_EDGE: oxide_ui::theme::Token = oxide_ui::theme::POPUP;
const PILL_HOVER: oxide_ui::theme::Token = oxide_ui::theme::POPUP;
const PILL_HOVER_EDGE: oxide_ui::theme::Token = oxide_ui::theme::FILL;
const PILL_TEXT: oxide_ui::theme::Token = oxide_ui::theme::UI_TEXT_DIM;
const PILL_PAD: f32 = 8.0;
const PILL_GAP: f32 = 6.0;

impl Pill {
    #[cfg(test)]
    pub(super) fn title(&self) -> &str {
        &self.title
    }

    fn new(icon: Icon, title: String, f: impl FnMut() + 'static) -> Self {
        Self {
            icon,
            title,
            on_click: Box::new(f),
            shaped: None,
        }
    }

    fn lines(
        &mut self,
        text: &mut oxide_render::TextSystem,
        s: f32,
    ) -> (&oxide_render::ShapedLine, &oxide_render::ShapedLine) {
        if self.shaped.as_ref().is_none_or(|(sc, ..)| *sc != s) {
            let style = oxide_ui::kit::widgets::ui_style(theme::UI_FONT_SIZE);
            let rest = text.shape_line(&self.title, &[], PILL_TEXT.get(), &style, s);
            let lit = text.shape_line(&self.title, &[], theme::UI_TEXT.get(), &style, s);
            self.shaped = Some((s, rest, lit));
        }
        let (_, rest, lit) = self.shaped.as_ref().unwrap();
        (rest, lit)
    }
}

impl Widget for Pill {
    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let s = cx.scale;
        let w = self.lines(cx.text, s).0.width / s;
        (
            PILL_PAD + 16.0 + PILL_GAP + w + PILL_GAP + 12.0 + PILL_PAD,
            FLAT_H,
        )
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let hovered = cx.is_hovered();
        let q = if hovered {
            Quad::fill(b, PILL_HOVER.get()).border(1.0, PILL_HOVER_EDGE.get())
        } else {
            // The island's colour: the log fading out under it doesn't
            // show through (D-535).
            Quad::fill(b, oxide_ui::theme::BG.get()).border(1.0, PILL_EDGE.get())
        };
        cx.scene.quad(q.rounded(6.0));
        let mut x = b.x + PILL_PAD;
        cx.text.paint_icon(
            cx.scene,
            &self.icon,
            (x, b.y + (b.h - 16.0) / 2.0),
            16.0,
            1.0,
        );
        x += 16.0 + PILL_GAP;
        let (rest, lit) = self.lines(cx.text, s);
        let line = if hovered { lit } else { rest }.clone();
        let y = ((b.y + (b.h - line.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &line, (x, y));
        x += line.width / s + PILL_GAP;
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::chevron_down(),
            (x, b.y + (b.h - 12.0) / 2.0),
            12.0,
            0.8,
        );
    }

    fn event(&mut self, cx: &mut oxide_ui::kit::EventCx, event: &oxide_ui::kit::Event) -> bool {
        use oxide_ui::kit::Event;
        match event {
            Event::MouseEntered | Event::MouseExited => {
                cx.set_needs_display();
                false
            }
            Event::MouseDown { .. } => {
                (self.on_click)();
                true
            }
            Event::MouseUp { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.clone());
        cx.node.add_action(accesskit::Action::Click);
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A limit's tooltip counts down to its reset.
    #[test]
    fn limits_tell_when_they_reset() {
        let in_3h = now() + 3 * 3600 + 150;
        let m = meters(
            None,
            Some(&vec![Limit {
                short: "5h".into(),
                name: "5-hour limit".into(),
                used: 19.0,
                resets: Some(in_3h),
            }]),
            None,
            0,
        );
        assert_eq!(m[0].3, "5-hour limit: 19% used, resets in 3h 2m");
        assert_eq!(until(now() + 5 * 86_400 + 3 * 3600 + 30), "5d 3h");
    }

    #[test]
    fn tokens_read_as_openidea_shows_them() {
        assert_eq!(tokens(850), "850");
        assert_eq!(tokens(83_100), "83.1k");
        assert_eq!(tokens(24_000), "24k");
        assert_eq!(tokens(167_400), "167k");
        assert_eq!(tokens(1_000_000), "1M");
        assert_eq!(tokens(1_500_000), "1.5M");
    }

    /// The meters: context, each limit, cost, work time (from a second).
    #[test]
    fn meters_show_what_is_known() {
        let limits = vec![Limit {
            short: "5h".into(),
            name: "5-hour limit".into(),
            used: 46.0,
            resets: None,
        }];
        let m = meters(
            Some((24_200, 1_000_000)),
            Some(&limits),
            Some(&(0.42, "USD".into())),
            185_400,
        );
        let shown: Vec<(&str, &str)> = m.iter().map(|x| (x.0.as_str(), x.2.as_str())).collect();
        assert_eq!(
            shown,
            [("", "2%"), ("5h", "46%"), ("", "$0.42"), ("", "3m 05s")]
        );
        assert!(meters(None, None, None, 500).is_empty());
    }

    /// Last Turn lists only the latest turn's edits.
    #[test]
    fn the_last_turn_lists_its_own_edits() {
        let s = |n: &str| (Some("a".to_string()), n.to_string());
        let changes = vec![
            Change {
                path: "/p/a.rs".into(),
                steps: vec![s("b"), s("c")],
                turns: vec![1, 2],
            },
            Change {
                path: "/p/b.rs".into(),
                steps: vec![s("x")],
                turns: vec![1],
            },
        ];
        assert_eq!(listed(&changes, false).len(), 2);
        let last = listed(&changes, true);
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].1, [s("c")]);
    }
}
