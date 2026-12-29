//! OxIDE.
//!
//! ```text
//! oxide [--wait] [DIR | [--line N] [--column M] FILE[:N[:M]]] [FILE…] [--snapshot out.png]
//! oxide -e [--wait] FILE…
//! ```
//! Opens a folder as the project, or a file inside its project (as a
//! profile sees it, e.g. its Cargo workspace; else the nearest folder
//! above it with `.git`, else its folder; D-127). Further files open in
//! tabs; `--line` and `--column` (1-based) put the next file's caret
//! there. `--wait` returns once the files named are closed (or the
//! project, when none are): OxIDE as `$EDITOR`.
//! `-e` (`--edit`) opens files in LightEdit: a window without their
//! project (S23).

use std::path::PathBuf;

mod docs;
mod shell_path;

use oxide_ui::kit::{KitWindow, WidgetTree};
use oxide_ui::tree::{FileTree, TreeView};
use oxide_ui::{HostOptions, theme};
use oxide_workbench::language::{self, Language};
use oxide_workbench::profile::{self, LanguageProfile};
use oxide_workbench::{Anchor, ToolWindow, Workbench};

/// Installed languages (ADR 0006): active in every project. Built in,
/// then the enabled plugins' (ADR 0018).
fn languages() -> Vec<Box<dyn Language>> {
    let mut all = builtin_languages();
    all.extend(oxide_plugins::boxed(oxide_plugins::languages(&plugins())));
    all
}

static PLUGINS: std::sync::Mutex<Option<Vec<oxide_plugins::Plugin>>> = std::sync::Mutex::new(None);

/// The plugins found again (S21: the Plugins page's Apply Now), and what
/// they give the whole app (keymaps, themes) set again.
fn reload_plugins() {
    if let Ok(mut p) = PLUGINS.lock() {
        *p = None;
    }
    oxide_workbench::keymap_page::set_presets(
        oxide_keymaps::keymaps()
            .into_iter()
            .chain(oxide_plugins::keymaps(&plugins()))
            .collect(),
    );
    // Plugins' colors first: their themes may refer to them.
    oxide_workbench::themes::set_plugin_colors(oxide_plugins::colors(&plugins()));
    oxide_workbench::themes::set_plugin_themes(oxide_plugins::themes(&plugins()));
    oxide_workbench::ui_language::set_plugin_packs(oxide_plugins::translations(&plugins()));
}

/// The installed plugins (ADR 0018), read once (again after
/// [`reload_plugins`]).
fn plugins() -> Vec<oxide_plugins::Plugin> {
    PLUGINS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(|| {
            let mut plugins = oxide_plugins::discover(
                &oxide_plugins::search_dirs(),
                &oxide_plugins::State::load(),
            );
            // `--disable-plugins` (S19, IntelliJ's start without
            // third-party plugins): none of them this run.
            if std::env::args().any(|a| a == "--disable-plugins") {
                for p in &mut plugins {
                    p.enabled = false;
                }
            }
            for p in &plugins {
                if let Err(e) = &p.manifest {
                    eprintln!("plugin {}: {e}", p.dir.display());
                }
            }
            plugins
        })
        .clone()
}

fn builtin_languages() -> Vec<Box<dyn Language>> {
    vec![
        Box::new(oxide_lang_rust::Rust),
        Box::new(oxide_lang_markdown::Markdown),
        // Languages without tooling (D-328).
        Box::new(oxide_lang_css::Css),
        Box::new(oxide_lang_json::Json),
        Box::new(oxide_lang_toml::Toml),
        Box::new(oxide_lang_yaml::Yaml),
        Box::new(oxide_lang_xml::Xml),
        Box::new(oxide_lang_typescript::TypeScript),
        Box::new(oxide_lang_swift::Swift),
        // Diagrams in documents (D-384).
        Box::new(oxide_lang_mermaid::Mermaid),
        Box::new(oxide_lang_plantuml::PlantUml),
        Box::new(oxide_lang_csv::Csv),
        Box::new(oxide_lang_bash::Bash),
        Box::new(oxide_lang_wit::Wit),
        Box::new(oxide_lang_config::Config),
        Box::new(oxide_lang_docker::Docker),
        Box::new(oxide_lang_make::Make),
        Box::new(oxide_lang_diff::Diff),
        Box::new(oxide_lang_just::Just),
        Box::new(oxide_lang_html::Html),
        Box::new(oxide_lang_c::CFamily),
        Box::new(oxide_lang_proto::Proto),
        Box::new(oxide_lang_graphql::GraphQl),
        Box::new(oxide_lang_sql::Sql),
        Box::new(oxide_lang_python::Python),
        Box::new(oxide_lang_web::Web),
        Box::new(oxide_lang_shaders::Shaders),
        Box::new(oxide_lang_go::Go),
        Box::new(oxide_lang_lua::Lua),
        Box::new(oxide_lang_ruby::Ruby),
        Box::new(oxide_lang_starlark::Starlark),
        Box::new(oxide_lang_rst::Rst),
        Box::new(oxide_lang_powershell::PowerShell),
        Box::new(oxide_lang_batch::Batch),
        Box::new(oxide_lang_perl::Perl),
        Box::new(oxide_lang_http::Http),
        Box::new(oxide_lang_regex::Regex),
        Box::new(oxide_lang_hcl::Hcl),
        Box::new(oxide_lang_nix::Nix),
        Box::new(oxide_lang_csharp::CSharp),
        Box::new(oxide_lang_java::Java),
        Box::new(oxide_lang_kotlin::Kotlin),
        Box::new(oxide_lang_groovy::Groovy),
    ]
}

/// The languages' tooling (D-070, ADR 0021): each language's profiles,
/// for projects they fit.
fn profiles() -> Vec<Box<dyn LanguageProfile>> {
    builtin_languages()
        .iter()
        .flat_map(|l| l.profiles())
        .collect()
}

/// Folders left out of the project view and search whatever the profile;
/// profiles add their own (e.g. build output, D-081).
const EXCLUDED: &[&str] = &["node_modules", ".idea"];

/// Those, and the folders version control systems keep repositories in.
fn excluded_folders() -> impl Iterator<Item = String> {
    let systems = oxide_workbench::version_control_folders();
    systems
        .into_iter()
        .chain(EXCLUDED.iter().copied())
        .map(String::from)
}

/// The Project view's parts that follow the active profiles (D-345):
/// its file icons, and which of the profiles' views its title offers
/// (the title is the switch, as IntelliJ's Project ▾, D-423).
#[derive(Default)]
struct ProjectViews {
    icons: Vec<language::FileIcon>,
    /// Each view (the files first): its title, its widget, whether its
    /// profile is active.
    views: Vec<(String, Option<oxide_ui::kit::WidgetId>, bool)>,
    /// The title's switch, and its options' views (indices into `views`).
    switch: Option<oxide_ui::kit::WidgetId>,
    offered: Vec<usize>,
}

impl ProjectViews {
    /// Show the switch's `i`th option.
    fn show(&self, tree: &mut WidgetTree, i: usize) {
        let pick = self.offered.get(i).copied().unwrap_or(0);
        for (j, (_, id, _)) in self.views.iter().enumerate() {
            if let Some(id) = id {
                tree.set_hidden(*id, j != pick);
            }
        }
    }

    /// The active profiles changed: the title offers their views (just a
    /// title with only the files), the files shown if the view showing
    /// went.
    fn sync(&mut self, tree: &mut WidgetTree) {
        use oxide_ui::kit::widgets::PopUpButton;
        let offered: Vec<usize> = (0..self.views.len())
            .filter(|&j| j == 0 || self.views[j].2)
            .collect();
        let Some(switch) = self.switch else {
            self.offered = offered;
            return;
        };
        let showing = tree
            .get_mut_quiet::<PopUpButton>(switch)
            .and_then(|b| self.offered.get(b.selected()).copied())
            .unwrap_or(0);
        let at = offered.iter().position(|&j| j == showing).unwrap_or(0);
        self.offered = offered;
        let titles: Vec<String> = self
            .offered
            .iter()
            .map(|&j| self.views[j].0.clone())
            .collect();
        if let Some(b) = tree.get_mut::<PopUpButton>(switch) {
            b.set_options(titles);
            b.set_selected(at);
        }
        self.show(tree, at);
        tree.set_needs_layout();
    }
}

type SharedViews = std::rc::Rc<std::cell::RefCell<ProjectViews>>;

fn project_tool_window(
    root: PathBuf,
    excluded: Vec<String>,
    folder_kinds: Vec<oxide_ui::tree::KindOf>,
    shared: SharedViews,
    views: Vec<profile::ProjectView>,
) -> ToolWindow {
    // Profiles' other views of the project (D-337: Xcode's navigator):
    // the title is a switch showing one at a time, the files (Project)
    // first, as IntelliJ's Project ▾ (D-423); only the active profiles'
    // (D-345). With just the files it's a plain title.
    let switch = {
        let shared = shared.clone();
        let title: oxide_workbench::ToolWindowContent =
            Box::new(move |tree: &mut WidgetTree, _| {
                let s = shared.clone();
                let id = tree.add(
                    oxide_ui::kit::widgets::PopUpButton::new(vec!["Project".into()], 0)
                        .heading(13.0)
                        .on_change(move |cx, i| {
                            let s = s.borrow();
                            let pick = s.offered.get(i).copied().unwrap_or(0);
                            for (j, (_, id, _)) in s.views.iter().enumerate() {
                                if let Some(id) = id {
                                    cx.set_hidden(*id, j != pick);
                                }
                            }
                            if let Some(Some(id)) = s.views.get(pick).map(|v| v.1) {
                                cx.focus(id);
                            }
                        }),
                );
                shared.borrow_mut().switch = Some(id);
                id
            });
        Some(title)
    };
    ToolWindow {
        // IntelliJ's Project header (D-241): New, Select Opened File,
        // Expand All, Collapse All, then Options and Hide. Narrowed, Select
        // Opened File, Expand All and Collapse All go first, then New;
        // Hide and Options stay longest (D-423).
        controls: oxide_workbench::Controls {
            drop_first: vec![
                oxide_workbench::workbench_actions::SELECT_OPENED_FILE,
                oxide_ui::kit::actions::EXPAND_ALL,
                oxide_ui::kit::actions::COLLAPSE_ALL,
                oxide_workbench::workbench_actions::PROJECT_NEW,
            ],
            // New opens a menu (the corner triangle), a divider after it
            // (D-426).
            menus: vec![oxide_workbench::workbench_actions::PROJECT_NEW],
            divider_after: vec![oxide_workbench::workbench_actions::PROJECT_NEW],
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
        title_widget: switch,
        title_accessory: None,
        content: Box::new(move |tree: &mut WidgetTree, wb| {
            // Excluded folders shown, sources and tests marked (D-382).
            let rules = oxide_workbench::folders::Folders {
                names: excluded.clone(),
                kinds: folder_kinds.clone(),
                ..Default::default()
            }
            .rules();
            let files = FileTree::scan_rules(&root, &rules)
                .unwrap_or_else(|_| FileTree::scan(&root).expect("scan"));
            let handle = wb.clone();
            let members = wb.clone();
            let previews = wb.clone();
            let menus = wb.clone();
            let drops = wb.clone();
            let outs = wb.clone();
            let copies = wb.clone();
            // Profiles' file icons first (D-112), then the generic ones;
            // the active profiles' (D-345).
            let icons = shared.clone();
            let mut view = TreeView::new(files);
            view.set_scan_rules(rules);
            let files = tree.add(
                view.expanding()
                    // Typing finds files in closed folders too (D-1797036983).
                    .search_collapsed()
                    .icons(move |name, is_dir| {
                        // A file type's files by their type (D-396).
                        (!is_dir).then(|| language::icon_for_name(&icons.borrow().icons, name))
                    })
                    .on_open(move |_, path| handle.open(path))
                    // Show Members (S22): a member opens at its line.
                    .on_open_member({
                        let h = members.clone();
                        move |_, path, line| h.open_at(path, (line, 0))
                    })
                    // A click or Space: the preview tab (D-587).
                    .on_preview(move |_, path, space| previews.preview(path, space))
                    .on_menu(move |_, path, at| menus.project_menu(path, at))
                    .on_drop(move |_, paths, dir| drops.project_drop(paths, dir))
                    // From other apps: copied in (D-1797977211).
                    .on_files(move |_, files, dir| copies.project_files(files, dir))
                    // Dragged to a terminal: their paths there (S12).
                    .on_drop_out(move |_, paths, at| outs.project_drop_out(paths, at))
                    .multi_select(),
            );
            shared.borrow_mut().views[0].1 = Some(files);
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
            for (k, v) in views.into_iter().enumerate() {
                let id = (v.content)(tree, wb);
                let n = tree.children(host).len();
                tree.insert_at(host, n, id);
                tree.set_hidden(id, true);
                shared.borrow_mut().views[k + 1].1 = Some(id);
            }
            shared.borrow_mut().sync(tree);
            host
        }),
    }
}

fn main() {
    // Plugins name the OxIDE versions they work with (ADR 0025).
    oxide_plugins::manifest::set_oxide_version(env!("CARGO_PKG_VERSION"));
    // Version control systems besides Git (ADR 0027).
    oxide_workbench::add_version_control(&oxide_vcs_lore::LORE);
    oxide_workbench::add_version_control(&oxide_vcs_jj::JJ);
    // sourcekit-lsp's build server for an Xcode project (D-341), started
    // from the project's `buildServer.json`: no window.
    let all: Vec<String> = std::env::args().collect();
    if all.get(1).is_some_and(|a| a == "--bsp") {
        let root = std::env::current_dir().unwrap_or_default();
        let container = all.get(2).cloned().unwrap_or_default();
        if let Err(e) = oxide_lang_swift::tooling::swift::bsp::serve(root, &container) {
            eprintln!("oxide --bsp: {e}");
        }
        return;
    }
    // `oxide format` and `oxide inspect` (S21): the project's window run
    // headless, handed the command; it ends the process when done.
    if let Some(cmd) = all.get(1).filter(|a| *a == "format" || *a == "inspect") {
        std::process::exit(run_batch(cmd, &all[2..]));
    }
    // `oxide docs export FILE` (D-1044): the documentation as a fresh
    // install shows it, as JSON, for the website.
    if all.get(1).is_some_and(|a| a == "docs") {
        std::process::exit(run_batch("docs", &all[2..]));
    }
    // `oxide http` (S26): request files run without a window, as
    // IntelliJ's HTTP Client CLI runs them.
    if all.get(1).is_some_and(|a| a == "http") {
        std::process::exit(oxide_lang_http::cli::main(&all[2..]));
    }
    // The documentation as an MCP server for agents outside the IDE
    // (D-431): `oxide mcp`, over stdin and stdout; no window.
    if all.get(1).is_some_and(|a| a == "mcp") {
        let langs = languages();
        let mut types: Vec<_> = langs
            .iter()
            .flat_map(|l| l.contributions().config_types)
            .collect();
        types.push(oxide_workbench::run_configs::program_type());
        types.push(oxide_workbench::run_configs::compound_type());
        types.push(oxide_workbench::run_configs::pipeline_type());
        docs::serve_mcp(langs, profiles(), types);
        return;
    }
    // Opened from the Dock or the Finder: the shell's `PATH`, not the
    // Dock's (D-375).
    if oxide_ui::app_bundle().is_some()
        || std::env::current_dir().is_ok_and(|d| d == std::path::Path::new("/"))
    {
        shell_path::widen();
    }
    oxide_ui::host::started();
    // Other editors' keymaps (D-902): the app's, then plugins'.
    oxide_workbench::keymap_page::set_presets(
        oxide_keymaps::keymaps()
            .into_iter()
            .chain(oxide_plugins::keymaps(&plugins()))
            .collect(),
    );
    // IntelliJ's colour schemes (S21).
    static ICLS: oxide_workbench::color_scheme::Icls = oxide_workbench::color_scheme::Icls {
        to_theme: oxide_import::icls::to_theme,
        from_theme: oxide_import::icls::from_theme,
    };
    oxide_workbench::color_scheme::set_icls(&ICLS);
    // Plugins' themes (S21).
    // Plugins' colors first: their themes may refer to them.
    oxide_workbench::themes::set_plugin_colors(oxide_plugins::colors(&plugins()));
    oxide_workbench::themes::set_plugin_themes(oxide_plugins::themes(&plugins()));
    // The UI's language (S21): plugins' packs, then the one chosen, before
    // any window is built.
    oxide_workbench::ui_language::set_plugin_packs(oxide_plugins::translations(&plugins()));
    oxide_workbench::ui_language::start();
    // Import Settings' sources (D-903).
    oxide_workbench::settings_import::set_finders(oxide_import::finders());
    let start = Start::parse(std::env::args().skip(1));
    // The editor font's choices, read off the UI thread (D-589).
    oxide_workbench::warm_fonts();
    // One app (ADR 0022): a copy already running takes this launch's
    // folders (or the welcome screen), and this one is done.
    let socket = oxide_workbench::state::instance_socket();
    if start.snapshot.is_none() && !start.new_instance {
        let args = start.args();
        if let Some(s) = &socket
            && oxide_ui::instance::forward(s, &args)
        {
            return;
        }
        // `--wait` with no copy running: one is started on its own (it
        // stays once this launch is done), and this one waits on it.
        if start.wait
            && let Some(s) = &socket
        {
            std::process::exit(wait_on_new_copy(s, &start));
        }
    }
    // The log (S21): this copy is the one running now. Not in a snapshot
    // (unless pointed at a state folder of its own) or a second copy
    // asked for, which would roll the first one's log.
    if (start.snapshot.is_none() && !start.new_instance)
        || std::env::var_os("OXIDE_STATE_DIR").is_some()
    {
        oxide_net::set_version(env!("CARGO_PKG_VERSION"));
        oxide_workbench::logs::start();
    }
    let request = start.request();
    let Start {
        paths,
        snapshot,
        welcome,
        reopen,
        new_instance,
        ..
    } = start;
    // Opened as an app (from the Dock or the Finder, where the folder is
    // `/`) with no folder named: the last project still on disk, unless
    // that's turned off; else the welcome screen (D-375, D-376).
    let cwd = std::env::current_dir().unwrap_or_default();
    let as_app = paths.is_empty()
        && snapshot.is_none()
        && (oxide_ui::app_bundle().is_some() || cwd == std::path::Path::new("/"));
    let last = || {
        oxide_workbench::state::recent()
            .into_iter()
            .find(|p| p.is_dir())
    };
    // Every project open at the last quit (ADR 0022), still on disk: the
    // first opens now, the rest once it shows.
    let mut reopened: Vec<PathBuf> =
        if reopen || (as_app && oxide_workbench::settings::reopen_last_project()) {
            oxide_workbench::state::open_projects()
                .into_iter()
                .filter(|p| p.is_dir())
                .collect()
        } else {
            Vec::new()
        };
    let start = match paths.first() {
        _ if welcome => None,
        Some(p) => Some(p.clone()),
        None if !reopened.is_empty() => Some(reopened.remove(0)),
        None if as_app || reopen => oxide_workbench::settings::reopen_last_project()
            .then(last)
            .flatten(),
        None => Some(cwd),
    };
    let mut app = OxideApp {
        snapshot: snapshot.is_some(),
        projects: std::collections::HashMap::new(),
        welcome: None,
        last_was_welcome: false,
        socket: socket.filter(|_| snapshot.is_none() && !new_instance),
        reopened,
        light: None,
    };
    // The first window is window 1 (ADR 0022).
    let (view, options) = match start {
        None => {
            app.welcome = Some(1);
            welcome_window(snapshot)
        }
        // LightEdit (S23): a window for the file's folder, remembering
        // nothing.
        Some(_) if request.command.first().is_some_and(|c| c == "lightedit") => {
            let folder = light_folder(&request.command);
            app.light = Some(1);
            app.projects.insert(1, folder.clone());
            project_window(&folder, request, snapshot, false)
        }
        Some(start) => {
            app.projects.insert(1, project_root(&start));
            project_window(&start, request, snapshot, true)
        }
    };
    // The Dock icon's menu: the recent projects (D-1072).
    oxide_ui::set_dock_projects(Box::new(oxide_workbench::recent_menu::dock_projects));
    oxide_ui::run_app(app, view, options);
}

/// `oxide format [-r] [-m MASKS] PATH…` and `oxide inspect PROJECT
/// OUTPUT [-d FOLDER]` (S21): the project's window run without one (as a
/// snapshot runs), the command handed to it; the workbench ends the
/// process with its status. Here only when the arguments are wrong.
fn run_batch(cmd: &str, rest: &[String]) -> i32 {
    let cwd = std::env::current_dir().unwrap_or_default();
    let abs = |a: &str| {
        std::fs::canonicalize(a)
            .unwrap_or_else(|_| cwd.join(a))
            .to_string_lossy()
            .into_owned()
    };
    let mut command = vec![cmd.to_string()];
    let root: PathBuf;
    if cmd == "format" {
        let mut first = None;
        let mut it = rest.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "-m" | "-mask" => {
                    command.push(a.clone());
                    if let Some(m) = it.next() {
                        command.push(m.clone());
                    }
                }
                a if a.starts_with('-') => command.push(a.to_string()),
                a => {
                    let p = abs(a);
                    first.get_or_insert_with(|| p.clone());
                    command.push(p);
                }
            }
        }
        let Some(first) = first else {
            eprintln!("usage: oxide format [-r] [-m *.rs,*.toml] PATH…");
            return 2;
        };
        let first = PathBuf::from(first);
        root = if first.is_dir() {
            first
        } else {
            first.parent().map(PathBuf::from).unwrap_or(cwd.clone())
        };
    } else if cmd == "docs" {
        let (Some("export"), Some(output), None) =
            (rest.first().map(String::as_str), rest.get(1), rest.get(3))
        else {
            eprintln!("usage: oxide docs export FILE [IMAGES]");
            return 2;
        };
        command.push(abs(output));
        // Where the screenshots go (D-1045): IMAGES, else `screenshots/`
        // beside FILE.
        let images = rest.get(2).map(|d| abs(d)).unwrap_or_else(|| {
            let file = PathBuf::from(abs(output));
            file.parent()
                .unwrap_or(std::path::Path::new("."))
                .join("screenshots")
                .to_string_lossy()
                .into_owned()
        });
        command.push(images);
        // A fresh install's: a data folder of its own (no settings, so the
        // default keys; no plugins) and an empty project.
        let scratch = std::env::temp_dir().join(format!("oxide-docs-{}", std::process::id()));
        let state = scratch.join("state");
        root = scratch.join("project");
        if let Err(e) = std::fs::create_dir_all(&state).and(std::fs::create_dir_all(&root)) {
            eprintln!("oxide docs export: {e}");
            return 2;
        }
        // SAFETY: before any thread starts.
        unsafe {
            std::env::set_var("OXIDE_STATE_DIR", &state);
            std::env::remove_var("OXIDE_PLUGIN_PATH");
        }
    } else {
        let (Some(project), Some(output)) = (rest.first(), rest.get(1)) else {
            eprintln!("usage: oxide inspect PROJECT OUTPUT [-d FOLDER]");
            return 2;
        };
        root = PathBuf::from(abs(project));
        command.push(abs(output));
        if let Some(i) = rest.iter().position(|a| a == "-d")
            && let Some(d) = rest.get(i + 1)
        {
            command.push(abs(d));
        }
    }
    // Headless: frames run until the workbench ends the process (an hour
    // at most).
    if std::env::var_os("OXIDE_SNAPSHOT_WAIT").is_none() {
        // SAFETY: before any thread starts.
        unsafe { std::env::set_var("OXIDE_SNAPSHOT_WAIT", "3600") };
    }
    let root = project_root(&root);
    let request = oxide_ui::OpenRequest {
        command,
        ..Default::default()
    };
    let snapshot = std::env::temp_dir().join(format!("oxide-batch-{}.png", std::process::id()));
    let mut app = OxideApp {
        snapshot: true,
        projects: std::collections::HashMap::new(),
        welcome: None,
        last_was_welcome: false,
        socket: None,
        reopened: Vec::new(),
        light: None,
    };
    app.projects.insert(1, root.clone());
    let (view, options) = project_window(&root, request, Some(snapshot), false);
    oxide_ui::run_app(app, view, options);
    eprintln!("oxide {cmd}: didn't finish");
    1
}

/// What a command line asks for: folders and files, the welcome screen,
/// a snapshot.
#[derive(Debug, Default, PartialEq)]
struct Start {
    paths: Vec<PathBuf>,
    /// Where each file's caret goes (0-based line and column), by path.
    positions: Vec<(PathBuf, (u32, u32))>,
    /// Return once the files (or the project) are closed (`--wait`).
    wait: bool,
    /// The waiting launch this one stands for, in the copy it handed over
    /// to ([`oxide_ui::instance::WAIT_TOKEN`]).
    wait_token: Option<u64>,
    snapshot: Option<PathBuf>,
    welcome: bool,
    /// Open every project open at the last quit (Restart, ADR 0022).
    reopen: bool,
    /// Run as a copy of its own, not handing over to a running one.
    new_instance: bool,
    /// Build the project's window again though it's open (S21).
    reload: bool,
    /// `oxide diff a b [c]` or `oxide merge local remote base output`
    /// (S21): the command and its files' whole paths.
    command: Vec<String>,
    /// `--agent-session ID`: the project's agent session to show (D-1077:
    /// another window's Agent Sessions opened it).
    agent_session: Option<String>,
}

impl Start {
    fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let args = args.into_iter();
        let mut start = Start::default();
        // `--line` and `--column` for the next file (1-based).
        let (mut line, mut column) = (None::<u32>, None::<u32>);
        let number = |v: Option<String>| v.and_then(|v| v.trim().parse::<u32>().ok());
        let mut args = args.peekable();
        // `diff` and `merge` (S21): their files, whole (a merge's output
        // may not exist yet); a merge waits until it's done.
        // `-e`/`--edit FILE…` (S23): LightEdit, as a command.
        if args.next_if(|a| a == "-e" || a == "--edit").is_some() {
            let cwd = std::env::current_dir().unwrap_or_default();
            let mut files: Vec<String> = Vec::new();
            while let Some(a) = args.next() {
                match a.as_str() {
                    "--snapshot" => start.snapshot = args.next().map(PathBuf::from),
                    "--new-instance" => start.new_instance = true,
                    oxide_ui::instance::WAIT => start.wait = true,
                    a if a.starts_with(oxide_ui::instance::WAIT_TOKEN) => {
                        start.wait_token = a[oxide_ui::instance::WAIT_TOKEN.len()..].parse().ok();
                    }
                    a => files.push(
                        std::fs::canonicalize(a)
                            .unwrap_or_else(|_| cwd.join(a))
                            .to_string_lossy()
                            .into_owned(),
                    ),
                }
            }
            start.command = std::iter::once("lightedit".to_string())
                .chain(files)
                .collect();
            return start;
        }
        if let Some(cmd) = args.next_if(|a| a == "diff" || a == "merge") {
            let cwd = std::env::current_dir().unwrap_or_default();
            let mut files: Vec<String> = Vec::new();
            for a in args.by_ref() {
                match a.as_str() {
                    oxide_ui::instance::WAIT => start.wait = true,
                    a if a.starts_with(oxide_ui::instance::WAIT_TOKEN) => {
                        start.wait_token = a[oxide_ui::instance::WAIT_TOKEN.len()..].parse().ok();
                    }
                    a => files.push(
                        std::fs::canonicalize(a)
                            .unwrap_or_else(|_| cwd.join(a))
                            .to_string_lossy()
                            .into_owned(),
                    ),
                }
            }
            start.wait |= cmd == "merge";
            start.command = std::iter::once(cmd).chain(files).collect();
            return start;
        }
        while let Some(a) = args.next() {
            match a.as_str() {
                "--snapshot" => start.snapshot = args.next().map(PathBuf::from),
                // The welcome screen, not a project (Close Project, D-376).
                "--welcome" => start.welcome = true,
                "--reopen" => start.reopen = true,
                // A window built again (S21: plugins applied).
                "--reload" => start.reload = true,
                "--new-instance" => start.new_instance = true,
                "--agent-session" => start.agent_session = args.next(),
                // Third-party plugins off for this run (S19): read by
                // `plugins()`.
                "--disable-plugins" => {}
                "--line" | "-l" => line = number(args.next()),
                "--column" | "-c" => column = number(args.next()),
                oxide_ui::instance::WAIT => start.wait = true,
                a if a.starts_with(oxide_ui::instance::WAIT_TOKEN) => {
                    start.wait_token = a[oxide_ui::instance::WAIT_TOKEN.len()..].parse().ok();
                }
                // Old macOS's process serial number, from a Finder launch.
                a if a.starts_with("-psn_") => {}
                _ => {
                    // `file:12` or `file:12:5` (as compilers print them),
                    // when the whole isn't a file itself.
                    let (path, at) = match std::fs::canonicalize(&a) {
                        Ok(p) => (Some(p), None),
                        Err(_) => match split_position(&a) {
                            Some((p, l, c)) => (std::fs::canonicalize(p).ok(), Some((l, c))),
                            None => (None, None),
                        },
                    };
                    let at = match (line.take(), column.take(), at) {
                        (Some(l), c, _) => Some((l, c.unwrap_or(1))),
                        (None, Some(c), _) => Some((1, c)),
                        (None, None, at) => at,
                    };
                    if let Some(path) = path {
                        if let Some((l, c)) = at {
                            let at = (l.saturating_sub(1), c.saturating_sub(1));
                            start.positions.push((path.clone(), at));
                        }
                        start.paths.push(path);
                    }
                }
            }
        }
        start
    }

    /// As a command line again, with whole paths (for the copy already
    /// running, whose folder isn't this launch's).
    fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        // A command first, with its files (S21).
        if !self.command.is_empty() {
            // LightEdit's as typed (S23): `-e` and its files.
            if self.command[0] == "lightedit" {
                args.push("-e".into());
                args.extend(self.command[1..].iter().cloned());
            } else {
                args.extend(self.command.iter().cloned());
            }
            if self.wait {
                args.push(oxide_ui::instance::WAIT.into());
            }
            return args;
        }
        for p in &self.paths {
            if let Some((_, (l, c))) = self.positions.iter().find(|(q, _)| q == p) {
                args.extend([
                    "--line".into(),
                    (l + 1).to_string(),
                    "--column".into(),
                    (c + 1).to_string(),
                ]);
            }
            args.push(p.to_string_lossy().into_owned());
        }
        if self.welcome {
            args.push("--welcome".into());
        }
        if let Some(id) = &self.agent_session {
            args.extend(["--agent-session".into(), id.clone()]);
        }
        if self.wait {
            args.push(oxide_ui::instance::WAIT.into());
        }
        args
    }

    /// The files to open in the window, each at its position if it has
    /// one, and the launch waiting on them.
    fn request(&self) -> oxide_ui::OpenRequest {
        oxide_ui::OpenRequest {
            files: self
                .paths
                .iter()
                .filter(|p| p.is_file())
                .map(|p| {
                    let at = self.positions.iter().find(|(q, _)| q == p).map(|(_, a)| *a);
                    (p.clone(), at)
                })
                .collect(),
            wait: self.wait_token,
            // An agent session to show is the window's command (D-1077).
            command: match &self.agent_session {
                Some(id) if self.command.is_empty() => vec!["agent-session".into(), id.clone()],
                _ => self.command.clone(),
            },
        }
    }
}

/// `path:line` or `path:line:column` split (1-based numbers).
fn split_position(a: &str) -> Option<(&str, u32, u32)> {
    let (rest, last) = a.rsplit_once(':')?;
    let last: u32 = last.parse().ok()?;
    match rest.rsplit_once(':') {
        Some((path, line)) if !path.is_empty() => match line.parse::<u32>() {
            Ok(line) => Some((path, line, last)),
            Err(_) => Some((rest, last, 1)),
        },
        _ if !rest.is_empty() => Some((rest, last, 1)),
        _ => None,
    }
}

/// `--wait` with no copy running: start one on its own, in a process group
/// of its own (a Ctrl-C here doesn't reach it), and once it listens, hand
/// it the files and wait. The exit code.
fn wait_on_new_copy(socket: &std::path::Path, start: &Start) -> i32 {
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("oxide --wait: can't find this program");
        return 1;
    };
    let mut alone = start.args();
    alone.retain(|a| a != oxide_ui::instance::WAIT);
    let mut command = std::process::Command::new(exe);
    command
        .args(&alone)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    if let Err(e) = command.spawn() {
        eprintln!("oxide --wait: can't start OxIDE: {e}");
        return 1;
    }
    let args = start.args();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < until {
        if oxide_ui::instance::forward(socket, &args) {
            return 0;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    eprintln!("oxide --wait: OxIDE didn't start");
    1
}

/// The folder a project opens as: a tool's project file (an
/// `.xcodeproj`) opens its folder (ADR 0016).
/// The folder a LightEdit window is for: its first file's (S23).
fn light_folder(command: &[String]) -> PathBuf {
    command
        .get(1)
        .map(PathBuf::from)
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

fn project_root(start: &std::path::Path) -> PathBuf {
    profile::opens_as(&profiles(), start).root
}

/// OxIDE as an app of windows (ADR 0022): a window per project and the
/// welcome screen, made when one asks; a project already open is brought
/// forward instead.
struct OxideApp {
    /// A headless run: windows made later don't touch remembered state.
    snapshot: bool,
    /// Each project window's folder.
    projects: std::collections::HashMap<oxide_ui::TopId, PathBuf>,
    welcome: Option<oxide_ui::TopId>,
    /// The last window closed was the welcome screen: nothing to show
    /// instead, so the app quits.
    last_was_welcome: bool,
    /// Where other launches hand over (not in snapshots or with
    /// `--new-instance`).
    socket: Option<PathBuf>,
    /// The rest of the projects to open again once the first shows.
    reopened: Vec<PathBuf>,
    /// The LightEdit window (S23): later `-e` files open there.
    light: Option<oxide_ui::TopId>,
}

impl oxide_ui::App for OxideApp {
    fn started(&mut self, open: oxide_ui::OpenSender) -> Vec<Vec<String>> {
        if let Some(s) = &self.socket {
            oxide_ui::instance::listen(s, move |args| open.open(args));
        }
        std::mem::take(&mut self.reopened)
            .into_iter()
            .map(|p| vec![p.to_string_lossy().into_owned()])
            .collect()
    }

    /// Quitting: the projects still open, to open again next time; other
    /// launches run on their own from now.
    fn quitting(&mut self) {
        if !self.snapshot {
            let mut open: Vec<(&oxide_ui::TopId, &PathBuf)> = self.projects.iter().collect();
            open.sort();
            let list: Vec<PathBuf> = open.into_iter().map(|(_, p)| p.clone()).collect();
            oxide_workbench::state::remember_open_projects(&list);
        }
        if let Some(s) = &self.socket {
            oxide_ui::instance::stop(s);
        }
    }

    fn open(&mut self, id: oxide_ui::TopId, args: &[String]) -> oxide_ui::Opened {
        // Another launch with nothing to open (the app opened again): the
        // newest window comes forward.
        if args.is_empty() {
            let newest = self.projects.keys().chain(self.welcome.iter()).max();
            if let Some(&w) = newest {
                return oxide_ui::Opened::Focus(w);
            }
        }
        let start = Start::parse(args.iter().cloned());
        // `oxide -e` (S23): the LightEdit window, made for the first file's
        // folder if there's none.
        if start.command.first().is_some_and(|c| c == "lightedit") {
            let request = start.request();
            if let Some(w) = self.light {
                return oxide_ui::Opened::Show(w, request);
            }
            let folder = light_folder(&start.command);
            self.light = Some(id);
            self.projects.insert(id, folder.clone());
            let (view, options) = project_window(&folder, request, None, false);
            return oxide_ui::Opened::New(view, options);
        }
        // `oxide diff` and `merge` (S21): in the newest project's window,
        // else one for the first file's folder.
        if !start.command.is_empty() {
            let request = start.request();
            if let Some(&w) = self.projects.keys().max() {
                return oxide_ui::Opened::Show(w, request);
            }
            let first = start
                .command
                .get(1)
                .map(PathBuf::from)
                .and_then(|p| p.parent().map(PathBuf::from))
                .unwrap_or_default();
            let root = project_root(&first);
            self.projects.insert(id, root);
            let (view, options) = project_window(&first, request, None, !self.snapshot);
            return oxide_ui::Opened::New(view, options);
        }
        if start.welcome || start.paths.is_empty() {
            // Nothing to wait on: the launch is let go.
            if let Some(token) = start.wait_token {
                oxide_ui::instance::release(token);
            }
            if let Some(w) = self.welcome {
                return oxide_ui::Opened::Focus(w);
            }
            self.welcome = Some(id);
            let (view, options) = welcome_window(None);
            return oxide_ui::Opened::New(view, options);
        }
        let first = start.paths[0].clone();
        let root = project_root(&first);
        let request = start.request();
        // Plugins applied (S21): read again, the window made anew (the
        // host closes the one it replaces).
        if start.reload {
            reload_plugins();
        } else if let Some((&open, _)) = self.projects.iter().find(|(_, r)| **r == root) {
            return oxide_ui::Opened::Show(open, request);
        }
        self.projects.insert(id, root);
        let (view, options) = project_window(&first, request, None, !self.snapshot);
        oxide_ui::Opened::New(view, options)
    }

    /// A project's window closing, or open as the app quits: where it is,
    /// to open there again. LightEdit's remembers nothing.
    fn framed(&mut self, id: oxide_ui::TopId, frame: oxide_ui::TopFrame) {
        if !self.snapshot
            && self.light != Some(id)
            && let Some(root) = self.projects.get(&id)
        {
            oxide_workbench::state::remember_window_frame(root, frame);
        }
    }

    fn closed(&mut self, id: oxide_ui::TopId) {
        self.projects.remove(&id);
        if self.light == Some(id) {
            self.light = None;
        }
        self.last_was_welcome = self.welcome == Some(id);
        if self.last_was_welcome {
            self.welcome = None;
        }
    }

    /// The last project closed: the welcome screen (Close Project, D-376);
    /// the welcome screen itself closed: quit.
    fn all_closed(
        &mut self,
        id: oxide_ui::TopId,
    ) -> Option<(Box<dyn oxide_ui::View>, HostOptions)> {
        if self.last_was_welcome {
            return None;
        }
        self.welcome = Some(id);
        Some(welcome_window(None))
    }
}

/// A project's window: its workbench, with every language and profile.
/// `persist`: it remembers its state (not in snapshots, unless pointed at a
/// state folder of their own).
fn project_window(
    start: &std::path::Path,
    request: oxide_ui::OpenRequest,
    snapshot: Option<PathBuf>,
    persist: bool,
) -> (Box<dyn oxide_ui::View>, HostOptions) {
    // LightEdit (S23): the file's folder as it is, no profile's tooling.
    let light = request.command.first().is_some_and(|c| c == "lightedit");
    // A tool's project file (an `.xcodeproj`) opens its folder (ADR 0016).
    let mut opened = profile::opens_as(&profiles(), start);
    if light {
        opened.root = start.to_path_buf();
        opened.settings.clear();
    }
    let root = opened.root.clone();
    // Every profile contributes; those the project chooses are active,
    // switched live in the title bar (D-345). Until the project's choice is
    // read: those that fit it.
    let profile_set = if light { Vec::new() } else { profiles() };
    let (parts, profile_windows, project_views) = profile::activate_each(&profile_set, &root);
    let auto = profile::chosen(&parts, "auto");
    let excluded: Vec<String> = excluded_folders()
        .chain(
            parts
                .iter()
                .filter(|p| auto.contains(&p.id))
                .flat_map(|p| p.contributions.excluded_dirs.iter().map(|d| d.to_string())),
        )
        .collect();
    // The languages' features, tuned and run by the profiles' tooling.
    let mut languages = language::contributions(&languages());
    let base_servers = languages.language_servers.clone();
    // Run configuration templates: the languages', then the platform's
    // (ADR 0010, D-174).
    let mut config_types = std::mem::take(&mut languages.config_types);
    config_types.push(oxide_workbench::run_configs::program_type());
    config_types.push(oxide_workbench::run_configs::compound_type());
    config_types.push(oxide_workbench::run_configs::pipeline_type());
    let config_types = std::rc::Rc::new(config_types);
    let run_markers = language::run_markers(
        std::mem::take(&mut languages.runnables),
        config_types.clone(),
    );
    let base_icons = languages.file_icons.clone();
    // The Project view's icons and views follow the active profiles.
    let view_owner: Vec<&'static str> = parts
        .iter()
        .flat_map(|p| p.views.iter().map(move |_| p.id))
        .collect();
    let shared: SharedViews = std::rc::Rc::new(std::cell::RefCell::new(ProjectViews {
        views: std::iter::once(("Project".to_string(), None, true))
            .chain(project_views.iter().map(|v| (v.title.clone(), None, false)))
            .collect(),
        ..Default::default()
    }));
    // What the profiles tell folders are (D-382).
    let folder_kinds: Vec<oxide_ui::tree::KindOf> = parts
        .iter()
        .filter(|p| auto.contains(&p.id))
        .flat_map(|p| p.contributions.folder_kinds.iter().copied())
        .collect();
    // The documentation's pages beside the platform's (D-431), and the
    // profiles' actions they may name.
    let doc_pages = docs::pages(&crate::languages(), &profiles(), &config_types);
    let doc_actions = docs::profile_actions(&parts, &profile_windows);
    let mut tool_windows = vec![project_tool_window(
        root.clone(),
        excluded.clone(),
        folder_kinds.clone(),
        shared.clone(),
        project_views,
    )];
    tool_windows.extend(profile_windows);
    let highlighters = languages.highlighters;
    let mut tree = WidgetTree::new();
    let mut wb = Workbench::build(
        &mut tree,
        root.clone(),
        tool_windows,
        Box::new(move |path| language::highlighter_for(&highlighters, path)),
    );
    // Project trust (D-750): a project not trusted opens in Safe Mode,
    // asked about when the window shows. Snapshots trust their project
    // unless `OXIDE_SNAPSHOT_TRUST` says `ask` (as a live window: the
    // store decides, and asks) or `safe` (Safe Mode, not asked).
    let trust = if snapshot.is_some() {
        std::env::var("OXIDE_SNAPSHOT_TRUST").unwrap_or_default()
    } else {
        "ask".to_string()
    };
    match trust.as_str() {
        "ask" if !oxide_workbench::trust::is_trusted(&root) => wb.enter_safe_mode(&mut tree, true),
        "safe" => wb.enter_safe_mode(&mut tree, false),
        _ => {}
    }
    // Languages' settings, and how they configure servers (ADR 0008);
    // the profiles' come with them below.
    let defs = std::mem::take(&mut languages.settings);
    let configs = std::mem::take(&mut languages.server_config);
    let base_configs = configs.clone();
    wb.add_settings(defs, configs);
    wb.set_language_servers(languages.language_servers);
    wb.set_project_templates(std::mem::take(&mut languages.project_templates));
    wb.set_new_file_types(languages.new_files.clone());
    wb.set_new_items(std::mem::take(&mut languages.new_items));
    wb.set_diagrams(std::mem::take(&mut languages.diagrams));
    // Plugins' inspections and actions (D-380).
    wb.set_extensions(oxide_plugins::extensions(&plugins()));
    // Settings ▸ Plugins (D-381).
    wb.set_plugin_manager(Box::new(oxide_plugins::manage::Manager {
        no_icons: std::env::args().any(|a| a == "--disable-plugins"),
        ..Default::default()
    }));
    wb.set_folder_kinds(folder_kinds);
    wb.set_excluded(excluded.clone());
    wb.set_run_markers(run_markers);
    wb.set_hierarchy(std::mem::take(&mut languages.hierarchy));
    wb.set_intentions(std::mem::take(&mut languages.intentions));
    wb.set_intention_catalogue(std::mem::take(&mut languages.intention_catalogue));
    wb.set_abbreviations(std::mem::take(&mut languages.abbreviations));
    wb.set_inspections(std::mem::take(&mut languages.inspections));
    wb.set_dictionary_words(std::mem::take(&mut languages.dictionary));
    wb.set_debugging(std::mem::take(&mut languages.debug_adapters));
    wb.set_run_config_types(config_types);
    wb.set_grammars(languages.grammars);
    wb.set_comments(std::mem::take(&mut languages.comments));
    wb.set_pairs(std::mem::take(&mut languages.pairs));
    wb.set_gutter_links(std::mem::take(&mut languages.gutter_links));
    wb.set_editor_toolbars(std::mem::take(&mut languages.editor_toolbars));
    wb.set_pastes(std::mem::take(&mut languages.pastes));
    wb.set_drops(std::mem::take(&mut languages.drops));
    wb.set_fragments(std::mem::take(&mut languages.fragments));
    wb.set_postfix(std::mem::take(&mut languages.postfix));
    wb.set_file_status(std::mem::take(&mut languages.file_status));
    wb.set_rename_files(std::mem::take(&mut languages.rename_files));
    wb.set_inlays(std::mem::take(&mut languages.inlays));
    wb.set_endpoints(
        std::mem::take(&mut languages.endpoints),
        std::mem::take(&mut languages.endpoint_actions),
    );
    wb.set_keys(std::mem::take(&mut languages.keys));
    wb.set_text_tables(std::mem::take(&mut languages.text_tables));
    wb.set_commands(std::mem::take(&mut languages.commands));
    wb.set_statements(std::mem::take(&mut languages.statements));
    wb.set_scheme_demos(std::mem::take(&mut languages.scheme_demos));
    wb.set_shell_commands(std::mem::take(&mut languages.shell_commands));
    wb.set_imports(std::mem::take(&mut languages.imports));
    wb.set_server_requests(std::mem::take(&mut languages.server_requests));
    wb.set_signatures(std::mem::take(&mut languages.signatures));
    wb.set_moves(std::mem::take(&mut languages.moves));
    wb.set_live_templates(std::mem::take(&mut languages.live_templates));
    wb.set_previews(std::mem::take(&mut languages.previews));
    wb.set_shader_previews(std::mem::take(&mut languages.shader_previews));
    wb.set_tables(std::mem::take(&mut languages.tables));
    wb.set_outlines(std::mem::take(&mut languages.outlines));
    wb.set_symbol_icons(languages.symbol_icons);
    wb.set_doc_pages(doc_pages, doc_actions);
    {
        let shared = shared.clone();
        let base_icons = base_icons.clone();
        let parts_icons: Vec<(&'static str, Vec<language::FileIcon>)> = parts
            .iter()
            .map(|p| (p.id, p.contributions.file_icons.clone()))
            .collect();
        wb.set_profiles(
            &mut tree,
            parts,
            oxide_workbench::profiles::Base {
                excluded: excluded_folders().collect(),
                icons: base_icons.clone(),
                servers: base_servers,
                configs: base_configs,
            },
            Box::new(move |tree, active| {
                let mut s = shared.borrow_mut();
                s.icons = parts_icons
                    .iter()
                    .filter(|(id, _)| active.contains(id))
                    .flat_map(|(_, i)| i.iter().cloned())
                    .chain(base_icons.iter().cloned())
                    .collect();
                for (j, owner) in view_owner.iter().enumerate() {
                    s.views[j + 1].2 = active.contains(owner);
                }
                s.sync(tree);
                // Icons changed: the Project view repaints.
                if let Some(Some(files)) = s.views.first().map(|v| v.1) {
                    let f = tree.frame(files);
                    tree.invalidate(f);
                }
            }),
        );
    }
    // Headless snapshots leave the remembered state alone, unless pointed
    // at a state folder of their own; their caches too (D-728).
    wb.persist = (persist && snapshot.is_none()) || std::env::var_os("OXIDE_STATE_DIR").is_some();
    if snapshot.is_some() && std::env::var_os("OXIDE_STATE_DIR").is_none() {
        oxide_workbench::state::use_ephemeral_cache();
    }
    // Requests name the app's version (D-767).
    oxide_net::set_version(env!("CARGO_PKG_VERSION"));
    // Previews fetch web images (D-768); headless snapshots only when
    // asked (`OXIDE_WEB_IMAGES=1`).
    oxide_workbench::web_images::set_enabled(
        snapshot.is_none() || std::env::var_os("OXIDE_WEB_IMAGES").is_some_and(|v| v == "1"),
    );
    // Coding agents (ADR 0014), after `persist`: their sessions are
    // remembered state.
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
    for (file, at) in &request.files {
        if let Err(e) = wb.open(&mut tree, file) {
            eprintln!("can't open {}: {e}", file.display());
        } else if let Some(at) = at {
            wb.handle().open_at(file.clone(), *at);
        }
    }
    if !request.command.is_empty() {
        // `oxide diff`, `merge`, `format`, `inspect` (S21): the window's.
        wb.open_request(oxide_ui::OpenRequest {
            command: request.command,
            wait: request.wait,
            ..Default::default()
        });
    } else if let Some(token) = request.wait {
        wb.wait_on(request.files.into_iter().map(|(p, _)| p).collect(), token);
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
    (
        Box::new(window),
        HostOptions {
            title,
            size: window_size(snapshot.is_some(), (1400.0, 900.0)),
            frame: persist
                .then(|| oxide_workbench::state::window_frame(&root))
                .flatten(),
            background: theme::SHELL.into(),
            snapshot,
            transparent_titlebar: true,
        },
    )
}

/// A window's size: `default`, or for a snapshot `OXIDE_SNAPSHOT_SIZE`
/// (`WxH` in logical px: the documentation's screenshots, D-1045).
fn window_size(snapshot: bool, default: (f64, f64)) -> (f64, f64) {
    let asked = snapshot
        .then(|| std::env::var("OXIDE_SNAPSHOT_SIZE").ok())
        .flatten()
        .and_then(|s| parse_size(&s));
    asked.unwrap_or(default)
}

/// `1200x760` → (1200, 760); sizes under 200 px aren't windows.
fn parse_size(s: &str) -> Option<(f64, f64)> {
    let (w, h) = s.trim().split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<f64>().ok()?, h.trim().parse::<f64>().ok()?);
    (w >= 200.0 && h >= 200.0).then_some((w, h))
}

/// The welcome screen (D-376): no project, the recent ones to choose from.
fn welcome_window(snapshot: Option<PathBuf>) -> (Box<dyn oxide_ui::View>, HostOptions) {
    let mut settings =
        oxide_workbench::settings::Settings::new(oxide_workbench::settings::platform());
    if let Some(dir) = oxide_workbench::state::data_dir() {
        settings.load(&dir.join("settings.toml"));
    }
    oxide_workbench::themes::reload();
    theme::set_current(oxide_workbench::themes::find(
        &settings.text("appearance.theme"),
    ));
    let templates = language::contributions(&languages()).project_templates;
    let mut tree = WidgetTree::new();
    let welcome = oxide_workbench::welcome::Welcome::build(
        &mut tree,
        &format!("Version {}", env!("CARGO_PKG_VERSION")),
        templates,
    );
    let title = "Welcome to OxIDE".to_string();
    let mut window = KitWindow::new(title.clone(), tree, welcome);
    window
        .delegate
        .install(&mut window.registry, &mut window.menu_bar);
    (
        Box::new(window),
        HostOptions {
            title,
            size: (820.0, 560.0),
            frame: None,
            background: theme::BG.into(),
            snapshot,
            transparent_titlebar: true,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `OXIDE_SNAPSHOT_SIZE` (D-1045).
    #[test]
    fn snapshot_sizes() {
        assert_eq!(parse_size("1200x760"), Some((1200.0, 760.0)));
        assert_eq!(parse_size(" 900 X 600 "), Some((900.0, 600.0)));
        for bad in ["", "1200", "x", "100x100", "wide x tall"] {
            assert_eq!(parse_size(bad), None, "{bad}");
        }
        assert_eq!(window_size(false, (1400.0, 900.0)), (1400.0, 900.0));
    }

    /// `--line`, `--column` and `file:N:M` put a file's caret (stored
    /// 0-based); `--wait` and its token survive the trip to another copy.
    #[test]
    fn command_lines_with_positions_and_waits() {
        let dir = std::env::temp_dir().join(format!("oxide-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("a.rs"), dir.join("b.rs"), dir.join("c.rs"));
        for f in [&a, &b, &c] {
            std::fs::write(f, "x").unwrap();
        }
        let s = |p: &PathBuf| p.to_string_lossy().into_owned();
        let start = Start::parse([
            "--line".into(),
            "42".into(),
            "--column".into(),
            "3".into(),
            s(&a),
            format!("{}:7", s(&b)),
            format!("{}:9:2", s(&c)),
            "--wait".into(),
        ]);
        let canon = |p: &PathBuf| std::fs::canonicalize(p).unwrap();
        assert_eq!(start.paths, [canon(&a), canon(&b), canon(&c)]);
        assert_eq!(
            start.positions,
            [
                (canon(&a), (41, 2)),
                (canon(&b), (6, 0)),
                (canon(&c), (8, 1))
            ]
        );
        assert!(start.wait);
        // Handed over: the same files and positions.
        let again = Start::parse(start.args());
        assert_eq!(again, start);
        // `--line` applies to the next file only.
        let start = Start::parse(["--line".into(), "5".into(), s(&a), s(&b)]);
        assert_eq!(start.positions, [(canon(&a), (4, 0))]);
        assert_eq!(start.request().files[1], (canon(&b), None));
        // The running copy's token.
        let start = Start::parse([s(&a), "--wait-token=7".into()]);
        assert_eq!(start.request().wait, Some(7));
        // Not positions: names with colons that are files, and bare names.
        assert_eq!(split_position("a:b"), None);
        assert_eq!(split_position(":3"), None);
        assert_eq!(split_position("x:3"), Some(("x", 3, 1)));
        assert_eq!(split_position("x:y:3"), Some(("x:y", 3, 1)));
        // `diff` and `merge` (S21): their files whole, a merge waiting;
        // handed over the same.
        let d = Start::parse(["diff".into(), s(&a), s(&b)]);
        assert_eq!(
            d.command,
            ["diff".to_string(), s(&canon(&a)), s(&canon(&b))]
        );
        assert!(!d.wait && d.paths.is_empty());
        let m = Start::parse(["merge".into(), s(&a), s(&b), s(&c), s(&dir.join("out.rs"))]);
        assert!(m.wait);
        assert_eq!(m.command.len(), 5);
        assert_eq!(
            m.command[4],
            s(&dir.join("out.rs")),
            "not there yet: whole anyway"
        );
        assert_eq!(Start::parse(m.args()), m);
        assert_eq!(m.request().command, m.command);
        // `-e` (S23): LightEdit's command, handed over as typed.
        let e = Start::parse(["-e".into(), s(&a), "--wait".into()]);
        assert_eq!(e.command, ["lightedit".to_string(), s(&canon(&a))]);
        assert!(e.wait);
        assert_eq!(e.args()[0], "-e");
        assert_eq!(Start::parse(e.args()), e);
        assert_eq!(light_folder(&e.command), canon(&a).parent().unwrap());
        // An agent session to show in the project (D-1077): a project's
        // launch (not a command's), the session the window's command;
        // handed over the same.
        let g = Start::parse([s(&dir), "--agent-session".into(), "abc".into()]);
        assert_eq!(g.paths, [canon(&dir)]);
        assert!(g.command.is_empty(), "routed as a project");
        assert_eq!(g.request().command, ["agent-session", "abc"]);
        assert_eq!(Start::parse(g.args()), g);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Every language a language requires is one OxIDE has (ADR 0021),
    /// and none requires itself.
    #[test]
    fn required_languages_exist() {
        let langs = builtin_languages();
        let ids: Vec<&str> = langs.iter().map(|l| l.id()).collect();
        for l in &langs {
            for r in l.requires() {
                assert!(
                    ids.contains(r),
                    "{} requires {r}, which isn't a language",
                    l.id()
                );
                assert_ne!(*r, l.id(), "{} requires itself", l.id());
            }
        }
        let kotlin = langs.iter().find(|l| l.id() == "kotlin").unwrap();
        assert_eq!(kotlin.requires(), ["java"]);
    }

    /// Every component (D-570) has its own id; a server gives a program
    /// one of the languages' servers runs; what one requires is another
    /// component (D-575), never itself; a downloadable one has a build
    /// for both kinds of Mac.
    #[test]
    fn components_fit_their_servers() {
        use oxide_workbench::components::{Kind, Source};
        let c = oxide_workbench::language::contributions(&builtin_languages());
        let servers: Vec<&str> = c
            .language_servers
            .iter()
            .map(|s| s.command.as_str())
            .collect();
        let mut ids = std::collections::HashSet::new();
        assert!(c.components.len() >= 9, "{}", c.components.len());
        for comp in &c.components {
            assert!(ids.insert(comp.id), "{} twice", comp.id);
            if comp.kind == Kind::Server {
                assert!(
                    servers.contains(&comp.command),
                    "{}: no server runs it",
                    comp.id
                );
            }
            for r in &comp.requires {
                assert_ne!(*r, comp.id, "{} requires itself", comp.id);
                assert!(
                    c.components.iter().any(|o| o.id == *r),
                    "{} requires {r}, which isn't a component",
                    comp.id
                );
            }
            if let Source::GitHub { assets, .. } = &comp.source {
                for arch in ["aarch64", "x86_64"] {
                    assert!(
                        assets.iter().any(|a| a.os == "macos" && a.arch == arch),
                        "{}: no macOS {arch} build",
                        comp.id
                    );
                }
            }
        }
    }

    /// Against the real sources (the network; run by hand with
    /// `--ignored`): every downloadable component's latest release
    /// installed into a temporary folder and asked for its version.
    #[test]
    #[ignore]
    fn components_install_from_their_sources() {
        use oxide_workbench::components;
        let c = oxide_workbench::language::contributions(&builtin_languages());
        let root = std::env::temp_dir().join(format!("oxide-components-{}", std::process::id()));
        let mut failed = Vec::new();
        for comp in c.components.iter().filter(|c| c.downloads()) {
            let result = components::latest(comp)
                .and_then(|r| components::install(comp, &r, &root, &|_| {}));
            match result {
                Ok(i) => {
                    let out = std::process::Command::new(&i.program)
                        .arg("--version")
                        .output();
                    let first = out
                        .map(|o| {
                            let t = format!(
                                "{}{}",
                                String::from_utf8_lossy(&o.stdout),
                                String::from_utf8_lossy(&o.stderr)
                            );
                            t.lines().next().unwrap_or("").to_string()
                        })
                        .unwrap_or_else(|e| format!("can't run: {e}"));
                    eprintln!("{}: {} → {first}", comp.id, i.version);
                }
                Err(e) => failed.push(format!("{}: {e}", comp.id)),
            }
        }
        let _ = std::fs::remove_dir_all(&root);
        assert!(failed.is_empty(), "{failed:#?}");
    }

    /// The languages bring the tooling that were profiles (ADR 0021): the
    /// eight, Gradle before Maven.
    /// Against the real sources (the network; run by hand with
    /// `--ignored`, D-575): parts of the Go, reStructuredText and Ruby
    /// bundles installed as Settings ▸ Components does, into a data folder
    /// in `OXIDE_TEST_ROOT` (the package managers' caches there too), each
    /// then asked for its version.
    #[test]
    #[ignore]
    fn bundles_install_from_their_sources() {
        use oxide_workbench::components::{self, Job};
        let root = std::path::PathBuf::from(
            std::env::var("OXIDE_TEST_ROOT").expect("OXIDE_TEST_ROOT: a throwaway folder"),
        );
        // SAFETY: this test runs alone (by hand), before any thread.
        unsafe {
            std::env::set_var("OXIDE_STATE_DIR", root.join("data"));
            std::env::set_var("GOPATH", root.join("gopath"));
            std::env::set_var("GOMODCACHE", root.join("gomodcache"));
            std::env::set_var("GOCACHE", root.join("gocache"));
            std::env::set_var("UV_CACHE_DIR", root.join("uv-cache"));
            std::env::set_var("UV_TOOL_DIR", root.join("uv-tools"));
            std::env::set_var("UV_PYTHON_INSTALL_DIR", root.join("uv-python"));
            std::env::set_var("GEM_HOME", root.join("gems"));
        }
        let c = oxide_workbench::language::contributions(&builtin_languages());
        let all = c.components.clone();
        let mut jobs = components::Jobs::default();
        let mut failed = Vec::new();
        for (id, version_args) in [
            ("go", &["version"][..]),
            ("gopls", &["version"][..]),
            ("dlv", &["version"][..]),
            ("uv", &["--version"][..]),
            ("esbonio", &["--version"][..]),
            ("ruby-lsp", &["--version"][..]),
        ] {
            let comp = all.iter().find(|c| c.id == id).expect(id).clone();
            let started = std::time::Instant::now();
            // Explicitly, so it installs even where another copy is found.
            jobs.start(&comp, &all, || {});
            let job = loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
                match jobs.job(id) {
                    Some(j @ (Job::Done(_) | Job::Failed(_))) => break j,
                    _ if started.elapsed().as_secs() > 900 => {
                        break Job::Failed("timed out".into());
                    }
                    _ => {}
                }
            };
            let secs = started.elapsed().as_secs();
            match job {
                Job::Done(v) => {
                    let program = components::installed(id)
                        .map(|i| i.program)
                        .expect("recorded as OxIDE's");
                    let out = std::process::Command::new(&program)
                        .args(version_args)
                        .output()
                        .map(|o| {
                            format!(
                                "{}{}",
                                String::from_utf8_lossy(&o.stdout),
                                String::from_utf8_lossy(&o.stderr)
                            )
                        })
                        .unwrap_or_else(|e| format!("can't run: {e}"));
                    let first = out.lines().next().unwrap_or("").to_string();
                    eprintln!(
                        "{id}: installed {v:?} in {secs} s at {} → {first}",
                        program.display()
                    );
                }
                Job::Failed(e) => {
                    eprintln!("{id}: FAILED in {secs} s: {e}");
                    failed.push(format!("{id}: {e}"));
                }
                _ => unreachable!(),
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }

    #[test]
    fn languages_bring_their_tooling() {
        let ids: Vec<&str> = profiles().iter().map(|p| p.id()).collect();
        for id in [
            "rust",
            "swift",
            "typescript",
            "go",
            "python",
            "dotnet",
            "gradle",
            "maven",
        ] {
            assert!(ids.contains(&id), "{id}: {ids:?}");
        }
        let g = ids.iter().position(|i| *i == "gradle").unwrap();
        let m = ids.iter().position(|i| *i == "maven").unwrap();
        assert!(g < m);
    }
}
