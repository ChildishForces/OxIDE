//! External Tools in the workbench (D-818 to D-821): loading and saving
//! them (app-level), their actions, menu items and context menu rows,
//! running one where it's asked from (its macros' context, `$Prompt$` and
//! the like asked first), its output in the Run window, and the files
//! synchronized after it.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
use oxide_ui::kit::{Action, ActionRegistry, MenuBar, MenuItem, WidgetId, WidgetTree};

use crate::external_tools::{self, Context, Tool};
use crate::history_dialogs::TextDialog;
use crate::{Workbench, run, safe_mode};

/// A tool whose `$Prompt$`, `$Password$` or `$FilePrompt$` are being
/// asked, before it runs.
pub(crate) struct ToolAsk {
    tool: Tool,
    cx: Context,
    left: Vec<&'static str>,
    dialog: Option<(TextDialog, &'static str)>,
    /// The file panel's answer (`Some(None)`: cancelled).
    file: Rc<RefCell<Option<Option<PathBuf>>>>,
    waiting_file: bool,
}

/// A tool running: its name (its Run tab's), and whether files are
/// synchronized when it ends; a tool without a console, its program.
pub(crate) struct ToolRunning {
    name: String,
    synchronize: bool,
    program: Option<crate::console::Program>,
}

/// The workbench's External Tools.
#[derive(Default)]
pub(crate) struct ExternalTools {
    pub tools: Vec<Tool>,
    /// Where they're kept (`None`: not kept, in tests and snapshots
    /// without a state folder).
    pub dir: Option<PathBuf>,
    /// The folder's files and their changes, to load them again when
    /// another window saved them (or deleted a group's file, D-846).
    stamp: Option<Stamp>,
    /// Bumped when they change; the window's actions and menu follow.
    version: u64,
    installed: Option<u64>,
    /// The Tools menu's length before the tools' items.
    menu_base: Option<usize>,
    /// Settings ▸ Tools ▸ External Tools: its working copy and page.
    pub working: Option<Rc<RefCell<Vec<Tool>>>>,
    pub page: Option<crate::external_tools_page::ToolsPage>,
    pub ask: Option<ToolAsk>,
    pub running: Vec<ToolRunning>,
}

/// A folder's files by name, each with its last change.
type Stamp = Vec<(std::ffi::OsString, Option<std::time::SystemTime>)>;

/// The files in `dir` and when each last changed (D-846): a file gone
/// changes it too, which the newest change alone missed.
fn stamp(dir: &Path) -> Option<Stamp> {
    let mut out: Stamp = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| {
            (
                e.file_name(),
                e.metadata().ok().and_then(|m| m.modified().ok()),
            )
        })
        .collect();
    out.sort();
    Some(out)
}

impl Workbench {
    // ── Kept ────────────────────────────────────────────────────────────

    /// Load the tools from the data folder (`dir`; D-818).
    pub(crate) fn load_external_tools(&mut self, dir: Option<PathBuf>) {
        self.ext_tools.dir = dir;
        let Some(dir) = self.ext_tools.dir.clone() else {
            return;
        };
        let (tools, bad) = external_tools::load(&dir);
        if !bad.is_empty() {
            self.notice = Some(format!("Can't read external tools: {}", bad.join("; ")));
        }
        self.ext_tools.stamp = stamp(&dir);
        self.set_external_tools(tools);
    }

    /// Another window may have saved them: loaded again if the folder
    /// changed (on coming to the front).
    pub(crate) fn reload_external_tools(&mut self) {
        let Some(dir) = self.ext_tools.dir.clone() else {
            return;
        };
        if stamp(&dir) != self.ext_tools.stamp && self.ext_tools.working.is_none() {
            self.load_external_tools(Some(dir));
        }
    }

    pub(crate) fn set_external_tools(&mut self, tools: Vec<Tool>) {
        if tools != self.ext_tools.tools {
            self.ext_tools.tools = tools;
            self.ext_tools.version += 1;
        }
    }

    /// The tool an action runs (enabled ones only).
    pub(crate) fn external_tool(&self, action: &Action) -> Option<&Tool> {
        if !action.as_str().starts_with("Tool_") {
            return None;
        }
        self.ext_tools
            .tools
            .iter()
            .find(|t| t.enabled && t.action() == *action)
    }

    // ── Actions and menus ───────────────────────────────────────────────

    /// The tools' actions and their place in Tools (D-818), when they
    /// changed: each enabled tool an action (Find Action, the Keymap), in
    /// Tools under its group's submenu.
    pub(crate) fn install_tool_actions(
        &mut self,
        registry: &mut ActionRegistry,
        menu: &mut Option<MenuBar>,
    ) -> bool {
        if self.ext_tools.installed == Some(self.ext_tools.version) {
            return false;
        }
        self.ext_tools.installed = Some(self.ext_tools.version);
        registry
            .entries
            .retain(|e| !e.action.as_str().starts_with("Tool_"));
        let tools: Vec<Tool> = self
            .ext_tools
            .tools
            .iter()
            .filter(|t| t.enabled)
            .cloned()
            .collect();
        for t in &tools {
            registry.register_owned(t.action(), t.title());
        }
        if let Some(bar) = menu
            && let Some(m) = bar.menus.iter_mut().find(|m| m.title == "Tools")
        {
            let base = *self.ext_tools.menu_base.get_or_insert(m.items.len());
            m.items.truncate(base);
            let shown: Vec<&Tool> = tools.iter().filter(|t| t.in_main_menu).collect();
            if !shown.is_empty() {
                m.items.push(MenuItem::Separator);
            }
            for (group, members) in by_group(&shown) {
                let items: Vec<MenuItem> = members
                    .iter()
                    .map(|t| MenuItem::Action(t.action()))
                    .collect();
                if group.is_empty() {
                    m.items.extend(items);
                } else {
                    m.items
                        .push(MenuItem::Submenu(oxide_ui::kit::Menu::new(&group, items)));
                }
            }
        }
        // The Keymap page lists them, and keys set for them apply.
        if let Some(d) = &mut self.keymap_data {
            let mut actions: Vec<(Action, String)> = registry
                .entries
                .iter()
                .map(|e| (e.action.clone(), e.title.to_string()))
                .collect();
            actions.sort_by_key(|a| a.1.to_lowercase());
            actions.dedup_by(|a, b| a.0 == b.0);
            d.actions = actions;
        }
        self.keymap_applied = None;
        true
    }

    /// The tools for a context menu (the editor's or the Project view's),
    /// a submenu a group: each row's tool action, through `push`.
    pub(crate) fn tool_menu_rows(
        &self,
        editor: bool,
        mut push: impl FnMut(Action) -> usize,
    ) -> Vec<MenuEntry> {
        let shown: Vec<&Tool> = self
            .ext_tools
            .tools
            .iter()
            .filter(|t| t.enabled && if editor { t.in_editor } else { t.in_project })
            .collect();
        let mut out: Vec<MenuEntry> = Vec::new();
        for (group, members) in by_group(&shown) {
            let rows: Vec<MenuEntry> = members
                .iter()
                .map(|t| MenuRow::new(t.title(), push(t.action())).into())
                .collect();
            if group.is_empty() {
                out.extend(rows);
            } else {
                out.push(MenuRow::submenu(&group, rows).into());
            }
        }
        out
    }

    // ── Running ─────────────────────────────────────────────────────────

    /// Where a tool runs from: `file` (the Project view's row), else the
    /// Project view's selection while it has the focus, else the editor's
    /// file, caret and selection.
    pub(crate) fn tool_context(&self, tree: &mut WidgetTree, file: Option<PathBuf>) -> Context {
        let mut cx = Context {
            project: self.root_dir.clone(),
            ..Default::default()
        };
        let file = file.or_else(|| {
            self.project_tree_selection(tree)
                .map(|(p, _)| p)
                .filter(|p| *p != self.root_dir)
        });
        if let Some(f) = file {
            cx.file = Some(f);
            return cx;
        }
        let Some(d) = self.editors.active() else {
            return cx;
        };
        let (path, editor) = (d.path.clone(), d.editor);
        cx.file = Some(path);
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            let b = &e.buffer;
            cx.encoding = Some(b.format().encoding_label().to_string());
            // Columns as IntelliJ's logical ones: tabs to the editor's tab
            // stops (D-849), 1-based.
            let tab = b.format().indent.width;
            let at = |i: usize| {
                let (l, c) = b.char_to_line_col(i);
                (l + 1, logical_column(&b.line(l), c, tab) + 1)
            };
            cx.caret = Some(at(b.caret()));
            let r = b.selected_range();
            if !r.is_empty() {
                cx.selection = Some((b.selected_text(), at(r.start), at(r.end)));
            }
        }
        cx
    }

    /// Run `tool` from where it was asked (`file`: a Project view row):
    /// its asking macros first, then the tool.
    pub(crate) fn start_external_tool(
        &mut self,
        tree: &mut WidgetTree,
        tool: Tool,
        file: Option<PathBuf>,
    ) {
        let mut cx = self.tool_context(tree, file);
        let texts = [
            tool.program.as_str(),
            tool.arguments.as_str(),
            tool.working_dir.as_str(),
        ];
        // The clipboard is read only when a macro asks for it.
        if texts.iter().any(|t| t.contains("$ClipboardContent$")) {
            cx.clipboard = oxide_ui::clipboard::get();
        }
        // Held in Safe Mode before anything is asked (D-840): its
        // password is asked once it may run, never kept while it waits.
        if self.safe.on {
            self.unless_safe(safe_mode::Held::External(Box::new((tool, cx))));
            return;
        }
        self.ask_and_run_tool(tree, tool, cx);
    }

    /// Ask what `tool`'s macros ask that `cx` hasn't an answer for
    /// (`$Prompt$`, `$Password$`, `$FilePrompt$`), then run it: from
    /// [`start_external_tool`](Self::start_external_tool), a held tool
    /// let go, and Rerun of a tool with a password (D-840).
    pub(crate) fn ask_and_run_tool(&mut self, tree: &mut WidgetTree, tool: Tool, cx: Context) {
        let texts = [
            tool.program.as_str(),
            tool.arguments.as_str(),
            tool.working_dir.as_str(),
        ];
        let left: Vec<&'static str> = external_tools::prompts_in(&texts)
            .into_iter()
            .filter(|p| match *p {
                "Prompt" => cx.prompt.is_none(),
                "Password" => cx.password.is_none(),
                _ => cx.file_prompt.is_none(),
            })
            .collect();
        if left.is_empty() {
            self.run_external_tool(tree, tool, cx);
            return;
        }
        self.ext_tools.ask = Some(ToolAsk {
            tool,
            cx,
            left: left.into_iter().rev().collect(),
            dialog: None,
            file: Rc::default(),
            waiting_file: false,
        });
        self.run_tool_asks(tree);
    }

    /// Each frame: the asking macros' dialogs, one after another; the
    /// tool runs once all are answered (any cancelled: it doesn't).
    pub(crate) fn run_tool_asks(&mut self, tree: &mut WidgetTree) {
        let Some(ask) = &mut self.ext_tools.ask else {
            return;
        };
        if let Some((d, which)) = &mut ask.dialog {
            let which = *which;
            let Some(answer) = d.sync(tree) else { return };
            ask.dialog = None;
            match answer {
                Some((text, _)) if which == "Password" => ask.cx.password = Some(text),
                Some((text, _)) => ask.cx.prompt = Some(text),
                None => {
                    self.ext_tools.ask = None;
                    return;
                }
            }
        }
        if ask.waiting_file {
            let Some(answer) = ask.file.borrow_mut().take() else {
                return;
            };
            ask.waiting_file = false;
            match answer {
                Some(p) => ask.cx.file_prompt = Some(p.display().to_string()),
                None => {
                    self.ext_tools.ask = None;
                    return;
                }
            }
        }
        match ask.left.pop() {
            Some("Password") => {
                let d = TextDialog::show_secure(tree, "Password", "Enter password:");
                ask.dialog = Some((d, "Password"));
            }
            Some("FilePrompt") => {
                ask.waiting_file = true;
                let cell = ask.file.clone();
                match tree.native_window() {
                    Some(w) => oxide_ui::choose_files(w, "Choose", &[], move |files| {
                        *cell.borrow_mut() = Some(files.into_iter().next());
                    }),
                    // No panel (tests, snapshots): nothing chosen.
                    None => *cell.borrow_mut() = Some(None),
                }
            }
            Some(_) => {
                let d = TextDialog::show(tree, "Input", "Enter parameters:", "", None, "OK");
                ask.dialog = Some((d, "Prompt"));
            }
            None => {
                let ToolAsk { tool, cx, .. } = self.ext_tools.ask.take().expect("asking");
                self.run_external_tool(tree, tool, cx);
            }
        }
    }

    /// Run `tool` in `cx` (D-818): held in Safe Mode until the project is
    /// trusted (D-820); files saved first (IntelliJ's); its output in the
    /// Run window (a tab named for it) unless it has no console.
    pub(crate) fn run_external_tool(&mut self, tree: &mut WidgetTree, tool: Tool, cx: Context) {
        if self.safe.on {
            // Its password isn't kept while it waits: asked again.
            let cx = Context {
                password: None,
                ..cx
            };
            self.unless_safe(safe_mode::Held::External(Box::new((tool, cx))));
            return;
        }
        self.save_all(tree);
        let (program, args, cwd) = external_tools::command(&tool, &cx);
        if program.is_empty() {
            self.notice = Some(format!("'{}' has no program to run", tool.name));
            return;
        }
        let config = crate::profile::RunConfig {
            name: tool.name.clone(),
            program,
            args,
            cwd,
            env: self.project_env(),
            terminal: false,
            input: None,
            task: None,
        };
        // A password (D-840): masked in what's shown and kept, asked again
        // on Rerun.
        let secret = cx.password.clone().filter(|p| !p.is_empty());
        let again = secret.as_ref().map(|_| {
            Box::new((
                tool.clone(),
                Context {
                    password: None,
                    ..cx.clone()
                },
            ))
        });
        let program = if tool.use_console {
            let filters = tool
                .filters
                .iter()
                .filter_map(|f| external_tools::OutputFilter::compile(&f.regexp))
                .collect();
            self.run.start_tool(
                config,
                run::StartOptions {
                    activate: true,
                    focus: false,
                    parallel: false,
                },
                run::ToolRun {
                    filters,
                    on_out: tool.show_on_stdout,
                    on_err: tool.show_on_stderr,
                    again,
                },
                secret.as_deref(),
            );
            None
        } else {
            // No console: it runs unseen; a failure to start, or an exit
            // code other than 0, is told.
            let Some(w) = self.waker.clone() else {
                return;
            };
            let wake = std::sync::Arc::new(move || w.wake());
            match crate::console::Program::spawn(&config, wake) {
                Ok(p) => Some(p),
                Err(e) => {
                    let shown = run::masked(&config, secret.as_deref().unwrap_or(""));
                    self.notice = Some(format!("Can't run {}: {e}", shown.program));
                    return;
                }
            }
        };
        self.ext_tools
            .running
            .retain(|r| r.name != tool.name || r.program.is_some());
        self.ext_tools.running.push(ToolRunning {
            name: tool.name.clone(),
            synchronize: tool.synchronize,
            program,
        });
    }

    /// Each frame: tools that ended. "Synchronize files after execution":
    /// open files changed on disk are loaded again (unsaved ones ask, as
    /// any change from outside does) and the project read again.
    pub(crate) fn poll_tool_runs(&mut self, tree: &mut WidgetTree) {
        // Rerun of a tool with a password: asked again (D-840).
        for (tool, cx) in std::mem::take(&mut self.run.tool_reruns) {
            if self.ext_tools.ask.is_none() {
                self.ask_and_run_tool(tree, tool, cx);
            }
        }
        if self.ext_tools.running.is_empty() {
            return;
        }
        let mut ended = Vec::new();
        let mut i = 0;
        while i < self.ext_tools.running.len() {
            let r = &mut self.ext_tools.running[i];
            let code = match &mut r.program {
                Some(p) => p.poll().into_iter().find_map(|c| match c {
                    crate::console::Chunk::Exit(code) => Some(code),
                    _ => None,
                }),
                // Its own run, not a configuration's of the same name
                // (D-841).
                None => (!self.run.tool_pending(&r.name))
                    .then(|| self.run.tool_exit_code(&r.name))
                    .flatten(),
            };
            match code {
                Some(code) => {
                    let r = self.ext_tools.running.remove(i);
                    ended.push((r, code));
                }
                None => i += 1,
            }
        }
        let mut sync = false;
        for (r, code) in ended {
            sync |= r.synchronize;
            if r.program.is_some()
                && let Some(c) = code.filter(|c| *c != 0)
            {
                self.notice = Some(format!("External tool '{}' exited with code {c}", r.name));
            }
        }
        if sync {
            let paths: Vec<PathBuf> = self.all_docs().into_iter().map(|(_, p)| p).collect();
            self.reload_changed(tree, &paths);
            self.history_watch(&paths);
            self.rescan_project(tree);
        }
    }

    // ── Settings ▸ Tools ▸ External Tools ───────────────────────────────

    pub(crate) fn show_tools_page(&mut self, tree: &mut WidgetTree, parent: WidgetId) {
        let changed = self.ext_tools.working.is_some();
        let working = self
            .ext_tools
            .working
            .get_or_insert_with(|| Rc::new(RefCell::new(self.ext_tools.tools.clone())))
            .clone();
        let cx = self.tool_context(tree, None);
        let changed = changed && *working.borrow() != self.ext_tools.tools;
        if let Some(t) = self.settings_dialog.tree(tree) {
            self.ext_tools.page = Some(crate::external_tools_page::ToolsPage::build(
                t, parent, working, cx, changed,
            ));
        }
    }

    pub(crate) fn sync_tools_page(&mut self, tree: &mut WidgetTree) {
        if let (Some(p), Some(t)) = (&mut self.ext_tools.page, self.settings_dialog.tree(tree)) {
            p.sync(t);
        }
        self.settings_dialog.other_pending = self
            .ext_tools
            .working
            .as_ref()
            .is_some_and(|w| *w.borrow() != self.ext_tools.tools);
    }

    /// The Settings window applied (`keep`) or cancelled: the working copy
    /// saved and the tools' actions made again, or dropped.
    pub(crate) fn tools_page_closed(&mut self, keep: bool, still_open: bool) {
        let working = self.ext_tools.working.as_ref().map(|w| w.borrow().clone());
        if keep && let Some(w) = working.filter(|w| *w != self.ext_tools.tools) {
            if let Some(dir) = &self.ext_tools.dir {
                match external_tools::save(dir, &w) {
                    Ok(()) => self.ext_tools.stamp = stamp(dir),
                    Err(e) => self.notice = Some(format!("Can't save the external tools: {e}")),
                }
            }
            self.set_external_tools(w);
        }
        if !still_open {
            self.ext_tools.page = None;
            self.ext_tools.working = None;
            self.settings_dialog.other_pending = false;
        }
    }
}

/// The logical column of char column `col` in `line` (0-based), as
/// IntelliJ's: a tab goes to the next multiple of `tab` (D-849).
fn logical_column(line: &str, col: usize, tab: usize) -> usize {
    let tab = tab.max(1);
    line.chars().take(col).fold(0, |at, c| {
        if c == '\t' {
            (at / tab + 1) * tab
        } else {
            at + 1
        }
    })
}

/// `tools` by group: none first, then by name; each group's in order.
fn by_group<'a>(tools: &[&'a Tool]) -> Vec<(String, Vec<&'a Tool>)> {
    let mut groups: Vec<String> = Vec::new();
    for t in tools {
        if !groups.contains(&t.group) {
            groups.push(t.group.clone());
        }
    }
    groups.sort();
    groups
        .into_iter()
        .map(|g| {
            let members = tools.iter().filter(|t| t.group == g).copied().collect();
            (g, members)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::external_tools::DEFAULT_GROUP;
    use crate::external_tools_page::{Field, Req};
    use crate::settings_dialog::{EXTERNAL_TOOLS_PAGE, Outcome};

    fn bench(name: &str) -> (WidgetTree, Workbench, PathBuf) {
        let dir = std::env::temp_dir().join(format!("oxide-tools-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), "one\ntwo words\n").unwrap();
        let mut tree = WidgetTree::new();
        let wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        (tree, wb, dir)
    }

    fn echo(args: &str) -> Tool {
        Tool {
            name: "Echo".into(),
            program: "echo".into(),
            arguments: args.into(),
            ..Default::default()
        }
    }

    /// A tool is an action (Find Action, the Keymap) and a menu item in
    /// Tools under its group; disabled, it's neither. Run from the
    /// editor, its macros are the editor's file, caret and selection, and
    /// it runs in the Run window with its name.
    #[test]
    fn a_tool_is_an_action_and_runs_with_the_editors_context() {
        oxide_ui::clipboard::stand_in_for_tests();
        let (mut tree, mut wb, dir) = bench("action");
        let a = dir.join("src/a.txt");
        wb.open(&mut tree, &a).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            e.select_range(4..7);
        }
        let mut other = echo("x");
        other.name = "Loose".into();
        other.group = String::new();
        let mut off = echo("y");
        off.name = "Off".into();
        off.enabled = false;
        wb.set_external_tools(vec![
            echo("\"$FilePath$\" $LineNumber$:$ColumnNumber$ [$SelectedText$] $FileRelativePath$"),
            other,
            off,
        ]);
        let mut registry = ActionRegistry::default();
        let mut menu = Some(MenuBar::standard("OxIDE"));
        if let Some(bar) = &mut menu {
            bar.menus
                .push(oxide_ui::kit::Menu::new("Tools", vec![MenuItem::Separator]));
        }
        assert!(wb.install_tool_actions(&mut registry, &mut menu));
        assert!(!wb.install_tool_actions(&mut registry, &mut menu), "once");
        let action = Action("Tool_External Tools_Echo".into());
        assert_eq!(registry.title(&action), Some("Echo"));
        assert!(
            registry
                .title(&Action("Tool_External Tools_Off".into()))
                .is_none()
        );
        let tools = menu
            .as_ref()
            .unwrap()
            .menus
            .iter()
            .find(|m| m.title == "Tools")
            .unwrap();
        let shape: Vec<String> = tools
            .items
            .iter()
            .map(|i| match i {
                MenuItem::Action(a) => a.as_str().to_string(),
                MenuItem::Submenu(m) => format!("{} ▸ {}", m.title, m.items.len()),
                _ => "-".into(),
            })
            .collect();
        assert_eq!(shape, ["-", "-", "Tool__Loose", "External Tools ▸ 1"]);
        assert!(oxide_ui::kit::WindowDelegate::validate_action(&wb, &action));
        // Run: from the editor.
        wb.perform_action_without_cx(&mut tree, &action);
        let c = wb.run.last.clone().expect("started");
        assert_eq!(c.name, "Echo");
        assert_eq!(c.program, "echo");
        assert_eq!(
            c.args,
            [
                a.display().to_string(),
                "2:4".to_string(),
                "[two]".to_string(),
                "src/a.txt".to_string()
            ]
        );
        assert_eq!(c.cwd, dir, "$ProjectFileDir$");
        assert_eq!(wb.run.pending_for_tests()[0].0, "Echo");
        // The editor's menu and the Project view's have it too.
        let rows = wb.tool_menu_rows(true, |_| 0);
        assert_eq!(rows.len(), 2, "Loose, and the External Tools group");
        // Changed elsewhere: the actions follow; the old ones go.
        wb.set_external_tools(vec![Tool {
            name: "Other".into(),
            ..echo("")
        }]);
        assert!(wb.install_tool_actions(&mut registry, &mut menu));
        assert!(registry.title(&action).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `$Prompt$` and `$Password$` are asked before the tool runs (in
    /// that order); cancelling one doesn't run it. In Safe Mode it's held
    /// until the project is trusted (D-820).
    #[test]
    fn prompts_are_asked_and_safe_mode_holds_it() {
        let (mut tree, mut wb, dir) = bench("prompts");
        let t = echo("$Password$ $Prompt$");
        wb.start_external_tool(&mut tree, t.clone(), None);
        let ask = wb.ext_tools.ask.as_ref().unwrap();
        assert_eq!(ask.dialog.as_ref().unwrap().1, "Prompt");
        ask.dialog
            .as_ref()
            .unwrap()
            .0
            .answer_for_tests("hello there");
        wb.run_tool_asks(&mut tree);
        let ask = wb.ext_tools.ask.as_ref().unwrap();
        assert_eq!(ask.dialog.as_ref().unwrap().1, "Password");
        ask.dialog.as_ref().unwrap().0.answer_for_tests("s3cret");
        wb.run_tool_asks(&mut tree);
        assert!(wb.ext_tools.ask.is_none());
        // The process gets the password; all that's shown and kept has it
        // masked (D-840): the command line printed, the last run, the tab.
        let (shown, real) = wb.run.pending_commands_for_tests().remove(0);
        assert_eq!(real.args, ["s3cret", "hello", "there"]);
        assert_eq!(shown.args, [run::MASK, "hello", "there"]);
        let c = wb.run.last.clone().expect("started");
        assert_eq!(c.args, [run::MASK, "hello", "there"]);
        // Rerun from its tab: the password asked again, not the prompt.
        let (config, kept) = wb.run.take_pending_tool_for_tests().unwrap();
        assert!(!format!("{config:?}{kept:?}").contains("s3cret"));
        wb.run.push_tab_for_tests(&mut tree, config, Some(kept));
        wb.run.rerun_current();
        wb.poll_tool_runs(&mut tree);
        let ask = wb.ext_tools.ask.as_ref().expect("asked again");
        assert_eq!(ask.dialog.as_ref().unwrap().1, "Password");
        assert_eq!(ask.cx.prompt.as_deref(), Some("hello there"));
        ask.dialog.as_ref().unwrap().0.answer_for_tests("n3w");
        wb.run_tool_asks(&mut tree);
        let (_, real) = wb.run.pending_commands_for_tests().remove(0);
        assert_eq!(real.args, ["n3w", "hello", "there"]);
        wb.run.take_pending_tool_for_tests();
        // Cancelled: nothing runs.
        wb.run.last = None;
        wb.start_external_tool(&mut tree, t.clone(), None);
        if let Some(a) = &mut wb.ext_tools.ask
            && let Some((d, _)) = &mut a.dialog
        {
            tree.close_overlay(d.overlay);
        }
        wb.ext_tools.ask = None;
        assert!(wb.run.last.is_none());
        // $FilePrompt$ without a window: nothing chosen, nothing run.
        wb.start_external_tool(&mut tree, echo("$FilePrompt$"), None);
        wb.run_tool_asks(&mut tree);
        assert!(wb.ext_tools.ask.is_none() && wb.run.last.is_none());
        // Safe Mode: held before anything is asked (no password kept
        // while it waits), then run on trust.
        wb.safe.on = true;
        wb.start_external_tool(&mut tree, echo("held"), None);
        assert!(wb.run.last.is_none());
        assert_eq!(wb.safe.held.len(), 1);
        wb.start_external_tool(&mut tree, t.clone(), None);
        assert!(wb.ext_tools.ask.is_none(), "nothing asked while held");
        assert_eq!(wb.safe.held.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A tool named as a run configuration (D-841): the configuration's
    /// end isn't the tool's.
    #[test]
    fn a_tool_ends_with_its_own_run_not_a_configurations() {
        let (mut tree, mut wb, dir) = bench("names");
        wb.start_external_tool(&mut tree, echo("x"), None);
        wb.run.start(
            crate::profile::RunConfig {
                name: "Echo".into(),
                program: "true".into(),
                ..Default::default()
            },
            None,
        );
        wb.run.finish_for_tests("Echo", 0);
        wb.poll_tool_runs(&mut tree);
        assert_eq!(wb.ext_tools.running.len(), 1, "the tool's still running");
        wb.run.finish_for_tests("Echo", 0);
        wb.poll_tool_runs(&mut tree);
        assert!(wb.ext_tools.running.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `$ColumnNumber$` and the selection's columns are IntelliJ's
    /// logical columns: a tab to the next tab stop (D-849).
    #[test]
    fn columns_expand_tabs() {
        assert_eq!(logical_column("\tx = 1", 1, 4), 4);
        assert_eq!(logical_column("ab\tx", 3, 4), 4);
        assert_eq!(logical_column("ab\tx", 4, 8), 9);
        assert_eq!(logical_column("abc", 2, 4), 2);
        let (mut tree, mut wb, dir) = bench("columns");
        let f = dir.join("src/tabs.txt");
        std::fs::write(&f, "\tlet x = 1;\n").unwrap();
        wb.open(&mut tree, &f).unwrap();
        let editor = wb.editors.active().unwrap().editor;
        let width = {
            let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
            e.select_range(1..4);
            e.buffer.format().indent.width
        };
        let cx = wb.tool_context(&mut tree, None);
        assert_eq!(cx.caret, Some((1, width + 4)));
        let sel = cx.selection.unwrap();
        assert_eq!((sel.1, sel.2), ((1, width + 1), (1, width + 4)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another window's deleting a group's file is seen (D-846): the
    /// stamp follows the folder's names, not just the newest change.
    #[test]
    fn a_deleted_group_file_changes_the_stamp() {
        let dir = std::env::temp_dir().join(format!("oxide-tools-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("A.xml"), "a").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("B.xml"), "b").unwrap();
        let before = stamp(&dir);
        // The older file goes: the newest change is the same as before.
        std::fs::remove_file(dir.join("A.xml")).unwrap();
        assert_ne!(stamp(&dir), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Synchronize files after execution: when the tool ends, an open
    /// file it changed is loaded again.
    #[test]
    fn files_are_synchronized_after_the_tool() {
        let (mut tree, mut wb, dir) = bench("sync");
        let a = dir.join("src/a.txt");
        wb.open(&mut tree, &a).unwrap();
        wb.start_external_tool(&mut tree, echo("x"), None);
        std::fs::write(&a, "changed by the tool\n").unwrap();
        wb.poll_tool_runs(&mut tree);
        assert_eq!(wb.ext_tools.running.len(), 1, "still running");
        wb.run.finish_for_tests("Echo", 0);
        wb.poll_tool_runs(&mut tree);
        assert!(wb.ext_tools.running.is_empty());
        let editor = wb.editors.active().unwrap().editor;
        let text = tree
            .get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .text();
        assert_eq!(text, "changed by the tool\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Settings ▸ Tools ▸ External Tools: Add opens Create Tool; Insert
    /// Macro puts a macro at the field's caret and previews its value;
    /// OK adds it under its group; the checkbox, Copy, Move and Remove;
    /// Apply saves the group's file and makes the actions; Cancel drops
    /// what wasn't applied.
    #[test]
    fn the_settings_page_edits_and_saves_tools() {
        oxide_ui::clipboard::stand_in_for_tests();
        let (mut tree, mut wb, dir) = bench("page");
        let store = dir.join("state-tools");
        wb.ext_tools.dir = Some(store.clone());
        wb.open(&mut tree, &dir.join("src/a.txt")).unwrap();
        wb.settings_dialog.show(&mut tree, &wb.settings, true);
        wb.settings_dialog
            .select_page(&mut tree, EXTERNAL_TOOLS_PAGE);
        wb.run_settings_dialog(&mut tree);
        wb.run_settings_dialog(&mut tree);
        let mut page = wb.ext_tools.page.take().expect("the page");
        let win = wb.settings_dialog.tree(&mut tree).unwrap();
        assert!(page.rows_for_tests().is_empty());
        page.handle(win, Req::Add);
        let d = page.dialog_for_tests().expect("Create Tool");
        let preview = d.insert_macro_for_tests(win, Field::Arguments, "FileName");
        assert_eq!(preview, "a.txt", "the macro's value where it'd run");
        assert_eq!(d.field_text(win, Field::Arguments), "$FileName$");
        d.answer_for_tests(|t| {
            t.name = "Count".into();
            t.program = "wc".into();
            t.arguments = format!("-l {}", t.arguments);
            t.filters = vec![crate::external_tools::Filter {
                regexp: "$FILE_PATH$:$LINE$".into(),
                ..Default::default()
            }];
        });
        page.sync(win);
        assert_eq!(page.rows_for_tests(), ["[x] External Tools", "  [x] Count"]);
        // Copy: named apart, in the same group.
        page.handle(win, Req::Select(1));
        page.handle(win, Req::Copy);
        page.dialog_for_tests().unwrap().answer_for_tests(|_| {});
        page.sync(win);
        assert_eq!(
            page.rows_for_tests(),
            ["[x] External Tools", "  [x] Count", "  [x] Count (1)"]
        );
        page.handle(win, Req::Up);
        assert_eq!(page.rows_for_tests()[1], "  [x] Count (1)");
        page.handle(win, Req::Check(1));
        // Some on, some off: the group's box is mixed, not ticked.
        assert_eq!(page.rows_for_tests()[0], "[ ] External Tools");
        assert_eq!(page.rows_for_tests()[1], "  [ ] Count (1)");
        page.handle(win, Req::Remove);
        assert_eq!(page.rows_for_tests().len(), 2);
        wb.ext_tools.page = Some(page);
        wb.run_settings_dialog(&mut tree);
        assert!(wb.settings_dialog.other_pending, "Apply enabled");
        wb.settings_dialog.press_for_tests(Outcome::Apply);
        wb.run_settings_dialog(&mut tree);
        assert_eq!(wb.ext_tools.tools.len(), 1);
        assert_eq!(wb.ext_tools.tools[0].arguments, "-l $FileName$");
        assert_eq!(wb.ext_tools.tools[0].group, DEFAULT_GROUP);
        let (saved, _) = external_tools::load(&store);
        assert_eq!(saved, wb.ext_tools.tools, "kept in IntelliJ's file");
        assert!(store.join("External Tools.xml").exists());
        // An edit then Cancel: dropped.
        let mut page = wb.ext_tools.page.take().expect("still open after Apply");
        let win = wb.settings_dialog.tree(&mut tree).unwrap();
        page.handle(win, Req::Select(0));
        page.handle(win, Req::Remove);
        wb.ext_tools.page = Some(page);
        wb.settings_dialog.press_for_tests(Outcome::Cancel);
        wb.run_settings_dialog(&mut tree);
        assert_eq!(wb.ext_tools.tools.len(), 1);
        assert!(wb.ext_tools.working.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
