//! OxIDE's Markdown language server (D-671), run in process
//! (`oxide_lsp::register_in_process`): links to files and headings
//! complete, go to their target, are found as a heading's usages and
//! follow it when it's renamed, and links follow files that move.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_lsp::{path_to_uri, read_message, uri_to_path, write_message};
use serde_json::{Value, json};

use crate::links::{self, Doc, Link, LinkKind};

/// The command that starts it.
pub const COMMAND: &str = "oxide-markdown";

/// Edits by file, each with the text they were made for.
type FileEdits = HashMap<PathBuf, (String, Vec<(Range<usize>, String)>)>;

/// Folders never searched for documents.
const SKIPPED: &[&str] = &["node_modules", "target", "build", "dist", "out", "vendor"];

/// The most documents read for a search.
const MAX_FILES: usize = 20_000;

/// Serve one client until it says `exit` or its input ends.
pub fn serve(input: Box<dyn Read + Send>, output: Box<dyn Write + Send>) {
    let mut r = BufReader::new(input);
    let mut w = output;
    let mut s = Server::default();
    while let Ok(Some(msg)) = read_message(&mut r) {
        let Some(method) = msg["method"].as_str() else {
            continue; // an answer to us: we ask nothing
        };
        if method == "exit" {
            return;
        }
        let answer = s.handle(method, &msg["params"]);
        if let Some(id) = msg.get("id") {
            let reply = match answer {
                Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                None => json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": format!("{method} isn't supported") },
                }),
            };
            if write_message(&mut w, &reply).is_err() {
                return;
            }
        }
    }
}

#[derive(Default)]
pub struct Server {
    root: PathBuf,
    /// Open documents' text, by path.
    open: HashMap<PathBuf, String>,
    /// Formatting settings (D-679), from the client's.
    pub settings: Value,
    /// The documents on disk and their text, read once and kept until
    /// the client says they changed (D-688).
    disk: RefCell<Disk>,
}

/// What the server read from the disk: the project's documents (`None`
/// until listed, or after files came or went) and their text.
#[derive(Default)]
struct Disk {
    files: Option<Vec<PathBuf>>,
    texts: HashMap<PathBuf, Option<String>>,
    /// How many times the project was walked (for tests).
    walks: usize,
}

/// A place in a document a request is about.
enum Target {
    /// A heading: its file and anchor.
    Heading(PathBuf, String),
    /// A file, as a link's path names it.
    File(PathBuf),
    /// A reference label in a document.
    Label(PathBuf, String),
}

impl Server {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            ..Default::default()
        }
    }

    pub fn handle(&mut self, method: &str, p: &Value) -> Option<Value> {
        Some(match method {
            "initialize" => {
                if let Some(root) = p["rootUri"].as_str().and_then(uri_to_path) {
                    self.root = root;
                }
                self.settings = p["initializationOptions"].clone();
                json!({
                    "capabilities": {
                        "textDocumentSync": { "openClose": true, "change": 2 },
                        "completionProvider": { "triggerCharacters": ["(", "/", "#", "["] },
                        "definitionProvider": true,
                        "referencesProvider": true,
                        "renameProvider": { "prepareProvider": true },
                        "documentFormattingProvider": true,
                        "documentRangeFormattingProvider": true,
                        "workspace": {
                            "fileOperations": {
                                "willRename": { "filters": [{ "pattern": { "glob": "**/*" } }] },
                            },
                        },
                    },
                    "serverInfo": { "name": "OxIDE Markdown" },
                })
            }
            "shutdown" => Value::Null,
            "workspace/didChangeConfiguration" => {
                if !p["settings"].is_null() {
                    self.settings = p["settings"].clone();
                }
                return None;
            }
            "workspace/didChangeWatchedFiles" => {
                self.files_changed(p);
                return None;
            }
            "textDocument/didOpen" => {
                if let Some(path) = uri(&p["textDocument"]) {
                    let text = p["textDocument"]["text"].as_str().unwrap_or("").to_string();
                    self.open.insert(path, text);
                }
                return None;
            }
            "textDocument/didChange" => {
                if let Some(path) = uri(&p["textDocument"])
                    && let Some(text) = self.open.get_mut(&path)
                {
                    for c in p["contentChanges"].as_array().into_iter().flatten() {
                        apply_change(text, c);
                    }
                }
                return None;
            }
            "textDocument/didClose" => {
                if let Some(path) = uri(&p["textDocument"]) {
                    // Saved or not, the disk's text is read again.
                    self.disk.borrow_mut().texts.remove(&path);
                    self.open.remove(&path);
                }
                return None;
            }
            "textDocument/completion" => {
                let (path, text, at) = self.at(p)?;
                Value::Array(self.complete(&path, &text, at))
            }
            "textDocument/definition" => {
                let (path, text, at) = self.at(p)?;
                self.definition(&path, &text, at).unwrap_or(Value::Null)
            }
            "textDocument/references" => {
                let (path, text, at) = self.at(p)?;
                let declaration = p["context"]["includeDeclaration"].as_bool().unwrap_or(true);
                Value::Array(self.references(&path, &text, at, declaration))
            }
            "textDocument/prepareRename" => {
                let (path, text, at) = self.at(p)?;
                self.prepare_rename(&path, &text, at).unwrap_or(Value::Null)
            }
            "textDocument/rename" => {
                let (path, text, at) = self.at(p)?;
                let name = p["newName"].as_str().unwrap_or("");
                self.rename(&path, &text, at, name).unwrap_or(Value::Null)
            }
            // Reformat Code (D-679).
            "textDocument/formatting" | "textDocument/rangeFormatting" => {
                let path = uri(&p["textDocument"])?;
                let text = self.text(&path)?;
                let range = p
                    .get("range")
                    .map(|r| offset(&text, &r["start"])..offset(&text, &r["end"]));
                let style = crate::format::Style::from_settings(&self.settings);
                Value::Array(
                    crate::format::format(&text, range, &style)
                        .into_iter()
                        .map(|(r, t)| json!({ "range": range_json(&text, r), "newText": t }))
                        .collect(),
                )
            }
            "workspace/willRenameFiles" => {
                let files: Vec<(PathBuf, PathBuf)> = p["files"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| {
                        Some((
                            uri_to_path(f["oldUri"].as_str()?)?,
                            uri_to_path(f["newUri"].as_str()?)?,
                        ))
                    })
                    .collect();
                self.files_renamed(&files)
            }
            _ => return None,
        })
    }

    /// A position request's document (path and text) and byte offset.
    fn at(&self, p: &Value) -> Option<(PathBuf, String, usize)> {
        let path = uri(&p["textDocument"])?;
        let text = self.text(&path)?;
        let at = offset(&text, &p["position"]);
        Some((path, text, at))
    }

    /// A document's text: as open, else from the disk (read once, kept
    /// until it changes).
    fn text(&self, path: &Path) -> Option<String> {
        if let Some(t) = self.open.get(path) {
            return Some(t.clone());
        }
        self.disk
            .borrow_mut()
            .texts
            .entry(path.to_path_buf())
            .or_insert_with(|| std::fs::read_to_string(path).ok())
            .clone()
    }

    /// Files changed on disk (`workspace/didChangeWatchedFiles`): their
    /// text read again, and the list of documents made again when one
    /// came or went.
    fn files_changed(&self, p: &Value) {
        let mut disk = self.disk.borrow_mut();
        for c in p["changes"].as_array().into_iter().flatten() {
            let Some(path) = c["uri"].as_str().and_then(uri_to_path) else {
                continue;
            };
            disk.texts.retain(|k, _| !k.starts_with(&path));
            let listed = disk
                .files
                .as_ref()
                .is_some_and(|f| f.binary_search(&path).is_ok());
            let kind = c["type"].as_u64().unwrap_or(2);
            // Created or deleted, or changed but not a document we know (a
            // new one, or a folder).
            if kind != 2 || !listed {
                disk.files = None;
            }
        }
    }

    /// Whether `root` may be searched: never the home folder or one
    /// above it (a `.git` there made it the repository root).
    fn searchable(root: &Path) -> bool {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        root.parent().is_some() && !home.is_some_and(|h| h.starts_with(root))
    }

    /// The project's Markdown documents (open ones too), sorted.
    fn documents(&self) -> Vec<PathBuf> {
        let mut disk = self.disk.borrow_mut();
        if disk.files.is_none() {
            disk.walks += 1;
            let mut found: HashSet<PathBuf> = HashSet::new();
            let mut stack = if Self::searchable(&self.root) {
                vec![self.root.clone()]
            } else {
                Vec::new()
            };
            'walk: while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for e in entries.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let Ok(kind) = e.file_type() else { continue };
                    if kind.is_dir() {
                        if !name.starts_with('.') && !SKIPPED.contains(&name.as_str()) {
                            stack.push(e.path());
                        }
                    } else if crate::is_markdown(&e.path()) {
                        found.insert(e.path());
                        if found.len() >= MAX_FILES {
                            break 'walk;
                        }
                    }
                }
            }
            let mut files: Vec<PathBuf> = found.into_iter().collect();
            files.sort();
            disk.files = Some(files);
        }
        let mut out: HashSet<PathBuf> = self.open.keys().cloned().collect();
        out.extend(disk.files.iter().flatten().cloned());
        let mut out: Vec<PathBuf> = out.into_iter().collect();
        out.sort();
        out
    }

    /// The link around byte `at`, if any.
    fn link_at(doc: &Doc, at: usize) -> Option<&Link> {
        doc.links
            .iter()
            .find(|l| l.range.start <= at && at <= l.range.end)
    }

    /// What's at byte `at` of the document at `path`.
    fn target_at(&self, path: &Path, text: &str, at: usize) -> Option<Target> {
        let doc = links::parse(text);
        let line = text[..at.min(text.len())].matches('\n').count();
        // A link first: one in a heading is followed, not the heading
        // (D-688).
        let Some(link) = Self::link_at(&doc, at) else {
            let h = doc
                .headings
                .iter()
                .find(|h| h.line == line || (h.text_range.start <= at && at <= h.text_range.end))?;
            return Some(Target::Heading(path.to_path_buf(), h.anchor.clone()));
        };
        if let Some((label, r)) = &link.label
            && (r.start <= at && at <= r.end || link.kind == LinkKind::Reference)
            && !(link.kind == LinkKind::Definition && at >= link.dest_range.start)
        {
            return Some(Target::Label(
                path.to_path_buf(),
                links::normalize_label(label),
            ));
        }
        let dest = doc.dest_of(link)?;
        if !links::is_local(dest) {
            return None;
        }
        let (p, anchor) = match dest.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (dest, None),
        };
        let file = links::resolve(path, &self.root, p).unwrap_or_else(|| path.to_path_buf());
        Some(match anchor {
            Some(a) if !a.is_empty() => Target::Heading(file, links::decode(a).to_lowercase()),
            _ => Target::File(file),
        })
    }

    fn definition(&self, path: &Path, text: &str, at: usize) -> Option<Value> {
        let doc = links::parse(text);
        let link = Self::link_at(&doc, at)?;
        // A reference: its definition (from its label), else where the
        // definition goes.
        if link.kind == LinkKind::Reference
            && let Some((label, r)) = &link.label
            && r.start <= at
            && at <= r.end
            && let Some(def) = doc.definition(label)
        {
            return Some(location(path, text, def.range.clone()));
        }
        match self.target_at(path, text, at)? {
            Target::Heading(file, anchor) => {
                let t = self.text(&file)?;
                let h = links::parse(&t).heading(&anchor)?.clone();
                Some(location(&file, &t, h.text_range))
            }
            Target::File(file) => file
                .is_file()
                .then(|| location(&file, "", 0..0))
                .or_else(|| file.is_dir().then(|| location(&file, "", 0..0))),
            Target::Label(_, label) => {
                let def = doc.definition(&label)?;
                Some(location(path, text, def.range.clone()))
            }
        }
    }

    /// The links to `target` in every document, as (file, text, range).
    fn usages(&self, target: &Target) -> Vec<(PathBuf, String, Range<usize>)> {
        let mut out = Vec::new();
        let files = match target {
            Target::Label(file, _) => vec![file.clone()],
            _ => self.documents(),
        };
        for file in files {
            let Some(text) = self.text(&file) else {
                continue;
            };
            let doc = links::parse(&text);
            for link in &doc.links {
                match target {
                    Target::Label(_, label) => {
                        if let Some((l, r)) = &link.label
                            && links::normalize_label(l) == *label
                        {
                            out.push((file.clone(), text.clone(), r.clone()));
                        }
                    }
                    Target::Heading(to, anchor) => {
                        if link.kind == LinkKind::Reference || !links::is_local(&link.dest) {
                            continue;
                        }
                        let (p, _) = link.path();
                        let resolved =
                            links::resolve(&file, &self.root, p).unwrap_or_else(|| file.clone());
                        if resolved == *to
                            && let Some((a, r)) = link.anchor()
                            && links::decode(a).to_lowercase() == *anchor
                        {
                            out.push((file.clone(), text.clone(), r));
                        }
                    }
                    Target::File(to) => {
                        if link.kind == LinkKind::Reference || !links::is_local(&link.dest) {
                            continue;
                        }
                        let (p, r) = link.path();
                        if links::resolve(&file, &self.root, p).as_ref() == Some(to) {
                            out.push((file.clone(), text.clone(), r));
                        }
                    }
                }
            }
        }
        out
    }

    fn references(&self, path: &Path, text: &str, at: usize, declaration: bool) -> Vec<Value> {
        let Some(target) = self.target_at(path, text, at) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if declaration {
            match &target {
                Target::Heading(file, anchor) => {
                    if let Some(t) = self.text(file)
                        && let Some(h) = links::parse(&t).heading(anchor)
                    {
                        out.push(location(file, &t, h.text_range.clone()));
                    }
                }
                Target::Label(file, label) => {
                    if let Some(t) = self.text(file)
                        && let Some(d) = links::parse(&t).definition(label)
                        && let Some((_, r)) = &d.label
                    {
                        out.push(location(file, &t, r.clone()));
                    }
                }
                Target::File(_) => {}
            }
        }
        for (file, t, r) in self.usages(&target) {
            let l = location(&file, &t, r);
            if !out.contains(&l) {
                out.push(l);
            }
        }
        out
    }

    fn prepare_rename(&self, path: &Path, text: &str, at: usize) -> Option<Value> {
        let doc = links::parse(text);
        match self.target_at(path, text, at)? {
            Target::Heading(file, anchor) => {
                let t = self.text(&file)?;
                let h = links::parse(&t).heading(&anchor)?.clone();
                // On the heading itself, its text; on a link, the anchor.
                let range = if file == path {
                    doc.headings
                        .iter()
                        .find(|x| x.anchor == h.anchor)
                        .filter(|x| {
                            let line = text[..at.min(text.len())].matches('\n').count();
                            x.line == line
                        })
                        .map(|x| x.text_range.clone())
                } else {
                    None
                };
                let range = match range {
                    Some(r) => r,
                    None => {
                        let link = Self::link_at(&doc, at)?;
                        link.anchor()?.1
                    }
                };
                Some(json!({ "range": range_json(text, range), "placeholder": h.text }))
            }
            Target::Label(_, label) => {
                let link = Self::link_at(&doc, at)?;
                let (_, r) = link.label.as_ref()?;
                Some(json!({ "range": range_json(text, r.clone()), "placeholder": label }))
            }
            Target::File(_) => None,
        }
    }

    fn rename(&self, path: &Path, text: &str, at: usize, name: &str) -> Option<Value> {
        let target = self.target_at(path, text, at)?;
        let mut edits: FileEdits = HashMap::new();
        let mut add = |file: &Path, t: &str, r: Range<usize>, new: String| {
            edits
                .entry(file.to_path_buf())
                .or_insert_with(|| (t.to_string(), Vec::new()))
                .1
                .push((r, new));
        };
        match &target {
            Target::Heading(file, anchor) => {
                let t = self.text(file)?;
                let doc = links::parse(&t);
                let h = doc.heading(anchor)?.clone();
                add(file, &t, h.text_range.clone(), name.to_string());
                // An explicit id (`{#id}`) stays, and so do the links to
                // it (D-688).
                if h.explicit_id {
                    return Some(workspace_edit(edits));
                }
                // The new anchor: as GitHub would number it among the
                // document's other headings.
                let mut taken: Vec<String> = doc
                    .headings
                    .iter()
                    .filter(|x| x.line != h.line)
                    .map(|x| x.anchor.clone())
                    .collect();
                taken.sort();
                let base = links::slug(name);
                let mut new_anchor = base.clone();
                let mut n = 1;
                while taken.contains(&new_anchor) {
                    new_anchor = format!("{base}-{n}");
                    n += 1;
                }
                for (f, t, r) in self.usages(&target) {
                    add(&f, &t, r, new_anchor.clone());
                }
            }
            Target::Label(file, _) => {
                let t = self.text(file)?;
                for (f, _, r) in self.usages(&target) {
                    add(&f, &t, r, name.to_string());
                }
            }
            Target::File(_) => return None,
        }
        Some(workspace_edit(edits))
    }

    /// Links that follow files moved or renamed (each old path to new;
    /// folders too): links to them in every document, and a moved
    /// document's own relative links.
    fn files_renamed(&self, files: &[(PathBuf, PathBuf)]) -> Value {
        let moved = |p: &Path| -> Option<PathBuf> {
            files.iter().find_map(|(old, new)| {
                if p == old {
                    Some(new.clone())
                } else {
                    p.strip_prefix(old).ok().map(|rest| new.join(rest))
                }
            })
        };
        let mut edits: FileEdits = HashMap::new();
        for file in self.documents() {
            let Some(text) = self.text(&file) else {
                continue;
            };
            let doc = links::parse(&text);
            // Where this document will be.
            let new_self = moved(&file);
            let dir_after = new_self
                .as_deref()
                .unwrap_or(&file)
                .parent()
                .map(Path::to_path_buf);
            for link in &doc.links {
                if link.kind == LinkKind::Reference || !links::is_local(&link.dest) {
                    continue;
                }
                let (p, r) = link.path();
                if p.is_empty() {
                    continue;
                }
                let Some(target) = links::resolve(&file, &self.root, p) else {
                    continue;
                };
                let target_after = moved(&target);
                if target_after.is_none() && new_self.is_none() {
                    continue;
                }
                let target_after = target_after.unwrap_or(target);
                let written = if p.starts_with('/') {
                    match target_after.strip_prefix(&self.root) {
                        Ok(rest) => format!("/{}", rest.to_string_lossy()),
                        Err(_) => continue,
                    }
                } else {
                    let Some(dir) = &dir_after else { continue };
                    let rel = links::relative(dir, &target_after);
                    if p.starts_with("./") && !rel.starts_with("..") {
                        format!("./{rel}")
                    } else {
                        rel
                    }
                };
                let written = links::encode(&written);
                if written != p {
                    edits
                        .entry(file.clone())
                        .or_insert_with(|| (text.clone(), Vec::new()))
                        .1
                        .push((r, written));
                }
            }
        }
        if edits.is_empty() {
            return Value::Null;
        }
        workspace_edit(edits)
    }

    /// Completions at byte `at`: paths and anchors in a link's
    /// destination, and reference labels.
    fn complete(&self, path: &Path, text: &str, at: usize) -> Vec<Value> {
        let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let before = &text[line_start..at];
        // `[text][lab|`: the document's labels.
        if let Some(i) = before.rfind("][")
            && !before[i + 2..].contains(']')
        {
            let typed = &before[i + 2..];
            let start = at - typed.len();
            let doc = links::parse(text);
            let mut labels: Vec<String> = doc
                .links
                .iter()
                .filter(|l| l.kind == LinkKind::Definition)
                .filter_map(|l| l.label.as_ref().map(|(x, _)| x.clone()))
                .collect();
            labels.dedup();
            return labels
                .into_iter()
                .map(|l| item(&l, 18, None, text, start..at, &l, false))
                .collect();
        }
        // The destination being typed: after `](`, or a definition's `]: `.
        let dest_start = if let Some(i) = before.rfind("](")
            && !before[i + 2..].contains([')', ' '])
        {
            i + 2
        } else if let Some(i) = before.find("]:")
            && before.trim_start().starts_with('[')
            && !before[i + 2..].trim_start().contains(' ')
        {
            let rest = &before[i + 2..];
            i + 2 + (rest.len() - rest.trim_start().len())
        } else {
            return Vec::new();
        };
        let typed = before[dest_start..].trim_start_matches('<');
        let typed_start = at - typed.len();
        if !links::is_local(typed) {
            return Vec::new();
        }
        // `path#anch|`: the headings there.
        if let Some(hash) = typed.find('#') {
            let p = &typed[..hash];
            let file = links::resolve(path, &self.root, p).unwrap_or_else(|| path.to_path_buf());
            let t = if file == path {
                text.to_string()
            } else {
                match self.text(&file) {
                    Some(t) => t,
                    None => return Vec::new(),
                }
            };
            let start = typed_start + hash + 1;
            return links::parse(&t)
                .headings
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    let mut it = item(
                        &h.anchor,
                        18,
                        Some(&h.text),
                        text,
                        start..at,
                        &h.anchor,
                        false,
                    );
                    it["sortText"] = json!(format!("{i:05}"));
                    it
                })
                .collect();
        }
        // `dir/fi|`: what's in the folder.
        let (dir_part, _) = typed.rsplit_once('/').unwrap_or(("", typed));
        let start = if typed.contains('/') {
            typed_start + dir_part.len() + 1
        } else {
            typed_start
        };
        let dir = if typed.starts_with('/') {
            self.root
                .join(links::decode(dir_part.trim_start_matches('/')))
        } else {
            match path.parent() {
                Some(p) => links::normalize(&p.join(links::decode(dir_part))),
                None => return Vec::new(),
            }
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let partial = &typed[start - typed_start..];
        let mut out: Vec<(bool, String)> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let hidden = name.starts_with('.') && !partial.starts_with('.');
                let is_dir = e.file_type().ok()?.is_dir();
                (!hidden && name != ".git").then_some((is_dir, name))
            })
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut items: Vec<Value> = out
            .into_iter()
            .enumerate()
            .map(|(i, (is_dir, name))| {
                let insert = if is_dir {
                    format!("{}/", links::encode(&name))
                } else {
                    links::encode(&name)
                };
                let mut it = item(
                    &name,
                    if is_dir { 19 } else { 17 },
                    None,
                    text,
                    start..at,
                    &insert,
                    is_dir,
                );
                it["sortText"] = json!(format!("{i:05}"));
                it
            })
            .collect();
        // This document's own headings, as `#anchor`, where nothing's typed.
        if typed.is_empty() {
            for (i, h) in links::parse(text).headings.iter().enumerate() {
                let a = format!("#{}", h.anchor);
                let mut it = item(&a, 18, Some(&h.text), text, start..at, &a, false);
                it["sortText"] = json!(format!("z{i:05}"));
                items.push(it);
            }
        }
        items
    }
}

/// A completion item replacing `range` with `insert`; a folder's asks for
/// what's in it next.
fn item(
    label: &str,
    kind: u32,
    detail: Option<&str>,
    text: &str,
    range: Range<usize>,
    insert: &str,
    retrigger: bool,
) -> Value {
    let mut it = json!({
        "label": label,
        "kind": kind,
        "filterText": label,
        "textEdit": { "range": range_json(text, range), "newText": insert },
    });
    if let Some(d) = detail {
        it["detail"] = json!(d);
    }
    if retrigger {
        it["command"] = json!({ "title": "", "command": "editor.action.triggerSuggest" });
    }
    it
}

fn workspace_edit(edits: FileEdits) -> Value {
    let mut changes = serde_json::Map::new();
    let mut files: Vec<_> = edits.into_iter().collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (file, (text, mut list)) in files {
        list.sort_by_key(|(r, _)| r.start);
        list.dedup_by(|a, b| a.0 == b.0);
        changes.insert(
            path_to_uri(&file),
            Value::Array(
                list.into_iter()
                    .map(|(r, t)| json!({ "range": range_json(&text, r), "newText": t }))
                    .collect(),
            ),
        );
    }
    json!({ "changes": changes })
}

fn uri(doc: &Value) -> Option<PathBuf> {
    uri_to_path(doc["uri"].as_str()?)
}

fn location(path: &Path, text: &str, r: Range<usize>) -> Value {
    json!({ "uri": path_to_uri(path), "range": range_json(text, r) })
}

/// Byte offset of an LSP position (line, UTF-16 column), clamped.
pub fn offset(text: &str, pos: &Value) -> usize {
    let line = pos["line"].as_u64().unwrap_or(0) as usize;
    let col = pos["character"].as_u64().unwrap_or(0) as usize;
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
    let mut units = 0;
    for (i, c) in text[start..end].char_indices() {
        if units >= col {
            return start + i;
        }
        units += c.len_utf16();
    }
    end
}

/// The LSP position of byte `at`.
pub fn position(text: &str, at: usize) -> Value {
    let at = at.min(text.len());
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..line_start].matches('\n').count();
    let col: usize = text[line_start..at].chars().map(char::len_utf16).sum();
    json!({ "line": line, "character": col })
}

pub fn range_json(text: &str, r: Range<usize>) -> Value {
    json!({ "start": position(text, r.start), "end": position(text, r.end) })
}

/// Apply one `contentChanges` entry.
fn apply_change(text: &mut String, c: &Value) {
    let new = c["text"].as_str().unwrap_or("");
    match c.get("range") {
        Some(r) => {
            let a = offset(text, &r["start"]);
            let b = offset(text, &r["end"]).max(a);
            text.replace_range(a..b, new);
        }
        None => *text = new.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(text: &str, needle: &str, k: usize) -> Value {
        position(text, text.find(needle).unwrap() + k)
    }

    /// A temporary project folder, deleted when dropped.
    struct Tmp(PathBuf);

    impl std::ops::Deref for Tmp {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.0
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn project() -> (Tmp, Server) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "oxide-md-server-{}-{}",
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("docs/img")).unwrap();
        std::fs::write(
            dir.join("README.md"),
            "# Project\n\nRead [the guide](docs/guide.md#install-it) and [usage](#usage).\n\n## Usage\n\nText.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("docs/guide.md"),
            "# Guide\n\n## Install it\n\nBack to [the start](../README.md).\nSee [below](#install-it).\n",
        )
        .unwrap();
        std::fs::write(dir.join("docs/img/logo.png"), "").unwrap();
        let mut s = Server::new(&dir);
        s.handle("initialize", &json!({ "rootUri": path_to_uri(&dir) }));
        (Tmp(dir), s)
    }

    /// A heading with an explicit id renamed: its links stay; a link in a
    /// heading is followed; documents are listed once and read again only
    /// once the client says files changed (D-688).
    #[test]
    fn explicit_ids_links_in_headings_and_the_disk() {
        let (dir, mut s) = project();
        let a = dir.join("a.md");
        let text =
            "# Title {#custom}\n\nSee [t](#custom).\n\n## See [b](docs/guide.md#install-it)\n";
        std::fs::write(&a, text).unwrap();
        s.handle(
            "textDocument/didOpen",
            &json!({ "textDocument": { "uri": path_to_uri(&a), "text": text } }),
        );
        let r = req(&mut s, "textDocument/rename", &a, text, "Title", 1);
        let edits = &r["changes"][path_to_uri(&a)];
        assert_eq!(edits.as_array().unwrap().len(), 1, "{r}");
        assert_eq!(edits[0]["newText"], json!("Installing"));
        assert_eq!(edits[0]["range"]["start"]["line"], json!(0));
        // Go to Declaration on the link in the heading: the guide.
        let d = req(&mut s, "textDocument/definition", &a, text, "guide.md", 2);
        assert_eq!(d["uri"], json!(path_to_uri(&dir.join("docs/guide.md"))));
        // Find Usages twice: the project walked once.
        let readme = dir.join("README.md");
        let rt = std::fs::read_to_string(&readme).unwrap();
        req(
            &mut s,
            "textDocument/references",
            &readme,
            &rt,
            "## Usage",
            4,
        );
        req(
            &mut s,
            "textDocument/references",
            &readme,
            &rt,
            "## Usage",
            4,
        );
        assert_eq!(s.disk.borrow().walks, 1);
        // A new document: found once the client says so.
        let new = dir.join("new.md");
        std::fs::write(&new, "[u](README.md#usage)\n").unwrap();
        let n = req(
            &mut s,
            "textDocument/references",
            &readme,
            &rt,
            "## Usage",
            4,
        );
        assert!(!n.to_string().contains("new.md"));
        s.handle(
            "workspace/didChangeWatchedFiles",
            &json!({ "changes": [{ "uri": path_to_uri(&new), "type": 1 }] }),
        );
        let n = req(
            &mut s,
            "textDocument/references",
            &readme,
            &rt,
            "## Usage",
            4,
        );
        assert!(n.to_string().contains("new.md"), "{n}");
        assert_eq!(s.disk.borrow().walks, 2);
        // Changed: read again.
        std::fs::write(&new, "nothing\n").unwrap();
        s.handle(
            "workspace/didChangeWatchedFiles",
            &json!({ "changes": [{ "uri": path_to_uri(&new), "type": 2 }] }),
        );
        let n = req(
            &mut s,
            "textDocument/references",
            &readme,
            &rt,
            "## Usage",
            4,
        );
        assert!(!n.to_string().contains("new.md"), "{n}");
        assert_eq!(s.disk.borrow().walks, 2);
        // The home folder is never searched.
        if let Some(home) = std::env::var_os("HOME") {
            assert!(!Server::searchable(Path::new(&home)));
            assert!(!Server::searchable(Path::new("/")));
        }
        assert!(Server::searchable(&dir));
    }

    fn req(s: &mut Server, method: &str, file: &Path, text: &str, needle: &str, k: usize) -> Value {
        s.handle(
            method,
            &json!({
                "textDocument": { "uri": path_to_uri(file) },
                "position": pos(text, needle, k),
                "context": { "includeDeclaration": true },
                "newName": "Installing",
            }),
        )
        .unwrap()
    }

    #[test]
    fn links_go_to_headings_and_files() {
        let (dir, mut s) = project();
        let readme = dir.join("README.md");
        let text = std::fs::read_to_string(&readme).unwrap();
        let d = req(
            &mut s,
            "textDocument/definition",
            &readme,
            &text,
            "install-it",
            2,
        );
        assert_eq!(d["uri"], json!(path_to_uri(&dir.join("docs/guide.md"))));
        assert_eq!(d["range"]["start"]["line"], json!(2));
        let d = req(
            &mut s,
            "textDocument/definition",
            &readme,
            &text,
            "(#usage",
            3,
        );
        assert_eq!(d["range"]["start"]["line"], json!(4));
        let d = req(
            &mut s,
            "textDocument/definition",
            &readme,
            &text,
            "docs/guide",
            2,
        );
        assert_eq!(
            d["range"]["start"]["line"],
            json!(2),
            "the anchor's heading: {d}"
        );
    }

    #[test]
    fn a_headings_usages_and_rename() {
        let (dir, mut s) = project();
        let guide = dir.join("docs/guide.md");
        let text = std::fs::read_to_string(&guide).unwrap();
        let refs = req(
            &mut s,
            "textDocument/references",
            &guide,
            &text,
            "Install it",
            1,
        );
        let refs = refs.as_array().unwrap();
        // The heading itself, the README's link and the guide's own.
        assert_eq!(refs.len(), 3, "{refs:?}");
        let p = req(
            &mut s,
            "textDocument/prepareRename",
            &guide,
            &text,
            "Install it",
            1,
        );
        assert_eq!(p["placeholder"], json!("Install it"));
        let e = req(
            &mut s,
            "textDocument/rename",
            &guide,
            &text,
            "Install it",
            1,
        );
        let changes = e["changes"].as_object().unwrap();
        let readme = &changes[&path_to_uri(&dir.join("README.md"))];
        assert_eq!(readme[0]["newText"], json!("installing"));
        let own = &changes[&path_to_uri(&guide)];
        assert_eq!(own.as_array().unwrap().len(), 2);
        assert!(
            own.as_array()
                .unwrap()
                .iter()
                .any(|e| e["newText"] == json!("Installing"))
        );
    }

    #[test]
    fn completes_paths_and_anchors() {
        let (dir, mut s) = project();
        let readme = dir.join("README.md");
        let text = "[a](docs/\n[b](docs/guide.md#\n[c](\n";
        s.handle(
            "textDocument/didOpen",
            &json!({ "textDocument": { "uri": path_to_uri(&readme), "text": text } }),
        );
        let labels = |v: Value| -> Vec<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|i| i["label"].as_str().unwrap().to_string())
                .collect()
        };
        let c = req(
            &mut s,
            "textDocument/completion",
            &readme,
            text,
            "docs/\n",
            5,
        );
        assert_eq!(labels(c), ["img", "guide.md"]);
        let c = req(&mut s, "textDocument/completion", &readme, text, "#\n", 1);
        assert_eq!(labels(c), ["guide", "install-it"]);
        let c = req(&mut s, "textDocument/completion", &readme, text, "[c](", 4);
        let l = labels(c);
        assert!(
            l.contains(&"docs".to_string()) && l.contains(&"README.md".to_string()),
            "{l:?}"
        );
    }

    #[test]
    fn links_follow_a_moved_file() {
        let (dir, s) = project();
        let e = s.files_renamed(&[(dir.join("docs/guide.md"), dir.join("guide.md"))]);
        let changes = e["changes"].as_object().unwrap();
        let readme = &changes[&path_to_uri(&dir.join("README.md"))];
        assert_eq!(readme[0]["newText"], json!("guide.md"));
        // The moved document's own link to the README.
        let own = &changes[&path_to_uri(&dir.join("docs/guide.md"))];
        assert_eq!(own[0]["newText"], json!("README.md"));
    }

    #[test]
    fn formats_with_its_settings() {
        let (dir, mut s) = project();
        let readme = dir.join("README.md");
        let text = "#   Title\nText   here.\n";
        s.handle(
            "textDocument/didOpen",
            &json!({ "textDocument": { "uri": path_to_uri(&readme), "text": text } }),
        );
        s.handle(
            "workspace/didChangeConfiguration",
            &json!({ "settings": { "format": { "spaceBetweenWords": false } } }),
        );
        let e = s
            .handle(
                "textDocument/formatting",
                &json!({ "textDocument": { "uri": path_to_uri(&readme) } }),
            )
            .unwrap();
        // The changed line only; the spaces kept, as asked.
        assert_eq!(e[0]["newText"], json!("# Title\n\n"));
        assert_eq!(e.as_array().unwrap().len(), 1);
    }

    #[test]
    fn positions_round_trip() {
        let t = "a\né😀x\n";
        let at = t.find('x').unwrap();
        let p = position(t, at);
        assert_eq!(p, json!({ "line": 1, "character": 3 }));
        assert_eq!(offset(t, &p), at);
        let mut s = t.to_string();
        apply_change(
            &mut s,
            &json!({ "range": { "start": p, "end": { "line": 1, "character": 4 } }, "text": "yz" }),
        );
        assert_eq!(s, "a\né😀yz\n");
    }
}
