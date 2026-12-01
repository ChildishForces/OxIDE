//! External Tools (D-818), IntelliJ's: programs the user sets up once
//! (Settings ▸ Tools ▸ External Tools) and runs from Tools ▸ External
//! Tools, the editor's and the Project view's menus, Find Action or keys
//! of their own, with macros (`$FilePath$`, `$SelectedText$`…) standing
//! for where they're run from.
//!
//! - **Stored as IntelliJ stores them:** app-level, a file per group in
//!   the data folder's `tools/` (`tools/External Tools.xml`), IntelliJ's
//!   `<toolSet>` format, so a group copied from IntelliJ's `tools/`
//!   folder loads. IntelliJ has no project-level tools, and neither does
//!   OxIDE.
//! - **Each tool is an action** (`Tool_<group>_<name>`, IntelliJ's id), in
//!   Find Action and the Keymap, so it can have keys.
//! - **Macros** ([`MACROS`], [`expand`]): the context's file, caret,
//!   selection, project, clipboard, and `$Prompt$`, `$Password$` and
//!   `$FilePrompt$`, asked before the tool runs. A macro with nothing to
//!   stand for (no file) is empty, as IntelliJ's; one not known is left
//!   as written.
//! - **Arguments** are split after macros are expanded, as IntelliJ's
//!   `ParametersList` does ([`parse_args`]): spaces separate them, double
//!   quotes keep spaces in one, `\"` is a quote.
//! - **Output filters** ([`OutputFilter`]): a regular expression with
//!   `$FILE_PATH$`, `$LINE$` and `$COLUMN$` in it makes those places in
//!   the tool's output links.

use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_ui::kit::Action;

/// The group new tools go in (IntelliJ's).
pub const DEFAULT_GROUP: &str = "External Tools";

/// An output filter (IntelliJ's `FilterInfo`): its name, description and
/// regular expression.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub description: String,
    pub regexp: String,
}

/// An external tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    /// Its group: a submenu of Tools ("" for none).
    pub group: String,
    pub description: String,
    pub program: String,
    pub arguments: String,
    pub working_dir: String,
    /// Shown in menus (the settings' checkbox).
    pub enabled: bool,
    pub synchronize: bool,
    /// Open a console for its output (else it runs unseen).
    pub use_console: bool,
    pub show_on_stdout: bool,
    pub show_on_stderr: bool,
    pub filters: Vec<Filter>,
    /// Where it shows (IntelliJ's file has these; its dialog no longer
    /// does): Tools, the editor's menu, the Project view's menu, and
    /// search results.
    pub in_main_menu: bool,
    pub in_editor: bool,
    pub in_project: bool,
    pub in_search: bool,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            name: String::new(),
            group: DEFAULT_GROUP.into(),
            description: String::new(),
            program: String::new(),
            arguments: String::new(),
            working_dir: "$ProjectFileDir$".into(),
            enabled: true,
            synchronize: true,
            use_console: true,
            show_on_stdout: false,
            show_on_stderr: false,
            filters: Vec::new(),
            in_main_menu: true,
            in_editor: true,
            in_project: true,
            in_search: true,
        }
    }
}

impl Tool {
    /// Its action (IntelliJ's id: `Tool_<group>_<name>`).
    pub fn action(&self) -> Action {
        Action(format!("Tool_{}_{}", self.group, self.name).into())
    }

    /// Its title in menus and Find Action.
    pub fn title(&self) -> String {
        self.name.clone()
    }
}

/// The groups of `tools`, in the order they first appear.
pub fn groups(tools: &[Tool]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in tools {
        if !out.contains(&t.group) {
            out.push(t.group.clone());
        }
    }
    out
}

/// The tools folder in the data folder.
pub fn dir(data: &Path) -> PathBuf {
    data.join("tools")
}

// ── IntelliJ's file ─────────────────────────────────────────────────────

fn attr_bool(n: &roxmltree::Node, name: &str, default: bool) -> bool {
    n.attribute(name).map_or(default, |v| v == "true")
}

/// The tools in one group's file (`<toolSet name="…">`).
pub fn parse(xml: &str) -> Result<Vec<Tool>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "toolSet" {
        return Err("not a toolSet".into());
    }
    let group = root.attribute("name").unwrap_or("").to_string();
    let mut out = Vec::new();
    for t in root.children().filter(|c| c.has_tag_name("tool")) {
        let mut tool = Tool {
            name: t.attribute("name").unwrap_or("").to_string(),
            group: group.clone(),
            description: t.attribute("description").unwrap_or("").to_string(),
            enabled: !attr_bool(&t, "disabled", false),
            synchronize: attr_bool(&t, "synchronizeAfterRun", true),
            use_console: attr_bool(&t, "useConsole", true),
            show_on_stdout: attr_bool(&t, "showConsoleOnStdOut", false),
            show_on_stderr: attr_bool(&t, "showConsoleOnStdErr", false),
            in_main_menu: attr_bool(&t, "showInMainMenu", true),
            in_editor: attr_bool(&t, "showInEditor", true),
            in_project: attr_bool(&t, "showInProject", true),
            in_search: attr_bool(&t, "showInSearchPopup", true),
            program: String::new(),
            arguments: String::new(),
            working_dir: String::new(),
            filters: Vec::new(),
        };
        let option = |parent: &roxmltree::Node, name: &str| -> String {
            parent
                .children()
                .find(|o| o.has_tag_name("option") && o.attribute("name") == Some(name))
                .and_then(|o| o.attribute("value"))
                .unwrap_or("")
                .to_string()
        };
        if let Some(exec) = t.children().find(|c| c.has_tag_name("exec")) {
            tool.program = option(&exec, "COMMAND");
            tool.arguments = option(&exec, "PARAMETERS");
            tool.working_dir = option(&exec, "WORKING_DIRECTORY");
        }
        for f in t.children().filter(|c| c.has_tag_name("filter")) {
            tool.filters.push(Filter {
                name: option(&f, "NAME"),
                description: option(&f, "DESCRIPTION"),
                regexp: option(&f, "REGEXP"),
            });
        }
        out.push(tool);
    }
    Ok(out)
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
    out
}

/// A group's file, as IntelliJ writes it.
pub fn to_xml(group: &str, tools: &[&Tool]) -> String {
    let mut x = format!("<toolSet name=\"{}\">\n", esc(group));
    for t in tools {
        x.push_str(&format!(
            "  <tool name=\"{}\" description=\"{}\" showInMainMenu=\"{}\" showInEditor=\"{}\" showInProject=\"{}\" showInSearchPopup=\"{}\" disabled=\"{}\" useConsole=\"{}\" showConsoleOnStdOut=\"{}\" showConsoleOnStdErr=\"{}\" synchronizeAfterRun=\"{}\">\n",
            esc(&t.name),
            esc(&t.description),
            t.in_main_menu,
            t.in_editor,
            t.in_project,
            t.in_search,
            !t.enabled,
            t.use_console,
            t.show_on_stdout,
            t.show_on_stderr,
            t.synchronize,
        ));
        x.push_str("    <exec>\n");
        for (k, v) in [
            ("COMMAND", &t.program),
            ("PARAMETERS", &t.arguments),
            ("WORKING_DIRECTORY", &t.working_dir),
        ] {
            x.push_str(&format!(
                "      <option name=\"{k}\" value=\"{}\" />\n",
                esc(v)
            ));
        }
        x.push_str("    </exec>\n");
        for f in &t.filters {
            x.push_str("    <filter>\n");
            for (k, v) in [
                ("NAME", &f.name),
                ("DESCRIPTION", &f.description),
                ("REGEXP", &f.regexp),
            ] {
                x.push_str(&format!(
                    "      <option name=\"{k}\" value=\"{}\" />\n",
                    esc(v)
                ));
            }
            x.push_str("    </filter>\n");
        }
        x.push_str("  </tool>\n");
    }
    x.push_str("</toolSet>\n");
    x
}

/// A group's file name: its name, with what file names can't have
/// replaced ("Default" for none).
fn file_name(group: &str) -> String {
    let base: String = group
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        })
        .collect();
    let base = base.trim().trim_start_matches('.');
    if base.is_empty() {
        "Default".into()
    } else {
        base.to_string()
    }
}

/// The tools in `dir` (each group's file, by file name). Files that
/// can't be read are skipped, and named in the second list.
pub fn load(dir: &Path) -> (Vec<Tool>, Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (Vec::new(), Vec::new());
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "xml"))
        .collect();
    files.sort();
    let mut tools = Vec::new();
    let mut bad = Vec::new();
    for f in files {
        match std::fs::read_to_string(&f)
            .map_err(|e| e.to_string())
            .and_then(|x| parse(&x))
        {
            Ok(ts) => tools.extend(ts),
            Err(e) => bad.push(format!(
                "{}: {e}",
                f.file_name().unwrap_or_default().to_string_lossy()
            )),
        }
    }
    (tools, bad)
}

/// Write `tools` to `dir`, a file per group; groups' files no longer
/// needed go (only `<toolSet>` files: nothing else there is touched).
pub fn save(dir: &Path, tools: &[Tool]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut written: Vec<PathBuf> = Vec::new();
    for g in groups(tools) {
        let members: Vec<&Tool> = tools.iter().filter(|t| t.group == g).collect();
        let base = file_name(&g);
        let mut path = dir.join(format!("{base}.xml"));
        let mut n = 2;
        // Compared without case (D-845): on a file system that ignores it
        // (macOS's, Windows'), `Tools` and `tools` are one file.
        while written.iter().any(|w| same_file_name(w, &path)) {
            path = dir.join(format!("{base} ({n}).xml"));
            n += 1;
        }
        let tmp = path.with_extension("xml.tmp");
        std::fs::write(&tmp, to_xml(&g, &members))?;
        std::fs::rename(&tmp, &path)?;
        written.push(path);
    }
    for e in std::fs::read_dir(dir)?.flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "xml")
            && !written.iter().any(|w| same_file_name(w, &p))
            && std::fs::read_to_string(&p).is_ok_and(|x| parse(&x).is_ok())
        {
            std::fs::remove_file(&p)?;
        }
    }
    Ok(())
}

/// Whether `a` and `b` name one file where case isn't told apart.
fn same_file_name(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

// ── Macros ──────────────────────────────────────────────────────────────

/// A macro and what it stands for (IntelliJ's descriptions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroDef {
    /// Its name, between the `$`s (with `(…)` for one taking a value).
    pub name: &'static str,
    pub description: &'static str,
}

const fn m(name: &'static str, description: &'static str) -> MacroDef {
    MacroDef { name, description }
}

/// The macros, IntelliJ's that aren't a language's or a build tool's
/// (its class path, modules and packages are Java's), alphabetically as
/// its Insert Macro list.
pub const MACROS: &[MacroDef] = &[
    m(
        "ClipboardContent",
        "The current contents of the system clipboard",
    ),
    m(
        "ColumnNumber",
        "The column number where the caret is located in the current file",
    ),
    m(
        "ContentRoot",
        "The path to the content root to which the current file belongs",
    ),
    m(
        "FileDir",
        "The absolute path to the directory that contains the current file",
    ),
    m(
        "FileDirName",
        "The name of the directory that contains the current file",
    ),
    m(
        "FileDirPathFromParent(dir)",
        "The current file's directory, from the nearest folder above it named dir",
    ),
    m(
        "FileDirRelativeToProjectRoot",
        "The current file's directory, relative to the project's folder",
    ),
    m("FileEncoding", "The encoding of the current file"),
    m("FileExt", "The extension of the current file"),
    m(
        "FileName",
        "The name of the current file (including all extensions)",
    ),
    m(
        "FileNameWithoutAllExtensions",
        "The name of the current file without any extensions",
    ),
    m(
        "FileNameWithoutExtension",
        "The name of the current file without the last extension",
    ),
    m(
        "FileParentDir",
        "The name of the folder above the current file's directory",
    ),
    m("FilePath", "The absolute path to the current file"),
    m(
        "FilePathRelativeToProjectRoot",
        "The path to the current file relative to the project's folder",
    ),
    m("FilePrompt", "Shows a file dialog to choose a file"),
    m(
        "FileRelativeDir",
        "The current file's directory, relative to the project's folder",
    ),
    m(
        "FileRelativePath",
        "The path to the current file relative to the project's folder",
    ),
    m(
        "LineNumber",
        "The line number where the caret is located in the current file",
    ),
    m("OSName", "The name of the operating system, in lower case"),
    m("Password", "Shows a dialog to type a password"),
    m(
        "PROJECT_DIR",
        "The absolute path to the current project's folder",
    ),
    m(
        "ProjectFileDir",
        "The absolute path to the current project's folder",
    ),
    m("ProjectName", "The name of the current project's folder"),
    m("Prompt", "Shows a dialog to type an arbitrary string"),
    m("SelectedText", "The text currently selected in the editor"),
    m(
        "SelectionEndColumn",
        "The column number where the selection ends",
    ),
    m(
        "SelectionEndLine",
        "The line number where the selection ends",
    ),
    m(
        "SelectionStartColumn",
        "The column number where the selection starts",
    ),
    m(
        "SelectionStartLine",
        "The line number where the selection starts",
    ),
    m("TempDir", "The directory for temporary files"),
    m(
        "UnixSeparators(path)",
        "The path given, with forward slashes as separators",
    ),
    m("USER_HOME", "The user's home directory"),
];

/// What macros stand for: where a tool is run from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    pub project: PathBuf,
    /// The file (the editor's, or the Project view's selection).
    pub file: Option<PathBuf>,
    /// Its encoding (`UTF-8`).
    pub encoding: Option<String>,
    /// The caret: 1-based line and column.
    pub caret: Option<(usize, usize)>,
    /// The selection's text, and its start and end (1-based line and
    /// column), if there's one.
    pub selection: Option<Sel>,
    pub clipboard: Option<String>,
    /// What `$Prompt$`, `$Password$` and `$FilePrompt$` were answered.
    pub prompt: Option<String>,
    pub password: Option<String>,
    pub file_prompt: Option<String>,
}

/// The macros that ask before a tool runs, in the order they're asked.
pub const PROMPTS: [&str; 3] = ["Prompt", "Password", "FilePrompt"];

/// The asking macros in `texts`, each once, in [`PROMPTS`]' order.
pub fn prompts_in(texts: &[&str]) -> Vec<&'static str> {
    PROMPTS
        .iter()
        .copied()
        .filter(|p| texts.iter().any(|t| t.contains(&format!("${p}$"))))
        .collect()
}

fn os_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "mac os x"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .map_or_else(|_| p.display().to_string(), |r| r.display().to_string())
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// What macro `name` (with its value, for one taking one) stands for;
/// `None`: it isn't a macro (left as written).
pub fn value(name: &str, arg: Option<&str>, cx: &Context) -> Option<String> {
    let file = cx.file.as_deref();
    let dir = file.and_then(Path::parent);
    let s = |p: Option<&Path>| p.map_or_else(String::new, |p| p.display().to_string());
    Some(match (name, arg) {
        ("UnixSeparators", Some(a)) => a.replace('\\', "/"),
        ("FileDirPathFromParent", Some(a)) => match dir {
            Some(d) => {
                // The part of the file's folder after the nearest folder
                // named `a` above it.
                let parts: Vec<String> = d
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                match parts.iter().rposition(|p| p == a) {
                    Some(i) => {
                        let rest = parts[i + 1..].join("/");
                        if rest.is_empty() {
                            String::new()
                        } else {
                            format!("{rest}/")
                        }
                    }
                    None => String::new(),
                }
            }
            None => String::new(),
        },
        (_, Some(_)) => return None,
        ("ClipboardContent", _) => cx.clipboard.clone().unwrap_or_default(),
        ("ColumnNumber", _) => cx.caret.map_or_else(String::new, |c| c.1.to_string()),
        ("LineNumber", _) => cx.caret.map_or_else(String::new, |c| c.0.to_string()),
        ("ContentRoot" | "ProjectFileDir" | "PROJECT_DIR", _) => cx.project.display().to_string(),
        ("ProjectName", _) => name_of(&cx.project),
        ("FileDir", _) => s(dir),
        ("FileDirName", _) => dir.map(name_of).unwrap_or_default(),
        ("FileParentDir", _) => dir.and_then(Path::parent).map(name_of).unwrap_or_default(),
        ("FileDirRelativeToProjectRoot" | "FileRelativeDir", _) => {
            dir.map(|d| rel(&cx.project, d)).unwrap_or_default()
        }
        ("FileEncoding", _) => {
            if file.is_some() {
                cx.encoding.clone().unwrap_or_else(|| "UTF-8".into())
            } else {
                String::new()
            }
        }
        ("FileExt", _) => file
            .and_then(Path::extension)
            .map_or_else(String::new, |e| e.to_string_lossy().into_owned()),
        ("FileName", _) => file.map(name_of).unwrap_or_default(),
        ("FileNameWithoutExtension", _) => file
            .and_then(Path::file_stem)
            .map_or_else(String::new, |e| e.to_string_lossy().into_owned()),
        ("FileNameWithoutAllExtensions", _) => {
            let n = file.map(name_of).unwrap_or_default();
            // A leading dot is part of the name (`.bashrc`).
            let start = usize::from(n.starts_with('.'));
            match n[start..].find('.') {
                Some(i) => n[..start + i].to_string(),
                None => n,
            }
        }
        ("FilePath", _) => s(file),
        ("FilePathRelativeToProjectRoot" | "FileRelativePath", _) => {
            file.map(|f| rel(&cx.project, f)).unwrap_or_default()
        }
        ("SelectedText", _) => cx
            .selection
            .as_ref()
            .map_or_else(String::new, |s| s.0.clone()),
        ("SelectionStartLine", _) => sel(cx, |s| s.1.0),
        ("SelectionStartColumn", _) => sel(cx, |s| s.1.1),
        ("SelectionEndLine", _) => sel(cx, |s| s.2.0),
        ("SelectionEndColumn", _) => sel(cx, |s| s.2.1),
        ("OSName", _) => os_name().into(),
        ("TempDir", _) => std::env::temp_dir()
            .display()
            .to_string()
            .trim_end_matches('/')
            .to_string(),
        ("USER_HOME" | "UserHome", _) => std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_default(),
        ("Prompt", _) => cx.prompt.clone().unwrap_or_default(),
        ("Password", _) => cx.password.clone().unwrap_or_default(),
        ("FilePrompt", _) => cx.file_prompt.clone().unwrap_or_default(),
        _ => return None,
    })
}

/// A selection: its text, and its start and end (1-based line, column).
pub type Sel = (String, (usize, usize), (usize, usize));

/// A link an output filter found: its chars, file, line and column.
pub type FoundLink = (Range<usize>, String, Option<u32>, Option<u32>);

fn sel(cx: &Context, f: impl Fn(&Sel) -> usize) -> String {
    cx.selection
        .as_ref()
        .map_or_else(String::new, |s| f(s).to_string())
}

/// `text` with its macros replaced; `$X$` that isn't a macro stays.
pub fn expand(text: &str, cx: &Context) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('$') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('$') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        let (name, arg) = match inner.find('(') {
            Some(i) if inner.ends_with(')') => (&inner[..i], Some(&inner[i + 1..inner.len() - 1])),
            _ => (inner, None),
        };
        let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        match ok.then(|| value(name, arg, cx)).flatten() {
            Some(v) => {
                out.push_str(&v);
                rest = &after[end + 1..];
            }
            None => {
                // Not a macro: the `$` stays, and the next one may start
                // one.
                out.push('$');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A command line's arguments, as IntelliJ's `ParametersList.parse`:
/// spaces separate them, double quotes keep spaces in one (and go), and
/// `\"` is a quote.
pub fn parse_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
                started = true;
            }
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

/// The command a tool runs in `cx`: its program, arguments and folder
/// (the project's when it names none).
pub fn command(tool: &Tool, cx: &Context) -> (String, Vec<String>, PathBuf) {
    let program = expand(tool.program.trim(), cx);
    let args = parse_args(&expand(&tool.arguments, cx));
    let dir = expand(tool.working_dir.trim(), cx);
    let dir = if dir.is_empty() {
        cx.project.clone()
    } else {
        let p = PathBuf::from(&dir);
        if p.is_absolute() {
            p
        } else {
            cx.project.join(p)
        }
    };
    (program, args, dir)
}

// ── Output filters ──────────────────────────────────────────────────────

/// A compiled output filter: where it finds a file, and its line and
/// column.
#[derive(Clone, Debug)]
pub struct OutputFilter {
    re: regex::Regex,
}

/// IntelliJ's `RegexpFilter` parts; a path doesn't start with a space,
/// and a drive letter starts a word (so `error: /a.rs:1` finds `/a.rs`).
const FILE_PATH: &str = r"((?:\b\p{Alphabetic}:)?[0-9a-zA-Z_\-\\./~][0-9 a-zA-Z_\-\\./~]*)";
const NUMBER: &str = "([0-9]+)";

impl OutputFilter {
    /// `regexp` with `$FILE_PATH$`, `$LINE$` and `$COLUMN$` in it (it
    /// needs the first); `None` if it doesn't compile.
    pub fn compile(regexp: &str) -> Option<Self> {
        if !regexp.contains("$FILE_PATH$") {
            return None;
        }
        let re = regexp
            .replace("$FILE_PATH$", &FILE_PATH.replacen('(', "(?P<file>", 1))
            .replace("$LINE$", &NUMBER.replacen('(', "(?P<line>", 1))
            .replace("$COLUMN$", &NUMBER.replacen('(', "(?P<col>", 1));
        regex::Regex::new(&re).ok().map(|re| Self { re })
    }

    /// Its links in `line`: their char ranges (the file to its line and
    /// column), file, line and column.
    pub fn find(&self, line: &str) -> Vec<FoundLink> {
        let chars = |b: usize| line[..b].chars().count();
        self.re
            .captures_iter(line)
            .filter_map(|c| {
                let f = c.name("file")?;
                let l = c.name("line");
                let col = c.name("col");
                let end = [Some(f.end()), l.map(|m| m.end()), col.map(|m| m.end())]
                    .into_iter()
                    .flatten()
                    .max()
                    .unwrap_or(f.end());
                Some((
                    chars(f.start())..chars(end),
                    f.as_str().trim().to_string(),
                    l.and_then(|m| m.as_str().parse().ok()),
                    col.and_then(|m| m.as_str().parse().ok()),
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> Context {
        Context {
            project: PathBuf::from("/work/app"),
            file: Some(PathBuf::from("/work/app/src/net/client.tar.gz")),
            encoding: Some("UTF-8".into()),
            caret: Some((12, 5)),
            selection: Some(("let x".into(), (12, 1), (12, 6))),
            clipboard: Some("copied".into()),
            prompt: Some("typed".into()),
            password: None,
            file_prompt: None,
        }
    }

    #[test]
    fn macros_stand_for_the_context() {
        let c = cx();
        let e = |t: &str| expand(t, &c);
        assert_eq!(e("$FilePath$"), "/work/app/src/net/client.tar.gz");
        assert_eq!(e("$FileDir$"), "/work/app/src/net");
        assert_eq!(e("$FileName$"), "client.tar.gz");
        assert_eq!(e("$FileNameWithoutExtension$"), "client.tar");
        assert_eq!(e("$FileNameWithoutAllExtensions$"), "client");
        assert_eq!(e("$FileExt$"), "gz");
        assert_eq!(e("$FileDirName$"), "net");
        assert_eq!(e("$FileParentDir$"), "src");
        assert_eq!(e("$FileRelativePath$"), "src/net/client.tar.gz");
        assert_eq!(
            e("$FilePathRelativeToProjectRoot$"),
            "src/net/client.tar.gz"
        );
        assert_eq!(e("$FileDirRelativeToProjectRoot$"), "src/net");
        assert_eq!(e("$FileDirPathFromParent(app)$"), "src/net/");
        assert_eq!(e("$UnixSeparators(a\\b\\c)$"), "a/b/c");
        assert_eq!(e("$ProjectFileDir$ $ProjectName$"), "/work/app app");
        assert_eq!(e("$LineNumber$:$ColumnNumber$"), "12:5");
        assert_eq!(e("[$SelectedText$]"), "[let x]");
        assert_eq!(
            e(
                "$SelectionStartLine$.$SelectionStartColumn$-$SelectionEndLine$.$SelectionEndColumn$"
            ),
            "12.1-12.6"
        );
        assert_eq!(e("$ClipboardContent$ $Prompt$"), "copied typed");
        assert_eq!(e("$FileEncoding$"), "UTF-8");
        // Not macros: kept; a lone `$` too.
        assert_eq!(
            e("cost $5 and $NotAMacro$ $FileName$"),
            "cost $5 and $NotAMacro$ client.tar.gz"
        );
        assert_eq!(e("echo $HOME"), "echo $HOME");
        // Without a file: empty.
        let none = Context {
            project: PathBuf::from("/p"),
            ..Default::default()
        };
        assert_eq!(expand("[$FilePath$][$LineNumber$]", &none), "[][]");
        // Every listed macro is known.
        for m in MACROS {
            let name = m.name.split('(').next().unwrap();
            let arg = m.name.contains('(').then_some("x");
            assert!(value(name, arg, &c).is_some(), "{}", m.name);
        }
    }

    #[test]
    fn arguments_split_as_intellij_does() {
        assert_eq!(parse_args("-a  b"), ["-a", "b"]);
        assert_eq!(parse_args(r#""a b" c"#), ["a b", "c"]);
        assert_eq!(parse_args(r#"say \"hi\""#), ["say", "\"hi\""]);
        assert_eq!(parse_args(r#"--x="1 2""#), ["--x=1 2"]);
        assert_eq!(parse_args(r#""""#), [""]);
        assert!(parse_args("   ").is_empty());
        assert_eq!(
            prompts_in(&["$Password$ $Prompt$", "$Prompt$"]),
            ["Prompt", "Password"]
        );
    }

    #[test]
    fn a_command_from_a_tool() {
        let t = Tool {
            name: "Lint".into(),
            program: "eslint".into(),
            arguments: "--fix \"$FilePath$\" -l $LineNumber$".into(),
            working_dir: "".into(),
            ..Default::default()
        };
        let (p, a, d) = command(&t, &cx());
        assert_eq!(p, "eslint");
        assert_eq!(a, ["--fix", "/work/app/src/net/client.tar.gz", "-l", "12"]);
        assert_eq!(d, PathBuf::from("/work/app"), "the project's folder");
        let t = Tool {
            working_dir: "$FileDir$".into(),
            ..t
        };
        assert_eq!(command(&t, &cx()).2, PathBuf::from("/work/app/src/net"));
        assert_eq!(t.action().as_str(), "Tool_External Tools_Lint");
    }

    #[test]
    fn filters_find_files_and_lines() {
        let f = OutputFilter::compile("$FILE_PATH$:$LINE$:$COLUMN$.*").unwrap();
        let found = f.find("error: /work/app/src/a.rs:12:5: bad");
        assert_eq!(found.len(), 1);
        let (r, file, line, col) = &found[0];
        assert_eq!(file, "/work/app/src/a.rs");
        assert_eq!((*line, *col), (Some(12), Some(5)));
        assert_eq!(*r, 7.."error: /work/app/src/a.rs:12:5".len());
        let f = OutputFilter::compile("at $FILE_PATH$ line $LINE$").unwrap();
        let found = f.find("die at /tmp/x.pl line 3.");
        assert_eq!(found[0].1, "/tmp/x.pl");
        assert_eq!(found[0].2, Some(3));
        assert!(OutputFilter::compile("$LINE$ only").is_none());
        assert!(OutputFilter::compile("$FILE_PATH$ (").is_none());
    }

    #[test]
    fn the_file_round_trips_and_reads_intellijs() {
        let xml = r#"<toolSet name="Formatters">
  <tool name="Prettier" description="Format &quot;it&quot;" showInMainMenu="false" showInEditor="true" showInProject="true" showInSearchPopup="true" disabled="false" useConsole="true" showConsoleOnStdOut="false" showConsoleOnStdErr="true" synchronizeAfterRun="true">
    <exec>
      <option name="COMMAND" value="/usr/local/bin/prettier" />
      <option name="PARAMETERS" value="--write $FilePath$" />
      <option name="WORKING_DIRECTORY" value="$ProjectFileDir$" />
    </exec>
    <filter>
      <option name="NAME" value="Paths" />
      <option name="DESCRIPTION" value="" />
      <option name="REGEXP" value="$FILE_PATH$:$LINE$" />
    </filter>
  </tool>
</toolSet>"#;
        let tools = parse(xml).unwrap();
        assert_eq!(tools.len(), 1);
        let t = &tools[0];
        assert_eq!(t.group, "Formatters");
        assert_eq!(t.description, "Format \"it\"");
        assert!(!t.in_main_menu && t.show_on_stderr && t.enabled);
        assert_eq!(t.arguments, "--write $FilePath$");
        assert_eq!(t.filters[0].regexp, "$FILE_PATH$:$LINE$");
        let again = parse(&to_xml(&t.group, &[t])).unwrap();
        assert_eq!(again, tools);
        // Saved a file a group; a group gone, its file goes; other files
        // stay.
        let dir = std::env::temp_dir().join(format!("oxide-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.xml"), "<notes/>").unwrap();
        let mut all = tools.clone();
        all.push(Tool {
            name: "Echo".into(),
            group: "".into(),
            program: "echo".into(),
            ..Default::default()
        });
        save(&dir, &all).unwrap();
        assert!(dir.join("Formatters.xml").exists() && dir.join("Default.xml").exists());
        let (back, bad) = load(&dir);
        assert_eq!(bad.len(), 1, "notes.xml isn't a tool set");
        assert_eq!(back.len(), 2);
        assert!(back.contains(&all[1]) && back.contains(&all[0]));
        save(&dir, &all[1..]).unwrap();
        assert!(!dir.join("Formatters.xml").exists());
        assert!(dir.join("notes.xml").exists(), "not ours: kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Groups whose names differ only in case get files of their own
    /// (D-845): on a file system that ignores case, one overwrote the
    /// other.
    #[test]
    fn groups_differing_in_case_keep_their_own_files() {
        let dir = std::env::temp_dir().join(format!("oxide-tools-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tool = |group: &str, name: &str| Tool {
            name: name.into(),
            group: group.into(),
            program: "echo".into(),
            ..Default::default()
        };
        let all = vec![tool("Tools", "One"), tool("tools", "Two")];
        save(&dir, &all).unwrap();
        let (mut back, bad) = load(&dir);
        assert!(bad.is_empty(), "{bad:?}");
        back.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(back, all, "both groups kept");
        // Saved again: still both (neither file taken for a stale one).
        save(&dir, &all).unwrap();
        assert_eq!(load(&dir).0.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
