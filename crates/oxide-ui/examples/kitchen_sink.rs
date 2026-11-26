//! The UI kitchen sink (D-369): a storybook of `oxide-ui`'s reusable
//! widgets, each shown in its states, to look at, try and compare across
//! themes.
//!
//! ```text
//! cargo run --release -p oxide-ui --example kitchen-sink [-- --story Tabs] [--light] [--snapshot out.png]
//! ```
//!
//! The sidebar lists the stories; the header switches Dark and Light (the
//! theme changes live); the log at the bottom shows what the widgets report
//! (clicks, toggles, selections, reorders). `--story` opens on a story by
//! name, `--light` starts in the Light theme, and `--snapshot` renders one
//! frame to a PNG and exits (with `OXIDE_SNAPSHOT_WAIT`/`_INPUT` as any
//! app's).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, FlexWrap, LengthPercentage, LengthPercentageAuto, Rect,
    Size, Style,
};
use oxide_ui::kit::widgets::{
    Button, ContextMenu, Dialog, DocPopup, FadeIn, Hairline, IconBar, Label, Link, ListView,
    MenuEntry, MenuRow, Panel, PopUpButton, PopupItem, PopupList, SearchField, SegmentedControl,
    Shimmer, Spinner, TabBar, TabItem, TextField, Toggle, Tooltip, scroll_view, split_view,
};
use oxide_ui::kit::widgets::{MemoryTable, TableSpot, TableView};
use oxide_ui::kit::{KitWindow, WidgetId, WidgetTree, WindowDelegate};
use oxide_ui::tree::{FileTree, FolderKind, Node, ScanRules, TreeView};
use oxide_ui::{Cx, HostOptions, icons, theme};

/// A story: its name in the sidebar, what it shows, and how it's built
/// (into the content column, with the requests its widgets make).
struct Story {
    name: &'static str,
    about: &'static str,
    build: fn(&mut WidgetTree, WidgetId, &Requests),
}

const STORIES: &[Story] = &[
    Story {
        name: "Label",
        about: "Text in the UI font: sizes, weights, the theme's text colours, and eliding to fit.",
        build: labels,
    },
    Story {
        name: "Button",
        about: "Push buttons: plain, default, disabled, with an icon.",
        build: buttons,
    },
    Story {
        name: "Split button",
        about: "An action, and a menu of alternatives beside it, in one outline (New Session); no hover fill.",
        build: split_buttons,
    },
    Story {
        name: "Link",
        about: "Text that acts, with or without an icon.",
        build: links,
    },
    Story {
        name: "Icon bar",
        about: "Rows (or columns) of icon buttons, in groups, toggled on or disabled.",
        build: icon_bars,
    },
    Story {
        name: "Toggle",
        about: "Check boxes with a title.",
        build: toggles,
    },
    Story {
        name: "Segmented control",
        about: "One of a few options, its fill sliding to the chosen one.",
        build: segmented,
    },
    Story {
        name: "Pop-up button",
        about: "A button that opens a menu of options: framed, flat, with a chevron or an icon.",
        build: popup_buttons,
    },
    Story {
        name: "Text field",
        about: "One line of text, with a placeholder; the focus border eases in.",
        build: text_fields,
    },
    Story {
        name: "Search field",
        about: "A search box with option toggles (match case, words, regex), framed or bare.",
        build: search_fields,
    },
    Story {
        name: "Tabs",
        about: "Tab bars: icons, modified and working tabs, close buttons; drag to reorder. The small variant is a tool window's.",
        build: tabs,
    },
    Story {
        name: "List",
        about: "A virtualized list: 10,000 rows, only those in view drawn.",
        build: lists,
    },
    Story {
        name: "Table",
        about: "Editable and windowed, 10,000 rows: select, type to edit, ⌘C/⌘V as TSV, sort, filter, resize.",
        build: tables,
    },
    Story {
        name: "Tree",
        about: "A file tree with icons and right-aligned details (lines added and removed); long names scroll out from under them.",
        build: trees,
    },
    Story {
        name: "Scroll view",
        about: "A document taller than its view, with overlay scrollbars.",
        build: scrolls,
    },
    Story {
        name: "Split view",
        about: "Two panes and a divider to drag.",
        build: splits,
    },
    Story {
        name: "Panel",
        about: "The containers everything sits in: a fill, a border, rounded corners, an island.",
        build: panels,
    },
    Story {
        name: "Markdown",
        about: "Documents and chat: lists, tables, coloured code (long blocks fold) and Mermaid diagrams.",
        build: markdown,
    },
    Story {
        name: "Popups and menus",
        about: "A popup list and a context menu as they draw, and buttons that open the real thing; a dialog; a tooltip.",
        build: popups,
    },
    Story {
        name: "Progress",
        about: "Things that say work is going on: the spinner, shimmering text, a hairline.",
        build: progress,
    },
    Story {
        name: "Fade in",
        about: "A row rising into place as it fades in (new log rows).",
        build: fades,
    },
];

/// What widgets ask the window for: things that need the tree.
#[derive(Clone, Debug)]
enum Request {
    /// A line in the event log.
    Log(String),
    /// Open a dialog, a context menu at a point.
    Dialog,
    Menu((f32, f32)),
    /// Reorder a tab bar's tabs.
    Reorder(WidgetId, usize, usize),
    /// Play a fade again in a holder.
    Replay(WidgetId),
    /// Switch the theme (0: Dark, 1: Light).
    Theme(usize),
    /// A table's rows filtered; its right-click menu (D-386).
    TableFilter(WidgetId, String),
    TableMenu(WidgetId, (f32, f32), TableSpot),
}

type Requests = Rc<RefCell<Vec<Request>>>;

fn log(r: &Requests, text: impl Into<String>) {
    r.borrow_mut().push(Request::Log(text.into()));
}

// ── Layout helpers ─────────────────────────────────────────────────────

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: px(gap),
            height: px(gap),
        },
        ..Default::default()
    }
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::Wrap,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: px(gap),
            height: px(gap),
        },
        ..Default::default()
    }
}

fn sized(w: f32, h: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        size: Size {
            width: Dimension::length(w),
            height: Dimension::length(h),
        },
        ..Default::default()
    }
}

/// A captioned section of a story; returns its body (a wrapping row).
fn section(tree: &mut WidgetTree, parent: WidgetId, caption: &str) -> WidgetId {
    let s = tree.add_child(parent, Panel::new(column(8.0)));
    tree.add_child(
        s,
        Label::new(caption)
            .size(11.0)
            .color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(s, Panel::new(row(12.0)))
}

// ── Stories ────────────────────────────────────────────────────────────

fn labels(tree: &mut WidgetTree, doc: WidgetId, _: &Requests) {
    let b = section(tree, doc, "Sizes and weights");
    for (text, size) in [("Small 11", 11.0), ("Body 13", 13.0), ("Title 16", 16.0)] {
        tree.add_child(b, Label::new(text).size(size));
    }
    tree.add_child(b, Label::new("Bold").bold());
    let b = section(tree, doc, "Colours (theme tokens)");
    tree.add_child(b, Label::new("UI_TEXT").color(theme::UI_TEXT));
    tree.add_child(
        b,
        Label::new("UI_TEXT_SECONDARY").color(theme::UI_TEXT_SECONDARY),
    );
    tree.add_child(b, Label::new("TEXT_MUTED").color(theme::TEXT_MUTED));
    tree.add_child(b, Label::new("ERROR_TEXT").color(theme::ERROR_TEXT));
    let b = section(tree, doc, "Elided to a 160 px box");
    let holder = tree.add_child(b, Panel::new(sized(160.0, 20.0)));
    tree.add_child(
        holder,
        Label::new("A label far too long to fit in the room it was given")
            .elide()
            .with_style(Style {
                min_size: Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::auto(),
                },
                flex_shrink: 1.0,
                ..Default::default()
            }),
    );
}

fn buttons(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "States");
    let r1 = r.clone();
    tree.add_child(
        b,
        Button::new("Button").on_click(move |_| log(&r1, "Button clicked")),
    );
    let r2 = r.clone();
    tree.add_child(
        b,
        Button::new("Default")
            .default_button()
            .on_click(move |_| log(&r2, "Default clicked")),
    );
    let mut off = Button::new("Disabled");
    off.set_enabled(false);
    tree.add_child(b, off);
    let r3 = r.clone();
    tree.add_child(
        b,
        Button::new("With icon")
            .icon(icons::refresh().clone())
            .on_click(move |_| log(&r3, "With icon clicked")),
    );
}

fn split_buttons(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    use oxide_ui::kit::widgets::{SplitButton, SplitPart};
    let b = section(tree, doc, "With an icon, and without (click either part)");
    for (icon, title) in [
        (Some(icons::tool_window_agents().clone()), "New Session"),
        (None, "Run All Tests"),
    ] {
        let r1 = r.clone();
        tree.add_child(
            b,
            SplitButton::new(icon, title)
                .menu_titled("More")
                .on_click(move |_, part| {
                    log(
                        &r1,
                        match part {
                            SplitPart::Action => format!("{title}: the action"),
                            SplitPart::Menu => format!("{title}: the ▾ (its menu)"),
                        },
                    )
                }),
        );
    }
}

fn links(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "Links");
    let r1 = r.clone();
    tree.add_child(
        b,
        Link::new("Open Settings").on_click(move |_| log(&r1, "Link: Open Settings")),
    );
    let r2 = r.clone();
    tree.add_child(
        b,
        Link::new("Show in Project")
            .icon(icons::locate())
            .on_click(move |_| log(&r2, "Link: Show in Project")),
    );
}

fn icon_bars(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let set = || {
        vec![
            (icons::run_run().clone(), "Run".to_string()),
            (icons::run_debug().clone(), "Debug".to_string()),
            (icons::run_stop().clone(), "Stop".to_string()),
            (icons::refresh().clone(), "Refresh".to_string()),
            (icons::general_settings().clone(), "Settings".to_string()),
        ]
    };
    let b = section(
        tree,
        doc,
        "Horizontal, in groups (2 + 1 + 2), Debug on, Stop disabled",
    );
    let r1 = r.clone();
    let mut bar = IconBar::new(set())
        .groups(&[2, 1, 2])
        .on_click(move |_, i| log(&r1, format!("Icon bar: button {i}")));
    bar.set_on(1, true);
    bar.set_enabled(2, false);
    tree.add_child(b, bar);
    let b = section(tree, doc, "Vertical");
    let r2 = r.clone();
    tree.add_child(
        b,
        IconBar::new(set())
            .vertical()
            .on_click(move |_, i| log(&r2, format!("Vertical icon bar: button {i}"))),
    );
}

fn toggles(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "Off and on");
    for (title, on) in [("Show line numbers", false), ("Soft-wrap", true)] {
        let r = r.clone();
        tree.add_child(
            b,
            Toggle::new(title, on).on_change(move |_, on| log(&r, format!("{title}: {on}"))),
        );
    }
}

fn segmented(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    for (caption, options) in [
        ("Two options", vec!["Whole Session", "Last Turn"]),
        ("Three options", vec!["Editor", "Both", "Preview"]),
    ] {
        let b = section(tree, doc, caption);
        let r = r.clone();
        let names: Vec<String> = options.iter().map(|s| s.to_string()).collect();
        let n2 = names.clone();
        // It fills its parent's width: a box for it.
        let holder = tree.add_child(b, Panel::new(sized(120.0 * names.len() as f32, 28.0)));
        tree.add_child(
            holder,
            SegmentedControl::new(names, 0)
                .on_change(move |_, i| log(&r, format!("Segmented: {}", n2[i]))),
        );
    }
}

fn popup_buttons(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let options = || vec!["Debug".to_string(), "Release".into(), "Profile".into()];
    let b = section(tree, doc, "Variants");
    let r1 = r.clone();
    tree.add_child(
        b,
        PopUpButton::new(options(), 0).on_change(move |_, i| log(&r1, format!("Pop-up: {i}"))),
    );
    let r2 = r.clone();
    tree.add_child(
        b,
        PopUpButton::new(options(), 1)
            .flat()
            .chevron()
            .on_change(move |_, i| log(&r2, format!("Flat pop-up: {i}"))),
    );
    let mut with_icon = PopUpButton::new(options(), 2).chevron();
    with_icon.set_icon(Some(icons::run_run().clone()));
    tree.add_child(b, with_icon);
}

fn text_fields(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(
        tree,
        doc,
        "Empty, filled, fixed width (click one: the focus border eases in)",
    );
    let r1 = r.clone();
    tree.add_child(
        b,
        TextField::new("Placeholder")
            .width(220.0)
            .on_change(move |_, t| log(&r1, format!("Text: {t}"))),
    );
    let mut filled = TextField::new("Name").width(220.0);
    filled.set_text("oxide-ui");
    tree.add_child(b, filled);
    tree.add_child(b, TextField::new("120 px").width(120.0));
}

fn search_fields(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "With toggles (Find in Files')");
    let r1 = r.clone();
    let r2 = r.clone();
    tree.add_child(b, Panel::new(sized(420.0, 34.0)));
    let holder = tree.children(b).last().copied().unwrap();
    tree.add_child(
        holder,
        SearchField::new("Search")
            .toggle(icons::inline_match_case().clone(), "Match Case", false)
            .toggle(icons::inline_words().clone(), "Words", false)
            .toggle(icons::inline_regex().clone(), "Regex", true)
            .on_change(move |_, t| log(&r1, format!("Search: {t}")))
            .on_toggle(move |_, i, on| log(&r2, format!("Search toggle {i}: {on}"))),
    );
    let b = section(tree, doc, "Bare (a popup's)");
    let holder = tree.add_child(b, Panel::new(sized(420.0, 34.0)));
    tree.add_child(holder, SearchField::new("Type to filter").bare());
}

fn tab_items() -> Vec<TabItem> {
    let tab = |title: &str| TabItem {
        title: title.into(),
        icon: Some(icons::for_file(title).clone()),
        ..Default::default()
    };
    vec![
        tab("package.json"),
        TabItem {
            modified: true,
            ..tab("settings.toml")
        },
        TabItem {
            working: true,
            ..tab("config.yaml")
        },
        tab("README.md"),
        TabItem {
            color: Some(theme::ERROR_TEXT.into()),
            ..tab("broken.json")
        },
        tab("a_rather_long_file_name.txt"),
    ]
}

fn tab_bar(tree: &mut WidgetTree, parent: WidgetId, r: &Requests, small: bool) -> WidgetId {
    let holder = tree.add_child(parent, Panel::new(sized(720.0, 40.0)));
    let (r1, r2, r3) = (r.clone(), r.clone(), r.clone());
    let reorder: Rc<Cell<Option<WidgetId>>> = Rc::default();
    let me = reorder.clone();
    let mut bar = TabBar::new()
        .on_select(move |_, i| log(&r1, format!("Tab {i} selected")))
        .on_close(move |_, i| log(&r2, format!("Tab {i} closed")))
        .on_reorder(move |_, from, to| {
            if let Some(id) = me.get() {
                r3.borrow_mut().push(Request::Reorder(id, from, to));
            }
        });
    if small {
        bar = bar.small();
    }
    bar.set_tabs(tab_items(), Some(0));
    let id = tree.add_child(holder, bar);
    reorder.set(Some(id));
    id
}

fn tabs(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "Editor tabs (drag one to reorder)");
    tab_bar(tree, b, r, false);
    let b = section(tree, doc, "Small (a tool window's)");
    tab_bar(tree, b, r, true);
}

fn lists(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "10,000 rows");
    let holder = tree.add_child(
        b,
        Panel::new(sized(360.0, 260.0)).border(1.0, theme::BORDER),
    );
    let r1 = r.clone();
    tree.add_child(
        holder,
        ListView::new(10_000, |i| format!("Row {i}"))
            .on_select(move |_, i| log(&r1, format!("List: row {i}"))),
    );
}

fn file_tree() -> FileTree {
    let mut nodes = vec![Node {
        name: "project".into(),
        parent: 0,
        children: vec![1, 5],
        is_dir: true,
        depth: 0,
        kind: None,
        unloaded: false,
    }];
    let mut add = |name: &str, parent: u32, is_dir: bool, depth: u16, children: Vec<u32>| {
        nodes.push(Node {
            name: name.into(),
            parent,
            children,
            is_dir,
            depth,
            kind: None,
            unloaded: false,
        })
    };
    add("src", 0, true, 1, vec![2, 3, 4]); // 1
    add("data.json", 1, false, 2, vec![]); // 2
    add("notes.txt", 1, false, 2, vec![]); // 3
    add(
        "a_document_with_a_very_long_name_indeed.md",
        1,
        false,
        2,
        vec![],
    ); // 4
    add("settings.toml", 0, false, 1, vec![]); // 5
    FileTree {
        root: PathBuf::from("/project"),
        nodes,
    }
}

fn trees(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(
        tree,
        doc,
        "A file tree, with lines added and removed (scroll sideways on a long name)",
    );
    let holder = tree.add_child(
        b,
        Panel::new(sized(300.0, 200.0)).border(1.0, theme::BORDER),
    );
    let r1 = r.clone();
    let mut view = TreeView::new(file_tree())
        .icons(|name, dir| {
            Some(if dir {
                icons::folder().clone()
            } else {
                icons::for_file(name).clone()
            })
        })
        .on_open(move |_, p| log(&r1, format!("Tree: open {}", p.display())));
    let mut details = vec![None; 6];
    details[2] = Some(vec!["+12".into(), "\u{2212}3".into()]);
    details[4] = Some(vec!["+240".into(), String::new()]);
    view.set_node_details(details);
    view.expand_all();
    tree.add_child(holder, view);

    // Every kind of folder (D-382), from a scratch folder: the excluded
    // one is read when it's expanded.
    let b = section(
        tree,
        doc,
        "Folders by kind: sources, tests, resources, generated, excluded (read when expanded)",
    );
    let holder = tree.add_child(
        b,
        Panel::new(sized(300.0, 236.0)).border(1.0, theme::BORDER),
    );
    let root = std::env::temp_dir().join("oxide-kitchen-sink-folders");
    for (dir, file) in [
        ("src", "main.rs"),
        ("tests", "smoke.rs"),
        ("resources", "logo.svg"),
        ("test-resources", "fixture.json"),
        ("generated", "bindings.rs"),
        ("target/debug", "app"),
        ("docs", "guide.md"),
    ] {
        let _ = std::fs::create_dir_all(root.join(dir));
        let _ = std::fs::write(root.join(dir).join(file), "");
    }
    let mut rules = ScanRules::default();
    for (path, kind) in [
        ("src", FolderKind::Sources),
        ("tests", FolderKind::TestSources),
        ("resources", FolderKind::Resources),
        ("test-resources", FolderKind::TestResources),
        ("generated", FolderKind::GeneratedSources),
        ("target", FolderKind::Excluded),
    ] {
        rules.marks.insert(path.into(), Some(kind));
    }
    if let Ok(files) = FileTree::scan_rules(&root, &rules) {
        let r2 = r.clone();
        let mut view = TreeView::new(files)
            .on_open(move |_, p| log(&r2, format!("Tree: open {}", p.display())));
        view.set_scan_rules(rules);
        tree.add_child(holder, view);
    }
}

/// 10,000 rows of made-up people (D-386).
fn people() -> MemoryTable {
    const FIRST: [&str; 10] = [
        "Ada", "Grace", "Alan", "Linus", "Barbara", "Edsger", "Margaret", "Dennis", "Frances",
        "Ken",
    ];
    const CITY: [&str; 8] = [
        "London", "New York", "Helsinki", "Zürich", "Tokyo", "Lagos", "Lima", "Oslo",
    ];
    let rows = (0..10_000)
        .map(|i: usize| {
            vec![
                (i + 1).to_string(),
                format!("{} {}", FIRST[i % 10], (b'A' + (i / 10 % 26) as u8) as char),
                (18 + (i * 7) % 60).to_string(),
                CITY[(i * 3) % 8].to_string(),
                format!("{}@example.com", FIRST[i % 10].to_lowercase()),
            ]
        })
        .collect();
    MemoryTable::new(
        ["id", "name", "age", "city", "email"]
            .map(String::from)
            .to_vec(),
        rows,
    )
}

fn tables(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(
        tree,
        doc,
        "Filter, then edit; right-click for rows and columns",
    );
    let holder = tree.add_child(
        b,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            gap: Size {
                width: px(0.0),
                height: px(8.0),
            },
            size: Size {
                width: Dimension::length(640.0),
                height: Dimension::length(420.0),
            },
            ..Default::default()
        }),
    );
    let table = TableView::new(people().shared()).labeled("People");
    let (r1, r2) = (r.clone(), r.clone());
    let filter_box = tree.add_child(holder, Panel::new(sized(260.0, 28.0)));
    let frame = tree.add_child(
        holder,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        })
        .border(1.0, theme::BORDER)
        .clipping(),
    );
    let id = tree.add_child(frame, table);
    if let Some(t) = tree.get_mut_quiet::<TableView>(id) {
        t.set_on_menu(move |_, at, spot| {
            r2.borrow_mut().push(Request::TableMenu(id, at, spot));
        });
    }
    tree.add_child(
        filter_box,
        SearchField::new("Filter rows").on_change(move |_, text| {
            r1.borrow_mut()
                .push(Request::TableFilter(id, text.to_string()));
        }),
    );
}

fn scrolls(tree: &mut WidgetTree, doc: WidgetId, _: &Requests) {
    let b = section(tree, doc, "50 rows in a 200 px view");
    let holder = tree.add_child(
        b,
        Panel::new(sized(360.0, 200.0)).border(1.0, theme::BORDER),
    );
    let (_, inner) = scroll_view(tree, holder, column(4.0));
    for i in 0..50 {
        tree.add_child(inner, Label::new(format!("Line {i} of the document")));
    }
}

fn splits(tree: &mut WidgetTree, doc: WidgetId, _: &Requests) {
    let b = section(tree, doc, "Drag the divider");
    let holder = tree.add_child(
        b,
        Panel::new(sized(560.0, 200.0)).border(1.0, theme::BORDER),
    );
    let left = tree.add(Panel::new(column(0.0)).background(theme::SHELL));
    tree.add_child(left, Label::new("Leading (sized)"));
    let right = tree.add(Panel::new(column(0.0)));
    tree.add_child(right, Label::new("Trailing (flexible)"));
    split_view(tree, holder, left, right, 200.0, 80.0);
}

fn panels(tree: &mut WidgetTree, doc: WidgetId, _: &Requests) {
    let b = section(tree, doc, "Fill, border, rounded, island");
    let card = |tree: &mut WidgetTree, panel: Panel, text: &str| {
        let p = tree.add_child(b, panel);
        tree.add_child(p, Label::new(text));
    };
    let base = || {
        let mut s = sized(140.0, 80.0);
        s.padding = Rect {
            left: px(10.0),
            right: px(10.0),
            top: px(10.0),
            bottom: px(10.0),
        };
        Panel::new(s)
    };
    card(tree, base().background(theme::SHELL), "Fill");
    card(tree, base().border(1.0, theme::BORDER), "Border");
    card(
        tree,
        base().background(theme::SHELL).rounded(8.0),
        "Rounded",
    );
    card(tree, base().island(10.0, theme::SHELL), "Island");
}

const MARKDOWN: &str = r#"# A heading

Some prose with `inline code`, **bold**, *italic* and a [link](https://example.com). A second sentence, so the paragraph wraps in a narrow column and shows its line height.

## A list

- A list item
- Another, with more words so that it wraps onto a second line, which starts under the item's text rather than under its bullet
- A third, with a list inside:
  - Nested, and long enough that its second line hangs under its own text too, one level further in than its parent's
  - Another nested item

1. Numbered, with a long first item whose later lines line up with its text, not with its number, however wide the number is
2. A second step

### A table

| Column | Kind | Notes |
|---|---|---|
| `id` | number | the key |
| `name` | text | shown |

## Code, coloured by its language

```rust
/// A point in the plane.
#[derive(Debug, Clone, Copy)]
pub struct Point {
    x: f32,
    y: f32,
}

impl Point {
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}
```

```ts
export async function load(url: string): Promise<string[]> {
  const res = await fetch(url);
  return (await res.json()) as string[];
}
```

```json
{ "name": "oxide", "version": "0.1.0", "private": true }
```

A long code block folds; hover it for the copy button:

```rust
fn long() {
    let a = 1;
    let b = 2;
    let c = 3;
    let d = 4;
    let e = 5;
    let f = 6;
    let g = 7;
    let h = 8;
    let i = 9;
    let j = 10;
    let k = 11;
    let l = 12;
    let m = 13;
    let n = 14;
}
```

## Diagrams

```mermaid
flowchart LR
  A[Open a file] --> B{Has a grammar?}
  B -- yes --> C[Colour it]
  B -- no --> D[Plain text]
```

```mermaid
sequenceDiagram
  participant Editor
  participant Server
  Editor->>Server: didChange
  Server-->>Editor: diagnostics
  Note over Editor,Server: incremental
```

A diagram with a mistake shows why:

```mermaid
flowchart LR
  A --> [[[
```
"#;

/// Code colours and diagrams as OxIDE's previews draw them (D-385).
fn doc_looks() -> (
    oxide_ui::kit::widgets::CodeStyler,
    oxide_ui::kit::widgets::DiagramRenderer,
) {
    use oxide_workbench::language::{self, Language};
    let langs: Vec<Box<dyn Language>> = vec![
        Box::new(oxide_lang_rust::Rust),
        Box::new(oxide_lang_typescript::TypeScript),
        Box::new(oxide_lang_json::Json),
        Box::new(oxide_lang_mermaid::Mermaid),
    ];
    let c = language::contributions(&langs);
    (
        language::code_styler(c.grammars),
        language::diagram_renderer(&c.diagrams),
    )
}

fn markdown(tree: &mut WidgetTree, doc: WidgetId, _: &Requests) {
    let (styler, diagrams) = doc_looks();
    let column = |tree: &mut WidgetTree, b: WidgetId, w: f32| {
        tree.add_child(
            b,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                size: Size {
                    width: Dimension::length(w),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }),
        )
    };
    let b = section(tree, doc, "A document (a Markdown preview)");
    let holder = column(tree, b, 640.0);
    let mut page = DocPopup::embedded("", None).document();
    page.set_diagrams(Some(diagrams.clone()));
    page.set_markdown(MARKDOWN, Some(&styler));
    tree.add_child(holder, page);
    let b = section(tree, doc, "Embedded (a chat message)");
    let holder = column(tree, b, 560.0);
    let mut chat = DocPopup::embedded("", None);
    chat.set_diagrams(Some(diagrams));
    chat.set_markdown(MARKDOWN, Some(&styler));
    tree.add_child(holder, chat);
}

fn menu_entries() -> Vec<MenuEntry> {
    vec![
        MenuEntry::Item(
            MenuRow::new("Copy", 0)
                .icon(icons::general_copy())
                .keys("⌘C"),
        ),
        MenuEntry::Item(MenuRow::new("Paste", 1).keys("⌘V")),
        MenuEntry::Item(MenuRow::new("Disabled", 2).enabled(false)),
        MenuEntry::Separator,
        MenuEntry::Item(MenuRow::submenu(
            "More",
            vec![
                MenuEntry::Item(MenuRow::new("First", 3)),
                MenuEntry::Item(MenuRow::new("Second", 4)),
            ],
        )),
        MenuEntry::Separator,
        MenuEntry::Item(MenuRow::new("Delete", 5).danger()),
    ]
}

fn popups(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "Open the real thing");
    let r1 = r.clone();
    tree.add_child(
        b,
        Button::new("Show Dialog…").on_click(move |_| r1.borrow_mut().push(Request::Dialog)),
    );
    let r2 = r.clone();
    tree.add_child(
        b,
        Button::new("Show Context Menu").on_click(move |cx| {
            let f = cx.frame_of(cx.id());
            r2.borrow_mut().push(Request::Menu((f.x, f.y + f.h + 4.0)))
        }),
    );
    let b = section(
        tree,
        doc,
        "As they draw: a popup list, a context menu, a tooltip",
    );
    let holder = tree.add_child(b, Panel::new(sized(260.0, 180.0)));
    let items = ["Button", "ButtonGroup", "ButtonStyle", "Buttons"]
        .iter()
        .map(|l| PopupItem {
            label: l.to_string(),
            detail: "oxide_ui::kit".into(),
            ..Default::default()
        })
        .collect();
    let r3 = r.clone();
    tree.add_child(
        holder,
        PopupList::new(items, 1).on_accept(move |_, i| log(&r3, format!("Popup list: {i}"))),
    );
    let menu = tree.add_child(b, Panel::new(sized(220.0, 220.0)));
    tree.add_child(menu, ContextMenu::new(menu_entries(), Rc::default()));
    tree.add_child(b, Tooltip::new("A tooltip: what this does"));
}

fn progress(tree: &mut WidgetTree, doc: WidgetId, _: &Requests) {
    let b = section(tree, doc, "Spinner");
    tree.add_child(b, Spinner::new());
    let b = section(tree, doc, "Shimmering text (live work)");
    let mut s = Shimmer::new("Running a command…");
    s.set_active(true);
    tree.add_child(b, s);
    let b = section(tree, doc, "Hairline");
    let holder = tree.add_child(b, Panel::new(sized(300.0, 1.0)));
    tree.add_child(holder, Hairline(theme::BORDER.get()));
}

fn fades(tree: &mut WidgetTree, doc: WidgetId, r: &Requests) {
    let b = section(tree, doc, "Click Replay");
    let holder = tree.add_child(b, Panel::new(sized(300.0, 40.0)));
    fade_into(tree, holder);
    let r1 = r.clone();
    tree.add_child(
        b,
        Button::new("Replay").on_click(move |_| r1.borrow_mut().push(Request::Replay(holder))),
    );
}

fn fade_into(tree: &mut WidgetTree, holder: WidgetId) {
    for c in tree.children(holder).to_vec() {
        tree.remove(c);
    }
    let f = tree.add_child(holder, FadeIn::new(column(0.0)));
    tree.add_child(f, Label::new("A new row, rising into place"));
}

// ── The window ─────────────────────────────────────────────────────────

struct Sink {
    chosen: Rc<Cell<Option<usize>>>,
    shown: Option<usize>,
    title: WidgetId,
    about: WidgetId,
    content: WidgetId,
    log: WidgetId,
    lines: Vec<String>,
    requests: Requests,
    menu_chosen: Rc<Cell<Option<usize>>>,
    /// A table's open menu: the table and the choice.
    table_menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
}

impl Sink {
    fn show(&mut self, tree: &mut WidgetTree, i: usize) {
        let story = &STORIES[i];
        self.shown = Some(i);
        for c in tree.children(self.content).to_vec() {
            tree.remove(c);
        }
        if let Some(l) = tree.get_mut::<Label>(self.title) {
            l.set_text(story.name);
        }
        if let Some(l) = tree.get_mut::<Label>(self.about) {
            l.set_text(story.about);
        }
        (story.build)(tree, self.content, &self.requests);
        tree.set_needs_layout();
        tree.invalidate_all();
    }

    fn note(&mut self, tree: &mut WidgetTree, line: String) {
        self.lines.push(line);
        let start = self.lines.len().saturating_sub(4);
        let text = self.lines[start..].join("   ·   ");
        if let Some(l) = tree.get_mut::<Label>(self.log) {
            l.set_text(text);
        }
    }
}

impl WindowDelegate for Sink {
    fn will_draw(&mut self, tree: &mut WidgetTree, _cx: &Cx) {
        if let Some(i) = self.chosen.take()
            && Some(i) != self.shown
            && i < STORIES.len()
        {
            self.show(tree, i);
        }
        if let Some((id, chosen)) = &self.table_menu
            && let Some(i) = chosen.take()
        {
            let id = *id;
            self.table_menu = None;
            if let Some(t) = tree.get_mut::<TableView>(id) {
                match i {
                    0 | 1 => t.insert_row(i == 1),
                    2 => t.delete_rows(),
                    3 | 4 => t.insert_column(i == 4, "new"),
                    _ => t.delete_column(),
                }
            }
            self.note(tree, format!("Table: menu item {i}"));
        }
        if let Some(i) = self.menu_chosen.take() {
            self.note(tree, format!("Context menu: item {i}"));
        }
        let requests: Vec<Request> = self.requests.borrow_mut().drain(..).collect();
        for r in requests {
            match r {
                Request::Log(line) => self.note(tree, line),
                Request::Dialog => {
                    let _ = Dialog::show(
                        tree,
                        "Delete the file?",
                        &["It goes to the Trash; Local History keeps its text."],
                        &["Cancel", "Delete"],
                        1,
                        0,
                    );
                }
                Request::Menu(at) => {
                    ContextMenu::show(tree, menu_entries(), at, self.menu_chosen.clone());
                }
                Request::TableFilter(id, text) => {
                    if let Some(t) = tree.get_mut::<TableView>(id) {
                        t.set_filter(&text);
                    }
                }
                Request::TableMenu(id, at, spot) => {
                    let row = |t: &str, i| MenuEntry::Item(MenuRow::new(t, i));
                    let on_cell = !matches!(spot, TableSpot::Empty);
                    let entries = vec![
                        row("Insert Row Above", 0),
                        row("Insert Row Below", 1),
                        MenuEntry::Item(MenuRow::new("Delete Rows", 2).enabled(on_cell)),
                        MenuEntry::Separator,
                        row("Insert Column Left", 3),
                        row("Insert Column Right", 4),
                        MenuEntry::Item(MenuRow::new("Delete Column", 5).enabled(on_cell)),
                    ];
                    let chosen: Rc<Cell<Option<usize>>> = Rc::default();
                    ContextMenu::show(tree, entries, at, chosen.clone());
                    self.table_menu = Some((id, chosen));
                }
                Request::Reorder(bar, from, to) => {
                    if let Some(b) = tree.get_mut::<TabBar>(bar) {
                        let mut items = b.tabs().to_vec();
                        let t = items.remove(from);
                        items.insert(to.min(items.len()), t);
                        b.set_tabs(items, Some(to));
                    }
                    self.note(tree, format!("Tabs: moved {from} to {to}"));
                }
                Request::Replay(holder) => fade_into(tree, holder),
                Request::Theme(i) => {
                    let name = if i == 0 { "Dark" } else { "Light" };
                    if let Some(t) = theme::builtin(name) {
                        theme::set_current(t.clone());
                        tree.theme_changed();
                        tree.invalidate_all();
                        // Diagrams carry the theme's colours: the story
                        // again.
                        if let Some(s) = self.shown.take() {
                            self.show(tree, s);
                        }
                    }
                }
            }
        }
    }
}

fn main() {
    let mut story = 0;
    let mut light = false;
    let mut snapshot = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--story" => {
                let name = args.next().unwrap_or_default().to_lowercase();
                story = STORIES
                    .iter()
                    .position(|s| s.name.to_lowercase().starts_with(&name))
                    .unwrap_or(0);
            }
            "--light" => light = true,
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            _ => {}
        }
    }
    if light && let Some(t) = theme::builtin("Light") {
        theme::set_current(t.clone());
    }

    let mut tree = WidgetTree::new();
    let root = tree.add(
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            size: Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            ..Default::default()
        })
        .background(theme::BG),
    );
    tree.set_root(root);

    // The sidebar: the stories.
    let mut side = column(0.0);
    side.size = Size {
        width: Dimension::length(220.0),
        height: Dimension::percent(1.0),
    };
    side.flex_shrink = 0.0;
    side.padding = Rect {
        left: px(8.0),
        right: px(8.0),
        top: px(40.0),
        bottom: px(8.0),
    };
    let sidebar = tree.add_child(root, Panel::new(side).background(theme::SHELL));
    let chosen: Rc<Cell<Option<usize>>> = Rc::default();
    let c = chosen.clone();
    tree.add_child(
        sidebar,
        ListView::new(STORIES.len(), |i| STORIES[i].name.to_string())
            .labeled("Stories")
            .on_select(move |_, i| c.set(Some(i))),
    );

    // The stage: a header, the story (scrolling), the event log.
    let mut main_style = column(0.0);
    main_style.flex_grow = 1.0;
    main_style.min_size = Size {
        width: LengthPercentageAuto::length(0.0),
        height: LengthPercentageAuto::length(0.0),
    };
    let stage = tree.add_child(root, Panel::new(main_style));
    let mut head = row(12.0);
    head.flex_wrap = FlexWrap::NoWrap;
    head.flex_shrink = 0.0;
    head.padding = Rect {
        left: px(24.0),
        right: px(24.0),
        top: px(36.0),
        bottom: px(12.0),
    };
    let header = tree.add_child(stage, Panel::new(head));
    let titles = tree.add_child(
        header,
        Panel::new(Style {
            flex_grow: 1.0,
            ..column(4.0)
        }),
    );
    let title = tree.add_child(titles, Label::new("").size(18.0).bold());
    let about = tree.add_child(titles, Label::new("").color(theme::UI_TEXT_SECONDARY));
    let requests: Requests = Rc::default();
    let r = requests.clone();
    // The theme switch, in a box of its own (it fills its width).
    let switch = tree.add_child(header, Panel::new(sized(160.0, 28.0)));
    tree.add_child(
        switch,
        SegmentedControl::new(vec!["Dark".into(), "Light".into()], usize::from(light))
            .on_change(move |_, i| r.borrow_mut().push(Request::Theme(i))),
    );
    tree.add_child(stage, Hairline(theme::BORDER.get()));
    let body = tree.add_child(
        stage,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..column(0.0)
        }),
    );
    let mut doc_style = column(24.0);
    doc_style.padding = Rect {
        left: px(24.0),
        right: px(24.0),
        top: px(20.0),
        bottom: px(24.0),
    };
    let (_, content) = scroll_view(&mut tree, body, doc_style);
    tree.add_child(stage, Hairline(theme::BORDER.get()));
    let mut foot = row(0.0);
    foot.flex_shrink = 0.0;
    foot.padding = Rect {
        left: px(24.0),
        right: px(24.0),
        top: px(8.0),
        bottom: px(8.0),
    };
    let footer = tree.add_child(stage, Panel::new(foot));
    let log = tree.add_child(
        footer,
        Label::new("Events show here.")
            .size(11.0)
            .color(theme::UI_TEXT_SECONDARY),
    );

    let mut sink = Sink {
        chosen,
        shown: None,
        title,
        about,
        content,
        log,
        lines: Vec::new(),
        requests,
        menu_chosen: Rc::default(),
        table_menu: None,
    };
    sink.show(&mut tree, story);
    oxide_ui::run(
        KitWindow::new("UI Kitchen Sink", tree, sink),
        HostOptions {
            title: "UI Kitchen Sink".into(),
            size: (1200.0, 800.0),
            background: theme::BG.into(),
            snapshot,
            transparent_titlebar: true,
        },
    );
}
