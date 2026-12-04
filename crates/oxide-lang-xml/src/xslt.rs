//! XSLT stylesheets (S25, IntelliJ's XSLT support): named templates and
//! variables and parameters found, so `call-template` and `$name` go to
//! their declarations, complete, and are checked (an undefined template or
//! variable; a local variable never used).

use std::ops::Range;

use crate::check::Problem;
use crate::dom::{Doc, Kind};

/// Whether `doc` is a stylesheet.
pub fn is_stylesheet(doc: &Doc) -> bool {
    doc.root()
        .is_some_and(|r| matches!(doc.nodes[r].local(), "stylesheet" | "transform"))
}

fn is_xsl(doc: &Doc, n: usize, local: &str) -> bool {
    let node = &doc.nodes[n];
    node.kind == Kind::Element
        && node.local() == local
        && (node.prefix().is_some_and(|p| {
            doc.namespace(n, Some(p)).as_deref() == Some("http://www.w3.org/1999/XSL/Transform")
        }) || node.prefix() == Some("xsl"))
}

/// A variable or parameter: its name, where, and the nodes it's seen in
/// (its scope: its following siblings and theirs; the whole stylesheet
/// for a global one).
#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub range: Range<usize>,
    pub node: usize,
    pub global: bool,
}

/// `$name` references in attributes (XPath ones, and `{…}` in others):
/// each name and where.
pub fn var_refs(doc: &Doc) -> Vec<(String, Range<usize>, usize)> {
    let mut out = Vec::new();
    for (i, n) in doc.nodes.iter().enumerate() {
        if n.kind != Kind::Element {
            continue;
        }
        for a in &n.attrs {
            let v = &a.value;
            let mut at = 0;
            while let Some(j) = v[at..].find('$') {
                let s = at + j + 1;
                let len = v[s..]
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')))
                    .unwrap_or(v.len() - s);
                if len > 0 {
                    let start = a.value_range.start + s;
                    out.push((v[s..s + len].to_string(), start..start + len, i));
                }
                at = s + len;
            }
        }
    }
    out
}

pub fn templates(doc: &Doc) -> Vec<(String, Range<usize>)> {
    (0..doc.nodes.len())
        .filter(|n| is_xsl(doc, *n, "template"))
        .filter_map(|n| {
            let a = doc.nodes[n].attr("name")?;
            Some((a.value.clone(), a.value_range.clone()))
        })
        .collect()
}

pub fn calls(doc: &Doc) -> Vec<(String, Range<usize>)> {
    (0..doc.nodes.len())
        .filter(|n| is_xsl(doc, *n, "call-template"))
        .filter_map(|n| {
            let a = doc.nodes[n].attr("name")?;
            Some((a.value.clone(), a.value_range.clone()))
        })
        .collect()
}

pub fn vars(doc: &Doc) -> Vec<Var> {
    let root = doc.root();
    (0..doc.nodes.len())
        .filter(|n| is_xsl(doc, *n, "variable") || is_xsl(doc, *n, "param"))
        .filter_map(|n| {
            let a = doc.nodes[n].attr("name")?;
            Some(Var {
                name: a.value.clone(),
                range: a.value_range.clone(),
                node: n,
                global: doc.nodes[n].parent == root,
            })
        })
        .collect()
}

/// Whether `v` is visible at node `at`: a global anywhere; a local in
/// its following siblings (and their descendants); a template's param
/// in the template.
fn visible(doc: &Doc, v: &Var, at: usize) -> bool {
    if v.global {
        return true;
    }
    let Some(parent) = doc.nodes[v.node].parent else {
        return false;
    };
    let start = doc.nodes[v.node].range().end;
    // `at` inside the parent, after the declaration.
    let r = doc.nodes[at].range();
    let pr = doc.nodes[parent].range();
    pr.start <= r.start && r.end <= pr.end && r.start >= start
        || (is_xsl(doc, v.node, "param") && pr.start <= r.start && r.end <= pr.end && at != v.node)
}

/// The declaration of what's at `at`: a template's name or a variable's.
pub fn declaration(doc: &Doc, at: usize) -> Option<Range<usize>> {
    if let Some((name, _)) = calls(doc)
        .into_iter()
        .find(|(_, r)| r.start <= at && at <= r.end)
    {
        return templates(doc)
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|t| t.1);
    }
    let (name, _, node) = var_refs(doc)
        .into_iter()
        .find(|(_, r, _)| r.start <= at && at <= r.end)?;
    vars(doc)
        .into_iter()
        .filter(|v| v.name == name && visible(doc, v, node))
        .max_by_key(|v| v.range.start)
        .map(|v| v.range)
}

/// Template names (in a `call-template`'s name) or variables (after `$`)
/// at `at`: the labels and what they replace.
pub fn complete(doc: &Doc, text: &str, at: usize) -> Option<(Vec<String>, Range<usize>)> {
    let before = &text[..at];
    let word = before
        .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')))
        .map_or(0, |i| i + 1);
    if before[..word].ends_with('$') {
        let node = doc.element_at(at)?;
        let mut names: Vec<String> = vars(doc)
            .into_iter()
            .filter(|v| visible(doc, v, node) || v.global)
            .map(|v| v.name)
            .collect();
        names.sort();
        names.dedup();
        return Some((names, word..at));
    }
    let n = doc.element_at(at)?;
    if is_xsl(doc, n, "call-template")
        && let Some(a) = doc.nodes[n].attr("name")
        && a.value_range.start <= at
        && at <= a.value_range.end
    {
        let mut names: Vec<String> = templates(doc).into_iter().map(|t| t.0).collect();
        names.sort();
        return Some((names, a.value_range.clone()));
    }
    None
}

/// What's wrong: templates and variables that aren't declared (unless
/// the stylesheet imports or includes others), and local variables never
/// used.
pub fn problems(doc: &Doc) -> Vec<Problem> {
    let mut out = Vec::new();
    let imports =
        (0..doc.nodes.len()).any(|n| is_xsl(doc, n, "import") || is_xsl(doc, n, "include"));
    let ts = templates(doc);
    let vs = vars(doc);
    let refs = var_refs(doc);
    if !imports {
        for (name, r) in calls(doc) {
            if !ts.iter().any(|(t, _)| *t == name) {
                out.push(Problem {
                    range: r,
                    message: format!("There's no template named '{name}'"),
                    error: true,
                });
            }
        }
        for (name, r, node) in &refs {
            if !vs.iter().any(|v| v.name == *name && visible(doc, v, *node)) {
                out.push(Problem {
                    range: r.clone(),
                    message: format!("Variable '{name}' isn't declared here"),
                    error: true,
                });
            }
        }
    }
    for v in &vs {
        if v.global || is_xsl(doc, v.node, "param") {
            continue;
        }
        if !refs
            .iter()
            .any(|(n, _, node)| *n == v.name && visible(doc, v, *node))
        {
            out.push(Problem {
                range: v.range.clone(),
                message: format!("Variable '{}' is never used", v.name),
                error: false,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom;

    const XSL: &str = r#"<xsl:stylesheet version="1.0" xmlns:xsl="http://www.w3.org/1999/XSL/Transform">
  <xsl:param name="title" select="'T'"/>
  <xsl:template match="/">
    <xsl:variable name="count" select="count(//item)"/>
    <xsl:variable name="unused" select="1"/>
    <h1 title="{$count}"><xsl:value-of select="$title"/></h1>
    <xsl:call-template name="list"/>
    <xsl:call-template name="gone"/>
    <xsl:value-of select="$nope"/>
  </xsl:template>
  <xsl:template name="list"><ul/></xsl:template>
</xsl:stylesheet>
"#;

    #[test]
    fn stylesheets() {
        let d = dom::parse(XSL);
        assert!(is_stylesheet(&d));
        let msgs: Vec<String> = problems(&d).into_iter().map(|p| p.message).collect();
        assert_eq!(
            msgs,
            [
                "There's no template named 'gone'",
                "Variable 'nope' isn't declared here",
                "Variable 'unused' is never used",
            ]
        );
        let at = XSL.find("name=\"list\"/>").unwrap() + 7;
        assert_eq!(&XSL[declaration(&d, at).unwrap()], "list");
        assert_eq!(
            declaration(&d, at).unwrap().start,
            XSL.rfind("\"list\"").unwrap() + 1
        );
        let at = XSL.find("$title").unwrap() + 2;
        assert_eq!(
            declaration(&d, at).unwrap().start,
            XSL.find("title\"").unwrap()
        );
        let at = XSL.find("$count").unwrap() + 2;
        assert_eq!(
            declaration(&d, at).unwrap().start,
            XSL.find("count\"").unwrap()
        );
        let at = XSL.find("$nope").unwrap() + 1;
        let (names, _) = complete(&d, XSL, at).unwrap();
        assert_eq!(names, ["count", "title", "unused"]);
        let at = XSL.find("\"gone\"").unwrap() + 1;
        assert_eq!(complete(&d, XSL, at).unwrap().0, ["list"]);
    }
}
