//! Choosing between version control systems, where a folder has more than
//! one (Git and another beside it; ADR 0028, 5C). One is used until the
//! user has said which: a notification names it and offers the others, and
//! Choose Version Control System… changes it later. The choice is the
//! project's setting, a line for each folder: `. = Git`.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::RwLock;

use oxide_ui::icons;
use oxide_ui::kit::taffy::Dimension;
use oxide_ui::kit::widgets::{
    CARD_ROW, CardRow, Dialog, DialogHeader, Lead, ListItems, ListView, Tag,
};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_vcs::System;
use serde_json::Value;

use crate::settings::{Scope, SettingDef};
use crate::{Workbench, git, settings, state, vcs_cards};

pub const CHOOSE: Action = Action::new("vcs.chooseSystem");
pub const KEY: &str = "vcs.systems";
/// The notification's key, before its folder.
pub(crate) const NOTICE: &str = "vcs_system:";

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::list(
            KEY,
            "Version control system to use",
            "Version Control/Directory Mappings",
            ListItems::Text,
        )
        .help("For a folder with more than one version control system: the folder, relative to the project, and the one to use, as in `. = Git`. Choose Version Control System… writes these.")
        .per_project(),
    ]
}

/// What the open projects' settings say, by folder; `None`: a project's
/// that says nothing.
static CHOSEN: RwLock<Option<HashMap<PathBuf, Option<String>>>> = RwLock::new(None);

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// A project's choices: each line's folder, and its system.
fn choices(project: &Path, lines: &[String]) -> HashMap<PathBuf, Option<String>> {
    let line = |l: &String| {
        let (folder, system) = l.rsplit_once('=')?;
        let (folder, system) = (folder.trim(), system.trim());
        let given = !folder.is_empty() && !system.is_empty();
        given.then(|| (real(&project.join(folder)), Some(system.to_string())))
    };
    lines.iter().filter_map(line).collect()
}

/// The choice for a project that isn't open (the welcome screen's), as its
/// settings were saved.
fn saved(project: &Path) -> Option<String> {
    let lines = |v: &Value| -> Vec<String> {
        let all = v.as_array().into_iter().flatten();
        all.filter_map(Value::as_str).map(str::to_string).collect()
    };
    let shared = settings::read_shared(project).and_then(Result::ok);
    let values = match shared {
        Some(values) => values,
        None => state::Workspace::load(project)?.settings,
    };
    choices(project, &lines(values.get(KEY)?)).remove(project)?
}

/// The systems with a repository `path` is in, and its folder: each one's
/// nearest. Only names are looked at.
pub(crate) fn around(path: &Path) -> Vec<(&'static dyn System, PathBuf)> {
    let path = real(path);
    let nearest = |s: &'static dyn System| {
        let root = path.ancestors().find(|dir| s.is_root(dir))?;
        Some((s, root.to_path_buf()))
    };
    git::systems().into_iter().filter_map(nearest).collect()
}

/// The systems with a repository at `root` itself.
pub(crate) fn beside(root: &Path) -> Vec<&'static str> {
    let all = around(root).into_iter();
    all.filter(|(_, at)| *at == real(root))
        .map(|(s, _)| s.name())
        .collect()
}

/// The system chosen for the repository `path` is in, if there's a choice
/// and it was made. A repository deeper than the folder the choice is for
/// isn't the one it's about. With its folder: a system may not take a
/// file's path to look from.
pub(crate) fn chosen(path: &Path) -> Option<(&'static dyn System, PathBuf)> {
    let all = around(path);
    if all.len() < 2 {
        return None;
    }
    let path = real(path);
    let deepest = all.iter().map(|(_, root)| root);
    let deepest = deepest.max_by_key(|r| r.components().count())?;
    let known = CHOSEN.read().unwrap_or_else(|e| e.into_inner());
    let known = known.as_ref().and_then(|known| {
        let mut up = path.ancestors();
        up.find_map(|at| Some((at.to_path_buf(), known.get(at)?.clone())))
    });
    let name = match known {
        Some((at, _)) if deepest != &at && deepest.starts_with(&at) => return None,
        Some((_, name)) => name?,
        None => saved(&path)?,
    };
    all.into_iter()
        .find(|(s, _)| is_called(s.name(), s.folder(), &name))
}

/// Whether a line of the setting that says `given` means the system called
/// `name`, kept in `folder`: by its name, or its folder's without the dot,
/// which is often its command's too.
fn is_called(name: &str, folder: &str, given: &str) -> bool {
    let folder = folder.trim_start_matches('.');
    name.eq_ignore_ascii_case(given) || folder.eq_ignore_ascii_case(given)
}

/// What's asked, and what it was asked about.
#[derive(Default)]
pub(crate) struct Asked {
    /// The lines of [`KEY`] in use.
    lines: Option<Vec<String>>,
    /// The folders whose systems have been pointed out, and the systems
    /// the notification's links are for.
    told: HashMap<PathBuf, Vec<&'static str>>,
    /// The dialog, the folder it's for and the systems it lists.
    dialog: Option<(SystemsDialog, PathBuf, Vec<&'static str>)>,
}

/// Choose Version Control System…: a card for each.
struct SystemsDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    selected: Rc<Cell<usize>>,
    /// A card was double-clicked, or Enter pressed on it.
    done: Rc<Cell<Option<usize>>>,
}

impl SystemsDialog {
    fn show(tree: &mut WidgetTree, about: &str, cards: Vec<CardRow>, selected: usize) -> Self {
        let chosen = Rc::new(Cell::new(selected));
        let done: Rc<Cell<Option<usize>>> = Rc::default();
        let (picked, ok) = (chosen.clone(), done.clone());
        let stop: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let made = stop.clone();
        let content = move |tree: &mut WidgetTree, body: WidgetId| {
            let n = cards.len();
            // Its border and the room inside it, around the rows.
            let height = n as f32 * CARD_ROW + 8.0;
            let size = (Dimension::length(500.0), Dimension::length(height));
            let frame = tree.add_child(body, vcs_cards::frame(size.0, size.1));
            let mut list = ListView::cards(n, move |i| cards.get(i).cloned().unwrap_or_default())
                .labeled("Version control systems")
                .on_select(move |_, i| picked.set(i))
                .on_activate(move |_, _| ok.set(Some(0)));
            list.selected = Some(selected);
            let list = tree.add_child(frame, list);
            tree.set_focus(Some(list));
            made.set(Some(list));
        };
        let header = DialogHeader {
            icon: icons::tool_window_vcs(),
            color: theme::ACCENT.into(),
            title: "Choose Version Control System",
            about,
        };
        let buttons = ["Use", "Cancel"];
        let (overlay, choice) =
            Dialog::show_headed(tree, header, Box::new(content), &buttons, 0, 1);
        Dialog::set_stops(tree, overlay, stop.take().into_iter().collect());
        Self {
            overlay,
            choice,
            selected: chosen,
            done,
        }
    }

    /// The answer, once there's one: a system's place in the list, or
    /// `None`: canceled.
    fn take(&self, tree: &mut WidgetTree) -> Option<Option<usize>> {
        let answer = self.choice.take().or(self.done.take())?;
        tree.close_overlay(self.overlay);
        Some((answer == 0).then(|| self.selected.get()))
    }
}

impl Workbench {
    /// The systems the settings say, used. Those of a repository that's
    /// open already are changed.
    pub(crate) fn sync_systems(&mut self, tree: &mut WidgetTree) {
        let lines = self.settings.list(KEY);
        if self.vcs_asked.lines.as_ref() == Some(&lines) {
            return;
        }
        let before = self.vcs_asked.lines.replace(lines.clone());
        let project = real(&self.root_dir);
        {
            let mut known = CHOSEN.write().unwrap_or_else(|e| e.into_inner());
            let known = known.get_or_insert_default();
            for folder in choices(&project, &before.unwrap_or_default()).keys() {
                known.remove(folder);
            }
            known.insert(project.clone(), None);
            known.extend(choices(&project, &lines));
        }
        for folder in choices(&project, &lines).keys() {
            let key = format!("{NOTICE}{}", folder.display());
            self.notifications.withdraw(&key);
        }
        if !self.git.follow_choice() {
            return;
        }
        // What the other system said is gone; the new one answers soon.
        self.fetched_on_start = false;
        self.recent_key = None;
        self.recent_committed.clear();
        self.github_repo = None;
        self.gitlab_project = None;
        self.shallow = false;
        self.apply_git_colors(tree);
        self.commit.set_status(tree, &[]);
        self.commit.set_operation(tree, None);
        self.git_log
            .set_branches(tree, &self.git.branches, &self.branch_memory);
        self.branch_now(tree);
        if self.git_log.built() {
            self.git.log();
        }
    }

    /// The folder a choice for the repository at `root` is kept for: the
    /// project's, for its own, which may be above it.
    fn choice_folder(&self, root: &Path) -> PathBuf {
        match self.git.primary_root().as_deref() == Some(root) {
            true => real(&self.root_dir),
            false => root.to_path_buf(),
        }
    }

    /// The systems the repository of `folder` can be in.
    fn choices_for(&self, folder: &Path) -> Vec<&'static str> {
        match folder == real(&self.root_dir) {
            true => around(folder).iter().map(|(s, _)| s.name()).collect(),
            false => beside(folder),
        }
    }

    /// Whether there's something to choose, for the repository in use.
    pub(crate) fn can_choose_system(&self) -> bool {
        self.git.choosable
    }

    /// After a status: a folder with more than one system, and no choice
    /// yet, is pointed out, once.
    pub(crate) fn point_out_systems(&mut self) {
        self.git.choosable = false;
        for repo in self.git.repositories() {
            let (root, using) = (repo.root().to_path_buf(), repo.system());
            let folder = self.choice_folder(&root);
            let all = self.choices_for(&folder);
            self.git.choosable |= all.len() > 1;
            let others = beside(&root).into_iter().filter(|s| *s != using);
            let mut others: Vec<&str> = others.collect();
            let made = choices(&real(&self.root_dir), &self.settings.list(KEY));
            if others.is_empty()
                || made.contains_key(&folder)
                || self.vcs_asked.told.contains_key(&folder)
            {
                continue;
            }
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            let text = format!(
                "{name} is in more than one version control system\nOxIDE is using {using}. It's in {} too.",
                others.join(" and ")
            );
            let mut links: Vec<String> = others.iter().map(|s| format!("Use {s}")).collect();
            links.push(format!("Keep {using}"));
            others.push(using);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let key = format!("{NOTICE}{}", folder.display());
            self.notifications.post(&text, now, &key, links);
            self.notice = Some(text);
            self.vcs_asked.told.insert(folder, others);
        }
    }

    /// A link of the notification about `folder`.
    pub(crate) fn system_link(&mut self, tree: &mut WidgetTree, folder: &str, link: usize) {
        let folder = PathBuf::from(folder);
        let told = self.vcs_asked.told.get(&folder);
        if let Some(system) = told.and_then(|all| all.get(link)).copied() {
            self.use_system(tree, &folder, system);
        }
    }

    /// Choose Version Control System…: those of the current repository.
    pub(crate) fn show_systems(&mut self, tree: &mut WidgetTree) {
        let repo = self.current_root().and_then(|r| self.git.repository(&r));
        let Some(repo) = repo else {
            self.notice = Some("The project isn't under version control".into());
            return;
        };
        let folder = self.choice_folder(repo.root());
        let all = around(&folder);
        let names = self.choices_for(&folder);
        if names.len() < 2 {
            self.notice = Some(format!(
                "{} is the only version control system here",
                repo.system()
            ));
            return;
        }
        let whole = real(&folder);
        let card = |(i, name): (usize, &&'static str)| {
            let found = all.iter().find(|(s, _)| s.name() == *name);
            let about = found.map_or("", |(s, _)| s.about());
            // Said only where it isn't the folder the dialog is about.
            let at = found.filter(|(_, at)| *at != whole);
            let above = at.map(|(_, at)| Tag::new(place(at), theme::UI_TEXT_SECONDARY));
            let used = *name == repo.system();
            let used = used.then(|| Tag::new("In use", theme::POSITIVE));
            CardRow {
                lead: Lead::Tile(
                    name.chars().next().unwrap_or('?'),
                    theme::GRAPH[i % theme::GRAPH.len()].into(),
                ),
                title: name.to_string(),
                tags: used.into_iter().chain(above).collect(),
                detail: about.to_string(),
                ..Default::default()
            }
        };
        let cards = names.iter().enumerate().map(card).collect();
        let selected = names.iter().position(|n| *n == repo.system());
        if let Some((dialog, ..)) = self.vcs_asked.dialog.take() {
            tree.close_overlay(dialog.overlay);
        }
        let about = format!(
            "{} is in more than one. OxIDE works with one at a time.",
            place(&folder)
        );
        let dialog = SystemsDialog::show(tree, &about, cards, selected.unwrap_or(0));
        self.vcs_asked.dialog = Some((dialog, folder, names));
    }

    /// The dialog's answer, taken.
    pub(crate) fn run_systems_dialog(&mut self, tree: &mut WidgetTree) {
        let Some((dialog, ..)) = &self.vcs_asked.dialog else {
            return;
        };
        let Some(answer) = dialog.take(tree) else {
            return;
        };
        if let (Some(i), Some((_, folder, names))) = (answer, self.vcs_asked.dialog.take())
            && let Some(system) = names.get(i)
        {
            self.use_system(tree, &folder, system);
        }
    }

    /// Use `system` for the repository of `folder` from now on.
    fn use_system(&mut self, tree: &mut WidgetTree, folder: &Path, system: &str) {
        if let Some(running) = self.git.running.first() {
            self.notice = Some(format!("Wait for {running} to finish, then choose again"));
            return;
        }
        let project = real(&self.root_dir);
        let shown = match folder.strip_prefix(&project) {
            Ok(rel) if rel.as_os_str().is_empty() => ".".to_string(),
            Ok(rel) => rel.display().to_string(),
            Err(_) => folder.display().to_string(),
        };
        let mut lines = self.settings.list(KEY);
        lines.retain(|l| !choices(&project, std::slice::from_ref(l)).contains_key(folder));
        lines.push(format!("{shown} = {system}"));
        self.settings
            .set(KEY, Some(serde_json::json!(lines)), Scope::Project);
        self.save_settings();
        self.sync_systems(tree);
        self.notice = Some(format!("Using {system}"));
    }
}

/// What a folder is called.
fn place(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// The systems' names, each once.
pub(crate) fn also_in(root: &Path, using: &str) -> Vec<&'static str> {
    let mut seen = HashSet::from([using]);
    let mut all = beside(root);
    all.retain(|s| seen.insert(s));
    all
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use oxide_ui::kit::actions;
    use oxide_vcs::Repository;

    use super::*;
    use crate::git::tests::told;

    /// A system of a folder with `.told` in it.
    struct ToldSystem;

    impl System for ToldSystem {
        fn name(&self) -> &'static str {
            "Told"
        }
        fn folder(&self) -> &'static str {
            ".told"
        }
        fn find(&self, path: &Path) -> Option<Arc<dyn Repository>> {
            let path = path.canonicalize().ok()?;
            let root = path.ancestors().find(|d| self.is_root(d))?;
            Some(told(root))
        }
        fn inside(&self, _project: &Path) -> Vec<PathBuf> {
            Vec::new()
        }
        fn is_root(&self, dir: &Path) -> bool {
            dir.join(".told").is_dir()
        }
        fn is_state(&self, _root: &Path, _path: &Path) -> bool {
            false
        }
    }

    /// A folder with a Git repository, and `.told` where `told` says.
    fn folder(name: &str, told: &[&str]) -> PathBuf {
        git::add_version_control(&ToldSystem);
        let dir = std::env::temp_dir().join(format!("oxide-choice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        oxide_git::cli::git(&dir, &["init", "-q", "-b", "trunk"]).unwrap();
        for at in told {
            std::fs::create_dir_all(dir.join(at).join(".told")).unwrap();
        }
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        dir
    }

    fn open(dir: &Path) -> (WidgetTree, Workbench) {
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.to_path_buf(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        wb.sync_systems(&mut tree);
        wb.git.start_for_tests();
        (tree, wb)
    }

    /// The branch the readers say, once they do.
    fn branch(wb: &mut Workbench) -> Option<String> {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            wb.git.poll(None);
            if wb.git.branches.current.is_some() {
                return wb.git.branches.current.clone();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// Two in one folder: the one used is named and the other offered,
    /// once. The choice changes everything over, is kept, and isn't asked
    /// about again.
    #[test]
    fn a_folder_with_two_is_asked_about() {
        let dir = folder("two", &["."]);
        let (mut tree, mut wb) = open(&dir);
        assert_eq!(wb.git.system(), "Told");
        assert!(!wb.can_choose_system());
        wb.point_out_systems();
        assert!(wb.can_choose_system() && wb.vcs_offers(&CHOOSE));
        let notice = wb.notice.take().unwrap();
        assert!(
            notice.contains("OxIDE is using Told. It's in Git too."),
            "{notice}"
        );
        wb.point_out_systems();
        assert_eq!(wb.notice, None, "once");
        assert_eq!(wb.notifications.unread(), 1);

        wb.system_link(&mut tree, &dir.display().to_string(), 0);
        assert_eq!(wb.git.system(), "Git");
        assert_eq!(wb.settings.list(KEY), [". = Git"]);
        assert_eq!(wb.notifications.unread(), 0, "it has its answer");
        assert_eq!(branch(&mut wb).as_deref(), Some("trunk"));
        assert_eq!(git::find(&dir.join("a.txt")).unwrap().system(), "Git");
        assert_eq!(also_in(&dir, "Git"), ["Told"]);

        // Back again, from the list; one line for a folder.
        wb.show_systems(&mut tree);
        let (dialog, _, names) = wb.vcs_asked.dialog.as_ref().unwrap();
        assert_eq!(names, &["Git", "Told"]);
        assert_eq!(dialog.selected.get(), 0, "the one in use");
        let text = format!("{:?}", tree.accessibility("t"));
        assert!(text.contains("Git, In use, Branches"), "{text}");
        tree.perform_action(&actions::MOVE_DOWN);
        tree.perform_action(&actions::INSERT_NEWLINE);
        wb.run_systems_dialog(&mut tree);
        assert!(wb.vcs_asked.dialog.is_none());
        assert_eq!(wb.settings.list(KEY), [". = Told"]);
        assert_eq!(wb.git.system(), "Told");
        assert_eq!(branch(&mut wb).as_deref(), Some("main"));

        // Something's running: not now.
        wb.git.running.push("Push".into());
        wb.use_system(&mut tree, &dir, "Git");
        assert_eq!(wb.git.system(), "Told");
        assert!(wb.notice.take().unwrap().contains("Wait for Push"));
        wb.git.running.clear();

        // Opened again with the choice kept: nothing to point out.
        wb.vcs_asked.told.clear();
        wb.point_out_systems();
        assert_eq!(wb.notice, None);
        assert!(wb.can_choose_system());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One system: nothing to choose, nothing said.
    #[test]
    fn a_folder_with_one_isnt() {
        let dir = folder("one", &[]);
        let (mut tree, mut wb) = open(&dir);
        wb.point_out_systems();
        assert_eq!(wb.notice, None);
        assert!(!wb.vcs_offers(&CHOOSE));
        wb.show_systems(&mut tree);
        assert!(wb.vcs_asked.dialog.is_none());
        assert!(wb.notice.take().unwrap().contains("Git is the only"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A repository inside another system's: the nearest, without a
    /// question; the outer one can be chosen. A deeper one keeps its own.
    #[test]
    fn a_repository_inside_anothers() {
        let dir = folder("inside", &["game", "game/lib/deep"]);
        let game = dir.join("game");
        let (mut tree, mut wb) = open(&game);
        assert_eq!(wb.git.system(), "Told");
        wb.point_out_systems();
        assert_eq!(wb.notice, None);
        assert!(wb.can_choose_system());
        wb.use_system(&mut tree, &game, "Git");
        assert_eq!(wb.git.primary_root(), Some(dir.clone()));
        let system = |at: &str| git::find(&dir.join(at)).unwrap().system();
        assert_eq!(system("game"), "Git");
        assert_eq!(system("game/lib"), "Git");
        assert_eq!(system("game/lib/deep"), "Told");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Another system's own folder is never a change, and Git ignores it
    /// from then on: a stash or Stage All would take it.
    #[test]
    fn the_others_folder_isnt_a_change() {
        let dir = folder("state", &[".", "lib"]);
        std::fs::write(dir.join(".told/state"), "x").unwrap();
        std::fs::write(dir.join("lib/.told/state"), "x").unwrap();
        let repo = System::find(&oxide_git::provider::Git, &dir).unwrap();
        let all = oxide_vcs::Changed::Everything;
        assert!(repo.status(&all).unwrap().files.len() > 1);
        let files = git::changes(&*repo, &all).unwrap().files;
        let paths: Vec<_> = files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [dir.join("a.txt")]);
        repo.index().unwrap().stage_all(false).unwrap();
        assert_eq!(repo.index().unwrap().status().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line written with a system's short name still means it.
    #[test]
    fn a_system_goes_by_its_folders_name_too() {
        for given in ["Long Name", "long name", "ln"] {
            assert!(is_called("Long Name", ".ln", given), "{given}");
        }
        for given in ["", "Long", ".ln", "Git"] {
            assert!(!is_called("Long Name", ".ln", given), "{given}");
        }
    }

    /// A project that isn't open goes by what its settings file says; a
    /// system that's gone is passed over.
    #[test]
    fn a_project_that_isnt_open() {
        let dir = folder("closed", &["."]);
        assert_eq!(git::find(&dir).unwrap().system(), "Told");
        std::fs::create_dir_all(dir.join(".oxide")).unwrap();
        let file = settings::shared_file(&dir);
        std::fs::write(&file, "\"vcs.systems\" = [\". = Git\"]\n").unwrap();
        assert_eq!(git::find(&dir).unwrap().system(), "Git");
        std::fs::write(&file, "\"vcs.systems\" = [\". = Gone\"]\n").unwrap();
        assert_eq!(git::find(&dir).unwrap().system(), "Told");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
