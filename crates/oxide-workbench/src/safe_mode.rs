//! Safe Mode in the workbench (D-750; `trust` keeps what's trusted): an
//! untrusted project opens with nothing of it run, says so in the title
//! bar ("Safe Mode") and in a banner over the editors, and asks to be
//! trusted when something would run its code. Trusting it starts what was
//! held: the profiles, the language servers, version control, and the
//! run, build or session that asked.
//!
//! The banner over the editors is the workbench's editor notification
//! (IntelliJ's `EditorNotificationPanel`): Safe Mode's, else one a
//! profile has for the active file (`profile::EditorNotice`).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::{Dialog, Panel, Prose, Toggle, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree,
};
use oxide_ui::theme;

use crate::profile::{Notice, NoticeLink};
use crate::{Workbench, builds, profile, trust};

/// Trust the project (the banner's link, the title bar's Safe Mode, Find
/// Action's "Trust Project…").
pub const TRUST_PROJECT: Action = Action::new("ide.trustProject");

/// What waits for the project to be trusted: done as it was asked once
/// it is.
pub(crate) enum Held {
    Run(
        Box<profile::RunConfig>,
        Option<crate::test_runner::TestFormat>,
        crate::run::StartOptions,
    ),
    Build(Box<builds::BuildCommand>, builds::Purpose),
    /// A configuration launched (run, or debugged if `true`), by name,
    /// with its steps before launch (D-757).
    Launch(String, bool),
    /// A configuration to debug, by name: its plan is made once trusted
    /// (making it may run the project's tools, D-757).
    Debug(String),
    /// An action of version control's.
    Action(Action),
    /// A coding agent's session (its process starts once trusted).
    Agents,
    /// An agent's (or an MCP client's) call of a tool that runs the
    /// project's code (D-704): made once trusted, else answered that it
    /// wasn't.
    Tool(Box<crate::agent_tools::ToolCall>),
    /// An external tool run in the project (D-820), where it was run
    /// from: it runs once trusted.
    External(Box<(crate::external_tools::Tool, crate::external_tools::Context)>),
}

/// The agents' tools Safe Mode holds (D-704, the user's): those that run
/// the project's code or tools on it (builds, runs, the Terminal, the
/// build tool's model, language servers and formatters, previews).
pub(crate) fn held_tool(name: &str) -> bool {
    // Version control's run the system's program, as the repository's
    // settings and hooks say, and nothing is known of it untrusted.
    name.starts_with("vcs_")
        || matches!(
            name,
            "build_project"
            | "execute_run_configuration"
            | "execute_terminal_command"
            | "xdebug_start_debug_session"
            | "xdebug_evaluate"
            | "get_project_modules"
            | "get_project_dependencies"
            | "get_file_problems"
            | "lint_files"
            | "get_symbol_info"
            | "search_symbol"
            | "analyze_calls"
            | "rename_refactoring"
            | "reformat_file"
            | "optimize_imports"
            | "preview_show"
            | "preview_refresh"
            | "preview_configure"
            // A push runs the repository's pre-push hook (D-1146).
            | "push_branch"
            | "create_pull_request"
        )
}

impl Held {
    /// What it is, for the question: "Running “app”".
    fn what(&self) -> String {
        match self {
            Held::Run(c, ..) => format!("running \u{201c}{}\u{201d}", c.name),
            Held::Build(b, _) => format!("the build \u{201c}{}\u{201d}", b.title),
            Held::Debug(name) | Held::Launch(name, true) => {
                format!("debugging \u{201c}{name}\u{201d}")
            }
            Held::Launch(name, false) => format!("running \u{201c}{name}\u{201d}"),
            Held::Action(_) => "version control".into(),
            Held::Agents => "starting a coding agent".into(),
            Held::Tool(c) => format!("an agent\u{2019}s \u{201c}{}\u{201d}", c.name),
            Held::External(t) => format!("the external tool \u{201c}{}\u{201d}", t.0.name),
        }
    }
}

/// Actions Safe Mode holds (D-750): version control's, its windows
/// included.
pub(crate) fn held_action(a: &Action) -> bool {
    let id = a.as_str();
    id.starts_with("git.")
        || id.starts_with("vcs.")
        || id == "toolwindow.git"
        || id == "toolwindow.commit"
        // Run with Coverage runs the project's code (S14).
        || id == "run.runWithCoverage"
}

/// Whether a link in a project's document opens in Safe Mode (D-757): a
/// web page or a mail address; not `file:` and other schemes, which the
/// system hands to whatever opens them (the project's own app or script).
pub(crate) fn opens_in_safe_mode(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|p| lower.starts_with(p))
}

/// Why the trust question is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// The project opening: Don't Open, Preview in Safe Mode, Trust
    /// Project.
    Open,
    /// Something held: Cancel, Trust Project.
    Run,
}

/// The trust question on screen.
pub(crate) struct TrustPrompt {
    pub(crate) overlay: WidgetId,
    pub(crate) choice: Rc<Cell<Option<usize>>>,
    /// "Trust all projects in '…' folder".
    pub(crate) folder: Rc<Cell<bool>>,
    pub(crate) asked: Asked,
}

/// Safe Mode's parts of the workbench.
#[derive(Default)]
pub(crate) struct SafeMode {
    /// The project isn't trusted: nothing of it runs.
    pub on: bool,
    /// Ask "Trust and Open Project?" when the window first draws.
    pub ask_on_open: bool,
    pub prompt: Option<TrustPrompt>,
    pub held: Vec<Held>,
    /// The title bar's Safe Mode, and its clicks.
    pub button: Option<WidgetId>,
    pub clicked: Rc<Cell<bool>>,
    /// Agents asked for while held were asked about (not again until
    /// another is).
    pub agents_asked: bool,
    /// Ask "Trust Project?" (something held, or Safe Mode clicked).
    pub ask_run: bool,
}

/// Safe Mode's notice (IntelliJ's `SafeModeEditorNotificationProvider`).
pub fn safe_mode_notice() -> Notice {
    Notice {
        text: "Safe Mode: OxIDE runs nothing of this project (build tools, language servers, configurations, version control).".into(),
        links: vec![
            ("Trust Project…".into(), NoticeLink::Action(TRUST_PROJECT)),
            ("Read more".into(), NoticeLink::Doc("project-security#safe-mode")),
        ],
        warning: true,
    }
}

const BANNER_H: f32 = 32.0;
const PAD: f32 = 12.0;
const ICON: f32 = 16.0;
const GAP: f32 = 8.0;
const LINK_GAP: f32 = 16.0;

/// The banner over the editors: hidden (0 high) without a notice.
pub struct Banner {
    notice: Option<Notice>,
    shaped: Option<(f32, Vec<ShapedLine>)>,
    /// Each link's place (window px), for clicks.
    link_rects: Vec<Rect>,
    clicked: Rc<Cell<Option<usize>>>,
}

impl Banner {
    pub fn new(clicked: Rc<Cell<Option<usize>>>) -> Self {
        Self {
            notice: None,
            shaped: None,
            link_rects: Vec::new(),
            clicked,
        }
    }

    /// Show `notice` (or none); true if that changed (it's measured
    /// again then).
    pub fn set(&mut self, notice: Option<Notice>) -> bool {
        if self.notice == notice {
            return false;
        }
        self.notice = notice;
        self.shaped = None;
        self.link_rects.clear();
        true
    }

    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }
}

impl Widget for Banner {
    /// The pointing hand over a link.
    fn mouse_cursor(&self, _frame: Rect, pos: (f32, f32)) -> Option<winit::window::CursorIcon> {
        let over =
            |r: &Rect| pos.0 >= r.x && pos.0 < r.x + r.w && pos.1 >= r.y && pos.1 < r.y + r.h;
        (self.notice.is_some() && self.link_rects.iter().any(over))
            .then_some(winit::window::CursorIcon::Pointer)
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        match self.notice {
            // The island's gap under it.
            Some(_) => (0.0, BANNER_H + theme::metrics().island_gap),
            None => (0.0, 0.0),
        }
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let Some(n) = self.notice.clone() else {
            return;
        };
        let b = cx.bounds();
        let s = cx.scale;
        let r = Rect::new(b.x, b.y, b.w, BANNER_H);
        let (bg, border) = if n.warning {
            (theme::BANNER_WARNING, theme::BANNER_WARNING_BORDER)
        } else {
            (theme::BANNER_INFO, theme::BANNER_INFO_BORDER)
        };
        let radius = theme::metrics().island_radius;
        cx.scene.quad(
            Quad::fill(r, bg.get())
                .rounded(radius)
                .border(1.0, border.get()),
        );
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let style = ui_style(theme::UI_FONT_SIZE);
            let mut lines = vec![
                cx.text
                    .shape_line(&n.text, &[], theme::UI_TEXT.get(), &style, s),
            ];
            for (t, _) in &n.links {
                lines.push(cx.text.shape_line(t, &[], theme::LINK.get(), &style, s));
            }
            self.shaped = Some((s, lines));
        }
        let Some((_, lines)) = &self.shaped else {
            return;
        };
        let mid = |h: f32| ((r.y + (r.h - h) / 2.0) * s).round() / s;
        let icon = if n.warning {
            oxide_ui::icons::status_warning()
        } else {
            oxide_ui::icons::status_info()
        };
        let mut x = r.x + PAD;
        cx.text
            .paint_icon(cx.scene, icon, (x, mid(ICON)), ICON, 1.0);
        x += ICON + GAP;
        // The links keep their room; the text is cut before them.
        let links_w: f32 = lines[1..].iter().map(|l| l.width / s + LINK_GAP).sum();
        let room = (r.x + r.w - PAD - links_w - x).max(0.0);
        let text = &lines[0];
        cx.scene.push_clip(Rect::new(x, r.y, room, r.h));
        cx.text
            .paint_line(cx.scene, text, (x, mid(text.height / s)));
        cx.scene.pop_clip();
        x += (text.width / s).min(room);
        self.link_rects.clear();
        for l in &lines[1..] {
            x += LINK_GAP;
            let w = l.width / s;
            cx.text.paint_line(cx.scene, l, (x, mid(l.height / s)));
            self.link_rects.push(Rect::new(x, r.y, w, r.h));
            x += w;
        }
    }

    fn event(&mut self, _cx: &mut EventCx, event: &Event) -> bool {
        if self.notice.is_none() {
            return false;
        }
        let at = |rects: &[Rect], p: (f32, f32)| {
            rects
                .iter()
                .position(|r| p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h)
        };
        match event {
            Event::MouseMoved { .. } | Event::MouseExited => true,
            Event::MouseDown { pos, .. } => {
                if let Some(i) = at(&self.link_rects, *pos) {
                    self.clicked.set(Some(i));
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Banner);
        if let Some(n) = &self.notice {
            cx.node.set_label(n.text.as_str());
        }
    }

    oxide_ui::impl_as_any!();
}

/// The title bar's "Safe Mode" (IntelliJ shows it in the window's title):
/// a warning icon and the words; a click asks to trust the project.
pub struct SafeModeButton {
    hover: bool,
    shaped: Option<(f32, ShapedLine)>,
    clicked: Rc<Cell<bool>>,
}

const BUTTON_PAD: f32 = 8.0;
const BUTTON_GAP: f32 = 4.0;

fn button_h() -> f32 {
    if theme::compact() { 26.0 } else { 30.0 }
}

fn button_font() -> f32 {
    if theme::compact() { 12.0 } else { 13.0 }
}

impl SafeModeButton {
    pub fn new(clicked: Rc<Cell<bool>>) -> Self {
        Self {
            hover: false,
            shaped: None,
            clicked,
        }
    }

    fn line(&mut self, text: &mut oxide_render::TextSystem, s: f32) -> ShapedLine {
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let l = text.shape_line(
                "Safe Mode",
                &[],
                theme::WARNING.get(),
                &ui_style(button_font()),
                s,
            );
            self.shaped = Some((s, l));
        }
        self.shaped.as_ref().expect("just shaped").1.clone()
    }
}

impl Widget for SafeModeButton {
    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn style(&self) -> Style {
        Style::default()
    }

    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let l = self.line(cx.text, cx.scale);
        (
            (BUTTON_PAD + ICON + BUTTON_GAP + l.width / cx.scale + BUTTON_PAD).round(),
            button_h(),
        )
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        Some("The project is open in Safe Mode: nothing of it runs. Click to trust it.".into())
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let h = button_h();
        let r = Rect::new(b.x, b.y + ((b.h - h) / 2.0).round(), b.w, h);
        if self.hover {
            cx.scene.quad(
                Quad::fill(r, theme::HOVER_STRONG.get()).rounded(theme::metrics().toolbar_radius),
            );
        }
        let mid = |size: f32| r.y + ((r.h - size) / 2.0 * s).round() / s;
        let x = r.x + BUTTON_PAD;
        cx.text.paint_icon(
            cx.scene,
            oxide_ui::icons::status_warning(),
            (x, mid(ICON)),
            ICON,
            1.0,
        );
        let l = self.line(cx.text, s);
        cx.text
            .paint_line(cx.scene, &l, (x + ICON + BUTTON_GAP, mid(l.height / s)));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseEntered | Event::MouseExited => {
                self.hover = matches!(event, Event::MouseEntered);
                cx.set_needs_display();
                true
            }
            Event::MouseDown { .. } => {
                self.clicked.set(true);
                true
            }
            Event::MouseUp { .. } | Event::MouseMoved { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label("Safe Mode: trust the project");
    }

    oxide_ui::impl_as_any!();
}

/// The trust question: `title` and `lines`, the folder checkbox, and its
/// buttons for why it's asked.
fn show_prompt(
    tree: &mut WidgetTree,
    root: &Path,
    title: &str,
    lines: &[String],
    asked: Asked,
) -> TrustPrompt {
    let folder = Rc::new(Cell::new(false));
    let parent = root.parent().map(Path::to_path_buf);
    let f = folder.clone();
    let lines: Vec<String> = lines.to_vec();
    let content = Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
        let col = tree.add_child(
            body,
            Panel::new(Style {
                flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
                gap: oxide_ui::kit::taffy::Size {
                    width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                    height: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                },
                ..Default::default()
            }),
        );
        for l in &lines {
            tree.add_child(
                col,
                Prose::new(l)
                    .color(theme::UI_TEXT_SECONDARY)
                    .max_width(460.0),
            );
        }
        if let Some(p) = &parent {
            tree.add_child(
                col,
                Toggle::new(
                    format!(
                        "Trust all projects in \u{2018}{}\u{2019} folder",
                        trust::display(p)
                    ),
                    false,
                )
                .on_change(move |_, on| f.set(on)),
            );
        }
    });
    let (overlay, choice) = match asked {
        Asked::Open => Dialog::show_with(
            tree,
            title,
            &[],
            Some(content),
            &["Don't Open", "Preview in Safe Mode", "Trust Project"],
            2,
            0,
        ),
        Asked::Run => Dialog::show_with(
            tree,
            title,
            &[],
            Some(content),
            &["Cancel", "Trust Project"],
            1,
            0,
        ),
    };
    TrustPrompt {
        overlay,
        choice,
        folder,
        asked,
    }
}

impl Workbench {
    /// Open the project in Safe Mode (D-750): nothing of it runs until
    /// it's trusted. `ask`: ask "Trust and Open Project?" when the window
    /// first draws. Before the profiles and servers are set.
    pub fn enter_safe_mode(&mut self, tree: &mut WidgetTree, ask: bool) {
        self.safe.on = true;
        self.safe.ask_on_open = ask;
        self.analysis.hold(true);
        self.git.hold(true);
        self.agents.held = true;
        if let Some(b) = self.safe.button {
            tree.set_hidden(b, false);
        }
        self.notices_key = None;
        tree.set_needs_layout();
    }

    /// Is the project open in Safe Mode?
    pub fn in_safe_mode(&self) -> bool {
        self.safe.on
    }

    /// Trust the project (D-750): remembered, and everything held starts:
    /// the profiles, the language servers (on the next sync), version
    /// control, and what asked.
    pub(crate) fn trust_project(&mut self, tree: &mut WidgetTree, folder: bool) {
        let remembered = if folder && let Some(p) = self.root_dir.parent() {
            // A Trusted Location, in the global settings.
            let list = trust::add_location(&self.settings.list(trust::LOCATIONS), p);
            self.settings.set(
                trust::LOCATIONS,
                Some(serde_json::Value::from(list)),
                crate::settings::Scope::Global,
            );
            self.save_settings();
            Ok(())
        } else {
            trust::trust_project(&self.root_dir)
        };
        if let Err(e) = remembered {
            self.notice = Some(format!("Can't remember the project as trusted: {e}"));
        }
        self.leave_safe_mode(tree);
    }

    /// Safe Mode ends: what it held starts.
    pub(crate) fn leave_safe_mode(&mut self, tree: &mut WidgetTree) {
        if !self.safe.on {
            return;
        }
        self.safe.on = false;
        self.analysis.hold(false);
        self.git.hold(false);
        self.agents.held = false;
        if let Some(b) = self.safe.button {
            tree.set_hidden(b, true);
        }
        // The run configurations the project suggests, asked now (D-757).
        self.run_detect_started = false;
        // The project's chosen profiles, now (their tasks start).
        self.profile_state.applied = None;
        self.run_profiles(tree);
        if !self.profile_state.parts.is_empty() && self.profile_state.applied.is_none() {
            self.apply_profiles(tree, "auto");
        }
        for h in std::mem::take(&mut self.safe.held) {
            match h {
                Held::Run(c, t, o) => self.run.start_with(*c, t, o),
                Held::Build(b, p) => self.start_build_now(*b, p),
                Held::Debug(name) => self.debug_now(tree, &name),
                Held::Launch(name, debug) => {
                    if self.launch_top(&name, debug, false) && debug {
                        self.debug_now(tree, &name);
                    }
                }
                Held::Action(a) => {
                    if tree.perform_action(&a).is_none() {
                        self.perform_action_without_cx(tree, &a);
                    }
                }
                Held::Agents => {}
                Held::Tool(call) => self.run_agent_tool(tree, *call),
                Held::External(t) => {
                    let (tool, cx) = *t;
                    // What it asks is asked now (D-840).
                    self.ask_and_run_tool(tree, tool, cx);
                }
            }
        }
        self.notices_key = None;
        tree.set_needs_layout();
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    /// `held` runs now if the project is trusted (returned to do so);
    /// else it waits and the trust question is asked.
    pub(crate) fn unless_safe(&mut self, held: Held) -> Option<Held> {
        if !self.safe.on {
            return Some(held);
        }
        self.safe.held.push(held);
        self.safe.ask_run = true;
        if let Some(w) = &self.waker {
            w.wake();
        }
        None
    }

    /// Each frame: the trust question asked (the project opening, a
    /// click on Safe Mode, something held) and answered.
    pub(crate) fn run_safe_mode(&mut self, tree: &mut WidgetTree) {
        if !self.safe.on && self.safe.prompt.is_none() {
            return;
        }
        // Agents wanted while held: asked about once.
        if self.safe.on && self.agents.wants_start() {
            if !self.safe.agents_asked {
                self.safe.agents_asked = true;
                self.unless_safe(Held::Agents);
            }
        } else {
            self.safe.agents_asked = false;
        }
        if self.safe.clicked.take() {
            self.safe.ask_run = true;
        }
        if let Some(p) = &self.safe.prompt
            && let Some(c) = p.choice.take()
        {
            let p = self.safe.prompt.take().expect("just seen");
            tree.close_overlay(p.overlay);
            let trusted = match p.asked {
                Asked::Open => c == 2,
                Asked::Run => c == 1,
            };
            if trusted {
                self.trust_project(tree, p.folder.get());
            } else {
                // What waited is dropped, and launches waiting on it end;
                // agents' calls are told (D-704).
                if !self.safe.held.is_empty() {
                    for h in std::mem::take(&mut self.safe.held) {
                        if let Held::Tool(call) = h {
                            self.answer_tool(
                                &call,
                                crate::agent_tools::text(
                                    "The project isn't trusted (Safe Mode): OxIDE runs nothing of it, and the user didn't trust it.",
                                    true,
                                ),
                            );
                        }
                    }
                    self.launching.clear();
                }
                if p.asked == Asked::Open && c == 0 {
                    // Don't Open: the window closes.
                    self.close_asked = true;
                }
            }
            return;
        }
        if self.safe.prompt.is_some() || !self.safe.on {
            return;
        }
        let name = project_name(&self.root_dir);
        if std::mem::take(&mut self.safe.ask_on_open) {
            self.safe.ask_run = false;
            let (title, lines) = trust::open_question(&name);
            self.safe.prompt = Some(show_prompt(
                tree,
                &self.root_dir,
                &title,
                &lines,
                Asked::Open,
            ));
        } else if std::mem::take(&mut self.safe.ask_run) {
            let what = self
                .safe
                .held
                .first()
                .map_or_else(|| "running the project's code".to_string(), Held::what);
            let mut what_cap = what.clone();
            if let Some(c) = what_cap.get(..1) {
                let up = c.to_uppercase();
                what_cap.replace_range(..1, &up);
            }
            let (title, lines) = trust::run_question(&what_cap);
            self.safe.prompt = Some(show_prompt(
                tree,
                &self.root_dir,
                &title,
                &lines,
                Asked::Run,
            ));
        }
    }
}

/// A folder's name, as the title bar shows it.
fn project_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// What the notification over the editors depends on: the active tab's
/// path and whether it's a text editor, whether the project is in Safe Mode
/// or lightly edited, and the versions of the settings, the profiles'
/// notices and the locks.
pub(crate) type NoticesKey = (Option<(PathBuf, bool)>, bool, u64, u64, u64);

impl Workbench {
    /// The notification over the editors (D-750, D-753): Safe Mode's, else
    /// that the active file is locked by someone else, else the first a
    /// profile has for it. Worked out again only when the active file, Safe
    /// Mode, the settings, the locks or a profile's generation change (D-367); its links' clicks done.
    pub(crate) fn sync_banner(&mut self, tree: &mut WidgetTree) {
        if let Some(i) = self.banner_clicks.take() {
            let link = tree
                .get_mut_quiet::<Banner>(self.banner)
                .and_then(|b| b.notice().and_then(|n| n.links.get(i).cloned()));
            match link.map(|l| l.1) {
                Some(NoticeLink::Action(a)) => {
                    if tree.perform_action(&a).is_none() {
                        self.perform_action_without_cx(tree, &a);
                    }
                }
                Some(NoticeLink::Doc(page)) => self.show_docs(tree, Some(page)),
                Some(NoticeLink::Settings(page)) => {
                    self.settings_dialog.show(tree, &self.settings, true);
                    self.settings_dialog.select_page(tree, page);
                }
                None => {}
            }
        }
        // A file's notices are for its editor: a diff, a merge or another
        // view in a tab (named `Diff: todos.rs` beside the file) gets none
        // (D-1045, found in the docs' screenshots: a diff of a Rust file
        // said it wasn't in the module tree). That it's locked is said over
        // a picture's or another viewer's tab too, which has the file's own
        // path, as the diff's hasn't (D-1798487333).
        let active = self.editors.active().map(|d| {
            let editor = tree.get_mut_quiet::<oxide_editor::EditorView>(d.editor);
            (d.path.clone(), editor.is_some())
        });
        let generation = self
            .editor_notices
            .iter()
            .fold(0u64, |g, n| g.wrapping_add((n.generation)()));
        let key = (
            active,
            self.safe.on || self.light_edit,
            self.settings.version(),
            generation,
            self.git.locks.generation,
        );
        if self.notices_key.as_ref() == Some(&key) {
            return;
        }
        let notice = if self.safe.on {
            Some(safe_mode_notice())
        } else if self.light_edit {
            Some(crate::light_edit::notice())
        } else {
            key.0.as_ref().and_then(|(p, in_editor)| {
                let locked = self.git.lock_of(p).and_then(crate::vcs_locks::notice);
                locked.or_else(|| {
                    self.editor_notices
                        .iter()
                        .filter(|_| *in_editor)
                        .find_map(|n| (n.notice)(p, &self.settings))
                })
            })
        };
        self.notices_key = Some(key);
        let changed = tree
            .get_mut_quiet::<Banner>(self.banner)
            .is_some_and(|b| b.notice() != notice.as_ref());
        if changed {
            if let Some(b) = tree.get_mut::<Banner>(self.banner) {
                b.set(notice);
            }
            tree.set_needs_layout();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web_links_open_in_safe_mode() {
        use super::opens_in_safe_mode as opens;
        assert!(opens("https://example.com/a"));
        assert!(opens("HTTP://example.com"));
        assert!(opens("mailto:a@example.com"));
        assert!(!opens("file:///tmp/p/run.command"));
        assert!(!opens("vscode://x"));
        assert!(!opens("/Applications/Calculator.app"));
        assert!(!opens("javascript:alert(1)"));
    }
}
