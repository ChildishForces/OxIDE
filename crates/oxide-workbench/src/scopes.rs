//! Scopes (D-735), IntelliJ's: named sets of the project's files, written
//! in its scope language, for Find in Files, the Project view and file
//! colours.
//!
//! - **The language** ([`parse`]): `file:src//*`, `src:*`, `test:*`,
//!   `lib:*`, joined with `&&`, `||` and `!`, grouped with parentheses,
//!   and `$Name` for another scope. A file pattern is matched against
//!   the path from the project's root, as IntelliJ's
//!   (`FilePatternPackageSet`): `*` is any run of characters (a single
//!   trailing one stays in its folder), `/` separates folders, and `//`
//!   is any number of them (`src//*`: everything under `src`). A pattern
//!   with no prefix is a file pattern. `file[module]:` is read as
//!   `file:` (OxIDE has no modules).
//! - **Predefined scopes** ([`PREDEFINED`]): Project Files, Project
//!   Production Files, Project Test Files (by the folders' kinds: test
//!   sources and test resources are tests), Open Files, Current File and
//!   Changed Files (the version control's).
//! - **Kept** ([`Scopes`]): local scopes in the project's workspace state;
//!   shared ones in `.oxide/scopes.toml`, which the team can commit.
//!   File colours (scope → colour) are kept the same way.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_ui::tree::FolderKind;
use serde_json::{Value, json};

/// The scopes every project has, as IntelliJ's.
pub const PROJECT_FILES: &str = "Project Files";
pub const PRODUCTION: &str = "Project Production Files";
pub const TESTS: &str = "Project Test Files";
pub const OPEN_FILES: &str = "Open Files";
pub const CURRENT_FILE: &str = "Current File";
pub const CHANGED_FILES: &str = "Changed Files";
pub const PREDEFINED: [&str; 6] = [
    PROJECT_FILES,
    PRODUCTION,
    TESTS,
    OPEN_FILES,
    CURRENT_FILE,
    CHANGED_FILES,
];

/// Which files a pattern's prefix allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// `file:`: any.
    All,
    /// `src:`: production files (not tests).
    Production,
    /// `test:`: test files.
    Tests,
    /// `lib:`: libraries' files, which aren't the project's.
    Libraries,
}

/// A parsed scope.
#[derive(Clone, Debug)]
pub enum Expr {
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Files(Part, Glob),
    /// `$Name`: another scope, named or predefined, and where the `$`
    /// is in the pattern. One naming no scope matches nothing.
    Ref(String, usize),
    /// A `$Name` resolved ([`Named`]): the user's scope at that index,
    /// and where the `$` is.
    Scope(usize, usize),
    /// A predefined scope, by name.
    Predefined(&'static str),
}

/// A file pattern, compiled.
#[derive(Clone, Debug)]
pub struct Glob {
    pub text: String,
    re: regex::Regex,
}

impl Glob {
    pub fn new(pattern: &str) -> Result<Self, String> {
        let re = regex::RegexBuilder::new(&format!("^(?:{})$", glob_regex(pattern)))
            .case_insensitive(cfg!(any(target_os = "macos", target_os = "windows")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            text: pattern.to_string(),
            re,
        })
    }

    pub fn matches(&self, rel: &str) -> bool {
        self.re.is_match(rel)
    }
}

/// IntelliJ's file pattern as a regular expression
/// (`FilePatternPackageSet.convertToRegexp`): `*` then anything else is
/// `.*`, a trailing `*` (or `**`) stays in its folder, `//` is any
/// number of folders.
fn glob_regex(pattern: &str) -> String {
    let mut out = String::new();
    let (mut after_sep, mut after_star) = (false, false);
    for c in pattern.chars() {
        if c != '/' && after_sep {
            out.push('/');
            after_sep = false;
        }
        if c != '*' && after_star {
            out.push_str(".*");
            after_star = false;
        }
        match c {
            '*' if after_star => {
                out.push_str("[^/]*");
                after_star = false;
            }
            '*' => after_star = true,
            '/' if after_sep => {
                out.push_str("/(?:.*/)?");
                after_sep = false;
            }
            '/' => after_sep = true,
            '?' => out.push_str("[^/]"),
            c => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    if after_star {
        out.push_str("[^/]*");
    }
    if after_sep {
        // `src/`: the folder and everything in it.
        out.push_str("(?:/.*)?");
    }
    out
}

/// A scope language error: what, and where (a byte offset).
#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub at: usize,
}

/// Parse a scope's pattern.
pub fn parse(text: &str) -> Result<Expr, ParseError> {
    let mut p = Parser { s: text, at: 0 };
    p.skip();
    if p.at >= text.len() {
        return Err(p.error("Empty pattern"));
    }
    let e = p.or()?;
    p.skip();
    if p.at < text.len() {
        return Err(p.error(&format!("Unexpected '{}'", &text[p.at..])));
    }
    Ok(e)
}

struct Parser<'a> {
    s: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn error(&self, m: &str) -> ParseError {
        ParseError {
            message: m.to_string(),
            at: self.at,
        }
    }

    fn rest(&self) -> &str {
        &self.s[self.at..]
    }

    fn skip(&mut self) {
        let n = self.rest().len() - self.rest().trim_start().len();
        self.at += n;
    }

    fn eat(&mut self, t: &str) -> bool {
        self.skip();
        if self.rest().starts_with(t) {
            self.at += t.len();
            true
        } else {
            false
        }
    }

    fn or(&mut self) -> Result<Expr, ParseError> {
        let mut e = self.and()?;
        while self.eat("||") {
            e = Expr::Or(Box::new(e), Box::new(self.and()?));
        }
        Ok(e)
    }

    fn and(&mut self) -> Result<Expr, ParseError> {
        let mut e = self.unary()?;
        while self.eat("&&") {
            e = Expr::And(Box::new(e), Box::new(self.unary()?));
        }
        Ok(e)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        if self.eat("!") {
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.eat("(") {
            let e = self.or()?;
            if !self.eat(")") {
                return Err(self.error("Missing ')'"));
            }
            return Ok(e);
        }
        self.skip();
        if self.rest().is_empty() {
            return Err(self.error("Pattern expected"));
        }
        if let Some(name) = self.rest().strip_prefix('$') {
            let n = name.find(stop).unwrap_or(name.len());
            if n == 0 {
                return Err(self.error("Scope name expected after '$'"));
            }
            let name = name[..n].to_string();
            let at = self.at;
            self.at += 1 + n;
            return Ok(Expr::Ref(name, at));
        }
        // `file:`, `file[module]:`, `src:`, `test:`, `lib:`, or none.
        let mut part = Part::All;
        for (prefix, p) in [
            ("file", Part::All),
            ("src", Part::Production),
            ("test", Part::Tests),
            ("lib", Part::Libraries),
        ] {
            let r = self.rest();
            let Some(after) = r.strip_prefix(prefix) else {
                continue;
            };
            let after_module = match after.strip_prefix('[') {
                Some(m) => match m.find(']') {
                    Some(end) => &m[end + 1..],
                    None => return Err(self.error("Missing ']'")),
                },
                None => after,
            };
            if let Some(pattern) = after_module.strip_prefix(':') {
                part = p;
                self.at += r.len() - pattern.len();
                break;
            }
        }
        let r = self.rest();
        let n = r.find(stop).unwrap_or(r.len());
        if n == 0 {
            return Err(self.error("Pattern expected"));
        }
        let glob = Glob::new(&r[..n]).map_err(|m| self.error(&m))?;
        self.at += n;
        Ok(Expr::Files(part, glob))
    }
}

/// Where a pattern or name ends.
fn stop(c: char) -> bool {
    c.is_whitespace() || matches!(c, '&' | '|' | ')' | '(' | '!')
}

/// Whether `$name` can refer to a scope called `name`: as IntelliJ's, a
/// reference ends at a space or an operator, so a name holding one
/// can't be referred to (IDEA-207042).
pub fn referable(name: &str) -> bool {
    !name.is_empty() && !name.contains(stop)
}

/// `name` made referable: what can't be in a reference becomes `_`.
pub fn referable_name(name: &str) -> String {
    name.chars()
        .map(|c| if stop(c) { '_' } else { c })
        .collect()
}

/// A scope a user made: its name, pattern, and whether it's shared.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeDef {
    pub name: String,
    pub pattern: String,
    pub shared: bool,
}

/// A file's colour by scope, if it has one (S19: search results).
pub type FileTint = std::rc::Rc<dyn Fn(&std::path::Path) -> Option<oxide_ui::theme::Token>>;

/// A file colour (D-736): files in `scope` tinted `color` (a
/// [`COLORS`] name).
#[derive(Clone, Debug, PartialEq)]
pub struct FileColor {
    pub scope: String,
    pub color: String,
    pub shared: bool,
}

/// IntelliJ's file colours, by name: their theme tokens.
pub const COLORS: [(&str, oxide_ui::theme::Token); 7] = [
    ("Blue", oxide_ui::theme::FILE_COLOR_BLUE),
    ("Green", oxide_ui::theme::FILE_COLOR_GREEN),
    ("Orange", oxide_ui::theme::FILE_COLOR_ORANGE),
    ("Rose", oxide_ui::theme::FILE_COLOR_ROSE),
    ("Violet", oxide_ui::theme::FILE_COLOR_VIOLET),
    ("Yellow", oxide_ui::theme::FILE_COLOR_YELLOW),
    ("Gray", oxide_ui::theme::FILE_COLOR_GRAY),
];

/// A colour's token by name.
pub fn color_token(name: &str) -> Option<oxide_ui::theme::Token> {
    COLORS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, t)| *t)
}

/// A project's scopes and file colours, local and shared.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scopes {
    pub scopes: Vec<ScopeDef>,
    pub colors: Vec<FileColor>,
}

/// The shared scopes' file in a project.
pub fn shared_file(root: &Path) -> PathBuf {
    root.join(".oxide").join("scopes.toml")
}

impl Scopes {
    /// The shared ones from `.oxide/scopes.toml`, then the local ones
    /// from the workspace state (`local`).
    pub fn load(root: &Path, local: &Value) -> Self {
        let mut out = Self::default();
        if let Ok(text) = std::fs::read_to_string(shared_file(root))
            && let Ok(v) = toml::from_str::<Value>(&text)
        {
            out.read(&v, true);
        }
        out.read(local, false);
        out
    }

    fn read(&mut self, v: &Value, shared: bool) {
        for s in v["scope"].as_array().into_iter().flatten() {
            if let (Some(name), Some(pattern)) = (s["name"].as_str(), s["pattern"].as_str())
                && !self.scopes.iter().any(|d| d.name == name)
            {
                self.scopes.push(ScopeDef {
                    name: name.to_string(),
                    pattern: pattern.to_string(),
                    shared,
                });
            }
        }
        for c in v["color"].as_array().into_iter().flatten() {
            if let (Some(scope), Some(color)) = (c["scope"].as_str(), c["color"].as_str()) {
                self.colors.push(FileColor {
                    scope: scope.to_string(),
                    color: color.to_string(),
                    shared,
                });
            }
        }
    }

    fn to_value(&self, shared: bool) -> Value {
        json!({
            "scope": self.scopes.iter().filter(|s| s.shared == shared).map(|s| json!({
                "name": s.name, "pattern": s.pattern,
            })).collect::<Vec<_>>(),
            "color": self.colors.iter().filter(|c| c.shared == shared).map(|c| json!({
                "scope": c.scope, "color": c.color,
            })).collect::<Vec<_>>(),
        })
    }

    /// The local ones, for the workspace state.
    pub fn local_json(&self) -> Value {
        self.to_value(false)
    }

    /// Write the shared ones to `.oxide/scopes.toml` (removed when there
    /// are none), if they changed from `before`'s (D-738). A file that's
    /// there but can't be read (a merge's conflict markers) is left
    /// alone, as an error: it's the team's, and overwriting it would
    /// lose their scopes.
    pub fn save_shared(&self, root: &Path, before: &Scopes) -> std::io::Result<()> {
        let v = self.to_value(true);
        if v == before.to_value(true) {
            return Ok(());
        }
        let path = shared_file(root);
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Err(e) = toml::from_str::<Value>(&text)
        {
            return Err(std::io::Error::other(format!(
                "{} can't be read, so it's left as it is: {}",
                path.display(),
                e.message()
            )));
        }
        let empty = self.scopes.iter().all(|s| !s.shared) && self.colors.iter().all(|c| !c.shared);
        if empty {
            if path.exists() {
                std::fs::remove_file(&path)?;
            }
            return Ok(());
        }
        let text = toml::to_string_pretty(&v).map_err(std::io::Error::other)?;
        if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, text)
    }

    /// Every scope's name a list offers: the predefined ones, then the
    /// user's.
    pub fn names(&self) -> Vec<String> {
        PREDEFINED
            .iter()
            .map(|s| s.to_string())
            .chain(self.scopes.iter().map(|s| s.name.clone()))
            .collect()
    }
}

/// What matching needs to know about the project: its folders' kinds
/// (by path from the root), the open, current and changed files, and the
/// user's scopes (parsed).
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub roots: Vec<(String, FolderKind)>,
    pub excluded: Vec<String>,
    pub open: Vec<String>,
    pub current: Option<String>,
    pub changed: Vec<String>,
    pub named: Named,
}

impl Facts {
    /// The kind of the nearest marked folder holding `rel`.
    fn kind(&self, rel: &str) -> Option<FolderKind> {
        self.roots
            .iter()
            .filter(|(r, _)| rel == r || rel.starts_with(&format!("{r}/")))
            .max_by_key(|(r, _)| r.len())
            .map(|(_, k)| *k)
    }

    fn is_test(&self, rel: &str) -> bool {
        matches!(
            self.kind(rel),
            Some(FolderKind::TestSources | FolderKind::TestResources)
        )
    }
}

/// A scope ready to match files: what it is and what it's matched
/// against. Cheap to clone and send to a worker.
#[derive(Clone, Debug)]
pub struct Matcher {
    pub name: String,
    expr: Arc<Expr>,
    facts: Arc<Facts>,
}

/// Two matchers are the same scope when they have the same name (an
/// unnamed pattern only equals itself).
impl PartialEq for Matcher {
    fn eq(&self, o: &Self) -> bool {
        self.name == o.name && (!self.name.is_empty() || Arc::ptr_eq(&self.expr, &o.expr))
    }
}

impl Matcher {
    /// The scope called `name` (predefined or the user's), if it parses
    /// and refers to itself nowhere.
    pub fn named(name: &str, facts: Arc<Facts>) -> Option<Self> {
        let expr = match PREDEFINED.iter().find(|p| **p == name) {
            Some(p) => Expr::Predefined(p),
            None => {
                let i = facts.named.index(name)?;
                facts.named.exprs[i].as_ref().ok()?;
                Expr::Scope(i, 0)
            }
        };
        Some(Self {
            name: name.to_string(),
            expr: Arc::new(expr),
            facts,
        })
    }

    /// A pattern, not named (a scope being edited).
    pub fn pattern(text: &str, facts: Arc<Facts>) -> Result<Self, ParseError> {
        let mut expr = parse(text)?;
        facts.named.resolve(&mut expr);
        Ok(Self {
            name: String::new(),
            expr: Arc::new(expr),
            facts,
        })
    }

    /// Whether the file at `rel` (from the root, `/`-separated) is in it.
    /// Each scope it refers to is worked out once, however often it's
    /// named.
    pub fn matches(&self, rel: &str) -> bool {
        let mut memo = vec![Memo::Unknown; self.facts.named.exprs.len()];
        eval(&self.expr, rel, &self.facts, &mut memo)
    }

    /// Whether `rel` is in it, or (a folder) holds anything in `files`
    /// (paths from the root) that is.
    pub fn holds(&self, rel: &str, files: &[String]) -> bool {
        if self.matches(rel) {
            return true;
        }
        let prefix = format!("{rel}/");
        files
            .iter()
            .any(|f| f.starts_with(&prefix) && self.matches(f))
    }

    /// Which of the changing facts it reads (directly or through the
    /// scopes it refers to): what its files must be worked out again for.
    pub fn uses(&self) -> Uses {
        let mut u = Uses::default();
        let mut seen = vec![false; self.facts.named.exprs.len()];
        uses(&self.expr, &self.facts.named, &mut seen, &mut u);
        u
    }
}

/// The facts a scope reads that change as the user works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    pub open: bool,
    pub current: bool,
    pub changed: bool,
}

impl Uses {
    pub fn or(self, o: Self) -> Self {
        Self {
            open: self.open || o.open,
            current: self.current || o.current,
            changed: self.changed || o.changed,
        }
    }
}

fn uses(e: &Expr, named: &Named, seen: &mut [bool], u: &mut Uses) {
    match e {
        Expr::Or(a, b) | Expr::And(a, b) => {
            uses(a, named, seen, u);
            uses(b, named, seen, u);
        }
        Expr::Not(a) => uses(a, named, seen, u),
        Expr::Files(..) | Expr::Ref(..) => {}
        Expr::Scope(i, _) => {
            if !std::mem::replace(&mut seen[*i], true)
                && let Ok(e) = &named.exprs[*i]
            {
                uses(e, named, seen, u);
            }
        }
        Expr::Predefined(p) => match *p {
            OPEN_FILES => u.open = true,
            CURRENT_FILE => u.current = true,
            CHANGED_FILES => u.changed = true,
            _ => {}
        },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Memo {
    Unknown,
    In,
    Out,
}

fn eval(e: &Expr, rel: &str, f: &Facts, memo: &mut [Memo]) -> bool {
    match e {
        Expr::Or(a, b) => eval(a, rel, f, memo) || eval(b, rel, f, memo),
        Expr::And(a, b) => eval(a, rel, f, memo) && eval(b, rel, f, memo),
        Expr::Not(a) => !eval(a, rel, f, memo),
        Expr::Files(part, glob) => {
            let ok = match part {
                Part::All => true,
                Part::Production => !f.is_test(rel),
                Part::Tests => f.is_test(rel),
                Part::Libraries => false,
            };
            ok && glob.matches(rel)
        }
        // A name no scope has.
        Expr::Ref(..) => false,
        // Resolved scopes hold no cycles (those that would are errors,
        // matching nothing), and each is worked out once per file.
        Expr::Scope(i, _) => match memo[*i] {
            Memo::In => true,
            Memo::Out => false,
            Memo::Unknown => {
                let r = match &f.named.exprs[*i] {
                    Ok(e) => eval(e, rel, f, memo),
                    Err(_) => false,
                };
                memo[*i] = if r { Memo::In } else { Memo::Out };
                r
            }
        },
        Expr::Predefined(p) => match *p {
            PROJECT_FILES => !oxide_index::in_excluded(rel, &f.excluded),
            PRODUCTION => !oxide_index::in_excluded(rel, &f.excluded) && !f.is_test(rel),
            TESTS => f.is_test(rel),
            OPEN_FILES => f.open.iter().any(|o| o == rel),
            CURRENT_FILE => f.current.as_deref() == Some(rel),
            CHANGED_FILES => f.changed.iter().any(|c| c == rel),
            _ => false,
        },
    }
}

/// The user's scopes, parsed once with their `$Name`s resolved to one
/// another (D-738): a scope that refers to itself, directly or round
/// about, is an error and matches nothing, so matching never recurses
/// without end, and a scope named many times is still worked out once
/// per file ([`Matcher::matches`]).
#[derive(Clone, Debug, Default)]
pub struct Named {
    names: Vec<String>,
    exprs: Vec<Result<Expr, ParseError>>,
}

impl Named {
    /// The user's scopes' names, in order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn new(scopes: &[ScopeDef]) -> Self {
        let names: Vec<String> = scopes.iter().map(|s| s.name.clone()).collect();
        let mut out = Self {
            names,
            exprs: Vec::new(),
        };
        let exprs: Vec<Result<Expr, ParseError>> = scopes
            .iter()
            .map(|s| {
                let mut e = parse(&s.pattern)?;
                out.resolve(&mut e);
                Ok(e)
            })
            .collect();
        out.exprs = exprs;
        // Cycles: each scope on one is an error (scopes are few: a
        // search from each is cheap).
        let refs: Vec<Vec<(usize, usize)>> = out
            .exprs
            .iter()
            .map(|e| {
                let mut r = Vec::new();
                if let Ok(e) = e {
                    scope_refs(e, &mut r);
                }
                r
            })
            .collect();
        let errors: Vec<Option<ParseError>> =
            (0..refs.len()).map(|i| out.cycle(i, &refs)).collect();
        for (i, err) in errors.into_iter().enumerate() {
            if let Some(err) = err {
                out.exprs[i] = Err(err);
            }
        }
        out
    }

    /// The cycle back to scope `i` through its references, if there is
    /// one, as an error at the reference it starts with.
    fn cycle(&self, i: usize, refs: &[Vec<(usize, usize)>]) -> Option<ParseError> {
        // Breadth first from `i`'s references, each scope reached once,
        // remembering how; the shortest way back names the cycle.
        let mut from: Vec<Option<(usize, usize)>> = vec![None; refs.len()];
        let mut queue = std::collections::VecDeque::new();
        for &(j, at) in &refs[i] {
            if from[j].is_none() {
                from[j] = Some((i, at));
                queue.push_back(j);
            }
        }
        while let Some(k) = queue.pop_front() {
            if k == i {
                let mut ring = vec![i];
                let mut at = 0;
                let mut c = i;
                loop {
                    let (p, a) = from[c]?;
                    if p == i {
                        at = a;
                        break;
                    }
                    ring.push(p);
                    c = p;
                    if ring.len() > refs.len() {
                        break;
                    }
                }
                ring.push(i);
                ring.reverse();
                let names: Vec<&str> = ring.iter().map(|k| self.names[*k].as_str()).collect();
                return Some(ParseError {
                    message: if ring.len() == 2 {
                        format!("'{}' refers to itself", self.names[i])
                    } else {
                        format!("Scopes refer to each other: {}", names.join(" → "))
                    },
                    at,
                });
            }
            for &(j, at) in &refs[k] {
                if from[j].is_none() {
                    from[j] = Some((k, at));
                    queue.push_back(j);
                }
            }
        }
        None
    }

    /// The user's scope called `name`, by index (the first so named).
    pub fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// What's wrong with the scope called `name`, if anything: its
    /// pattern's error, or the cycle its references make.
    pub fn error(&self, name: &str) -> Option<&ParseError> {
        self.exprs[self.index(name)?].as_ref().err()
    }

    /// `$Name`s in `e` pointed at the scopes they name.
    fn resolve(&self, e: &mut Expr) {
        match e {
            Expr::Or(a, b) | Expr::And(a, b) => {
                self.resolve(a);
                self.resolve(b);
            }
            Expr::Not(a) => self.resolve(a),
            Expr::Ref(name, at) => {
                if let Some(p) = PREDEFINED.iter().find(|p| **p == name.as_str()) {
                    *e = Expr::Predefined(p);
                } else if let Some(i) = self.index(name) {
                    *e = Expr::Scope(i, *at);
                }
            }
            Expr::Files(..) | Expr::Scope(..) | Expr::Predefined(_) => {}
        }
    }
}

/// The user's scopes `e` refers to, and where.
fn scope_refs(e: &Expr, out: &mut Vec<(usize, usize)>) {
    match e {
        Expr::Or(a, b) | Expr::And(a, b) => {
            scope_refs(a, out);
            scope_refs(b, out);
        }
        Expr::Not(a) => scope_refs(a, out),
        Expr::Scope(i, at) => out.push((*i, *at)),
        Expr::Files(..) | Expr::Ref(..) | Expr::Predefined(_) => {}
    }
}

/// The user's scopes parsed and resolved, for [`Facts::named`].
pub fn parse_all(scopes: &[ScopeDef]) -> Named {
    Named::new(scopes)
}

/// IntelliJ's pattern for a file or folder (the Scopes page's Include
/// and Exclude): a file's path, a folder's contents (`dir/*`), or all
/// under it (`dir//*`).
pub fn pattern_for(rel: &str, is_dir: bool, recursive: bool) -> String {
    match (is_dir, recursive) {
        (false, _) => format!("file:{rel}"),
        (true, false) => format!("file:{rel}/*"),
        (true, true) => format!("file:{rel}//*"),
    }
}

/// `pattern` with `part` included (`||`) or excluded (`&&!`), as the
/// Scopes page's buttons do. An exclude applies to the whole pattern:
/// one holding a `||` is put in parentheses first (`&&` binds tighter).
pub fn combine(pattern: &str, part: &str, include: bool) -> String {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return if include {
            part.to_string()
        } else {
            String::new()
        };
    }
    // An include of what was excluded takes the exclude away.
    let neg = format!("!{part}");
    let terms = split_top(pattern, "&&");
    if include && terms.contains(&neg.as_str()) {
        let kept: Vec<&str> = terms.into_iter().filter(|t| *t != neg).collect();
        return match kept.as_slice() {
            [one] => unwrap_parens(one).to_string(),
            _ => kept.join("&&"),
        };
    }
    if include {
        format!("{pattern}||{part}")
    } else if split_top(pattern, "||").len() > 1 {
        format!("({pattern})&&!{part}")
    } else {
        format!("{pattern}&&!{part}")
    }
}

/// `s` split at `op` outside parentheses, each part trimmed.
fn split_top<'a>(s: &'a str, op: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut i) = (0i32, 0, 0);
    let b = s.as_bytes();
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 && s[i..].starts_with(op) => {
                out.push(s[start..i].trim());
                i += op.len();
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(s[start..].trim());
    out
}

/// `(…)` around the whole of `s` taken off.
fn unwrap_parens(s: &str) -> &str {
    let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) else {
        return s;
    };
    // Only when the first `(` closes at the end: not `(a)||(b)`.
    let mut depth = 0i32;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return s;
                }
            }
            _ => {}
        }
    }
    inner.trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Arc<Facts> {
        Arc::new(Facts {
            roots: vec![
                ("src".into(), FolderKind::Sources),
                ("tests".into(), FolderKind::TestSources),
            ],
            excluded: vec!["target".into()],
            open: vec!["src/main.rs".into()],
            current: Some("src/main.rs".into()),
            changed: vec!["README.md".into()],
            named: parse_all(&[
                ScopeDef {
                    name: "Handlers".into(),
                    pattern: "file:src/handlers//*".into(),
                    shared: false,
                },
                ScopeDef {
                    name: "Loop".into(),
                    pattern: "$Loop".into(),
                    shared: false,
                },
            ]),
        })
    }

    fn m(p: &str) -> Matcher {
        Matcher::pattern(p, facts()).unwrap()
    }

    /// IntelliJ's file patterns: `*` crosses folders unless it ends the
    /// pattern, `//` is any depth, a trailing `/` the folder's contents.
    #[test]
    fn file_patterns_match_as_intellij() {
        assert!(m("file:*.md").matches("README.md"));
        assert!(m("file:*.md").matches("docs/a/b.md"));
        assert!(m("file:src/*").matches("src/main.rs"));
        assert!(!m("file:src/*").matches("src/a/b.rs"), "one level");
        assert!(m("file:src//*").matches("src/a/b.rs"));
        assert!(m("file:src//*").matches("src/main.rs"));
        assert!(!m("file:src//*").matches("other/src/x.rs"));
        assert!(m("file:*/handlers/*").matches("src/handlers/a.rs"));
        assert!(m("src/").matches("src/a/b.rs"), "a folder and all in it");
        assert!(m("file:src/main.?s").matches("src/main.rs"));
        assert!(m("*.toml").matches("a/b.toml"), "no prefix: a file pattern");
    }

    #[test]
    fn operators_prefixes_and_references() {
        assert!(m("file:*.rs&&!file:tests//*").matches("src/main.rs"));
        assert!(!m("file:*.rs&&!file:tests//*").matches("tests/a.rs"));
        assert!(m("file:*.md || file:*.rs").matches("README.md"));
        assert!(m("!(file:*.md || file:*.toml)").matches("src/main.rs"));
        assert!(m("test:*/").matches("tests/a.rs"));
        assert!(!m("test:*/").matches("src/main.rs"));
        assert!(m("src:*/").matches("src/main.rs"));
        assert!(!m("src:*/").matches("tests/a.rs"));
        assert!(m("file:*/").matches("a/b/c.d"), "everything");
        assert!(!m("file:*").matches("a/b"), "the top level only");
        assert!(!m("lib:*/").matches("src/main.rs"));
        assert!(m("file[app]:src/*").matches("src/main.rs"));
        assert!(m("$Handlers").matches("src/handlers/x.rs"));
        assert!(!m("$Handlers").matches("src/main.rs"));
        assert!(
            !m("$Loop").matches("src/main.rs"),
            "a cycle matches nothing"
        );
        assert_eq!(
            facts().named.error("Loop").unwrap().message,
            "'Loop' refers to itself"
        );
        assert!(!m("$Nothing").matches("src/main.rs"));
    }

    #[test]
    fn predefined_scopes() {
        let f = facts();
        let named = |n: &str| Matcher::named(n, f.clone()).unwrap();
        assert!(named(PROJECT_FILES).matches("src/main.rs"));
        assert!(!named(PROJECT_FILES).matches("target/debug/x"));
        assert!(named(TESTS).matches("tests/a.rs"));
        assert!(!named(PRODUCTION).matches("tests/a.rs"));
        assert!(named(OPEN_FILES).matches("src/main.rs"));
        assert!(named(CURRENT_FILE).matches("src/main.rs"));
        assert!(named(CHANGED_FILES).matches("README.md"));
        assert!(!named(CHANGED_FILES).matches("src/main.rs"));
        assert!(named("Handlers").matches("src/handlers/x.rs"));
        // The same scope looked up again is the same (Inspect Code
        // remembers the one chosen; D-738).
        assert_eq!(named("Handlers"), named("Handlers"));
        assert_ne!(named("Handlers"), named(TESTS));
        assert!(Matcher::named("Missing", f).is_none());
    }

    #[test]
    fn errors_say_where() {
        assert_eq!(parse("").unwrap_err().message, "Empty pattern");
        assert_eq!(parse("(file:*").unwrap_err().message, "Missing ')'");
        let e = parse("file:*.rs &&").unwrap_err();
        assert_eq!((e.message.as_str(), e.at), ("Pattern expected", 12));
        assert!(parse("file:a ) b").is_err());
    }

    #[test]
    fn include_and_exclude_build_patterns() {
        assert_eq!(pattern_for("src", true, true), "file:src//*");
        assert_eq!(pattern_for("src", true, false), "file:src/*");
        assert_eq!(pattern_for("a.rs", false, true), "file:a.rs");
        let p = combine("", "file:src//*", true);
        assert_eq!(p, "file:src//*");
        let p = combine(&p, "file:src/gen//*", false);
        assert_eq!(p, "file:src//*&&!file:src/gen//*");
        let p = combine(&p, "file:src/gen//*", true);
        assert_eq!(p, "file:src//*");
    }

    /// An exclude applies to the whole of a pattern holding `||` (D-738).
    #[test]
    fn exclude_from_a_union_applies_to_all_of_it() {
        let p = combine("file:src//*||file:tests//*", "file:src/gen//*", false);
        assert_eq!(p, "(file:src//*||file:tests//*)&&!file:src/gen//*");
        let m = Matcher::pattern(&p, Arc::new(Facts::default())).unwrap();
        assert!(!m.matches("src/gen/x.rs"));
        assert!(m.matches("src/a.rs") && m.matches("tests/a.rs"));
        let p = combine(&p, "file:tests/x//*", false);
        assert_eq!(
            p,
            "(file:src//*||file:tests//*)&&!file:src/gen//*&&!file:tests/x//*"
        );
        let p = combine(&p, "file:tests/x//*", true);
        assert_eq!(p, "(file:src//*||file:tests//*)&&!file:src/gen//*");
        let p = combine(&p, "file:src/gen//*", true);
        assert_eq!(
            p, "file:src//*||file:tests//*",
            "parentheses gone with the last exclude"
        );
        // An include after an exclude adds to the whole.
        let p = combine("file:src//*&&!file:src/gen//*", "file:docs//*", true);
        let m = Matcher::pattern(&p, Arc::new(Facts::default())).unwrap();
        assert!(m.matches("docs/a.md") && !m.matches("src/gen/a.rs"));
        assert_eq!(unwrap_parens("(a)||(b)"), "(a)||(b)");
    }

    fn named(defs: &[(&str, &str)]) -> Arc<Facts> {
        Arc::new(Facts {
            named: parse_all(
                &defs
                    .iter()
                    .map(|(n, p)| ScopeDef {
                        name: n.to_string(),
                        pattern: p.to_string(),
                        shared: false,
                    })
                    .collect::<Vec<_>>(),
            ),
            ..Default::default()
        })
    }

    /// Scopes referring to themselves, directly or round about, are
    /// errors and match nothing, at once; a scope named many times, or
    /// through a long chain of repeats, is worked out once per file
    /// (D-738).
    #[test]
    fn reference_cycles_are_errors_and_repeats_are_cheap() {
        let f = named(&[("A", "$A||$A||$A")]);
        assert_eq!(f.named.error("A").unwrap().message, "'A' refers to itself");
        assert_eq!(f.named.error("A").unwrap().at, 0);
        assert!(Matcher::named("A", f.clone()).is_none());
        let t = std::time::Instant::now();
        assert!(!Matcher::pattern("$A", f).unwrap().matches("src/main.rs"));
        let f = named(&[
            ("X", "file:*.md || $Y"),
            ("Y", "file:*.rs && $Z"),
            ("Z", "$X"),
            ("W", "$X || file:*.txt"),
        ]);
        let e = f.named.error("X").unwrap();
        assert_eq!(e.message, "Scopes refer to each other: X → Y → Z → X");
        assert_eq!(e.at, 13, "at X's `$Y`");
        assert!(f.named.error("Y").is_some() && f.named.error("Z").is_some());
        assert!(f.named.error("W").is_none(), "W only refers to a cycle");
        let w = Matcher::named("W", f).unwrap();
        assert!(w.matches("a.txt") && !w.matches("a.md"));
        // 24 scopes, each naming the one before three times: 3^24
        // evaluations without memoising.
        let mut defs = vec![("S0".to_string(), "file:src//*".to_string())];
        for i in 1..24 {
            defs.push((format!("S{i}"), format!("$S{0}||$S{0}||$S{0}", i - 1)));
        }
        let defs: Vec<(&str, &str)> = defs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let f = named(&defs);
        let m = Matcher::named("S23", f).unwrap();
        for _ in 0..1000 {
            assert!(m.matches("src/main.rs"));
            assert!(!m.matches("README.md"));
        }
        assert!(
            t.elapsed() < std::time::Duration::from_secs(1),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn what_a_scope_reads() {
        let f = named(&[("Mine", "$Open||file:*.md"), ("Open", "file:x")]);
        let m = Matcher::named("Mine", f.clone()).unwrap();
        assert_eq!(m.uses(), Uses::default());
        let f = Arc::new(Facts {
            named: parse_all(&[ScopeDef {
                name: "Touched".into(),
                pattern: "file:*.rs".into(),
                shared: false,
            }]),
            ..(*f).clone()
        });
        assert!(
            Matcher::named(CHANGED_FILES, f.clone())
                .unwrap()
                .uses()
                .changed
        );
        assert_eq!(
            Matcher::named("Touched", f).unwrap().uses(),
            Uses::default()
        );
    }

    /// Shared scopes go to `.oxide/scopes.toml`, local ones to the
    /// workspace state; both come back.
    #[test]
    fn shared_and_local_are_kept_apart() {
        let dir = std::env::temp_dir().join(format!("oxide-scopes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = Scopes {
            scopes: vec![
                ScopeDef {
                    name: "Shared".into(),
                    pattern: "file:src//*".into(),
                    shared: true,
                },
                ScopeDef {
                    name: "Mine".into(),
                    pattern: "file:*.md".into(),
                    shared: false,
                },
            ],
            colors: vec![FileColor {
                scope: "Shared".into(),
                color: "Blue".into(),
                shared: true,
            }],
        };
        s.save_shared(&dir, &Scopes::default()).unwrap();
        let text = std::fs::read_to_string(shared_file(&dir)).unwrap();
        assert!(text.contains("Shared") && !text.contains("Mine"), "{text}");
        let back = Scopes::load(&dir, &s.local_json());
        assert_eq!(back, s);
        // None shared: the file goes.
        let local = Scopes {
            scopes: vec![s.scopes[1].clone()],
            colors: Vec::new(),
        };
        local.save_shared(&dir, &s).unwrap();
        assert!(!shared_file(&dir).exists());
        // Only a change to the shared ones writes; a file that can't be
        // read is never removed or overwritten.
        let conflicted = "<<<<<<< HEAD\n[[scope]]\nname = \"A\"\n=======\n>>>>>>> b\n";
        std::fs::create_dir_all(shared_file(&dir).parent().unwrap()).unwrap();
        std::fs::write(shared_file(&dir), conflicted).unwrap();
        let loaded = Scopes::load(&dir, &local.local_json());
        assert!(loaded.scopes.iter().all(|s| !s.shared));
        let mut mine = loaded.clone();
        mine.scopes[0].pattern = "file:*.txt".into();
        mine.save_shared(&dir, &loaded).unwrap();
        assert_eq!(
            std::fs::read_to_string(shared_file(&dir)).unwrap(),
            conflicted
        );
        let mut shared = loaded.clone();
        shared.scopes[0].shared = true;
        assert!(shared.save_shared(&dir, &loaded).is_err());
        assert_eq!(
            std::fs::read_to_string(shared_file(&dir)).unwrap(),
            conflicted
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
