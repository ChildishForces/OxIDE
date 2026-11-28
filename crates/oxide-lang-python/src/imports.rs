//! Add import for Python (D-510), which pyright doesn't offer: the name at
//! the caret, if the file doesn't define or import it, from the standard
//! library's common names or from the project's own top-level `def`s,
//! `class`es and assignments (PyCharm's "Import this name"). The import
//! goes after the file's last top-level import, or joins an existing
//! `from M import …` line.

use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_workbench::language::Intention;

/// Names from the standard library: (name, module; `None`: the name is a
/// module, `import name`).
const STDLIB: &[(&str, Option<&str>)] = &[
    ("os", None),
    ("sys", None),
    ("re", None),
    ("json", None),
    ("math", None),
    ("time", None),
    ("random", None),
    ("subprocess", None),
    ("shutil", None),
    ("logging", None),
    ("itertools", None),
    ("functools", None),
    ("collections", None),
    ("typing", None),
    ("asyncio", None),
    ("pathlib", None),
    ("datetime", None),
    ("argparse", None),
    ("tempfile", None),
    ("copy", None),
    ("csv", None),
    ("Path", Some("pathlib")),
    ("PurePath", Some("pathlib")),
    ("dataclass", Some("dataclasses")),
    ("field", Some("dataclasses")),
    ("defaultdict", Some("collections")),
    ("Counter", Some("collections")),
    ("OrderedDict", Some("collections")),
    ("deque", Some("collections")),
    ("namedtuple", Some("collections")),
    ("datetime", Some("datetime")),
    ("date", Some("datetime")),
    ("timedelta", Some("datetime")),
    ("timezone", Some("datetime")),
    ("Enum", Some("enum")),
    ("IntEnum", Some("enum")),
    ("auto", Some("enum")),
    ("partial", Some("functools")),
    ("reduce", Some("functools")),
    ("lru_cache", Some("functools")),
    ("wraps", Some("functools")),
    ("cache", Some("functools")),
    ("ABC", Some("abc")),
    ("abstractmethod", Some("abc")),
    ("Any", Some("typing")),
    ("Optional", Some("typing")),
    ("Union", Some("typing")),
    ("Callable", Some("typing")),
    ("Iterable", Some("typing")),
    ("Iterator", Some("typing")),
    ("Protocol", Some("typing")),
    ("TypeVar", Some("typing")),
    ("Generic", Some("typing")),
    ("Literal", Some("typing")),
    ("cast", Some("typing")),
    ("overload", Some("typing")),
    ("override", Some("typing")),
    ("TYPE_CHECKING", Some("typing")),
    ("chain", Some("itertools")),
    ("groupby", Some("itertools")),
    ("product", Some("itertools")),
    ("contextmanager", Some("contextlib")),
    ("suppress", Some("contextlib")),
    ("StringIO", Some("io")),
    ("BytesIO", Some("io")),
    ("sleep", Some("time")),
    ("pprint", Some("pprint")),
    ("deepcopy", Some("copy")),
    ("uuid4", Some("uuid")),
    ("UUID", Some("uuid")),
];

/// At most this many project files are read for names.
const MAX_FILES: usize = 3000;

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier at byte `at` of `text`.
fn word_at(text: &str, at: usize) -> Option<&str> {
    let at = at.min(text.len());
    let start = text[..at].rfind(|c: char| !is_word(c)).map_or(0, |i| i + 1);
    let end = text[at..]
        .find(|c: char| !is_word(c))
        .map_or(text.len(), |i| at + i);
    let w = &text[start..end];
    (!w.is_empty() && !w.starts_with(|c: char| c.is_ascii_digit())).then_some(w)
}

/// Whether `line` (trimmed) defines or imports `name`.
fn defines(line: &str, name: &str) -> bool {
    let t = line.trim_start();
    let after = |p: &str| {
        t.strip_prefix(p)
            .is_some_and(|r| r.starts_with(name) && !r[name.len()..].starts_with(is_word))
    };
    if after("def ") || after("class ") || after("async def ") {
        return true;
    }
    if t.starts_with(name)
        && t[name.len()..].trim_start().starts_with('=')
        && !t[name.len()..].trim_start().starts_with("==")
    {
        return true;
    }
    (t.starts_with("import ") || t.starts_with("from "))
        && t.split(|c: char| !is_word(c)).any(|w| w == name)
}

/// A top-level definition of `name` in `text`.
fn defines_top_level(text: &str, name: &str) -> bool {
    text.lines()
        .filter(|l| !l.starts_with([' ', '\t']))
        .any(|l| {
            let t = l;
            (t.starts_with("def ")
                || t.starts_with("class ")
                || t.starts_with("async def ")
                || t.starts_with(name))
                && defines(t, name)
                && !t.starts_with("import ")
                && !t.starts_with("from ")
        })
}

/// The project's root for `file`: the nearest folder above it with
/// `pyproject.toml`, `setup.py`, `setup.cfg` or `.git`; else its folder.
fn root_of(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new("."));
    dir.ancestors()
        .find(|d| {
            ["pyproject.toml", "setup.py", "setup.cfg", ".git"]
                .iter()
                .any(|m| d.join(m).exists())
        })
        .unwrap_or(dir)
        .to_path_buf()
}

/// `root`-relative module of a file (`pkg/mod.py` → `pkg.mod`; a `src/`
/// layout's `src.` left off).
fn module_of(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?.with_extension("");
    let mut parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.last().is_some_and(|p| p == "__init__") {
        parts.pop();
    }
    if parts.first().is_some_and(|p| p == "src") && !root.join("src/__init__.py").exists() {
        parts.remove(0);
    }
    (!parts.is_empty()).then(|| parts.join("."))
}

/// Modules in the project (other than `file`) that define `name` at the
/// top level.
fn project_modules(file: &Path, name: &str) -> Vec<String> {
    let root = root_of(file);
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    let mut read = 0;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if !fname.starts_with('.')
                    && ![
                        "venv",
                        "node_modules",
                        "__pycache__",
                        "site-packages",
                        "build",
                        "dist",
                    ]
                    .contains(&fname.as_str())
                {
                    stack.push(p);
                }
            } else if fname.ends_with(".py") && p != file {
                read += 1;
                if read > MAX_FILES {
                    return out;
                }
                if let Ok(t) = std::fs::read_to_string(&p)
                    && defines_top_level(&t, name)
                    && let Some(m) = module_of(&root, &p)
                {
                    out.push(m);
                }
            }
        }
    }
    out.sort();
    out
}

/// Where a new import goes: after the last top-level import line (and its
/// continuation), else after a module docstring, else at the start.
fn insert_at(text: &str) -> usize {
    let mut at = 0;
    let mut pos = 0;
    let mut in_parens = false;
    for line in text.split_inclusive('\n') {
        let t = line.trim_end();
        if in_parens {
            if t.contains(')') {
                in_parens = false;
                at = pos + line.len();
            }
        } else if t.starts_with("import ") || t.starts_with("from ") {
            in_parens = t.contains('(') && !t.contains(')');
            at = pos + line.len();
        }
        pos += line.len();
    }
    if at == 0 && (text.starts_with("\"\"\"") || text.starts_with("'''")) {
        let q = &text[..3];
        if let Some(end) = text[3..].find(q) {
            let e = 3 + end + 3;
            return text[e..].find('\n').map_or(text.len(), |i| e + i + 1);
        }
    }
    at
}

/// The edit importing `name` (from `module`, or the module itself).
fn import_edit(text: &str, name: &str, module: Option<&str>) -> (Range<usize>, String) {
    if let Some(m) = module {
        // Join `from m import a, b` (one line, no parentheses).
        let prefix = format!("from {m} import ");
        let mut pos = 0;
        for line in text.split_inclusive('\n') {
            let t = line.trim_end_matches(['\n', '\r']);
            if t.starts_with(&prefix) && !t.contains('(') && !t.contains('\\') {
                let end = pos + t.len();
                return (end..end, format!(", {name}"));
            }
            pos += line.len();
        }
    }
    let at = insert_at(text);
    let line = match module {
        Some(m) => format!("from {m} import {name}\n"),
        None => format!("import {name}\n"),
    };
    (at..at, line)
}

/// Add import intentions at `at` in `file`'s `text`.
pub fn find(file: &Path, text: &str, at: Range<usize>) -> Vec<Intention> {
    let Some(name) = word_at(text, at.start) else {
        return Vec::new();
    };
    // Defined or imported here already, or a keyword-ish lower word that
    // isn't a stdlib module.
    if text.lines().any(|l| defines(l, name)) {
        return Vec::new();
    }
    let mut out: Vec<Intention> = Vec::new();
    let mut push = |module: Option<&str>| {
        let title = match module {
            Some(m) => format!("Import '{name}' from {m}"),
            None => format!("Import '{name}'"),
        };
        if out.iter().any(|i| i.title == title) {
            return;
        }
        out.push(Intention {
            id: "import",
            title,
            edits: vec![import_edit(text, name, module)],
            caret: None,
        });
    };
    for m in project_modules(file, name) {
        push(Some(&m));
    }
    for (n, m) in STDLIB {
        if *n == name {
            push(*m);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::intentions_query::apply;

    fn titles(found: &[Intention]) -> Vec<&str> {
        found.iter().map(|i| i.title.as_str()).collect()
    }

    #[test]
    fn stdlib_names_import_after_the_last_import() {
        let text = "\"\"\"Doc.\"\"\"\nimport os\nfrom x import (\n    a,\n)\n\np = Path('.')\n";
        let at = text.find("Path").unwrap() + 1;
        let found = find(Path::new("/nowhere/m.py"), text, at..at);
        assert_eq!(titles(&found), ["Import 'Path' from pathlib"]);
        assert_eq!(
            apply(text, &found[0].edits),
            "\"\"\"Doc.\"\"\"\nimport os\nfrom x import (\n    a,\n)\nfrom pathlib import Path\n\np = Path('.')\n"
        );
        // After a docstring when there are no imports; a module imported
        // whole; `datetime` both ways.
        let t2 = "'''Doc.'''\nx = json.dumps(1)\n";
        let at = t2.find("json").unwrap();
        let f2 = find(Path::new("/nowhere/m.py"), t2, at..at);
        assert_eq!(
            apply(t2, &f2[0].edits),
            "'''Doc.'''\nimport json\nx = json.dumps(1)\n"
        );
        let t3 = "d = datetime.now()\n";
        let at = t3.find("datetime").unwrap();
        let f3 = find(Path::new("/nowhere/m.py"), t3, at..at);
        assert_eq!(
            titles(&f3),
            ["Import 'datetime'", "Import 'datetime' from datetime"]
        );
    }

    #[test]
    fn an_existing_from_import_is_joined_and_known_names_skipped() {
        let text = "from typing import Any\n\ndef f(x: Optional[int]) -> Any: ...\n";
        let at = text.find("Optional").unwrap();
        let found = find(Path::new("/nowhere/m.py"), text, at..at);
        assert_eq!(
            apply(text, &found[0].edits),
            "from typing import Any, Optional\n\ndef f(x: Optional[int]) -> Any: ...\n"
        );
        let at = text.find("Any:").unwrap();
        assert!(
            find(Path::new("/nowhere/m.py"), text, at..at).is_empty(),
            "imported"
        );
        let t = "class Path: pass\np = Path()\n";
        let at = t.rfind("Path").unwrap();
        assert!(
            find(Path::new("/nowhere/m.py"), t, at..at).is_empty(),
            "defined here"
        );
    }

    #[test]
    fn the_projects_own_names_import_from_their_modules() {
        let root = std::env::temp_dir().join(format!(
            "oxide-py-import-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/app/util")).unwrap();
        std::fs::write(root.join("pyproject.toml"), "").unwrap();
        std::fs::write(root.join("src/app/__init__.py"), "").unwrap();
        std::fs::write(
            root.join("src/app/util/__init__.py"),
            "def helper():\n    pass\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/app/models.py"),
            "class Box:\n    def helper(self): ...\n",
        )
        .unwrap();
        let main = root.join("src/app/main.py");
        let text = "x = helper()\nb = Box()\n";
        std::fs::write(&main, text).unwrap();
        let found = find(&main, text, 5..5);
        assert_eq!(
            titles(&found),
            ["Import 'helper' from app.util"],
            "not the method"
        );
        let at = text.find("Box").unwrap();
        assert_eq!(
            titles(&find(&main, text, at..at)),
            ["Import 'Box' from app.models"]
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
