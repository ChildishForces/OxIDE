//! OxIDE.
//!
//! ```text
//! oxide [DIR | FILE]
//! ```
//! Opens a folder as the project, or a file inside its project (the
//! nearest folder above it with `.git`, else its folder).

use std::path::{Path, PathBuf};

use oxide_ui::kit::taffy::{Dimension, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Label, Panel};
use oxide_ui::kit::{KitWindow, WidgetTree};
use oxide_ui::tree::{FileTree, TreeView};
use oxide_ui::{HostOptions, theme};
use oxide_workbench::{Anchor, ToolWindow, Workbench};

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

/// Folders IntelliJ excludes from the project view by default.
const EXCLUDED: &[&str] = &[".git", "target", "node_modules", ".idea"];

fn project_tool_window(root: PathBuf) -> ToolWindow {
    ToolWindow {
        id: "project".into(),
        title: "Project".into(),
        anchor: Anchor::Left,
        stripe_label: "Pr".into(),
        keys: Some("cmd+1".into()),
        open: true,
        content: Box::new(move |tree: &mut WidgetTree, wb| {
            let files = FileTree::scan_with(&root, EXCLUDED)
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
    let mut path = None;
    let mut snapshot = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            _ => path = Some(PathBuf::from(a)),
        }
    }
    let start = path
        .as_deref()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let root = project_root(&start);
    let mut tree = WidgetTree::new();
    let mut wb = Workbench::build(
        &mut tree,
        root.clone(),
        vec![project_tool_window(root.clone()), problems_tool_window()],
        Box::new(|_| Box::new(|_| Vec::new())),
    );
    if start.is_file()
        && let Err(e) = wb.open(&mut tree, &start)
    {
        eprintln!("can't open {}: {e}", start.display());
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
