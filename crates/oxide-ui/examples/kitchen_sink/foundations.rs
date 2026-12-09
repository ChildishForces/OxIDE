//! The guide's first pages: what it is, and the foundations every widget
//! shares (colour, type, icons, spacing and shape).

use oxide_render::Icon;
use oxide_ui::icons;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexWrap, Style};
use oxide_ui::kit::widgets::{Label, Panel, ui_style};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme::{self, Token};

use crate::chrome::{Prose, card, column, eyebrow, grid, hex, pad, row, sized, wide};
use crate::{Ctx, Knobs, Request, Story};

fn no_code(_: &Knobs) -> String {
    String::new()
}

pub fn overview() -> Story {
    Story {
        group: "Start",
        name: "Overview",
        icon: icons::help,
        lead: "OxIDE's interface is built from one small kit of widgets. This guide shows each of them: what it's for, how it behaves, its options to try, and how to use it well. Everything here is live, and follows the theme.",
        api: "oxide_ui::kit",
        refs: &["ADR 0001", "ADR 0017"],
        knobs: &[],
        play: None,
        code: no_code,
        gallery: Some(overview_page),
        dos: &[],
        donts: &[],
    }
}

pub fn stories() -> Vec<Story> {
    vec![
        Story {
            group: "Foundations",
            name: "Color",
            icon: icons::picture,
            lead: "Every color comes from the theme. Widgets draw with tokens, named by role rather than by hue, so Dark and Light (and themes still to come) change everything at once, live.",
            api: "oxide_ui::theme",
            refs: &["ADR 0017", "D-339"],
            knobs: &[],
            play: None,
            code: no_code,
            gallery: Some(colours),
            dos: &[
                "Draw with a token: `theme::UI_TEXT.get()`, or keep a `Paint` (`theme::UI_TEXT.into()`) so a theme switch reaches it.",
                "Pick a token by its role (a popup's border, secondary text), not because its color looks right today.",
                "Add a key to `theme/tokens.rs` with a value in both `dark.toml` and `light.toml` when nothing fits.",
            ],
            donts: &[
                "Write a `Color::hex` literal in a widget: it won't follow the theme.",
                "Cache themed drawing without keying it by color or clearing it in `theme_changed`.",
                "Use the accent for decoration. It means selected, focused or primary.",
            ],
        },
        Story {
            group: "Foundations",
            name: "Typography",
            icon: icons::text,
            lead: "Inter for the interface, JetBrains Mono for code, as IntelliJ's New UI. A few sizes and two weights carry the hierarchy; color does the rest.",
            api: "oxide_ui::theme::UI_FONT",
            refs: &["D-112", "D-135"],
            knobs: &[],
            play: None,
            code: no_code,
            gallery: Some(typography),
            dos: &[
                "Use 13 px body text for nearly everything: lists, trees, controls, menus.",
                "Make hierarchy with weight and the text colors (secondary, muted) before size.",
                "Elide labels that may not fit (`Label::elide`) rather than letting them overflow.",
            ],
            donts: &[
                "Use more than two weights in one view.",
                "Set code or paths in the UI font, or prose in the monospace one.",
            ],
        },
        Story {
            group: "Foundations",
            name: "Iconography",
            icon: icons::tool_window_structure,
            lead: "IntelliJ's New UI icon set: 16 px line icons that read at a glance and recolor for the theme. Language crates add their own file icons.",
            api: "oxide_ui::icons",
            refs: &["D-112"],
            knobs: &[],
            play: None,
            code: no_code,
            gallery: Some(iconography),
            dos: &[
                "Pair an icon with a title or a tooltip: an icon alone is a guess.",
                "Draw icons at 16 px (20 px in toolbars and stripes) on whole pixels.",
                "Use the same icon for the same action everywhere.",
            ],
            donts: &[
                "Mix icon sets or styles, or recolor icons by hand.",
                "Name a language in the platform's icons: file icons come from language crates.",
            ],
        },
        Story {
            group: "Foundations",
            name: "Spacing and shape",
            icon: icons::split_right,
            lead: "A 4 px grid, a few corner radii and two densities. The frame is islands on a shell, with even gaps around them.",
            api: "oxide_ui::theme::metrics",
            refs: &["D-108", "D-188"],
            knobs: &[],
            play: None,
            code: no_code,
            gallery: Some(spacing),
            dos: &[
                "Space things in steps of 4 px: 4 inside a control, 8 to 12 between related ones, 24 and more between groups.",
                "Size rows and the frame from `theme::metrics()`, so Compact mode reaches them.",
                "Snap anything pixel-exact (baselines, scroll offsets) to device pixels.",
            ],
            donts: &[
                "Nudge by odd pixels to make something line up: fix the layout.",
                "Round a corner of something that scrolls under a fixed edge (blits carry it along).",
            ],
        },
        Story {
            group: "Foundations",
            name: "Motion",
            icon: icons::run_run,
            lead: "How long things take and how they move. Every duration, easing, spring and frame rate is a token in `theme::motion`: transitions respond quickly and settle, fades are gentle at both ends, and nothing moves when nothing changes.",
            api: "oxide_ui::theme::motion",
            refs: &["D-430", "D-276", "D-429"],
            knobs: &[],
            play: None,
            code: no_code,
            gallery: Some(crate::motion::page),
            dos: &[
                "Take a duration and an easing from `theme::motion` by what moves (`FADE`, `EASE_FADE`), never a number in place.",
                "Repaint only what moves, only while it moves: timed redraws at `FRAME`, none at rest.",
                "Respect `motion::instant()`: a change asked to be instant takes effect at once.",
                "Use a spring for anything that can be interrupted mid-way (a slide reversed): it keeps its speed.",
            ],
            donts: &[
                "Animate what people are reading or typing into.",
                "Keep a loop running for something that isn't under way (a spinner with nothing pending).",
                "Add a new token when an existing role fits; add one, with its use, when none does.",
            ],
        },
    ]
}

// ── Overview ───────────────────────────────────────────────────────────

const PRINCIPLES: &[(&str, &str)] = &[
    (
        "Native in feel",
        "AppKit-style retained widgets (`NSView`-shaped), IntelliJ's keymap and look. Things behave as a Mac user expects.",
    ),
    (
        "Themed to the last pixel",
        "Colors are tokens, so Dark and Light switch live. Nothing in a widget names a color.",
    ),
    (
        "Fast and quiet",
        "Frames fit 120 Hz, a widget repaints only what changed, and an idle window uses no CPU.",
    ),
    (
        "Keyboard first",
        "Commands are actions: bound in the keymap, listed in menus, sent along the responder chain.",
    ),
];

fn overview_page(tree: &mut WidgetTree, doc: WidgetId, cx: &Ctx) {
    let s = crate::chrome::heading(tree, doc, "Principles", None);
    let cards = tree.add_child(s, Panel::new(grid(16.0)));
    for (i, (title, text)) in PRINCIPLES.iter().enumerate() {
        let mut st = column(10.0);
        st.flex_basis = Dimension::length(200.0);
        st.flex_grow = 1.0;
        st.min_size = crate::chrome::shrinkable();
        st.padding = pad(18.0, 18.0, 20.0, 18.0);
        let c = tree.add_child(cards, card(st));
        tree.add_child(
            c,
            Label::new(format!("0{}", i + 1))
                .size(12.0)
                .bold()
                .color(theme::LINK_BRIGHT),
        );
        tree.add_child(c, Label::new(*title).size(14.0).bold());
        tree.add_child(c, Prose::new(text).color(theme::UI_TEXT_SECONDARY));
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Browse",
        Some("Every page has what the widget is for, a playground, its variants and guidelines."),
    );
    let cards = tree.add_child(s, Panel::new(grid(12.0)));
    let all = crate::stories();
    for group in crate::GROUPS.iter().skip(1) {
        let pages: Vec<(usize, &Story)> = all
            .iter()
            .enumerate()
            .filter(|(_, s)| s.group == *group)
            .collect();
        let mut st = column(8.0);
        st.size.width = Dimension::length(226.0);
        st.flex_shrink = 0.0;
        st.padding = pad(16.0, 16.0, 16.0, 16.0);
        let c = tree.add_child(cards, card(st));
        tree.add_child(c, eyebrow(group));
        for (i, page) in pages {
            let r = cx.requests.clone();
            tree.add_child(
                c,
                oxide_ui::kit::widgets::Link::new(page.name)
                    .icon((page.icon)())
                    .on_click(move |_| r.borrow_mut().push(Request::Show(i))),
            );
        }
    }

    let s = crate::chrome::heading(tree, doc, "Running it", None);
    let c = tree.add_child(s, Panel::new(column(10.0)));
    tree.add_child(
        c,
        Prose::new("`cargo run --release -p oxide-ui --example kitchen-sink`  (or the shared run configuration UI Kitchen Sink). Add `--story Tabs` to open on a page, `--light` for the Light theme, and `--snapshot out.png` to render a page headless.")
            .color(theme::UI_TEXT_SECONDARY)
            .max_width(760.0),
    );
}

// ── Colour ─────────────────────────────────────────────────────────────

macro_rules! toks {
    ($($t:ident : $what:literal),* $(,)?) => {
        &[$((theme::$t, stringify!($t), $what)),*]
    };
}

type Swatches = &'static [(Token, &'static str, &'static str)];

const COLOURS: &[(&str, &str, Swatches)] = &[
    (
        "Surfaces",
        "From the shell around the islands to popups above them.",
        toks![
            SHELL: "The frame around the islands",
            BG: "Islands: the editor, tool windows",
            POPUP: "Popups, tooltips",
            MENU: "Menus and list popups",
            DIALOG: "Dialogs and their fields",
            CARD: "Cards in chat and in this guide",
            CODE_BLOCK: "Code blocks, documents",
            FILL: "Chips, tracks, raised fills",
        ],
    ),
    (
        "Text",
        "A ramp from primary to faint. Step down for less important text, not smaller.",
        toks![
            UI_TEXT: "Primary: lists, trees, controls",
            UI_TEXT_LABEL: "Labels in dialogs and cards",
            UI_TEXT_SECONDARY: "Secondary: descriptions",
            UI_TEXT_MUTED: "Hints, empty states",
            UI_TEXT_FAINT: "The faintest text",
            LINK: "Links",
            TEXT_ON_ACCENT: "Text on the accent",
            ERROR_TEXT: "Errors in prose",
        ],
    ),
    (
        "Accent and selection",
        "The accent means focused, selected or primary. Nothing else.",
        toks![
            ACCENT: "The accent",
            FOCUS_RING: "A focused control's border",
            SELECTION: "Selection, focused",
            SELECTION_INACTIVE: "Selection, unfocused",
            LIST_SELECTION: "A list's selected row",
            TREE_SELECTION: "A tree's selected row",
            HOVER: "Hover over rows",
            MATCH_BACKGROUND: "A search match",
        ],
    ),
    (
        "Status",
        "Saved for what they mean. Pair them with an icon or words.",
        toks![
            ERROR: "Errors: marks, invalid fields",
            WARNING: "Warnings",
            SUCCESS: "Success",
            INFO: "Information",
            NOTICE: "Notices, intentions",
            POSITIVE: "Additions, the run widget",
        ],
    ),
    (
        "Lines",
        "Borders and separators, weakest to strongest.",
        toks![
            SEPARATOR: "Separators in dialogs and lists",
            LINE: "Lines in tooltips and icon bars",
            BORDER: "Hairlines, panels",
            BORDER_STRONG: "Cards and frames",
            CONTROL_BORDER: "A control at rest",
            MENU_BORDER: "Menus' and popups' edges and dividers",
            POPUP_BORDER: "Outlined buttons, notifications",
        ],
    ),
    (
        "Controls",
        "Buttons, fields and toggles have tokens of their own.",
        toks![
            BUTTON: "A button",
            BUTTON_BORDER: "A button's border",
            BUTTON_DEFAULT: "The default button",
            BUTTON_DISABLED: "A disabled button",
            FIELD: "A text field",
            CHECKBOX: "A check box",
            SEGMENTED_SELECTED: "A segmented control's choice",
            TOGGLE_ON: "A search option that's on",
        ],
    ),
];

fn colours(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    for (title, note, swatches) in COLOURS {
        let s = crate::chrome::heading(tree, doc, title, Some(note));
        let cards = tree.add_child(s, Panel::new(grid(12.0)));
        for (token, name, what) in swatches.iter() {
            swatch(tree, cards, *token, name, what);
        }
    }
}

fn swatch(tree: &mut WidgetTree, grid: WidgetId, token: Token, name: &str, what: &str) {
    let c = tree.add_child(grid, card(wide(226.0)).clipping());
    // The colour, over the card's and the window's fill so translucent
    // ones show what they do.
    // Inset in the card, so its own edge shows all round.
    let mut top = sized(226.0, 64.0);
    top.size.width = Dimension::auto();
    top.margin = oxide_ui::kit::taffy::Rect {
        left: oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0),
        right: oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0),
        top: oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0),
        bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
    };
    let chip_area = tree.add_child(c, Panel::new(top).background(theme::BG).rounded(6.0));
    let mut fill = sized(0.0, 64.0);
    fill.size.width = Dimension::percent(1.0);
    tree.add_child(
        chip_area,
        Panel::new(fill)
            .background(token)
            .rounded(6.0)
            // An edge inside the chip that dark colours on the dark page
            // still show against: the text colour at 10% (near-white in
            // Dark, black in Light).
            .border(1.0, theme::Paint::Faded(theme::UI_TEXT, 0.1)),
    );
    let mut text = column(3.0);
    text.padding = pad(10.0, 12.0, 12.0, 12.0);
    let t = tree.add_child(c, Panel::new(text));
    let mut mono = ui_style(12.0);
    mono.family = theme::MONO_FONT.into();
    mono.weight = 500.0;
    tree.add_child(t, Label::new(name).text_style(mono).elide());
    tree.add_child(
        t,
        Label::new(format!("{}  ·  {}", token.key(), hex(token.get())))
            .size(11.0)
            .color(theme::UI_TEXT_MUTED)
            .elide(),
    );
    tree.add_child(
        t,
        Label::new(what)
            .size(12.0)
            .color(theme::UI_TEXT_SECONDARY)
            .elide(),
    );
}

// ── Typography ─────────────────────────────────────────────────────────

const SCALE: &[(&str, f32, f32, &str, &str)] = &[
    (
        "Display",
        30.0,
        600.0,
        "A page's title",
        "The quick brown fox",
    ),
    (
        "Title",
        18.0,
        600.0,
        "A dialog's or a card's title",
        "Run configurations",
    ),
    (
        "Heading",
        14.0,
        600.0,
        "A section in a form",
        "Editor › Code Style",
    ),
    (
        "Body",
        13.0,
        400.0,
        "Lists, trees, controls, menus",
        "src/main.rs was changed on disk",
    ),
    (
        "Body strong",
        13.0,
        600.0,
        "Emphasis in a row",
        "3 problems in 2 files",
    ),
    (
        "Small",
        12.0,
        400.0,
        "Descriptions, details",
        "Indexing · 2,140 files",
    ),
    (
        "Caption",
        11.0,
        400.0,
        "Captions, status, counts",
        "UTF-8  LF  4 spaces",
    ),
];

fn typography(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    let s = crate::chrome::heading(
        tree,
        doc,
        "Type scale",
        Some("Inter, at the sizes and weights the interface uses."),
    );
    let c = tree.add_child(s, card(column(0.0)));
    for (i, (name, size, weight, use_, sample)) in SCALE.iter().enumerate() {
        if i > 0 {
            crate::chrome::rule(tree, c);
        }
        let mut line = row(24.0);
        line.flex_wrap = FlexWrap::NoWrap;
        line.padding = pad(16.0, 20.0, 16.0, 20.0);
        let l = tree.add_child(c, Panel::new(line));
        let meta = tree.add_child(l, Panel::new(wide(200.0)));
        tree.add_child(meta, Label::new(*name).size(12.5).bold());
        tree.add_child(
            meta,
            Label::new(format!("{size} px · {weight}  —  {use_}"))
                .size(11.0)
                .color(theme::UI_TEXT_MUTED)
                .elide(),
        );
        let mut st = ui_style(*size);
        st.weight = *weight;
        tree.add_child(l, Label::new(*sample).text_style(st).elide());
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Code",
        Some(
            "JetBrains Mono for code, paths and keys, on a whole-pixel grid so every glyph looks the same.",
        ),
    );
    let c = tree.add_child(s, card(column(6.0)));
    if let Some(p) = tree.get_mut::<Panel>(c) {
        p.style.padding = pad(16.0, 20.0, 16.0, 20.0);
    }
    for (text, color) in [
        ("fn main() -> Result<(), Error> {", theme::UI_TEXT),
        (
            "    let tree = WidgetTree::new();  // 13 px",
            theme::UI_TEXT_SECONDARY,
        ),
        ("crates/oxide-ui/src/kit/tree.rs:591", theme::LINK),
    ] {
        let mut st = ui_style(13.0);
        st.family = theme::MONO_FONT.into();
        st.cell_grid = true;
        tree.add_child(c, Label::new(text).text_style(st).color(color));
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Text colors",
        Some("Five steps. Use the next one down for each less important piece of a row."),
    );
    let c = tree.add_child(s, Panel::new(row(28.0)));
    for (name, token) in [
        ("UI_TEXT", theme::UI_TEXT),
        ("UI_TEXT_LABEL", theme::UI_TEXT_LABEL),
        ("UI_TEXT_SECONDARY", theme::UI_TEXT_SECONDARY),
        ("UI_TEXT_MUTED", theme::UI_TEXT_MUTED),
        ("UI_TEXT_FAINT", theme::UI_TEXT_FAINT),
    ] {
        let p = tree.add_child(c, Panel::new(column(4.0)));
        tree.add_child(p, Label::new("Aa").size(26.0).bold().color(token));
        tree.add_child(p, Label::new(name).size(11.0).color(theme::UI_TEXT_MUTED));
    }
}

// ── Iconography ────────────────────────────────────────────────────────

/// A group of icons: each one's function and its name.
type IconSet = &'static [(fn() -> &'static Icon, &'static str)];

const ICONS: &[(&str, IconSet)] = &[
    (
        "Actions",
        &[
            (icons::run_run, "run_run"),
            (icons::run_debug, "run_debug"),
            (icons::run_stop, "run_stop"),
            (icons::run_rerun, "run_rerun"),
            (icons::refresh, "refresh"),
            (icons::general_add, "general_add"),
            (icons::general_remove, "general_remove"),
            (icons::general_copy, "general_copy"),
            (icons::general_delete, "general_delete"),
            (icons::general_settings, "general_settings"),
            (icons::general_filter, "general_filter"),
            (icons::general_search, "general_search"),
            (icons::locate, "locate"),
            (icons::edit, "edit"),
            (icons::more_vertical, "more_vertical"),
            (icons::general_pin, "general_pin"),
        ],
    ),
    (
        "Tool windows",
        &[
            (icons::tool_window_project, "tool_window_project"),
            (icons::tool_window_find, "tool_window_find"),
            (icons::tool_window_terminal, "tool_window_terminal"),
            (icons::tool_window_run, "tool_window_run"),
            (icons::tool_window_debug, "tool_window_debug"),
            (icons::tool_window_problems, "tool_window_problems"),
            (icons::tool_window_commit, "tool_window_commit"),
            (icons::tool_window_structure, "tool_window_structure"),
            (icons::tool_window_agents, "tool_window_agents"),
            (
                icons::tool_window_notifications,
                "tool_window_notifications",
            ),
        ],
    ),
    (
        "Status",
        &[
            (icons::status_error, "status_error"),
            (icons::status_warning, "status_warning"),
            (icons::status_info, "status_info"),
            (icons::test_passed, "test_passed"),
            (icons::test_failed, "test_failed"),
            (icons::test_ignored, "test_ignored"),
            (icons::problem_error, "problem_error"),
            (icons::problem_warning, "problem_warning"),
        ],
    ),
    (
        "Version control",
        &[
            (icons::vcs_branch, "vcs_branch"),
            (icons::vcs_commit, "vcs_commit"),
            (icons::vcs_push, "vcs_push"),
            (icons::vcs_update, "vcs_update"),
            (icons::vcs_diff, "vcs_diff"),
            (icons::vcs_revert, "vcs_revert"),
            (icons::vcs_tag, "vcs_tag"),
        ],
    ),
    (
        "Files and folders",
        &[
            (icons::folder, "folder"),
            (icons::source_root, "source_root"),
            (icons::test_root, "test_root"),
            (icons::resources_root, "resources_root"),
            (icons::exclude_root, "exclude_root"),
            (icons::text, "text"),
            (icons::json, "json"),
            (icons::markdown, "markdown"),
            (icons::toml, "toml"),
            (icons::yaml, "yaml"),
            (icons::image, "image"),
            (icons::archive, "archive"),
        ],
    ),
];

fn iconography(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    for (title, set) in ICONS {
        // A group's shared prefix goes in its note, not on every card.
        let prefix = if *title == "Tool windows" {
            "tool_window_"
        } else {
            ""
        };
        let note = (!prefix.is_empty()).then(|| format!("`icons::{prefix}…()`"));
        let s = crate::chrome::heading(tree, doc, title, note.as_deref());
        let cards = tree.add_child(s, Panel::new(grid(10.0)));
        for (icon, name) in set.iter() {
            let mut st = column(10.0);
            st.size.width = Dimension::length(146.0);
            st.flex_shrink = 0.0;
            st.align_items = AlignItems::CENTER;
            st.padding = pad(16.0, 8.0, 12.0, 8.0);
            let c = tree.add_child(cards, card(st));
            tree.add_child(c, IconView(icon()));
            let mut mono = ui_style(10.5);
            mono.family = theme::MONO_FONT.into();
            tree.add_child(
                c,
                Label::new(name.trim_start_matches(prefix))
                    .text_style(mono)
                    .color(theme::UI_TEXT_SECONDARY),
            );
        }
    }
}

/// An icon at 20 px.
struct IconView(&'static Icon);

impl oxide_ui::kit::Widget for IconView {
    fn style(&self) -> Style {
        sized(20.0, 20.0)
    }

    fn draw(&mut self, cx: &mut oxide_ui::kit::DrawCx) {
        let b = cx.bounds();
        cx.text.paint_icon(cx.scene, self.0, (b.x, b.y), 20.0, 1.0);
    }

    oxide_ui::impl_as_any!();
}

// ── Spacing and shape ──────────────────────────────────────────────────

fn spacing(tree: &mut WidgetTree, doc: WidgetId, _: &Ctx) {
    let s = crate::chrome::heading(
        tree,
        doc,
        "Spacing",
        Some(
            "Steps of 4 px. The smaller steps live inside controls; the larger ones separate groups.",
        ),
    );
    let c = tree.add_child(s, card(column(12.0)));
    if let Some(p) = tree.get_mut::<Panel>(c) {
        p.style.padding = pad(20.0, 20.0, 20.0, 20.0);
    }
    for (step, use_) in [
        (4.0, "Icon to text in a tight control"),
        (8.0, "Between a label and its control"),
        (12.0, "Between related controls"),
        (16.0, "Card padding, between cards"),
        (24.0, "Between groups"),
        (32.0, "Around a stage"),
        (48.0, "A page's margin"),
    ] {
        let mut line = row(16.0);
        line.flex_wrap = FlexWrap::NoWrap;
        let l = tree.add_child(c, Panel::new(line));
        tree.add_child(
            l,
            Label::new(format!("{step}"))
                .size(12.0)
                .bold()
                .with_style(sized(28.0, 16.0)),
        );
        let track = tree.add_child(l, Panel::new(sized(200.0, 12.0)));
        tree.add_child(
            track,
            Panel::new(sized(step * 4.0, 12.0))
                .background(theme::ACCENT)
                .rounded(2.0),
        );
        tree.add_child(
            l,
            Label::new(use_).size(12.0).color(theme::UI_TEXT_SECONDARY),
        );
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Corner radii",
        Some("Small for controls, larger for the containers they sit in."),
    );
    let cards = tree.add_child(s, Panel::new(grid(16.0)));
    for (r, use_) in [
        (3.0, "Chips, check boxes"),
        (5.0, "Buttons, fields, pop-ups"),
        (6.0, "Rows, toolbar buttons"),
        (8.0, "Popups, menus"),
        (10.0, "Islands, cards"),
    ] {
        let p = tree.add_child(cards, Panel::new(column(8.0)));
        tree.add_child(
            p,
            Panel::new(sized(120.0, 72.0))
                .background(theme::FILL)
                .border(1.0, theme::BORDER_STRONG)
                .rounded(r),
        );
        tree.add_child(p, Label::new(format!("{r} px")).size(12.0).bold());
        tree.add_child(p, Label::new(use_).size(11.0).color(theme::UI_TEXT_MUTED));
    }

    let s = crate::chrome::heading(
        tree,
        doc,
        "Frame metrics",
        Some(
            "The window's sizes, from IntelliJ's Islands theme, in its default and compact densities.",
        ),
    );
    let c = tree.add_child(s, card(column(0.0)));
    let m = theme::metrics();
    for (i, (name, value)) in [
        ("Window header", format!("{} px", m.header)),
        (
            "Toolbar button",
            format!("{} px, icon {} px", m.toolbar_button, m.toolbar_icon),
        ),
        ("Tree row", format!("{} px", m.tree_row)),
        ("Gap between islands", format!("{} px", m.island_gap)),
        ("Island corner", format!("{} px", m.island_radius)),
        (
            "Stripe button",
            format!("{} × {} px", m.stripe_button.0, m.stripe_button.1),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            crate::chrome::rule(tree, c);
        }
        let mut line = row(0.0);
        line.flex_wrap = FlexWrap::NoWrap;
        line.justify_content = oxide_ui::kit::taffy::JustifyContent::SPACE_BETWEEN;
        line.padding = pad(11.0, 20.0, 11.0, 20.0);
        let l = tree.add_child(c, Panel::new(line));
        tree.add_child(l, Label::new(name).size(13.0));
        let mut mono = ui_style(12.0);
        mono.family = theme::MONO_FONT.into();
        tree.add_child(
            l,
            Label::new(value)
                .text_style(mono)
                .color(theme::UI_TEXT_SECONDARY),
        );
    }
}
