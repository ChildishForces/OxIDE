//! OxIDE.
//!
//! ```text
//! oxide [DIR | FILE] [FILE…] [--snapshot out.png]
//! ```
//! Opens a folder as the project, or a file inside its project (the
//! nearest folder above it with `.git`, else its folder). Further files
//! open in tabs.

use std::path::{Path, PathBuf};

use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Label, Panel};
use oxide_ui::kit::{KitWindow, WidgetTree};
use oxide_ui::tree::{FileTree, TreeView};
use oxide_ui::{HostOptions, theme};
use oxide_workbench::profile::{self, LanguageProfile};
use oxide_workbench::{Anchor, ToolWindow, Workbench};

/// Installed Language Profiles (D-070). TypeScript is next.
fn profiles() -> Vec<Box<dyn LanguageProfile>> {
    vec![Box::new(oxide_profile_rust::RustProfile)]
}

/// The project root for `path`: itself if a folder, else the nearest
/// ancestor with `.git`, else the file's folder.
fn project_root(path: &Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    let mut dir = path.parent();
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return d.to_path_buf();
        }
        dir = d.parent();
    }
    path.parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// Folders left out of the project view and search whatever the profile;
/// profiles add their own (e.g. build output, D-081).
const EXCLUDED: &[&str] = &[".git", "node_modules", ".idea"];

fn project_tool_window(root: PathBuf, excluded: Vec<String>) -> ToolWindow {
    ToolWindow {
        id: "project".into(),
        title: "Project".into(),
        anchor: Anchor::Left,
        stripe_label: "Pr".into(),
        keys: Some("cmd+1".into()),
        open: true,
        content: Box::new(move |tree: &mut WidgetTree, wb| {
            let excluded: Vec<&str> = excluded.iter().map(String::as_str).collect();
            let files = FileTree::scan_with(&root, &excluded)
                .unwrap_or_else(|_| FileTree::scan(&root).expect("scan"));
            let handle = wb.clone();
            tree.add(TreeView::new(files).on_open(move |_, path| handle.open(path)))
        }),
    }
}

fn problems_tool_window() -> ToolWindow {
    ToolWindow {
        id: "problems".into(),
        title: "Problems".into(),
        anchor: Anchor::Bottom,
        stripe_label: "!".into(),
        keys: Some("cmd+6".into()),
        open: false,
        content: Box::new(|tree: &mut WidgetTree, _| {
            let panel = tree.add(Panel::new(Style {
                flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
                flex_grow: 1.0,
                padding: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentage::length(12.0),
                    right: oxide_ui::kit::taffy::LengthPercentage::length(12.0),
                    top: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                },
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::auto(),
                },
                ..Default::default()
            }));
            tree.add_child(
                panel,
                Label::new("No problems (diagnostics arrive with language profiles)")
                    .color(theme::TEXT_MUTED),
            );
            panel
        }),
    }
}

fn main() {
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
    let root = project_root(&start);
    // Profiles that fit this project contribute their features.
    let (active, contributions) = profile::activate(&profiles(), &root);
    let excluded: Vec<String> = EXCLUDED
        .iter()
        .chain(&contributions.excluded_dirs)
        .map(|s| s.to_string())
        .collect();
    let mut tool_windows = vec![
        project_tool_window(root.clone(), excluded.clone()),
        problems_tool_window(),
    ];
    tool_windows.extend(contributions.tool_windows);
    let highlighters = contributions.highlighters;
    let mut tree = WidgetTree::new();
    let mut wb = Workbench::build(
        &mut tree,
        root.clone(),
        tool_windows,
        Box::new(move |path| profile::highlighter_for(&highlighters, path)),
    );
    wb.add_profile_work(contributions.actions, contributions.tasks);
    wb.set_language_servers(contributions.language_servers);
    wb.set_excluded(excluded);
    wb.set_grammars(contributions.grammars);
    wb.profiles = active;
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
            background: theme::BG,
            snapshot,
        },
    );
}
