//! A document checked against its schema, and what may be typed where
//! (S25): elements in their places (content models), attributes known
//! and required, values of their types, and completion of each.

use std::ops::Range;

use crate::dom::{self, Doc, Kind};
use crate::schema::{AttrDecl, ElementDecl, Nfa, Schema, TypeDef, check_value};

/// A problem: where, what, and whether it's an error (else a warning).
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub range: Range<usize>,
    pub message: String,
    pub error: bool,
}

fn problem(range: Range<usize>, message: String) -> Problem {
    Problem {
        range,
        message,
        error: true,
    }
}

/// Attributes every element may have, whatever its schema.
fn universal(name: &str) -> bool {
    name == "xmlns"
        || name.starts_with("xmlns:")
        || name.starts_with("xml:")
        || name.starts_with("xsi:")
}

/// Each element's declaration as validation found it (by node).
pub type Decls = Vec<Option<ElementDecl>>;

/// The document's problems against `schema`, and each element's
/// declaration.
pub fn validate(doc: &Doc, text: &str, schema: &Schema) -> (Vec<Problem>, Decls) {
    let mut out = Vec::new();
    let mut decls: Decls = vec![None; doc.nodes.len()];
    let Some(root) = doc.root() else {
        return (out, decls);
    };
    match schema.element(&doc.nodes[root].name) {
        Some(d) => {
            decls[root] = Some(d.clone());
            element(doc, text, schema, root, d, &mut out, &mut decls);
        }
        None => out.push(problem(
            doc.nodes[root].name_range.clone(),
            format!(
                "Element '{}' isn't declared as a root by the schema",
                doc.nodes[root].name
            ),
        )),
    }
    (out, decls)
}

fn element(
    doc: &Doc,
    text: &str,
    schema: &Schema,
    n: usize,
    d: &ElementDecl,
    out: &mut Vec<Problem>,
    decls: &mut Decls,
) {
    let node = &doc.nodes[n];
    let t = schema.type_of(d);
    attributes(doc, schema, n, &t, out);
    if t.any {
        // Anything inside: its children by their global declarations.
        for c in doc.elements(n) {
            if let Some(cd) = schema.element(&doc.nodes[c].name) {
                decls[c] = Some(cd.clone());
                element(doc, text, schema, c, cd, out, decls);
            }
        }
        return;
    }
    // Text where only elements may be.
    let has_text = node.children.iter().any(|c| {
        matches!(doc.nodes[*c].kind, Kind::Text | Kind::CData)
            && !text[doc.nodes[*c].start.clone()].trim().is_empty()
    });
    if has_text && !t.mixed && t.simple.is_none() {
        let first = node
            .children
            .iter()
            .find(|c| {
                matches!(doc.nodes[**c].kind, Kind::Text | Kind::CData)
                    && !text[doc.nodes[**c].start.clone()].trim().is_empty()
            })
            .map(|c| doc.nodes[*c].start.clone())
            .unwrap_or(node.name_range.clone());
        let r = trimmed(text, first);
        out.push(problem(
            r,
            format!("Element '{}' can't have text", node.name),
        ));
    }
    if let Some(s) = &t.simple {
        let kids: Vec<usize> = doc.elements(n).collect();
        if let Some(c) = kids.first() {
            out.push(problem(
                doc.nodes[*c].name_range.clone(),
                format!("Element '{}' holds only text", node.name),
            ));
        } else if node.end.is_some() || node.self_closing {
            let inner = node.inner();
            let v = dom::unescape(&text[inner.clone()]);
            if let Err(e) = check_value(s, &v) {
                let r = if inner.is_empty() {
                    node.name_range.clone()
                } else {
                    trimmed(text, inner)
                };
                out.push(problem(r, e));
            }
        }
        return;
    }
    if t.empty {
        if let Some(c) = doc.elements(n).next() {
            out.push(problem(
                doc.nodes[c].name_range.clone(),
                format!("Element '{}' must be empty", node.name),
            ));
        }
        return;
    }
    // The children against the content model.
    let nfa = Nfa::build(schema, t.content.as_ref());
    let mut states = nfa.start();
    let mut seen_all: Vec<String> = Vec::new();
    for c in doc.elements(n) {
        let cn = &doc.nodes[c];
        let (next, cd) = nfa.step(&states, &cn.name);
        if next.is_empty() {
            let (allowed, any) = nfa.next(&states);
            let msg = if allowed.is_empty() && !any {
                format!(
                    "Element '{}' isn't allowed here: '{}' has no more children",
                    cn.name, node.name
                )
            } else {
                format!(
                    "Element '{}' isn't allowed here; expected {}",
                    cn.name,
                    expected(&allowed, any)
                )
            };
            out.push(problem(cn.name_range.clone(), msg));
            // Checked by its global declaration, if it has one.
            if let Some(g) = schema.element(&cn.name) {
                decls[c] = Some(g.clone());
                element(doc, text, schema, c, g, out, decls);
            }
            continue;
        }
        // `xs:all`: each at most once.
        if matches!(
            t.content.as_ref().map(|o| &o.p),
            Some(crate::schema::Particle::All(_))
        ) {
            if seen_all.contains(&cn.name) {
                out.push(problem(
                    cn.name_range.clone(),
                    format!("Element '{}' is there twice", cn.name),
                ));
            }
            seen_all.push(cn.name.clone());
        }
        states = next;
        let cd = cd.or_else(|| schema.element(&cn.name).cloned());
        if let Some(cd) = cd {
            decls[c] = Some(cd.clone());
            element(doc, text, schema, c, &cd, out, decls);
        }
    }
    if !nfa.accepts(&states) && (node.end.is_some() || node.self_closing) {
        let (allowed, any) = nfa.next(&states);
        out.push(problem(
            node.name_range.clone(),
            format!(
                "Element '{}' isn't complete; expected {}",
                node.name,
                expected(&allowed, any)
            ),
        ));
    }
}

fn trimmed(text: &str, r: Range<usize>) -> Range<usize> {
    let s = &text[r.clone()];
    let lead = s.len() - s.trim_start().len();
    r.start + lead..r.start + s.trim_end().len().max(lead)
}

fn expected(allowed: &[ElementDecl], any: bool) -> String {
    let mut names: Vec<String> = allowed.iter().map(|d| format!("'{}'", d.name)).collect();
    if any {
        names.push("any element".into());
    }
    if names.is_empty() {
        "nothing more".into()
    } else {
        names.join(", ")
    }
}

fn attributes(doc: &Doc, _schema: &Schema, n: usize, t: &TypeDef, out: &mut Vec<Problem>) {
    let node = &doc.nodes[n];
    for a in &node.attrs {
        if universal(&a.name) {
            continue;
        }
        match t.attrs.iter().find(|d| d.name == dom::local(&a.name)) {
            Some(d) => {
                let v = dom::unescape(&a.value);
                if let Some(f) = &d.fixed
                    && &v != f
                {
                    out.push(problem(
                        a.value_range.clone(),
                        format!("'{}' must be '{f}'", a.name),
                    ));
                } else if let Err(e) = check_value(&d.kind, &v) {
                    let r = if a.value_range.is_empty() {
                        a.name_range.clone()
                    } else {
                        a.value_range.clone()
                    };
                    out.push(problem(r, e));
                }
            }
            None if !t.any_attr && !t.any => out.push(problem(
                a.name_range.clone(),
                format!("Attribute '{}' isn't allowed on '{}'", a.name, node.name),
            )),
            None => {}
        }
    }
    for d in &t.attrs {
        if d.required && !node.attrs.iter().any(|a| dom::local(&a.name) == d.name) {
            out.push(problem(
                node.name_range.clone(),
                format!("Element '{}' needs attribute '{}'", node.name, d.name),
            ));
        }
    }
}

/// Namespace prefixes used without a declaration: each use's place, and
/// the prefix.
pub fn unbound_prefixes(doc: &Doc) -> Vec<(Range<usize>, String)> {
    let mut out = Vec::new();
    for (i, n) in doc.nodes.iter().enumerate() {
        if n.kind != Kind::Element {
            continue;
        }
        if let Some(p) = n.prefix()
            && p != "xml"
            && p != "xmlns"
            && doc.namespace(i, Some(p)).is_none()
        {
            out.push((
                n.name_range.start..n.name_range.start + p.len(),
                p.to_string(),
            ));
        }
        for a in &n.attrs {
            if let Some((p, _)) = a.name.split_once(':')
                && p != "xmlns"
                && p != "xml"
                && doc.namespace(i, Some(p)).is_none()
            {
                out.push((
                    a.name_range.start..a.name_range.start + p.len(),
                    p.to_string(),
                ));
            }
        }
    }
    out
}

/// What may be typed at a place.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    /// 10 property (attribute), 12 value, 22 struct (element).
    pub kind: u32,
    pub detail: String,
    pub doc: String,
    pub insert: String,
    pub snippet: bool,
    pub replace: Range<usize>,
}

/// The element `n`'s declaration and type: as validation found it, else
/// its global one.
fn decl_of<'a>(decls: &'a Decls, schema: &'a Schema, doc: &Doc, n: usize) -> Option<ElementDecl> {
    decls
        .get(n)
        .cloned()
        .flatten()
        .or_else(|| schema.element(&doc.nodes[n].name).cloned())
}

/// Completion at `at`.
pub fn complete(doc: &Doc, text: &str, at: usize, schema: &Schema, decls: &Decls) -> Vec<Item> {
    let before = &text[..at];
    let lt = before.rfind('<');
    let gt = before.rfind('>');
    let in_tag = lt.is_some_and(|l| gt.is_none_or(|g| g < l));
    let word_start = before
        .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.')))
        .map_or(0, |i| i + 1);
    let replace = word_start..at;
    if in_tag {
        let l = lt.unwrap();
        let tag = &text[l..at];
        // `</`: the open element's name.
        if tag.starts_with("</") {
            let open = doc
                .element_at(l.saturating_sub(1))
                .or_else(|| doc.element_at(l));
            return open
                .map(|o| {
                    let name = doc.nodes[o].name.clone();
                    vec![Item {
                        label: name.clone(),
                        kind: 22,
                        detail: String::new(),
                        doc: String::new(),
                        insert: format!("{name}>"),
                        snippet: false,
                        replace: word_start..at,
                    }]
                })
                .unwrap_or_default();
        }
        // In a value: its kind's values.
        let quotes = tag.matches(['"', '\'']).count();
        if quotes % 2 == 1 {
            let q = tag.rfind(['"', '\'']).unwrap();
            let eq = tag[..q].trim_end().trim_end_matches('=');
            let name = eq
                .rsplit(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_string();
            let el_name: String = tag[1..]
                .chars()
                .take_while(|c| !c.is_whitespace())
                .collect();
            let d = parent_decl(doc, l, schema, decls)
                .and_then(|p| child_decl(schema, &p, &el_name))
                .or_else(|| schema.element(&el_name).cloned());
            let Some(d) = d else { return Vec::new() };
            let t = schema.type_of(&d);
            let Some(a) = t.attrs.iter().find(|a| a.name == dom::local(&name)) else {
                return Vec::new();
            };
            let start = l + q + 1;
            let mut vals = a.kind.values.clone();
            if a.kind.base == "boolean" && vals.is_empty() {
                vals = vec!["true".into(), "false".into()];
            }
            return vals
                .into_iter()
                .map(|v| Item {
                    label: v.clone(),
                    kind: 12,
                    detail: a.kind.base.clone(),
                    doc: String::new(),
                    insert: v,
                    snippet: false,
                    replace: start..at,
                })
                .collect();
        }
        let el_name: String = tag[1..]
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '>' && *c != '/')
            .collect();
        let name_done = tag[1..].contains(char::is_whitespace);
        if !name_done {
            // The element's name: what its parent allows here.
            return element_items(doc, text, l, schema, decls, word_start..at);
        }
        // Attributes not yet written.
        let d = parent_decl(doc, l, schema, decls)
            .and_then(|p| child_decl(schema, &p, &el_name))
            .or_else(|| schema.element(&el_name).cloned());
        let Some(d) = d else { return Vec::new() };
        let t = schema.type_of(&d);
        let written: Vec<String> = tag
            .split(|c: char| c.is_whitespace())
            .filter_map(|w| w.split_once('=').map(|(n, _)| n.to_string()))
            .collect();
        return attr_items(&t.attrs, &written, replace);
    }
    // In content after `<` typed without a name yet is handled above; a
    // bare position offers nothing.
    Vec::new()
}

fn attr_items(attrs: &[AttrDecl], written: &[String], replace: Range<usize>) -> Vec<Item> {
    let mut items: Vec<Item> = attrs
        .iter()
        .filter(|a| !written.contains(&a.name))
        .map(|a| Item {
            label: a.name.clone(),
            kind: 10,
            detail: if a.required {
                format!("{} (required)", a.kind.base)
            } else {
                a.kind.base.clone()
            },
            doc: a.doc.clone(),
            insert: format!("{}=\"$1\"$0", a.name),
            snippet: true,
            replace: replace.clone(),
        })
        .collect();
    // Required ones first.
    items.sort_by_key(|i| !i.detail.ends_with("(required)"));
    items
}

/// The declaration of the element that holds `at`.
fn parent_decl(doc: &Doc, at: usize, schema: &Schema, decls: &Decls) -> Option<ElementDecl> {
    let p = doc
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.kind == Kind::Element
                && n.start.end <= at
                && n.end.as_ref().is_none_or(|e| at <= e.start)
                && !n.self_closing
        })
        .map(|(i, _)| i)
        .max_by_key(|i| doc.nodes[*i].start.start)?;
    decl_of(decls, schema, doc, p)
}

/// `name`'s declaration as a child of `parent`.
fn child_decl(schema: &Schema, parent: &ElementDecl, name: &str) -> Option<ElementDecl> {
    let t = schema.type_of(parent);
    let nfa = Nfa::build(schema, t.content.as_ref());
    // Any state: the first declaration with that name anywhere in it.
    let mut states = nfa.start();
    for _ in 0..64 {
        let (_, d) = nfa.step(&states, name);
        if d.is_some() {
            return d;
        }
        let (next, _) = nfa.next(&states);
        let mut more = Vec::new();
        for n in next {
            more.extend(nfa.step(&states, &n.name).0);
        }
        more.sort_unstable();
        more.dedup();
        if more.is_empty() || more == states {
            break;
        }
        states = more;
    }
    None
}

/// Elements that may start at `l` (a `<`): the next ones its parent's
/// content allows after the children before it, else any of them; at the
/// top, the schema's elements.
fn element_items(
    doc: &Doc,
    _text: &str,
    l: usize,
    schema: &Schema,
    decls: &Decls,
    replace: Range<usize>,
) -> Vec<Item> {
    let item = |d: &ElementDecl, first: bool| Item {
        label: d.name.clone(),
        kind: 22,
        detail: if first {
            "expected here".into()
        } else {
            String::new()
        },
        doc: d.doc.clone(),
        insert: d.name.clone(),
        snippet: false,
        replace: replace.clone(),
    };
    let Some(parent) = parent_decl(doc, l, schema, decls) else {
        return schema
            .order
            .iter()
            .filter_map(|n| schema.element(n))
            .map(|d| item(d, false))
            .collect();
    };
    let t = schema.type_of(&parent);
    let nfa = Nfa::build(schema, t.content.as_ref());
    // The parent's children before the caret.
    let pid = doc
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.kind == Kind::Element
                && n.start.end <= l
                && n.end.as_ref().is_none_or(|e| l <= e.start)
                && !n.self_closing
        })
        .map(|(i, _)| i)
        .max_by_key(|i| doc.nodes[*i].start.start);
    let mut states = nfa.start();
    if let Some(p) = pid {
        for c in doc.elements(p) {
            if doc.nodes[c].start.start >= l {
                break;
            }
            let (next, _) = nfa.step(&states, &doc.nodes[c].name);
            if next.is_empty() {
                break;
            }
            states = next;
        }
    }
    let (next, any) = nfa.next(&states);
    let mut out: Vec<Item> = next.iter().map(|d| item(d, true)).collect();
    if any || out.is_empty() {
        for n in &schema.order {
            if let Some(d) = schema.element(n)
                && !out.iter().any(|i| i.label == d.name)
            {
                out.push(item(d, false));
            }
        }
    }
    out
}

/// What hovering at `at` says: the element's or attribute's
/// documentation and type.
pub fn hover(doc: &Doc, at: usize, schema: &Schema, decls: &Decls) -> Option<String> {
    for (i, n) in doc.nodes.iter().enumerate() {
        if n.kind != Kind::Element {
            continue;
        }
        let on_name = n.name_range.start <= at && at <= n.name_range.end
            || n.end.as_ref().is_some_and(|e| e.start <= at && at < e.end);
        if on_name {
            let d = decl_of(decls, schema, doc, i)?;
            let mut s = format!("**{}**", d.name);
            if let crate::schema::TypeRef::Named(t) = &d.ty {
                s.push_str(&format!(" : `{t}`"));
            }
            if !d.doc.is_empty() {
                s.push_str(&format!("\n\n{}", d.doc));
            }
            return Some(s);
        }
        for a in &n.attrs {
            if a.name_range.start <= at && at <= a.name_range.end {
                let d = decl_of(decls, schema, doc, i)?;
                let t = schema.type_of(&d);
                let ad = t.attrs.iter().find(|x| x.name == dom::local(&a.name))?;
                let mut s = format!("**{}** : `{}`", ad.name, ad.kind.base);
                if ad.required {
                    s.push_str(" (required)");
                }
                if !ad.kind.values.is_empty() {
                    s.push_str(&format!("\n\nOne of: {}", ad.kind.values.join(", ")));
                }
                if !ad.doc.is_empty() {
                    s.push_str(&format!("\n\n{}", ad.doc));
                }
                return Some(s);
            }
        }
    }
    None
}

/// Where the element or attribute at `at` is declared.
pub fn declaration(
    doc: &Doc,
    at: usize,
    schema: &Schema,
    decls: &Decls,
) -> Option<(std::path::PathBuf, Range<usize>)> {
    for (i, n) in doc.nodes.iter().enumerate() {
        if n.kind != Kind::Element {
            continue;
        }
        if n.name_range.start <= at && at <= n.name_range.end
            || n.end.as_ref().is_some_and(|e| e.start <= at && at < e.end)
        {
            return decl_of(decls, schema, doc, i)?.at;
        }
        for a in &n.attrs {
            if a.name_range.start <= at && at <= a.name_range.end {
                let d = decl_of(decls, schema, doc, i)?;
                return schema
                    .type_of(&d)
                    .attrs
                    .into_iter()
                    .find(|x| x.name == dom::local(&a.name))?
                    .at;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::read_xsd;
    use std::path::Path;

    fn shop() -> Schema {
        let mut s = Schema::default();
        read_xsd(
            crate::schema::tests_xsd(),
            Path::new("/s/shop.xsd"),
            &|_, _| None,
            &mut Vec::new(),
            &mut s,
        );
        s
    }

    #[test]
    fn documents_validated() {
        let s = shop();
        let msgs = |t: &str| {
            let d = dom::parse(t);
            validate(&d, t, &s)
                .0
                .into_iter()
                .map(|p| p.message)
                .collect::<Vec<_>>()
        };
        assert!(
            msgs(
                "<shop open=\"true\"><name>A</name><item><id>1</id><price>2.5</price></item></shop>"
            )
            .is_empty()
        );
        assert_eq!(
            msgs("<shop><name>A</name></shop>"),
            ["Element 'shop' needs attribute 'open'"]
        );
        assert_eq!(
            msgs("<shop open=\"yes\" x=\"1\"><item/></shop>"),
            [
                "'yes' isn't a valid boolean",
                "Attribute 'x' isn't allowed on 'shop'",
                "Element 'item' isn't allowed here; expected 'name'",
                "Element 'item' isn't complete; expected 'id'",
                "Element 'shop' isn't complete; expected 'name'",
            ]
        );
        assert_eq!(
            msgs(
                "<shop open=\"1\"><name>A</name><item size=\"XL\"><id>x</id><price>1</price></item></shop>"
            ),
            ["'XL' isn't one of 'S', 'M', 'L'", "'x' isn't a valid int"]
        );
        assert_eq!(
            msgs("<shop open=\"1\"><name>A</name>text</shop>"),
            ["Element 'shop' can't have text"]
        );
        assert_eq!(
            msgs("<other/>"),
            ["Element 'other' isn't declared as a root by the schema"]
        );
    }

    #[test]
    fn completion_and_hover() {
        let s = shop();
        let labels = |t: &str, at: usize| {
            let d = dom::parse(t);
            let (_, decls) = validate(&d, t, &s);
            complete(&d, t, at, &s, &decls)
                .into_iter()
                .map(|i| i.label)
                .collect::<Vec<_>>()
        };
        let t = "<shop open=\"true\"><name>A</name><</shop>";
        assert_eq!(labels(t, t.find("<</").unwrap() + 1), ["item"]);
        let t = "<shop open=\"true\"><</shop>";
        assert_eq!(labels(t, t.find("<</").unwrap() + 1), ["name"]);
        let t = "<shop open=\"true\"><name>A</name><item ></item></shop>";
        assert_eq!(labels(t, t.find("item ").unwrap() + 5), ["kind", "size"]);
        let t = "<shop open=\"true\"><name>A</name><item size=\"\"></item></shop>";
        assert_eq!(labels(t, t.find("size=\"").unwrap() + 6), ["S", "M", "L"]);
        let t = "<shop open=\"\"></shop>";
        assert_eq!(labels(t, t.find("open=\"").unwrap() + 6), ["true", "false"]);
        let t = "<";
        assert_eq!(labels(t, 1), ["shop", "item"]);
        let t = "<shop open=\"true\"><name>A</";
        assert_eq!(labels(t, t.len()), ["name"]);
        let d = dom::parse("<shop open=\"true\"/>");
        let (_, decls) = validate(&d, "", &s);
        assert_eq!(
            hover(&d, 2, &s, &decls).unwrap(),
            "**shop**\n\nA shop and its items."
        );
        assert!(
            hover(&d, 7, &s, &decls)
                .unwrap()
                .starts_with("**open** : `boolean` (required)")
        );
        let (file, r) = declaration(&d, 2, &s, &decls).unwrap();
        assert_eq!(file, Path::new("/s/shop.xsd"));
        assert_eq!(&crate::schema::tests_xsd()[r], "shop");
        let d = dom::parse("<a:b c:d=\"1\" xmlns:a=\"urn:a\"/>");
        assert_eq!(unbound_prefixes(&d), [(5..6, "c".to_string())]);
    }
}
