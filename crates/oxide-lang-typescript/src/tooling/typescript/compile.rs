//! Compiling TypeScript (S25, IntelliJ's TypeScript tool window and
//! Compile actions): the project's `tsc` (or TypeScript 7's `tsgo`) run on
//! its tsconfig.json. **Compile TypeScript** builds it (Build ▸ Build
//! Project, the Build window listing the errors); **Recompile on
//! changes** does so after a TypeScript file is saved; the Problems
//! window's **TypeScript** tab lists the whole project's errors
//! (`--noEmit`), not only the open files' the server reports; New ▸
//! tsconfig.json.

use std::path::{Path, PathBuf};

use oxide_ui::Waker;
use oxide_ui::kit::Action;
use oxide_workbench::builds::{BuildCommand, BuildLine, BuildMessage, BuildOutput};
use oxide_workbench::profile::{BackgroundTask, ProblemsTab, RunConfig};
use oxide_workbench::settings::{SettingDef, Settings};

pub const COMPILE: Action = Action::new("typescript.compile");
pub const ON_CHANGES: &str = "typescript.recompile_on_changes";

pub fn settings(page: &'static str) -> Vec<SettingDef> {
    vec![SettingDef::bool(ON_CHANGES, "Recompile on changes", page, false)
        .help("Compile the project with tsc each time a TypeScript file is saved (the project's tsconfig.json).")
        .section("Compiler")]
}

/// The project's compiler: `node_modules/.bin`'s `tsc` or `tsgo`, nearest
/// first, else one on the `PATH`.
pub fn compiler(root: &Path) -> Option<PathBuf> {
    for d in root.ancestors() {
        for name in ["tsgo", "tsc"] {
            let p = d.join("node_modules/.bin").join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .flat_map(|d| [d.join("tsgo"), d.join("tsc")])
        .find(|p| p.is_file())
}

/// `tsc -p .` (`--noEmit` to check only), its messages plain.
pub fn command(root: &Path, check_only: bool) -> Option<RunConfig> {
    if !root.join("tsconfig.json").is_file() {
        return None;
    }
    let tsc = compiler(root)?;
    let mut args = vec![
        "-p".to_string(),
        ".".into(),
        "--pretty".into(),
        "false".into(),
    ];
    if check_only {
        args.push("--noEmit".into());
    }
    Some(RunConfig {
        name: "tsc".into(),
        program: tsc.display().to_string(),
        args,
        cwd: root.to_path_buf(),
        env: Vec::new(),
        ..Default::default()
    })
}

/// `src/a.ts(3,5): error TS2322: Type … .`: its file (from `root`),
/// 0-based line and column, whether it's an error, and the message.
pub fn parse_line(line: &str, root: &Path) -> Option<(PathBuf, usize, usize, bool, String)> {
    let open = line.find('(')?;
    let close = open + line[open..].find("):")?;
    let (file, pos) = (&line[..open], &line[open + 1..close]);
    let (l, c) = pos.split_once(',')?;
    let (l, c): (usize, usize) = (l.trim().parse().ok()?, c.trim().parse().ok()?);
    let rest = line[close + 2..].trim();
    let (kind, msg) = rest.split_once(' ')?;
    let error = match kind {
        "error" => true,
        "warning" => false,
        _ => return None,
    };
    let path = Path::new(file);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    Some((
        path,
        l.saturating_sub(1),
        c.saturating_sub(1),
        error,
        msg.trim().to_string(),
    ))
}

/// The Build window's reading of tsc's output.
struct Reader {
    root: PathBuf,
}

impl BuildOutput for Reader {
    fn line(&mut self, line: &str) -> Vec<BuildLine> {
        let mut out = vec![BuildLine::Text(format!("{line}\n"))];
        if let Some((file, l, c, error, msg)) = parse_line(line, &self.root) {
            out.push(BuildLine::Message(BuildMessage {
                severity: if error {
                    oxide_workbench::builds::Severity::Error
                } else {
                    oxide_workbench::builds::Severity::Warning
                },
                title: msg,
                file: Some(file),
                line: l,
                col: c,
                rendered: line.to_string(),
                fixes: Vec::new(),
            }));
        }
        out
    }
}

/// Build ▸ Build Project, for a project with a tsconfig.json.
pub fn build(root: &Path) -> Option<BuildCommand> {
    let config = command(root, false)?;
    let r = root.to_path_buf();
    let name = root
        .file_name()
        .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    Some(BuildCommand {
        title: format!("Compile {name}"),
        config,
        reader: Some(std::rc::Rc::new(move || {
            Box::new(Reader { root: r.clone() })
        })),
        steps: Vec::new(),
    })
}

/// What `tsc --noEmit` says, by file.
pub fn problems(out: &str, root: &Path) -> Vec<(PathBuf, Vec<oxide_lsp::Diagnostic>)> {
    use oxide_lsp::{Diagnostic, Position, Range, Severity};
    let mut by_file: Vec<(PathBuf, Vec<Diagnostic>)> = Vec::new();
    let mut last: Option<(usize, usize)> = None;
    for line in out.lines() {
        // Continuation lines (a type's elaboration) join the message above.
        if line.starts_with(' ')
            && let Some((f, d)) = last
        {
            let msg = &mut by_file[f].1[d].message;
            msg.push('\n');
            msg.push_str(line.trim());
            continue;
        }
        let Some((file, l, c, error, msg)) = parse_line(line, root) else {
            last = None;
            continue;
        };
        let at = Position {
            line: l as u32,
            character: c as u32,
        };
        let d = Diagnostic {
            range: Range { start: at, end: at },
            severity: if error {
                Severity::Error
            } else {
                Severity::Warning
            },
            message: msg,
            code: None,
            source: Some("tsc".into()),
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        };
        let f = match by_file.iter().position(|(p, _)| *p == file) {
            Some(f) => f,
            None => {
                by_file.push((file, Vec::new()));
                by_file.len() - 1
            }
        };
        by_file[f].1.push(d);
        last = Some((f, by_file[f].1.len() - 1));
    }
    by_file
}

/// The Problems window's TypeScript tab: the whole project checked.
pub fn problems_tab() -> ProblemsTab {
    ProblemsTab {
        title: "TypeScript",
        prepare: std::rc::Rc::new(|_: &Settings, root: &Path| {
            let root = root.to_path_buf();
            Box::new(move || {
                let Some(c) = command(&root, true) else {
                    return Vec::new();
                };
                let Ok(out) = std::process::Command::new(&c.program)
                    .args(&c.args)
                    .current_dir(&c.cwd)
                    .output()
                else {
                    return Vec::new();
                };
                problems(&String::from_utf8_lossy(&out.stdout), &root)
            })
        }),
    }
}

/// Compile TypeScript, and recompiling on changes.
pub struct CompileTask {
    root: PathBuf,
    on_changes: bool,
    builds: Vec<BuildCommand>,
}

impl CompileTask {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            on_changes: false,
            builds: Vec::new(),
        }
    }
}

/// Whether a changed file is the project's TypeScript (not a package's or
/// an output).
pub fn is_source(p: &Path) -> bool {
    let ts = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e, "ts" | "tsx" | "mts" | "cts"));
    ts && !p.to_string_lossy().ends_with(".d.ts")
        && !p.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some("node_modules" | "dist" | "build" | "out")
            )
        })
}

impl BackgroundTask for CompileTask {
    fn start(&mut self, _waker: Waker) {}

    fn poll(&mut self, _tree: &mut oxide_ui::kit::WidgetTree) -> Option<String> {
        None
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action != COMPILE {
            return false;
        }
        if let Some(b) = build(&self.root) {
            self.builds.push(b);
            waker.wake();
        }
        true
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.on_changes = settings.bool(ON_CHANGES);
    }

    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        if self.on_changes
            && self.builds.is_empty()
            && paths.iter().any(|p| is_source(p))
            && let Some(b) = build(&self.root)
        {
            self.builds.push(b);
            waker.wake();
        }
    }

    fn take_builds(&mut self) -> Vec<BuildCommand> {
        std::mem::take(&mut self.builds)
    }
}

/// New ▸ tsconfig.json.
pub fn new_tsconfig(dir: &Path, _name: &str, _kind: usize) -> Result<Vec<PathBuf>, String> {
    let file = dir.join("tsconfig.json");
    if file.exists() {
        return Err(format!("{} exists already", file.display()));
    }
    std::fs::write(
        &file,
        "{\n  \"compilerOptions\": {\n    \"target\": \"es2022\",\n    \"module\": \"nodenext\",\n    \"moduleResolution\": \"nodenext\",\n    \"strict\": true,\n    \"outDir\": \"dist\",\n    \"skipLibCheck\": true\n  },\n  \"include\": [\"src\"]\n}\n",
    )
    .map_err(|e| e.to_string())?;
    Ok(vec![file])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tsc_output_read() {
        let root = Path::new("/p");
        let out = "src/a.ts(3,5): error TS2322: Type 'string' is not assignable to type 'number'.\nsrc/b.ts(10,1): error TS2304: Cannot find name 'x'.\n  Did you mean 'y'?\nnot a message\n";
        let by = problems(out, root);
        assert_eq!(by.len(), 2);
        assert_eq!(by[0].0, Path::new("/p/src/a.ts"));
        assert_eq!(
            (
                by[0].1[0].range.start.line,
                by[0].1[0].range.start.character
            ),
            (2, 4)
        );
        assert_eq!(
            by[1].1[0].message,
            "TS2304: Cannot find name 'x'.\nDid you mean 'y'?"
        );
        assert!(is_source(Path::new("/p/src/a.ts")));
        assert!(!is_source(Path::new("/p/node_modules/x/a.ts")));
        assert!(!is_source(Path::new("/p/src/a.d.ts")));
        let mut r = Reader { root: root.into() };
        assert!(matches!(
            r.line("src/a.ts(1,1): error TS1: x")[1],
            BuildLine::Message(_)
        ));
    }

    /// The real compiler, where the project's tsc can be found (else
    /// nothing to check).
    #[test]
    fn compiles_for_real() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-tsc-{stamp}"));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        if compiler(&dir).is_none() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        new_tsconfig(&dir, "", 0).unwrap();
        std::fs::write(
            dir.join("src/a.ts"),
            "const n: number = \"x\";\nexport {};\n",
        )
        .unwrap();
        let c = command(&dir, true).unwrap();
        let out = std::process::Command::new(&c.program)
            .args(&c.args)
            .current_dir(&c.cwd)
            .output()
            .unwrap();
        let by = problems(&String::from_utf8_lossy(&out.stdout), &dir);
        assert_eq!(by.len(), 1, "{}", String::from_utf8_lossy(&out.stdout));
        assert!(by[0].1[0].message.contains("TS2322"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
