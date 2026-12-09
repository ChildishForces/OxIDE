//! Live templates (D-627), IntelliJ's: an abbreviation typed in the
//! editor expands with Tab into a template's text, whose `$NAME$`
//! variables are then filled in one after another (Tab, ⇧Tab), each
//! variable's occurrences typed together, until the caret lands on
//! `$END$`. Insert Live Template (⌘J) lists the templates that apply at
//! the caret; Surround with Live Template (⌥⌘J) those with `$SELECTION$`.
//!
//! A template applies in its **contexts**: a language names the kinds of
//! place its files have (a statement, an expression…) and says
//! which ones a position is in; a template turns each kind on or off, and
//! a kind it doesn't mention follows its parent's setting (IntelliJ's
//! `TemplateContext`). `EVERYWHERE` is every kind's root.
//!
//! A variable's **expression** gives its value: a string (`"foo"`),
//! another variable (`NAME`), or a function (`camelCase(NAME)`,
//! `complete()`, a language's own), and its default
//! value when the expression gives nothing. A variable that is defined and
//! may be skipped (`alwaysStopAt="false"`) isn't stopped at.
//!
//! Templates are written in IntelliJ's XML (`<templateSet>`); languages
//! ship theirs that way, and the user's own and their changes to the
//! built-in ones are kept in `settings.toml`'s `live_templates`.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use oxide_editor::snippet::{Compute, TemplateField, TemplateText};
use serde_json::{Value, json};

/// The root of every context kind: a template on here applies anywhere.
pub const EVERYWHERE: &str = "EVERYWHERE";

/// A template's variable.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Variable {
    pub name: String,
    /// Its value (an expression), if any.
    pub expression: String,
    /// Its value where the expression gives none (an expression too).
    pub default: String,
    /// Stop here even when it has a value (IntelliJ's `alwaysStopAt`; off:
    /// "Skip if defined").
    pub always_stop: bool,
}

/// A live template.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LiveTemplate {
    /// Its group (a language's name), as the settings list them.
    pub group: String,
    /// The abbreviation typed to expand it.
    pub name: String,
    pub description: String,
    /// `$NAME$` for a variable, `$END$` for where the caret ends,
    /// `$SELECTION$` for what it surrounds, `$$` for a `$`.
    pub text: String,
    pub variables: Vec<Variable>,
    /// Context kinds turned on or off; the others follow their parents.
    pub contexts: BTreeMap<String, bool>,
    /// IntelliJ's options (D-643): reformat what went in ("Reformat
    /// according to style", `toReformat`), shorten qualified names
    /// ("Shorten FQ names", `toShortenFQNames`), the key that expands it
    /// (`shortcut`), and whether it's off (`deactivated`, its checkbox).
    pub reformat: bool,
    pub shorten: bool,
    pub expand_with: ExpandWith,
    pub deactivated: bool,
}

impl LiveTemplate {
    /// A new template as IntelliJ's `TemplateImpl` starts (D-643): names
    /// shortened, not reformatted, expanding with the default key.
    pub fn new_user() -> Self {
        LiveTemplate {
            shorten: true,
            ..Default::default()
        }
    }
}

/// The key a template expands with (D-643), IntelliJ's `shortcut`:
/// the settings' default ("By default expand with"), or its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExpandWith {
    #[default]
    Default,
    Tab,
    Enter,
    Space,
    /// Only from Insert Live Template (⌘J).
    None,
}

impl ExpandWith {
    /// IntelliJ's attribute value (`TAB`, `ENTER`, `SPACE`, `NONE`; none
    /// for the default).
    pub fn attribute(self) -> Option<&'static str> {
        match self {
            ExpandWith::Default => None,
            ExpandWith::Tab => Some("TAB"),
            ExpandWith::Enter => Some("ENTER"),
            ExpandWith::Space => Some("SPACE"),
            ExpandWith::None => Some("NONE"),
        }
    }

    pub fn from_attribute(s: Option<&str>) -> Self {
        match s {
            Some("TAB") => ExpandWith::Tab,
            Some("ENTER") => ExpandWith::Enter,
            Some("SPACE") => ExpandWith::Space,
            Some("NONE") => ExpandWith::None,
            _ => ExpandWith::Default,
        }
    }

    /// The key it means where the settings' default is `default`.
    pub fn resolve(self, default: ExpandWith) -> ExpandWith {
        match self {
            ExpandWith::Default => match default {
                ExpandWith::Default => ExpandWith::Tab,
                d => d,
            },
            k => k,
        }
    }

    /// As the settings write "By default expand with" (`Tab`, `Enter`,
    /// `Space`).
    pub fn from_setting(s: &str) -> Self {
        match s {
            "Enter" => ExpandWith::Enter,
            "Space" => ExpandWith::Space,
            _ => ExpandWith::Tab,
        }
    }
}

/// A kind of place a template may apply in (`LANG_STATEMENT`), under its
/// parent (`LANG`; a language's own top kind is under `EVERYWHERE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextType {
    pub id: &'static str,
    /// As the settings show it (`Statement`).
    pub title: &'static str,
    pub parent: &'static str,
}

/// The context kinds at a byte offset of a file's text (the most
/// specific; their parents follow).
pub type ContextAt = Arc<dyn Fn(&str, usize) -> Vec<&'static str> + Send + Sync>;

/// What a template's functions get: the file, where the template goes, and
/// what it surrounds.
pub struct TemplateCx<'a> {
    /// The file's text without the abbreviation.
    pub text: &'a str,
    /// Where the template goes (bytes).
    pub offset: usize,
    pub path: &'a Path,
    pub selection: &'a str,
    pub clipboard: Option<&'a str>,
    /// The file's comment syntax (`lineCommentStart()` and the others).
    pub comments: &'a oxide_editor::CommentTokens,
    /// The project's folder (`fileRelativePath()`).
    pub root: Option<&'a Path>,
}

/// A function a template's expressions may call: its arguments' values in,
/// its value out (`None`: none).
pub type TemplateFn = Arc<dyn Fn(&TemplateCx, &[String]) -> Option<String> + Send + Sync>;

#[derive(Clone)]
pub struct TemplateFunction {
    pub name: &'static str,
    pub eval: TemplateFn,
}

/// A language's live templates (D-627): its context kinds and where its
/// files' positions are, its templates and its own functions.
#[derive(Clone, Default)]
pub struct LiveTemplatesContribution {
    /// Files `context_at` reads.
    pub extensions: Vec<&'static str>,
    pub contexts: Vec<ContextType>,
    pub context_at: Option<ContextAt>,
    pub templates: Vec<LiveTemplate>,
    pub functions: Vec<TemplateFunction>,
}

// ── IntelliJ's XML ───────────────────────────────────────────────────────

/// Templates from IntelliJ's `<templateSet group="…">` XML (a set's
/// group, unless `group` names one).
pub fn parse_xml(xml: &str) -> Result<Vec<LiveTemplate>, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "templateSet" {
        return Err("not a <templateSet>".into());
    }
    let group = root.attribute("group").unwrap_or("User").to_string();
    let mut out = Vec::new();
    for t in root.children().filter(|n| n.has_tag_name("template")) {
        let template = read_template(t, &group);
        if template.name.is_empty() {
            return Err("a template without a name".into());
        }
        out.push(template);
    }
    Ok(out)
}

/// A `<template>` element, in `group` (IntelliJ's `readTemplateFromElement`).
fn read_template(t: roxmltree::Node, group: &str) -> LiveTemplate {
    let mut template = LiveTemplate {
        group: group.to_string(),
        name: t.attribute("name").unwrap_or("").to_string(),
        description: t.attribute("description").unwrap_or("").to_string(),
        text: t.attribute("value").unwrap_or("").to_string(),
        // IntelliJ's `Boolean.parseBoolean`: absent is false.
        reformat: t.attribute("toReformat") == Some("true"),
        shorten: t.attribute("toShortenFQNames") == Some("true"),
        expand_with: ExpandWith::from_attribute(t.attribute("shortcut")),
        deactivated: t.attribute("deactivated") == Some("true"),
        ..Default::default()
    };
    for v in t.children().filter(|n| n.has_tag_name("variable")) {
        template.variables.push(Variable {
            name: v.attribute("name").unwrap_or("").to_string(),
            expression: v.attribute("expression").unwrap_or("").to_string(),
            default: v.attribute("defaultValue").unwrap_or("").to_string(),
            always_stop: v.attribute("alwaysStopAt") == Some("true"),
        });
    }
    for c in t.children().filter(|n| n.has_tag_name("context")) {
        for o in c.children().filter(|n| n.has_tag_name("option")) {
            if let Some(name) = o.attribute("name") {
                template
                    .contexts
                    .insert(name.to_string(), o.attribute("value") == Some("true"));
            }
        }
    }
    template
}

/// Templates pasted into `group` (D-647, IntelliJ's `LiveTemplateTree.
/// performPaste`): `<template>` elements, as Copy writes them.
pub fn parse_pasted(text: &str, group: &str) -> Vec<LiveTemplate> {
    if !text.trim_start().starts_with("<template ") {
        return Vec::new();
    }
    let wrapped = format!("<root>{text}</root>");
    let Ok(doc) = roxmltree::Document::parse(&wrapped) else {
        return Vec::new();
    };
    doc.root_element()
        .children()
        .filter(|n| n.has_tag_name("template"))
        .map(|t| read_template(t, group))
        .filter(|t| !t.name.is_empty())
        .collect()
}

/// Templates as IntelliJ's `<templateSet>` XML (D-643: Copy in the
/// settings, as IntelliJ's `serializeTemplate`), one set per group they
/// come from in the first's name, as IntelliJ copies them.
pub fn to_xml(templates: &[LiveTemplate]) -> String {
    let esc = xml_escape;
    let group = templates.first().map_or("user", |t| t.group.as_str());
    let mut out = format!("<templateSet group=\"{}\">\n", esc(group));
    for t in templates {
        out.push_str(&template_xml(t, "  "));
    }
    out.push_str("</templateSet>\n");
    out
}

/// One template as IntelliJ's `<template>` element, each line after
/// `lead` (D-647: Copy in the settings writes these).
pub fn template_xml(t: &LiveTemplate, lead: &str) -> String {
    let esc = xml_escape;
    let mut out = String::new();
    out.push_str(&format!(
        "{lead}<template name=\"{}\" value=\"{}\"",
        esc(&t.name),
        esc(&t.text)
    ));
    if let Some(k) = t.expand_with.attribute() {
        out.push_str(&format!(" shortcut=\"{k}\""));
    }
    out.push_str(&format!(
        " description=\"{}\" toReformat=\"{}\" toShortenFQNames=\"{}\"",
        esc(&t.description),
        t.reformat,
        t.shorten
    ));
    if t.deactivated {
        out.push_str(" deactivated=\"true\"");
    }
    out.push_str(">\n");
    for v in &t.variables {
        out.push_str(&format!(
            "{lead}  <variable name=\"{}\" expression=\"{}\" defaultValue=\"{}\" alwaysStopAt=\"{}\" />\n",
            esc(&v.name),
            esc(&v.expression),
            esc(&v.default),
            v.always_stop
        ));
    }
    out.push_str(&format!("{lead}  <context>\n"));
    for (k, on) in &t.contexts {
        out.push_str(&format!(
            "{lead}    <option name=\"{}\" value=\"{on}\" />\n",
            esc(k)
        ));
    }
    out.push_str(&format!("{lead}  </context>\n{lead}</template>\n"));
    out
}

fn xml_escape(s: &str) -> String {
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

// ── Contexts ─────────────────────────────────────────────────────────────

/// Whether `template` is on in context kind `id`: its own setting, else
/// its parent's, up to `EVERYWHERE` (off unless set).
pub fn enabled_in(template: &LiveTemplate, id: &str, types: &[ContextType]) -> bool {
    let mut id = id;
    for _ in 0..32 {
        if let Some(on) = template.contexts.get(id) {
            return *on;
        }
        match types.iter().find(|t| t.id == id) {
            Some(t) if t.id != EVERYWHERE => id = t.parent,
            _ => return false,
        }
    }
    false
}

/// Whether `template` applies where the kinds `at` are (`EVERYWHERE` is
/// always among them).
pub fn applies(template: &LiveTemplate, at: &[&str], types: &[ContextType]) -> bool {
    // A template turned off applies nowhere (D-643).
    !template.deactivated
        && at
            .iter()
            .chain(std::iter::once(&EVERYWHERE))
            .any(|id| enabled_in(template, id, types))
}

// ── The template's text ──────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Var(String),
    End,
    Selection,
}

fn pieces(text: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('$') {
        lit.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(r) = after.strip_prefix('$') {
            lit.push('$');
            rest = r;
            continue;
        }
        let name_len = after
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if name_len > 0 && after[name_len..].starts_with('$') {
            if !lit.is_empty() {
                out.push(Piece::Text(std::mem::take(&mut lit)));
            }
            let name = &after[..name_len];
            out.push(match name {
                "END" => Piece::End,
                "SELECTION" => Piece::Selection,
                _ => Piece::Var(name.to_string()),
            });
            rest = &after[name_len + 1..];
        } else {
            lit.push('$');
            rest = after;
        }
    }
    lit.push_str(rest);
    if !lit.is_empty() {
        out.push(Piece::Text(lit));
    }
    out
}

/// The variables a template's text uses, in the order Tab visits them:
/// those it declares, then the others as they come.
pub fn variable_names(template: &LiveTemplate) -> Vec<String> {
    let used: Vec<String> = pieces(&template.text)
        .into_iter()
        .filter_map(|p| match p {
            Piece::Var(n) => Some(n),
            _ => None,
        })
        .collect();
    let mut out: Vec<String> = template
        .variables
        .iter()
        .map(|v| v.name.clone())
        .filter(|n| used.contains(n))
        .collect();
    for n in used {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Whether the template surrounds a selection.
pub fn surrounds(template: &LiveTemplate) -> bool {
    pieces(&template.text).contains(&Piece::Selection)
}

// ── Expressions ──────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Str(String),
    Var(String),
    Call(String, Vec<Expr>),
}

/// An expression (`camelCase(NAME)`, `"x"`, `NAME`), or `None` if it
/// doesn't parse (or is empty).
pub fn parse_expr(s: &str) -> Option<Expr> {
    let mut p = ExprParser {
        s: s.as_bytes(),
        at: 0,
    };
    let e = p.expr()?;
    p.ws();
    (p.at == p.s.len()).then_some(e)
}

struct ExprParser<'a> {
    s: &'a [u8],
    at: usize,
}

impl ExprParser<'_> {
    fn ws(&mut self) {
        while self.at < self.s.len() && self.s[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn expr(&mut self) -> Option<Expr> {
        self.ws();
        match *self.s.get(self.at)? {
            b'"' => {
                self.at += 1;
                let mut out = Vec::new();
                while let Some(&c) = self.s.get(self.at) {
                    self.at += 1;
                    match c {
                        b'"' => return Some(Expr::Str(String::from_utf8(out).ok()?)),
                        b'\\' => {
                            out.push(*self.s.get(self.at)?);
                            self.at += 1;
                        }
                        _ => out.push(c),
                    }
                }
                None
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = self.at;
                while self
                    .s
                    .get(self.at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    self.at += 1;
                }
                let name = String::from_utf8(self.s[start..self.at].to_vec()).ok()?;
                self.ws();
                if self.s.get(self.at) != Some(&b'(') {
                    return Some(Expr::Var(name));
                }
                self.at += 1;
                let mut args = Vec::new();
                self.ws();
                if self.s.get(self.at) == Some(&b')') {
                    self.at += 1;
                    return Some(Expr::Call(name, args));
                }
                loop {
                    args.push(self.expr()?);
                    self.ws();
                    match self.s.get(self.at)? {
                        b',' => self.at += 1,
                        b')' => {
                            self.at += 1;
                            return Some(Expr::Call(name, args));
                        }
                        _ => return None,
                    }
                }
            }
            _ => None,
        }
    }
}

impl Expr {
    /// Whether it reads another variable (its value follows that one's).
    pub fn reads_variables(&self) -> bool {
        match self {
            Expr::Var(_) => true,
            Expr::Str(_) => false,
            Expr::Call(_, args) => args.iter().any(Expr::reads_variables),
        }
    }

    /// Whether it opens completion (`complete()`, `completeSmart()`).
    pub fn completes(&self) -> bool {
        matches!(self, Expr::Call(n, _) if n == "complete" || n == "completeSmart")
    }
}

/// What an expression is evaluated with: the file and what it
/// surrounds, the functions there are, and the variables' values.
#[derive(Clone)]
pub struct EvalCx {
    pub text: Rc<str>,
    pub offset: usize,
    pub path: PathBuf,
    pub selection: String,
    pub clipboard: Option<String>,
    pub functions: Rc<Vec<TemplateFunction>>,
    pub comments: oxide_editor::CommentTokens,
    pub root: Option<PathBuf>,
}

impl EvalCx {
    pub fn eval(&self, e: &Expr, get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        match e {
            Expr::Str(s) => Some(s.clone()),
            Expr::Var(n) => get(n),
            Expr::Call(name, args) => {
                let args: Vec<String> = args
                    .iter()
                    .map(|a| self.eval(a, get).unwrap_or_default())
                    .collect();
                let cx = TemplateCx {
                    text: &self.text,
                    offset: self.offset,
                    path: &self.path,
                    selection: &self.selection,
                    clipboard: self.clipboard.as_deref(),
                    comments: &self.comments,
                    root: self.root.as_deref(),
                };
                // A language's own first, then the platform's.
                if let Some(f) = self.functions.iter().find(|f| f.name == name) {
                    return (f.eval)(&cx, &args);
                }
                builtin(name, &cx, &args)
            }
        }
    }
}

/// The words of `s`: split at `_`, `-`, spaces and lower-to-upper case
/// changes, lower-cased.
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if c == '_' || c == '-' || c.is_whitespace() || c == '.' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn decapitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_lowercase().chain(c).collect())
        .unwrap_or_default()
}

/// Today (UTC) as (year, month, day), and the time of day.
fn now_utc() -> ((i64, u32, u32), (u32, u32, u32)) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        (y, m, d),
        (
            (rest / 3600) as u32,
            (rest % 3600 / 60) as u32,
            (rest % 60) as u32,
        ),
    )
}

/// The platform's functions, IntelliJ's names (template-variables.html).
pub const BUILTIN_FUNCTIONS: &[&str] = &[
    "camelCase",
    "capitalize",
    "capitalizeAndUnderscore",
    "blockCommentEnd",
    "blockCommentStart",
    "clipboard",
    "commentEnd",
    "commentStart",
    "complete",
    "completeSmart",
    "concat",
    "date",
    "decapitalize",
    "enum",
    "escapeString",
    "fileName",
    "fileNameWithoutExtension",
    "filePath",
    "fileRelativePath",
    "firstWord",
    "lineCommentStart",
    "lineNumber",
    "lowercaseAndDash",
    "regularExpression",
    "selection",
    "showParameterInfo",
    "snakeCase",
    "spaceSeparated",
    "spacesToUnderscores",
    "substringBefore",
    "time",
    "underscoresToCamelCase",
    "underscoresToSpaces",
    "user",
];

fn builtin(name: &str, cx: &TemplateCx, args: &[String]) -> Option<String> {
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
    let w = || words(&arg(0));
    Some(match name {
        "camelCase" | "underscoresToCamelCase" => {
            let w = w();
            let mut out = w.first().cloned().unwrap_or_default();
            for x in w.iter().skip(1) {
                out.push_str(&capitalize(x));
            }
            out
        }
        "snakeCase" => w().join("_"),
        "lowercaseAndDash" => w().join("-"),
        "spaceSeparated" | "underscoresToSpaces" => w().join(" "),
        // IntelliJ's `ReplaceSpacesWithUnderscoresMacro` (D-644).
        "spacesToUnderscores" => arg(0).replace(' ', "_"),
        // `StringUtil.escapeStringCharacters`: a Java string's escapes.
        "escapeString" => escape_string(&arg(0)),
        // `CommentMacro`'s, from the file's language (D-644).
        "lineCommentStart" => cx.comments.line.as_deref()?.trim().to_string(),
        "blockCommentStart" => cx.comments.block.as_ref()?.0.trim().to_string(),
        "blockCommentEnd" => cx.comments.block.as_ref()?.1.trim().to_string(),
        "commentStart" => match &cx.comments.line {
            Some(l) if !l.trim().is_empty() => l.trim().to_string(),
            _ => cx.comments.block.as_ref()?.0.trim().to_string(),
        },
        "commentEnd" => match &cx.comments.line {
            Some(l) if !l.trim().is_empty() => String::new(),
            _ => cx.comments.block.as_ref()?.1.trim().to_string(),
        },
        // `FileRelativePathMacro`: the path under the project.
        "fileRelativePath" => match cx.root.and_then(|r| cx.path.strip_prefix(r).ok()) {
            Some(rel) => rel.display().to_string(),
            None => cx.path.display().to_string(),
        },
        // Parameter info opens there; no value of its own.
        "showParameterInfo" => return None,
        "capitalizeAndUnderscore" => w().join("_").to_uppercase(),
        "capitalize" => capitalize(&arg(0)),
        "decapitalize" => decapitalize(&arg(0)),
        "firstWord" => arg(0).split_whitespace().next()?.to_string(),
        "concat" => args.concat(),
        "substringBefore" => {
            let s = arg(0);
            let i = s.find(&arg(1))?;
            s[..i].to_string()
        }
        "regularExpression" => {
            let re = regex::Regex::new(&arg(1)).ok()?;
            re.replace_all(&arg(0), arg(2).as_str()).into_owned()
        }
        "enum" => arg(0),
        "complete" | "completeSmart" => return None,
        "fileName" => cx.path.file_name()?.to_string_lossy().into_owned(),
        "fileNameWithoutExtension" => cx.path.file_stem()?.to_string_lossy().into_owned(),
        "filePath" => cx.path.display().to_string(),
        "lineNumber" => {
            let at = cx.offset.min(cx.text.len());
            (cx.text[..at].matches('\n').count() + 1).to_string()
        }
        "selection" => cx.selection.to_string(),
        "clipboard" => cx.clipboard?.to_string(),
        "user" => std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok()?,
        // `CurrentDateMacro`: `SimpleDateFormat`'s pattern when given
        // (D-644), else the date or time as IntelliJ shows them.
        "date" => {
            let now = now_utc();
            match args.first().filter(|p| !p.is_empty()) {
                Some(p) => simple_date_format(p, now),
                None => simple_date_format("yyyy-MM-dd", now),
            }
        }
        "time" => {
            let now = now_utc();
            match args.first().filter(|p| !p.is_empty()) {
                Some(p) => simple_date_format(p, now),
                None => simple_date_format("HH:mm", now),
            }
        }
        _ => return None,
    })
}

/// Java's string escapes (`StringUtil.escapeStringCharacters` with `"`).
fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Java's `SimpleDateFormat` letters (D-644): `y`, `M` (numbers, `MMM`
/// and `MMMM` names), `d`, `H`, `h`, `m`, `s`, `a`, `E` (day names),
/// quoted text and `''`; others are kept as they are.
fn simple_date_format(
    pattern: &str,
    ((y, mo, d), (h, mi, s)): ((i64, u32, u32), (u32, u32, u32)),
) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    // The weekday (0: Monday) by days since 1970-01-01, a Thursday.
    let weekday = {
        let days_from_civil = |y: i64, m: u32, d: u32| -> i64 {
            let y = if m <= 2 { y - 1 } else { y };
            let era = y.div_euclid(400);
            let yoe = y - era * 400;
            let mp = (m as i64 + 9) % 12;
            let doy = (153 * mp + 2) / 5 + d as i64 - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            era * 146097 + doe - 719468
        };
        (days_from_civil(y, mo, d) + 3).rem_euclid(7) as usize
    };
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // `''` is a quote; `'text'` is text.
            if chars.get(i + 1) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            i += 1;
            continue;
        }
        let mut n = 1;
        while chars.get(i + n) == Some(&c) {
            n += 1;
        }
        let num = |v: i64| format!("{v:0n$}");
        match c {
            'y' if n == 2 => out.push_str(&format!("{:02}", y.rem_euclid(100))),
            'y' => out.push_str(&num(y)),
            'M' if n >= 4 => out.push_str(MONTHS[(mo - 1) as usize]),
            'M' if n == 3 => out.push_str(&MONTHS[(mo - 1) as usize][..3]),
            'M' => out.push_str(&num(mo as i64)),
            'd' => out.push_str(&num(d as i64)),
            'H' => out.push_str(&num(h as i64)),
            'h' => out.push_str(&num(match h % 12 {
                0 => 12,
                x => x as i64,
            })),
            'm' => out.push_str(&num(mi as i64)),
            's' => out.push_str(&num(s as i64)),
            'a' => out.push_str(if h < 12 { "AM" } else { "PM" }),
            'E' if n >= 4 => out.push_str(DAYS[weekday]),
            'E' => out.push_str(&DAYS[weekday][..3]),
            _ => out.extend(std::iter::repeat_n(c, n)),
        }
        i += n;
    }
    out
}

// ── Expanding ────────────────────────────────────────────────────────────

/// Where a template goes and what's around it.
pub struct Place<'a> {
    /// What the line it starts on is indented with: its later lines get
    /// it too.
    pub indent: &'a str,
    /// One level of the file's indent (`    `, `\t`): the template's own
    /// indent (4 spaces or a tab a level) becomes this.
    pub unit: &'a str,
}

/// The template's text and fields as they go in (D-627), its variables'
/// values worked out with `cx`: each variable's expression, else its
/// default; a variable whose expression reads others follows them while
/// it's not typed in.
pub fn instantiate(template: &LiveTemplate, place: &Place, cx: &EvalCx) -> TemplateText {
    let names = variable_names(template);
    let var = |n: &str| template.variables.iter().find(|v| v.name == n);
    // The values, in Tab order (a later one may read an earlier one).
    let mut values: HashMap<String, String> = HashMap::new();
    for n in &names {
        let v = var(n);
        let value = {
            let get = |k: &str| values.get(k).cloned();
            v.and_then(|v| parse_expr(&v.expression))
                .and_then(|e| cx.eval(&e, &get))
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    v.and_then(|v| parse_expr(&v.default))
                        .and_then(|e| cx.eval(&e, &get))
                })
                .unwrap_or_default()
        };
        values.insert(n.clone(), value);
    }
    // The text, indented, and where each variable lands.
    let mut text = String::new();
    let mut len = 0usize;
    let mut ranges: HashMap<String, Vec<Range<usize>>> = HashMap::new();
    let mut end = None;
    let mut at_line_start = false;
    let push = |text: &mut String, len: &mut usize, s: &str| {
        text.push_str(s);
        *len += s.chars().count();
    };
    let selection = dedent(&cx.selection);
    for p in pieces(&template.text) {
        match p {
            Piece::Text(t) => {
                let n = t.split('\n').count();
                for (i, line) in t.split('\n').enumerate() {
                    if i > 0 {
                        push(&mut text, &mut len, "\n");
                        at_line_start = true;
                    }
                    let line = if at_line_start {
                        if line.is_empty() {
                            continue;
                        }
                        at_line_start = false;
                        let body = line.trim_start_matches([' ', '\t']);
                        let lead = &line[..line.len() - body.len()];
                        // A blank line stays blank (IntelliJ reformats).
                        if body.is_empty() && i + 1 < n {
                            at_line_start = true;
                            continue;
                        }
                        format!("{}{}{body}", place.indent, reindent(lead, place.unit))
                    } else {
                        line.to_string()
                    };
                    push(&mut text, &mut len, &line);
                }
            }
            Piece::Var(n) => {
                if at_line_start {
                    push(&mut text, &mut len, place.indent);
                    at_line_start = false;
                }
                let v = values.get(&n).cloned().unwrap_or_default();
                let start = len;
                push(&mut text, &mut len, &v);
                ranges.entry(n).or_default().push(start..len);
            }
            Piece::End => {
                if at_line_start {
                    push(&mut text, &mut len, place.indent);
                    at_line_start = false;
                }
                end.get_or_insert(len);
            }
            Piece::Selection => {
                // Its later lines indented as the line it's on.
                let line_lead: String = {
                    let line = text.rsplit('\n').next().unwrap_or("");
                    line.chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .collect()
                };
                let lead = if at_line_start {
                    at_line_start = false;
                    let l = place.indent.to_string();
                    push(&mut text, &mut len, &l);
                    l
                } else {
                    line_lead
                };
                for (i, line) in selection.split('\n').enumerate() {
                    if i > 0 {
                        push(&mut text, &mut len, "\n");
                        if !line.is_empty() {
                            push(&mut text, &mut len, &lead);
                        }
                    }
                    push(&mut text, &mut len, line);
                }
            }
        }
    }
    let fields = names
        .iter()
        .map(|n| {
            let v = var(n);
            let expr = v.and_then(|v| parse_expr(&v.expression));
            let value = values.get(n).cloned().unwrap_or_default();
            let compute: Option<Compute> = match &expr {
                Some(e) if e.reads_variables() => {
                    let (e, cx) = (e.clone(), cx.clone());
                    Some(Rc::new(move |get: &dyn Fn(&str) -> Option<String>| {
                        cx.eval(&e, get).filter(|s| !s.is_empty())
                    }))
                }
                _ => None,
            };
            TemplateField {
                name: n.clone(),
                ranges: ranges.remove(n).unwrap_or_default(),
                stop: v.is_none_or(|v| v.always_stop) || value.is_empty(),
                complete: expr.as_ref().is_some_and(Expr::completes),
                // `enum("a", "b")`: its choices (D-644), as IntelliJ's
                // `EnumMacro.calculateLookupItems`.
                choices: match &expr {
                    Some(Expr::Call(name, args)) if name == "enum" => args
                        .iter()
                        .filter_map(|a| cx.eval(a, &|k: &str| values.get(k).cloned()))
                        .filter(|c| !c.is_empty())
                        .collect(),
                    _ => Vec::new(),
                },
                compute,
            }
        })
        .collect();
    TemplateText {
        end: end.unwrap_or(len),
        text,
        fields,
    }
}

/// A template line's leading whitespace in the file's indent: each tab or
/// 4 spaces a level.
fn reindent(lead: &str, unit: &str) -> String {
    if unit == "    " || lead.is_empty() {
        return lead.to_string();
    }
    let spaces = lead
        .chars()
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum::<usize>();
    format!("{}{}", unit.repeat(spaces / 4), " ".repeat(spaces % 4))
}

/// `s`'s lines without the indent they all share (the first line, which
/// may start mid-line, aside).
fn dedent(s: &str) -> String {
    if !s.contains('\n') {
        return s.to_string();
    }
    let common = s
        .split('\n')
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start_matches([' ', '\t']).len())
        .min()
        .unwrap_or(0);
    s.split('\n')
        .enumerate()
        .map(|(i, l)| {
            if i == 0 {
                l.trim_start_matches([' ', '\t'])
            } else {
                l.get(common..).unwrap_or("")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The abbreviation before byte `caret` of `line_before` (the line up to
/// the caret) that is a template's name: the longest such name preceded
/// by a non-word character or the line's start.
pub fn abbreviation<'a>(line_before: &str, names: impl Iterator<Item = &'a str>) -> Option<String> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    names
        .filter(|n| !n.is_empty() && line_before.ends_with(*n))
        .filter(|n| {
            let before = &line_before[..line_before.len() - n.len()];
            let first = n.chars().next().unwrap_or(' ');
            !word(first) || !before.chars().next_back().is_some_and(word)
        })
        .max_by_key(|n| n.len())
        .map(str::to_string)
}

// ── The user's templates (settings) ──────────────────────────────────────

/// A change of the user's: a template of their own, a built-in one
/// changed, or a built-in one removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserEntry {
    Template(LiveTemplate),
    /// The built-in (group, name) is gone.
    Removed(String, String),
}

pub fn to_json(entries: &[UserEntry]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|e| match e {
                UserEntry::Template(t) => json!({
                    "group": t.group,
                    "name": t.name,
                    "description": t.description,
                    "text": t.text,
                    "variables": t.variables.iter().map(|v| json!({
                        "name": v.name,
                        "expression": v.expression,
                        "default": v.default,
                        "always_stop": v.always_stop,
                    })).collect::<Vec<_>>(),
                    "contexts": t.contexts,
                    "reformat": t.reformat,
                    "shorten": t.shorten,
                    "expand_with": t.expand_with.attribute(),
                    "deactivated": t.deactivated,
                }),
                UserEntry::Removed(group, name) => json!({
                    "group": group,
                    "name": name,
                    "removed": true,
                }),
            })
            .collect(),
    )
}

pub fn from_json(v: &Value) -> Vec<UserEntry> {
    let s = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    v.as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            if o.get("removed").and_then(Value::as_bool) == Some(true) {
                return UserEntry::Removed(s(o, "group"), s(o, "name"));
            }
            UserEntry::Template(LiveTemplate {
                group: s(o, "group"),
                name: s(o, "name"),
                description: s(o, "description"),
                text: s(o, "text"),
                variables: o
                    .get("variables")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|v| Variable {
                        name: s(v, "name"),
                        expression: s(v, "expression"),
                        default: s(v, "default"),
                        always_stop: v
                            .get("always_stop")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                    })
                    .collect(),
                contexts: o
                    .get("contexts")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_bool()?)))
                    .collect(),
                reformat: o.get("reformat").and_then(Value::as_bool).unwrap_or(false),
                shorten: o.get("shorten").and_then(Value::as_bool).unwrap_or(false),
                expand_with: ExpandWith::from_attribute(
                    o.get("expand_with").and_then(Value::as_str),
                ),
                deactivated: o
                    .get("deactivated")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect()
}

/// Every template in effect: the built-in ones with the user's changes,
/// then the user's own, in the order the user's came.
pub fn effective(built_in: &[LiveTemplate], user: &[UserEntry]) -> Vec<LiveTemplate> {
    let key = |t: &LiveTemplate| (t.group.clone(), t.name.clone());
    let mut out: Vec<LiveTemplate> = built_in
        .iter()
        .filter(|b| {
            !user.iter().any(|u| match u {
                UserEntry::Removed(g, n) => (g.clone(), n.clone()) == key(b),
                UserEntry::Template(_) => false,
            })
        })
        .map(|b| {
            user.iter()
                .find_map(|u| match u {
                    UserEntry::Template(t) if key(t) == key(b) => Some(t.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| b.clone())
        })
        .collect();
    for u in user {
        if let UserEntry::Template(t) = u
            && !built_in.iter().any(|b| key(b) == key(t))
            && !out.iter().any(|o| key(o) == key(t))
        {
            out.push(t.clone());
        }
    }
    out
}

/// The user's entries that make `wanted` from `built_in`: each template
/// that isn't a built-in one as it ships, and each built-in one missing.
pub fn diff(built_in: &[LiveTemplate], wanted: &[LiveTemplate]) -> Vec<UserEntry> {
    let key = |t: &LiveTemplate| (t.group.clone(), t.name.clone());
    let mut out: Vec<UserEntry> = built_in
        .iter()
        .filter(|b| !wanted.iter().any(|w| key(w) == key(b)))
        .map(|b| UserEntry::Removed(b.group.clone(), b.name.clone()))
        .collect();
    for w in wanted {
        if !built_in.iter().any(|b| b == w) {
            out.push(UserEntry::Template(w.clone()));
        }
    }
    out
}

/// The settings' key for the user's entries.
pub const SETTINGS_KEY: &str = "live_templates";

/// Settings ▸ Editor ▸ Live Templates' "By default expand with" (D-643):
/// `Tab`, `Enter` or `Space`.
pub const EXPAND_WITH_KEY: &str = "editor.live_templates_expand_with";

// ── In the editor ────────────────────────────────────────────────────────

/// The workbench's live templates (D-627): every language's, the user's
/// changes over them, and the Insert Live Template popup.
#[derive(Default)]
pub struct Engine {
    contributions: Vec<LiveTemplatesContribution>,
    /// Every language's templates as they ship.
    pub built_in: Vec<LiveTemplate>,
    /// Every context kind, the platform's `EVERYWHERE` first.
    pub types: Vec<ContextType>,
    /// The templates in effect.
    pub templates: Vec<LiveTemplate>,
    functions: Rc<Vec<TemplateFunction>>,
    /// The user's entries the templates were made with.
    user_for: Option<Value>,
    popup: Option<Shown>,
    /// A field's choices while they show (D-644).
    choices: Option<ChoicesShown>,
    /// The project's folder, for `fileRelativePath()`.
    pub root: Option<PathBuf>,
    /// Templates that reformat (D-645): to reformat now (an editor and
    /// chars), and those to reformat again when they end (an editor and
    /// a marker over the template).
    reformat_now: Vec<(oxide_ui::kit::WidgetId, Range<usize>)>,
    reformat_at_end: Vec<(oxide_ui::kit::WidgetId, usize)>,
}

/// An `enum(…)` field's list while it shows (D-644).
struct ChoicesShown {
    overlay: oxide_ui::kit::WidgetId,
    editor: oxide_ui::kit::WidgetId,
    version: u64,
    values: Vec<String>,
    chosen: Rc<std::cell::Cell<Option<usize>>>,
}

/// What a key after an abbreviation did (D-643).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expanded {
    /// Nothing: the key does what it otherwise does.
    No,
    /// A template went in (true: completion opens at its first field).
    Inserted(bool),
    /// Several apply: a list to choose from shows.
    Choosing,
}

/// The Insert Live Template popup while it shows.
struct Shown {
    overlay: oxide_ui::kit::WidgetId,
    editor: oxide_ui::kit::WidgetId,
    version: u64,
    path: PathBuf,
    /// Replaced by the template chosen (chars): the prefix typed, or the
    /// lines surrounded.
    range: Range<usize>,
    surround: Option<String>,
    items: Vec<usize>,
    chosen: Rc<std::cell::Cell<Option<usize>>>,
}

/// Where a template would go in an editor.
struct Site {
    text: String,
    /// The line the caret is on, up to it.
    line_before: String,
    caret: usize,
    unit: String,
}

/// The platform's context kind.
pub fn everywhere() -> ContextType {
    ContextType {
        id: EVERYWHERE,
        title: "Everywhere",
        parent: EVERYWHERE,
    }
}

impl Engine {
    pub fn new(contributions: Vec<LiveTemplatesContribution>) -> Self {
        let mut types = vec![everywhere()];
        let mut built_in = Vec::new();
        let mut functions = Vec::new();
        for c in &contributions {
            types.extend(c.contexts.iter().cloned());
            built_in.extend(c.templates.iter().cloned());
            functions.extend(c.functions.iter().cloned());
        }
        Self {
            templates: built_in.clone(),
            built_in,
            types,
            functions: Rc::new(functions),
            contributions,
            user_for: None,
            popup: None,
            choices: None,
            root: None,
            reformat_now: Vec::new(),
            reformat_at_end: Vec::new(),
        }
    }

    /// The user's entries (`settings.toml`'s `live_templates`) changed:
    /// the templates in effect again. Cheap when they didn't.
    pub fn sync_settings(&mut self, user: &Value) {
        if self.user_for.as_ref() == Some(user) {
            return;
        }
        self.templates = effective(&self.built_in, &from_json(user));
        self.user_for = Some(user.clone());
    }

    /// The context kinds at byte `offset` of `path`'s `text`.
    pub fn contexts_at(&self, path: &Path, text: &str, offset: usize) -> Vec<&'static str> {
        let ext = crate::language::file_ext(path).unwrap_or_default();
        self.contributions
            .iter()
            .filter(|c| c.extensions.contains(&ext.as_str()))
            .filter_map(|c| c.context_at.as_ref())
            .flat_map(|f| f(text, offset.min(text.len())))
            .collect()
    }

    /// The templates that apply at byte `offset` of `path`'s `text`.
    pub fn applicable(&self, path: &Path, text: &str, offset: usize) -> Vec<usize> {
        let at = self.contexts_at(path, text, offset);
        (0..self.templates.len())
            .filter(|&i| applies(&self.templates[i], &at, &self.types))
            .collect()
    }

    fn site(e: &oxide_editor::EditorView) -> Site {
        let caret = e.buffer.caret();
        let (line, col) = e.buffer.char_to_line_col(caret);
        let full = e.buffer.line(line);
        let line_before: String = full.chars().take(col).collect();
        let f = e.buffer.format().indent;
        Site {
            text: e.buffer.text(),
            line_before,
            caret,
            unit: if f.tabs {
                "\t".into()
            } else {
                " ".repeat(f.width.max(1))
            },
        }
    }

    fn eval_cx(
        &self,
        text: &str,
        range: Range<usize>,
        path: &Path,
        selection: &str,
        comments: oxide_editor::CommentTokens,
        wants_clipboard: bool,
    ) -> EvalCx {
        // The text as the template sees it: without what it replaces.
        let a = char_to_byte(text, range.start);
        let b = char_to_byte(text, range.end);
        EvalCx {
            text: format!("{}{}", &text[..a], &text[b..]).into(),
            offset: a,
            path: path.to_path_buf(),
            selection: selection.to_string(),
            // The system clipboard, as IntelliJ's `clipboard()` (D-644);
            // OxIDE's own last copy when it holds no text. Read only for
            // a template that asks (the pasteboard is the system's).
            clipboard: wants_clipboard
                .then(|| {
                    oxide_ui::clipboard::get()
                        .or_else(|| oxide_editor::clipboard_history().into_iter().next())
                })
                .flatten(),
            functions: self.functions.clone(),
            comments,
            root: self.root.clone(),
        }
    }

    /// Insert template `i` over `range` (chars) of `editor`; returns
    /// whether completion should open (its first field is `complete()`).
    fn insert(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
        i: usize,
        range: Range<usize>,
        selection: Option<&str>,
    ) -> bool {
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return false;
        };
        let site = Self::site(e);
        let indent = {
            let line = e.buffer.char_to_line_col(range.start).0;
            e.buffer
                .line(line)
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect::<String>()
        };
        let comments = e.comment_tokens().clone();
        let wants_clipboard = self.templates[i]
            .variables
            .iter()
            .any(|v| v.expression.contains("clipboard") || v.default.contains("clipboard"));
        let cx = self.eval_cx(
            &site.text,
            range.clone(),
            path,
            selection.unwrap_or(""),
            comments,
            wants_clipboard,
        );
        let t = instantiate(
            &self.templates[i],
            &Place {
                indent: &indent,
                unit: &site.unit,
            },
            &cx,
        );
        let len = t.text.chars().count();
        let reformat = self.templates[i].reformat;
        let ends = t.fields.iter().any(|f| f.stop && !f.ranges.is_empty());
        let rects = e.insert_template(range.clone(), t);
        let complete = e.take_wants_completion();
        // "Reformat according to style" (D-645), as IntelliJ's
        // `TemplateState`: once it's in, and again when it ends.
        if reformat {
            let r = range.start..range.start + len;
            self.reformat_now.push((editor, r.clone()));
            if ends && e.in_template() {
                let m = e.buffer.add_marker(r);
                self.reformat_at_end.push((editor, m));
            }
        }
        for r in rects {
            tree.invalidate(r);
        }
        complete
    }

    /// The abbreviations that expand with Space (D-643), for the editor's
    /// check as Space is typed.
    pub fn space_abbreviations(&self, default: ExpandWith) -> Vec<String> {
        let mut out: Vec<String> = self
            .templates
            .iter()
            .filter(|t| !t.deactivated && t.expand_with.resolve(default) == ExpandWith::Space)
            .map(|t| t.name.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// A key after an abbreviation (IntelliJ's Expand Live Template by
    /// Tab, and by Enter or Space, D-643): the templates by that name that
    /// apply there and expand with `key` (theirs, else `default`). One
    /// goes in; several show a list to choose from, as IntelliJ's
    /// `TemplateManagerImpl` does.
    pub fn expand_by_key(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
        key: ExpandWith,
        default: ExpandWith,
    ) -> Expanded {
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return Expanded::No;
        };
        if e.in_template()
            || !e.buffer.sel.is_empty()
            || e.buffer.has_extra_carets()
            || e.buffer.read_only()
        {
            return Expanded::No;
        }
        let site = Self::site(e);
        let Some(name) = abbreviation(
            &site.line_before,
            self.templates
                .iter()
                .filter(|t| t.expand_with.resolve(default) == key)
                .map(|t| t.name.as_str()),
        ) else {
            return Expanded::No;
        };
        let start = site.caret - name.chars().count();
        let at = self.contexts_at(path, &site.text, char_to_byte(&site.text, start));
        let found: Vec<usize> = (0..self.templates.len())
            .filter(|&i| {
                let t = &self.templates[i];
                t.name == name
                    && t.expand_with.resolve(default) == key
                    && applies(t, &at, &self.types)
            })
            .collect();
        match found.as_slice() {
            [] => Expanded::No,
            [i] => Expanded::Inserted(self.insert(tree, editor, path, *i, start..site.caret, None)),
            _ => {
                self.open_list(tree, editor, path, found, start..site.caret, None, &name);
                Expanded::Choosing
            }
        }
    }

    /// Tab after an abbreviation: [`Self::expand_by_key`] with Tab.
    /// `Some(complete)` if one went in.
    pub fn expand_by_tab(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
    ) -> Option<bool> {
        match self.expand_by_key(tree, editor, path, ExpandWith::Tab, ExpandWith::Tab) {
            Expanded::Inserted(c) => Some(c),
            _ => None,
        }
    }

    /// Insert Live Template (⌘J), or Surround with Live Template (⌥⌘J):
    /// the templates that apply at the caret (those starting with the
    /// word typed before it, else all), or that surround, in a popup.
    /// Returns a notice when there are none.
    pub fn show_popup(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
        surround: bool,
    ) -> Option<&'static str> {
        self.close(tree);
        let e = tree.get_mut_quiet::<oxide_editor::EditorView>(editor)?;
        if e.buffer.read_only() {
            return Some("The file is read-only");
        }
        let site = Self::site(e);
        let (range, selection, prefix) = if surround {
            let (range, text) = Self::surround_range(e);
            (range, Some(text), String::new())
        } else {
            let word: String = site
                .line_before
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let start = site.caret - word.chars().count();
            (start..site.caret, None, word)
        };
        let offset = char_to_byte(&site.text, range.start);
        let mut items: Vec<usize> = self
            .applicable(path, &site.text, offset)
            .into_iter()
            .filter(|&i| surrounds(&self.templates[i]) == surround)
            .collect();
        let (range, prefix) = if !surround
            && items
                .iter()
                .any(|&i| self.templates[i].name.starts_with(&prefix))
        {
            items.retain(|&i| self.templates[i].name.starts_with(&prefix));
            (range, prefix)
        } else if surround {
            (range, prefix)
        } else {
            (site.caret..site.caret, String::new())
        };
        if items.is_empty() {
            return Some(if surround {
                "No live templates surround here"
            } else {
                "No live templates apply here"
            });
        }
        self.open_list(tree, editor, path, items, range, selection, &prefix);
        None
    }

    /// The popup of templates `items` (sorted by name) to go over `range`
    /// (chars) of `editor`, the `prefix` typed lit.
    #[allow(clippy::too_many_arguments)]
    fn open_list(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
        mut items: Vec<usize>,
        range: Range<usize>,
        selection: Option<String>,
        prefix: &str,
    ) {
        use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList};
        self.close(tree);
        items.sort_by(|a, b| self.templates[*a].name.cmp(&self.templates[*b].name));
        let rows: Vec<PopupItem> = items
            .iter()
            .map(|&i| {
                let t = &self.templates[i];
                PopupItem {
                    label: t.name.clone(),
                    detail: t.group.clone(),
                    matches: if prefix.is_empty() {
                        Vec::new()
                    } else {
                        std::iter::once(0..prefix.len().min(t.name.len())).collect()
                    },
                    label_detail: format!("  {}", t.description),
                    hint: String::new(),
                    badge: None,
                    icon: None,
                    inline: Vec::new(),
                    submenu: false,
                    deprecated: false,
                    font: None,
                }
            })
            .collect();
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return;
        };
        let version = e.buffer.version();
        let cell = e.char_rect(range.start);
        let overlay = tree.show_overlay(
            Popup::default(),
            cell,
            oxide_ui::kit::OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(rows, 0).on_accept(move |_, i| c.set(Some(i)));
        list.overlay = Some(overlay);
        tree.add_child(overlay, list);
        self.popup = Some(Shown {
            overlay,
            editor,
            version,
            path: path.to_path_buf(),
            range,
            surround: selection,
            items,
            chosen,
        });
    }

    /// What a surrounding template takes (D-627): a selection over lines
    /// takes them whole (and the caret's line without one), from their
    /// first one's indent; else the selection. Chars and the text.
    fn surround_range(e: &oxide_editor::EditorView) -> (Range<usize>, String) {
        let sel = e.buffer.sel.range();
        let (l0, _) = e.buffer.char_to_line_col(sel.start);
        let (l1, c1) = e.buffer.char_to_line_col(sel.end);
        let l1 = if l1 > l0 && c1 == 0 { l1 - 1 } else { l1 };
        let whole = sel.is_empty() || l0 != l1 || {
            let line = e.buffer.line(l0);
            sel.len() == line.trim_end_matches(['\n', '\r']).chars().count()
        };
        let range = if whole {
            let first = e.buffer.line(l0);
            let lead = first
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .count();
            let last = e.buffer.line(l1);
            let end = last.trim_end_matches(['\n', '\r']).chars().count();
            e.buffer.line_col_to_char(l0, lead)..e.buffer.line_col_to_char(l1, end)
        } else {
            sel
        };
        let text: String = e.buffer.rope().slice(range.clone()).to_string();
        (range, text)
    }

    /// The templates that surround and apply where `editor`'s selection
    /// starts (D-646: Surround With's live templates), by name.
    pub fn surrounding(
        &self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
    ) -> Vec<usize> {
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return Vec::new();
        };
        if e.buffer.read_only() {
            return Vec::new();
        }
        let (range, _) = Self::surround_range(e);
        let text = e.buffer.text();
        let offset = char_to_byte(&text, range.start);
        let mut out: Vec<usize> = self
            .applicable(path, &text, offset)
            .into_iter()
            .filter(|&i| surrounds(&self.templates[i]))
            .collect();
        out.sort_by(|a, b| self.templates[*a].name.cmp(&self.templates[*b].name));
        out
    }

    /// Surround `editor`'s selection with template `i` (D-646: chosen in
    /// Surround With). `Some(complete)` if it went in.
    pub fn surround_with(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
        i: usize,
    ) -> Option<bool> {
        let e = tree.get_mut_quiet::<oxide_editor::EditorView>(editor)?;
        if i >= self.templates.len() || e.buffer.read_only() {
            return None;
        }
        let (range, text) = Self::surround_range(e);
        Some(self.insert(tree, editor, path, i, range, Some(&text)))
    }

    /// The ranges to reformat now (D-645): templates that just went in,
    /// and those whose filling in just ended.
    pub fn take_reformats(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
    ) -> Vec<(oxide_ui::kit::WidgetId, Range<usize>)> {
        let mut out = std::mem::take(&mut self.reformat_now);
        self.reformat_at_end.retain(|&(editor, m)| {
            let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
                return false;
            };
            if e.in_template() {
                return true;
            }
            if let Some(r) = e.buffer.marker(m) {
                out.push((editor, r));
            }
            e.buffer.remove_marker(m);
            false
        });
        out
    }

    /// Each frame: a field with choices just reached in `editor` (the
    /// active one) shows them under the caret, as IntelliJ's lookup for
    /// `enum(…)`; the one chosen goes in the field (D-644). The list goes
    /// when the text changes otherwise or the field is left.
    pub fn run_choices(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
        editor: Option<oxide_ui::kit::WidgetId>,
    ) {
        use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList};
        if let Some(c) = &self.choices {
            let e = tree.get_mut_quiet::<oxide_editor::EditorView>(c.editor);
            let version = e.as_ref().map(|e| e.buffer.version());
            if let Some(i) = c.chosen.take() {
                let c = self.choices.take().expect("shown");
                if tree.is_overlay(c.overlay) {
                    tree.close_overlay(c.overlay);
                }
                if version == Some(c.version)
                    && let Some(v) = c.values.get(i)
                    && let Some(e) = tree.get_mut::<oxide_editor::EditorView>(c.editor)
                {
                    for r in e.choose_in_field(v) {
                        tree.invalidate(r);
                    }
                }
            } else if !tree.is_overlay(c.overlay) || version != Some(c.version) {
                let c = self.choices.take().expect("shown");
                if tree.is_overlay(c.overlay) {
                    tree.close_overlay(c.overlay);
                }
            }
        }
        let Some(editor) = editor else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return;
        };
        let values = e.take_wants_choices();
        if values.is_empty() {
            return;
        }
        let version = e.buffer.version();
        let current = e.buffer.selected_text();
        let cell = e.char_rect(e.buffer.selected_range().start);
        if let Some(c) = self.choices.take()
            && tree.is_overlay(c.overlay)
        {
            tree.close_overlay(c.overlay);
        }
        let rows: Vec<PopupItem> = values
            .iter()
            .map(|v| PopupItem {
                label: v.clone(),
                ..Default::default()
            })
            .collect();
        let overlay = tree.show_overlay(
            Popup::default(),
            cell,
            oxide_ui::kit::OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(rows, 0).on_accept(move |_, i| c.set(Some(i)));
        // The field's value selected, as the lookup preselects it.
        if let Some(i) = values.iter().position(|v| *v == current) {
            list.set_selected(i);
        }
        list.overlay = Some(overlay);
        tree.add_child(overlay, list);
        self.choices = Some(ChoicesShown {
            overlay,
            editor,
            version,
            values,
            chosen,
        });
    }

    pub fn close(&mut self, tree: &mut oxide_ui::kit::WidgetTree) {
        if let Some(p) = self.popup.take()
            && tree.is_overlay(p.overlay)
        {
            tree.close_overlay(p.overlay);
        }
    }

    /// A new template from code (Save as Live Template, D-628): its text
    /// dedented, `$` written `$$`, in the language's top kind at byte
    /// `offset` (else everywhere), in the user's group.
    pub fn template_from(
        &self,
        path: &Path,
        text: &str,
        offset: usize,
        code: &str,
    ) -> LiveTemplate {
        let kinds = self.contexts_at(path, text, offset);
        // The top of the first kind's line: the language itself.
        let top = kinds
            .first()
            .map(|k| {
                let mut k = *k;
                for _ in 0..16 {
                    match self.types.iter().find(|t| t.id == k) {
                        Some(t) if t.parent != EVERYWHERE && t.id != EVERYWHERE => k = t.parent,
                        _ => break,
                    }
                }
                k
            })
            .unwrap_or(EVERYWHERE);
        LiveTemplate {
            group: crate::live_templates_page::USER_GROUP.to_string(),
            name: String::new(),
            description: String::new(),
            text: dedent(code.trim_end_matches('\n')).replace('$', "$$"),
            variables: Vec::new(),
            contexts: [(top.to_string(), true)].into(),
            // IntelliJ's `SaveAsTemplateAction`: reformatted; a new
            // `TemplateImpl`'s names shortened.
            reformat: true,
            ..LiveTemplate::new_user()
        }
    }

    /// Whether the popup shows.
    pub fn is_open(&self) -> bool {
        self.popup.is_some()
    }

    /// Each frame while the popup is up: the template chosen goes in (if
    /// the text is as it was). `Some((editor, complete))` if one did.
    pub fn run(
        &mut self,
        tree: &mut oxide_ui::kit::WidgetTree,
    ) -> Option<(oxide_ui::kit::WidgetId, bool)> {
        let p = self.popup.as_ref()?;
        let version = tree
            .get_mut_quiet::<oxide_editor::EditorView>(p.editor)
            .map(|e| e.buffer.version());
        let chosen = p.chosen.take();
        if chosen.is_none() {
            // Closed (Escape, a click elsewhere), or the text changed.
            if !tree.is_overlay(p.overlay) || version != Some(p.version) {
                self.close(tree);
            }
            return None;
        }
        let p = self.popup.take()?;
        if tree.is_overlay(p.overlay) {
            tree.close_overlay(p.overlay);
        }
        if version != Some(p.version) {
            return None;
        }
        let i = *p.items.get(chosen?)?;
        let complete = self.insert(tree, p.editor, &p.path, i, p.range, p.surround.as_deref());
        Some((p.editor, complete))
    }
}

/// Byte offset of char `at` in `text`.
fn char_to_byte(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(b, _)| b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<templateSet group="Test">
        <template name="pd" description="debug" value="eprintln!(&quot;$COPY$ = {:?}&quot;, $EXPR$);">
            <variable name="EXPR" expression="" defaultValue="" alwaysStopAt="true"/>
            <variable name="COPY" expression="EXPR" defaultValue="" alwaysStopAt="true"/>
            <context><option name="T_STATEMENT" value="true"/></context>
        </template>
        <template name="f" description="field" value="$IDENT$: $TYPE$,">
            <variable name="IDENT" expression="" defaultValue="&quot;foo&quot;" alwaysStopAt="false"/>
            <variable name="TYPE" expression="" defaultValue="&quot;u32&quot;" alwaysStopAt="true"/>
            <context><option name="T" value="true"/><option name="T_EXPRESSION" value="false"/></context>
        </template>
    </templateSet>"#;

    fn types() -> Vec<ContextType> {
        vec![
            ContextType {
                id: "T",
                title: "T",
                parent: EVERYWHERE,
            },
            ContextType {
                id: "T_STATEMENT",
                title: "Statement",
                parent: "T",
            },
            ContextType {
                id: "T_EXPRESSION",
                title: "Expression",
                parent: "T",
            },
        ]
    }

    fn cx() -> EvalCx {
        EvalCx {
            text: "".into(),
            offset: 0,
            path: PathBuf::from("/p/src/main.rs"),
            selection: String::new(),
            clipboard: None,
            functions: Rc::new(Vec::new()),
            comments: oxide_editor::CommentTokens {
                line: Some("// ".into()),
                block: Some(("/*".into(), "*/".into())),
                line_wrap: None,
            },
            root: Some(PathBuf::from("/p")),
        }
    }

    #[test]
    fn reads_intellij_xml() {
        let t = parse_xml(XML).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].group, "Test");
        assert_eq!(t[0].text, "eprintln!(\"$COPY$ = {:?}\", $EXPR$);");
        assert_eq!(t[0].variables[1].expression, "EXPR");
        assert!(!t[1].variables[0].always_stop);
        assert_eq!(t[1].variables[0].default, "\"foo\"");
        assert!(parse_xml("<x/>").is_err());
    }

    /// A kind a template doesn't set follows its parent's (IntelliJ's).
    #[test]
    fn contexts_follow_their_parents() {
        let t = parse_xml(XML).unwrap();
        let ty = types();
        assert!(applies(&t[0], &["T_STATEMENT"], &ty));
        assert!(!applies(&t[0], &["T_EXPRESSION"], &ty));
        assert!(!applies(&t[0], &[], &ty), "a comment: no kinds");
        assert!(applies(&t[1], &["T_STATEMENT"], &ty), "T's");
        assert!(!applies(&t[1], &["T_EXPRESSION"], &ty), "off there");
    }

    #[test]
    fn expressions_parse_and_evaluate() {
        let e = parse_expr(r#"concat(camelCase(NAME), "X\"")"#).unwrap();
        assert!(e.reads_variables());
        let get = |n: &str| (n == "NAME").then(|| "my_long-name".to_string());
        assert_eq!(cx().eval(&e, &get).as_deref(), Some("myLongNameX\""));
        for (f, arg, out) in [
            ("snakeCase", "fooBarBaz", "foo_bar_baz"),
            ("capitalizeAndUnderscore", "fooBar", "FOO_BAR"),
            ("lowercaseAndDash", "FooBar", "foo-bar"),
            ("capitalize", "foo", "Foo"),
            ("decapitalize", "Foo", "foo"),
            ("underscoresToSpaces", "a_b", "a b"),
        ] {
            let e = parse_expr(&format!("{f}(\"{arg}\")")).unwrap();
            assert_eq!(cx().eval(&e, &|_| None).as_deref(), Some(out), "{f}");
        }
        let file = parse_expr("fileNameWithoutExtension()").unwrap();
        assert_eq!(cx().eval(&file, &|_| None).as_deref(), Some("main"));
        assert!(parse_expr("complete()").unwrap().completes());
        assert_eq!(parse_expr("a(").map(|_| ()), None);
        assert_eq!(parse_expr(""), None);
        let date = cx()
            .eval(&parse_expr("date()").unwrap(), &|_| None)
            .unwrap();
        assert_eq!(date.len(), 10);
        // IntelliJ's other platform macros (D-644).
        let ev = |e: &str| cx().eval(&parse_expr(e).unwrap(), &|_| None);
        assert_eq!(ev("lineCommentStart()").as_deref(), Some("//"));
        assert_eq!(ev("blockCommentStart()").as_deref(), Some("/*"));
        assert_eq!(ev("blockCommentEnd()").as_deref(), Some("*/"));
        assert_eq!(ev("commentStart()").as_deref(), Some("//"));
        assert_eq!(ev("commentEnd()").as_deref(), Some(""));
        assert_eq!(ev("fileRelativePath()").as_deref(), Some("src/main.rs"));
        assert_eq!(
            ev("spacesToUnderscores(\"a b c\")").as_deref(),
            Some("a_b_c")
        );
        assert_eq!(
            ev("escapeString(\"say \\\"hi\\\"\")").as_deref(),
            Some("say \\\"hi\\\"")
        );
        assert_eq!(ev("showParameterInfo()"), None);
        let at = ((2026, 3, 5), (14, 7, 9));
        assert_eq!(
            simple_date_format("yyyy-MM-dd HH:mm:ss", at),
            "2026-03-05 14:07:09"
        );
        assert_eq!(
            simple_date_format("d MMM yy, h:mm a", at),
            "5 Mar 26, 2:07 PM"
        );
        assert_eq!(
            simple_date_format("EEEE, MMMM d 'at' HH''mm", at),
            "Thursday, March 5 at 14'07"
        );
        // `enum`: its first choice, and the field's list.
        let t = parse_xml(
            r#"<templateSet group="T"><template name="e" value="$K$"><variable name="K" expression="enum(&quot;pub&quot;, &quot;pub(crate)&quot;)" defaultValue="" alwaysStopAt="true"/></template></templateSet>"#,
        )
        .unwrap();
        let text = instantiate(
            &t[0],
            &Place {
                indent: "",
                unit: "    ",
            },
            &cx(),
        );
        assert_eq!(text.text, "pub");
        assert_eq!(text.fields[0].choices, ["pub", "pub(crate)"]);
    }

    /// Variables land where they occur, `$END$` where the caret ends, a
    /// skippable defined one isn't stopped at, and later lines take the
    /// line's indent and the file's unit.
    #[test]
    fn instantiates_with_fields_and_indent() {
        let t = parse_xml(XML).unwrap();
        let place = Place {
            indent: "  ",
            unit: "  ",
        };
        let i = instantiate(&t[0], &place, &cx());
        assert_eq!(i.text, "eprintln!(\" = {:?}\", );");
        assert_eq!(
            i.fields
                .iter()
                .map(|f| (f.name.as_str(), f.ranges.clone(), f.compute.is_some()))
                .collect::<Vec<_>>(),
            vec![
                ("EXPR", std::iter::once(21..21).collect(), false),
                ("COPY", std::iter::once(11..11).collect(), true)
            ]
        );
        assert_eq!(i.end, i.text.chars().count());
        let i = instantiate(&t[1], &place, &cx());
        assert_eq!(i.text, "foo: u32,");
        assert!(!i.fields[0].stop && i.fields[1].stop);
        let block = LiveTemplate {
            name: "loop".into(),
            text: "loop {\n    $END$\n}".into(),
            ..Default::default()
        };
        let i = instantiate(&block, &place, &cx());
        assert_eq!(i.text, "loop {\n    \n  }");
        assert_eq!(i.end, 11);
        // Linked: the same variable twice.
        let twice = LiveTemplate {
            name: "c".into(),
            text: "|$P$| $P$$$".into(),
            ..Default::default()
        };
        let i = instantiate(&twice, &place, &cx());
        assert_eq!(i.text, "|| $");
        assert_eq!(i.fields[0].ranges, vec![1..1, 3..3]);
    }

    #[test]
    fn selection_goes_in_indented() {
        let t = LiveTemplate {
            name: "s".into(),
            text: "if x {\n    $SELECTION$\n}$END$".into(),
            ..Default::default()
        };
        let mut c = cx();
        c.selection = "    a();\n        b();\n    c();\n".into();
        let place = Place {
            indent: "    ",
            unit: "    ",
        };
        let i = instantiate(&t, &place, &c);
        assert_eq!(
            i.text,
            "if x {\n        a();\n            b();\n        c();\n\n    }"
        );
        assert!(surrounds(&t));
    }

    #[test]
    fn abbreviation_before_the_caret() {
        let names = ["p", "pd", "ppd", "fmt"];
        let ab = |s: &str| abbreviation(s, names.iter().copied());
        assert_eq!(ab("    pd").as_deref(), Some("pd"));
        assert_eq!(ab("x.p"), Some("p".into()));
        assert_eq!(ab("    upd"), None, "part of a word");
        assert_eq!(ab("let s = fmt").as_deref(), Some("fmt"));
    }

    /// The user's changes: a built-in one changed or removed, their own
    /// added; and back to entries.
    #[test]
    fn user_changes_override_built_in_ones() {
        let built = parse_xml(XML).unwrap();
        let mut wanted = built.clone();
        wanted[0].description = "mine".into();
        wanted.remove(1);
        wanted.push(LiveTemplate {
            group: "User".into(),
            name: "hi".into(),
            text: "hello".into(),
            ..Default::default()
        });
        let entries = diff(&built, &wanted);
        assert_eq!(entries.len(), 3);
        let json = to_json(&entries);
        let back = from_json(&json);
        assert_eq!(back, entries);
        assert_eq!(effective(&built, &back), wanted);
        assert!(diff(&built, &built).is_empty());
    }
}
