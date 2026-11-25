//! OxIDE.
//!
//! ```text
//! oxide [DIR | FILE] [FILE…] [--snapshot out.png]
//! ```
//! Opens a folder as the project, or a file inside its project (as a
//! profile sees it, e.g. its Cargo workspace; else the nearest folder
//! above it with `.git`, else its folder; D-127). Further files open in
//! tabs.

use std::path::PathBuf;

use oxide_ui::kit::{KitWindow, WidgetTree};
use oxide_ui::tree::{FileTree, TreeView};
use oxide_ui::{HostOptions, theme};
use oxide_workbench::language::{self, Language};
use oxide_workbench::profile::{self, LanguageProfile};
use oxide_workbench::{Anchor, ToolWindow, Workbench};

/// Installed languages (ADR 0006): active in every project.
fn languages() -> Vec<Box<dyn Language>> {
    vec![
        Box::new(oxide_lang_rust::Rust),
        Box::new(oxide_lang_markdown::Markdown),
        // Languages without tooling (D-328).
        Box::new(oxide_lang_css::Css),
        Box::new(oxide_lang_json::Json),
        Box::new(oxide_lang_toml::Toml),
        Box::new(oxide_lang_yaml::Yaml),
        Box::new(oxide_lang_swift::Swift),
    ]
}

/// Installed profiles (D-070): a language's tooling, for projects it fits.
fn profiles() -> Vec<Box<dyn LanguageProfile>> {
    vec![
        Box::new(oxide_profile_rust::RustProfile),
        Box::new(oxide_profile_swift::SwiftProfile),
    ]
}

/// Folders left out of the project view and search whatever the profile;
/// profiles add their own (e.g. build output, D-081).
const EXCLUDED: &[&str] = &[".git", "node_modules", ".idea"];

fn project_tool_window(
    root: PathBuf,
    excluded: Vec<String>,
    icons: Vec<language::FileIcon>,
    views: Vec<profile::ProjectView>,
) -> ToolWindow {
    // Profiles' other views of the project (D-337: Xcode's navigator):
    // a switch in the header shows one at a time, the files first.
    let shown: std::rc::Rc<std::cell::RefCell<Vec<oxide_ui::kit::WidgetId>>> = Default::default();
    let titles: Vec<String> = std::iter::once("Files".to_string())
        .chain(views.iter().map(|v| v.title.clone()))
        .collect();
    let switch = (titles.len() > 1).then(|| {
        let shown = shown.clone();
        let accessory: oxide_workbench::ToolWindowContent =
            Box::new(move |tree: &mut WidgetTree, _| {
                tree.add(
                    oxide_ui::kit::widgets::PopUpButton::new(titles, 0)
                        .flat()
                        .chevron()
                        .on_change(move |cx, i| {
                            let ids = shown.borrow();
                            for (j, id) in ids.iter().enumerate() {
                                cx.set_hidden(*id, j != i);
                            }
                            if let Some(id) = ids.get(i) {
                                cx.focus(*id);
                            }
                        }),
                )
            });
        accessory
    });
    ToolWindow {
        // IntelliJ's Project header (D-241): Select Opened File, Expand
        // All, Collapse All, then Options and Hide.
        controls: oxide_workbench::Controls {
            custom: vec![
                oxide_workbench::ToolControl {
                    icon: oxide_ui::icons::general_add().clone(),
                    title: "New…".into(),
                    action: oxide_workbench::workbench_actions::PROJECT_NEW,
                },
                oxide_workbench::ToolControl {
                    icon: oxide_ui::icons::locate().clone(),
                    title: "Select Opened File".into(),
                    action: oxide_workbench::workbench_actions::SELECT_OPENED_FILE,
                },
                oxide_workbench::ToolControl {
                    icon: oxide_ui::icons::general_expand_all().clone(),
                    title: "Expand All  ⌘=".into(),
                    action: oxide_ui::kit::actions::EXPAND_ALL,
                },
                oxide_workbench::ToolControl {
                    icon: oxide_ui::icons::general_collapse_all().clone(),
                    title: "Collapse All  ⌘-".into(),
                    action: oxide_ui::kit::actions::COLLAPSE_ALL,
                },
            ],
            ..Default::default()
        },
        id: "project".into(),
        title: "Project".into(),
        anchor: Anchor::Left,
        icon: Some(oxide_ui::icons::tool_window_project().clone()),
        stripe_label: "Pr".into(),
        keys: Some("cmd+1".into()),
        open: true,
        title_accessory: switch,
        content: Box::new(move |tree: &mut WidgetTree, wb| {
            let excluded: Vec<&str> = excluded.iter().map(String::as_str).collect();
            let files = FileTree::scan_with(&root, &excluded)
                .unwrap_or_else(|_| FileTree::scan(&root).expect("scan"));
            let handle = wb.clone();
            let menus = wb.clone();
            let drops = wb.clone();
            // Profiles' file icons first (D-112), then the generic ones.
            let files = tree.add(
                TreeView::new(files)
                    .expanding()
                    .icons(move |name, is_dir| {
                        (!is_dir)
                            .then(|| language::file_icon(&icons, name))
                            .flatten()
                    })
                    .on_open(move |_, path| handle.open(path))
                    .on_menu(move |_, path, at| menus.project_menu(path, at))
                    .on_drop(move |_, paths, dir| drops.project_drop(paths, dir))
                    .multi_select(),
            );
            if views.is_empty() {
                return files;
            }
            let host = tree.add(oxide_ui::kit::widgets::Panel::new(
                oxide_ui::kit::taffy::Style {
                    flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
                    flex_grow: 1.0,
                    ..Default::default()
                },
            ));
            tree.insert_at(host, 0, files);
            let mut ids = vec![files];
            for v in views {
                let id = (v.content)(tree, wb);
                let n = tree.children(host).len();
                tree.insert_at(host, n, id);
                tree.set_hidden(id, true);
                ids.push(id);
            }
            *shown.borrow_mut() = ids;
            host
        }),
    }
}

fn main() {
    // sourcekit-lsp's build server for an Xcode project (D-341), started
    // from the project's `buildServer.json`: no window.
    let all: Vec<String> = std::env::args().collect();
    if all.get(1).is_some_and(|a| a == "--bsp") {
        let root = std::env::current_dir().unwrap_or_default();
        let container = all.get(2).cloned().unwrap_or_default();
        if let Err(e) = oxide_profile_swift::bsp::serve(root, &container) {
            eprintln!("oxide --bsp: {e}");
        }
        return;
    }
    oxide_ui::host::started();
    let mut args = std::env::args().skip(1);
    let mut paths = Vec::new();
    let mut snapshot = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            _ => paths.extend(std::fs::canonicalize(&a).ok()),
        }
    }
    let start = paths
        .first()
        .cloned()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    // A tool's project file (an `.xcodeproj`) opens its folder (ADR 0016).
    let opened = profile::opens_as(&profiles(), &start);
    let root = opened.root.clone();
    // Profiles that fit this project contribute their features.
    let (active, contributions) = profile::activate(&profiles(), &root);
    let excluded: Vec<String> = EXCLUDED
        .iter()
        .chain(&contributions.excluded_dirs)
        .map(|s| s.to_string())
        .collect();
    let mut contributions = contributions;
    // The languages' features, tuned and run by the profiles' tooling.
    let mut languages = language::contributions(&languages());
    language::tune_servers(
        &mut languages.language_servers,
        &contributions.server_settings,
    );
    // Run configuration templates: the languages', then the platform's
    // (ADR 0010, D-174).
    let mut config_types = std::mem::take(&mut languages.config_types);
    config_types.push(oxide_workbench::run_configs::program_type());
    let config_types = std::rc::Rc::new(config_types);
    let run_markers = language::run_markers(
        std::mem::take(&mut languages.runnables),
        config_types.clone(),
    );
    let mut file_icons = std::mem::take(&mut contributions.file_icons);
    file_icons.extend(languages.file_icons);
    let mut tool_windows = vec![project_tool_window(
        root.clone(),
        excluded.clone(),
        file_icons.clone(),
        std::mem::take(&mut contributions.project_views),
    )];
    tool_windows.extend(contributions.tool_windows);
    let highlighters = languages.highlighters;
    let mut tree = WidgetTree::new();
    let mut wb = Workbench::build(
        &mut tree,
        root.clone(),
        tool_windows,
        Box::new(move |path| language::highlighter_for(&highlighters, path)),
    );
    wb.add_profile_work(contributions.actions, contributions.tasks);
    wb.set_live_previews(std::mem::take(&mut contributions.live_previews));
    // Languages' and profiles' settings, and how they configure servers
    // (ADR 0008).
    let mut defs = std::mem::take(&mut languages.settings);
    defs.extend(std::mem::take(&mut contributions.settings));
    let mut configs = std::mem::take(&mut languages.server_config);
    configs.extend(std::mem::take(&mut contributions.server_config));
    wb.add_settings(defs, configs);
    wb.set_language_servers(languages.language_servers);
    wb.set_excluded(excluded);
    wb.set_file_icons(file_icons);
    wb.set_run_markers(run_markers);
    wb.set_debugging(std::mem::take(&mut languages.debug_adapters));
    wb.set_run_config_types(config_types);
    wb.set_grammars(languages.grammars);
    wb.set_comments(std::mem::take(&mut languages.comments));
    wb.set_previews(std::mem::take(&mut languages.previews));
    wb.set_symbol_icons(languages.symbol_icons);
    wb.profiles = active;
    // Headless snapshots leave the remembered state alone, unless pointed
    // at a state folder of their own.
    wb.persist = snapshot.is_none() || std::env::var_os("OXIDE_STATE_DIR").is_some();
    // Coding agents (ADR 0014), after `persist`: their sessions are
    // remembered state.
    wb.set_agent_env(std::mem::take(&mut contributions.agent_env));
    wb.set_agents(vec![
        oxide_agent_claude::agent(),
        oxide_agent_codex::agent(),
        oxide_agent_gemini::agent(),
        oxide_agent_opencode::agent(),
    ]);
    wb.restore_state(&mut tree);
    // What opening a tool's project file chose (its Xcode project active),
    // over what the project remembered.
    for (key, value) in opened.settings {
        wb.settings
            .set(key, Some(value), oxide_workbench::settings::Scope::Project);
    }
    for file in paths.iter().filter(|p| p.is_file()) {
        if let Err(e) = wb.open(&mut tree, file) {
            eprintln!("can't open {}: {e}", file.display());
        }
    }
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let title = format!("{name} — OxIDE");
    let mut window = KitWindow::new(title.clone(), tree, wb);
    window.delegate.install(
        &mut window.keymap,
        &mut window.registry,
        &mut window.menu_bar,
    );
    oxide_ui::run(
        window,
        HostOptions {
            title,
            size: (1400.0, 900.0),
            background: theme::SHELL.into(),
            snapshot,
            transparent_titlebar: true,
        },
    );
}
