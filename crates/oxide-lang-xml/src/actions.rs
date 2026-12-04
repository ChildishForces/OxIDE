//! Tools ▸ XML Actions and XPath (S25, IntelliJ's): Evaluate XPath (the
//! nodes it finds selected in the editor, or its value said), Copy
//! Unique XPath (the element or attribute at the caret), and the
//! generators: DTD or XSD from a document, a sample document from a
//! schema, a DTD converted to XSD or RELAX NG.

use std::ops::Range;
use std::path::{Path, PathBuf};

use oxide_ui::kit::Action;
use oxide_workbench::language::{
    CommandCx, CommandEdit, CommandMenu, CommandRun, CommandsContribution, EditorCommand,
    FilesAnswer, FormField, NewFile,
};
use sxd_xpath::nodeset::Node as XNode;

use crate::dom::{self, Doc, Kind};
use crate::generate;
use crate::resources::{self, Resources};
use crate::schema::Schema;

pub const EVALUATE: Action = Action::new("xml.evaluateXPath");
pub const UNIQUE: Action = Action::new("xml.copyUniqueXPath");
pub const GEN_DTD: Action = Action::new("xml.generateDtd");
pub const GEN_XSD: Action = Action::new("xml.generateXsd");
pub const GEN_INSTANCE: Action = Action::new("xml.generateInstance");
pub const CONVERT: Action = Action::new("xml.convertSchema");

/// What an XPath found: places in the text, or a value.
#[derive(Debug, PartialEq)]
pub enum Found {
    Nodes(Vec<Range<usize>>),
    Value(String),
}

/// `expr` evaluated in the document `text` (its prefixes as the root
/// declares them).
pub fn evaluate(text: &str, expr: &str) -> Result<Found, String> {
    let doc = dom::parse(text);
    if !doc.errors.is_empty() {
        return Err("The document isn't well-formed".into());
    }
    let package = sxd_document::Package::new();
    let d = package.as_document();
    // The document copied, each node's place kept beside it.
    let mut places: Vec<(XNode, Range<usize>)> = Vec::new();
    fn copy<'d>(
        doc: &Doc,
        text: &str,
        n: usize,
        d: &sxd_document::dom::Document<'d>,
        parent: Option<sxd_document::dom::Element<'d>>,
        places: &mut Vec<(XNode<'d>, Range<usize>)>,
    ) {
        let node = &doc.nodes[n];
        match node.kind {
            Kind::Element => {
                let ns = doc.namespace(n, node.prefix());
                let qn = sxd_document::QName::with_namespace_uri(ns.as_deref(), node.local());
                let e = d.create_element(qn);
                for a in &node.attrs {
                    if a.name == "xmlns" || a.name.starts_with("xmlns:") {
                        continue;
                    }
                    let ans = a
                        .name
                        .split_once(':')
                        .and_then(|(p, _)| doc.namespace(n, Some(p)));
                    let attr = e.set_attribute_value(
                        sxd_document::QName::with_namespace_uri(
                            ans.as_deref(),
                            dom::local(&a.name),
                        ),
                        &dom::unescape(&a.value),
                    );
                    places.push((
                        XNode::Attribute(attr),
                        a.name_range.start..a.value_range.end + 1,
                    ));
                }
                match parent {
                    Some(p) => p.append_child(e),
                    None => d.root().append_child(e),
                }
                places.push((XNode::Element(e), node.range()));
                for &c in &node.children {
                    copy(doc, text, c, d, Some(e), places);
                }
            }
            Kind::Text | Kind::CData => {
                if let Some(p) = parent {
                    let raw = &text[node.start.clone()];
                    let t = if node.kind == Kind::CData {
                        raw.trim_start_matches("<![CDATA[")
                            .trim_end_matches("]]>")
                            .to_string()
                    } else {
                        dom::unescape(raw)
                    };
                    let tn = d.create_text(&t);
                    p.append_child(tn);
                    places.push((XNode::Text(tn), node.start.clone()));
                }
            }
            Kind::Comment => {
                if let Some(p) = parent {
                    let c = d.create_comment(&text[node.start.clone()]);
                    p.append_child(c);
                    places.push((XNode::Comment(c), node.start.clone()));
                }
            }
            Kind::Pi => {}
        }
    }
    let root = doc.root().ok_or("The document has no root element")?;
    copy(&doc, text, root, &d, None, &mut places);
    let xpath = sxd_xpath::Factory::new()
        .build(expr)
        .map_err(|e| format!("The XPath isn't right: {e}"))?
        .ok_or("Type an XPath expression")?;
    let mut cx = sxd_xpath::Context::new();
    for a in &doc.nodes[root].attrs {
        if let Some(p) = a.name.strip_prefix("xmlns:") {
            cx.set_namespace(p, &a.value);
        }
    }
    let v = xpath
        .evaluate(&cx, d.root())
        .map_err(|e| format!("The XPath couldn't be evaluated: {e}"))?;
    Ok(match v {
        sxd_xpath::Value::Nodeset(ns) => Found::Nodes(
            ns.document_order()
                .into_iter()
                .filter_map(|n| places.iter().find(|(p, _)| *p == n).map(|(_, r)| r.clone()))
                .collect(),
        ),
        sxd_xpath::Value::Boolean(b) => Found::Value(b.to_string()),
        sxd_xpath::Value::Number(n) => Found::Value(if n.fract() == 0.0 && n.abs() < 1e15 {
            format!("{}", n as i64)
        } else {
            n.to_string()
        }),
        sxd_xpath::Value::String(s) => Found::Value(format!("\"{s}\"")),
    })
}

/// The path that finds just the element or attribute at `at`:
/// `/shop/item[2]/@size`.
pub fn unique_path(text: &str, at: usize) -> Option<String> {
    let doc = dom::parse(text);
    let n = doc.element_at(at)?;
    let mut parts = Vec::new();
    let mut cur = Some(n);
    while let Some(i) = cur {
        let node = &doc.nodes[i];
        let same: Vec<usize> = match node.parent {
            Some(p) => doc
                .elements(p)
                .filter(|c| doc.nodes[*c].name == node.name)
                .collect(),
            None => vec![i],
        };
        if same.len() > 1 {
            let k = same.iter().position(|c| *c == i).unwrap_or(0) + 1;
            parts.push(format!("{}[{k}]", node.name));
        } else {
            parts.push(node.name.clone());
        }
        cur = node.parent;
    }
    parts.reverse();
    let mut path = format!("/{}", parts.join("/"));
    if let Some(a) = doc.nodes[n]
        .attrs
        .iter()
        .find(|a| a.name_range.start <= at && at <= a.value_range.end + 1)
    {
        path.push_str(&format!("/@{}", a.name));
    }
    Some(path)
}

fn evaluate_fields(_: &CommandCx) -> Vec<FormField> {
    vec![FormField {
        label: "XPath expression",
        value: String::new(),
        toggle: false,
    }]
}

/// Evaluate XPath: the nodes selected (the first's caret at its start), or
/// the value (said, as a refusal says why).
fn evaluate_run(cx: &CommandCx, v: &[String]) -> FilesAnswer {
    let expr = v.first().map(|s| s.trim()).unwrap_or("");
    match evaluate(cx.text, expr)? {
        Found::Nodes(r) if r.is_empty() => Err(format!("Nothing matches {expr}")),
        Found::Nodes(r) => Ok((
            CommandEdit {
                edits: Vec::new(),
                selections: r,
            },
            Vec::new(),
        )),
        Found::Value(v) => Err(format!("{expr} = {v}")),
    }
}

fn copy_unique(cx: &CommandCx) -> Result<(String, String), String> {
    let path = unique_path(cx.text, cx.selection.start).ok_or("The caret isn't in an element")?;
    Ok((path.clone(), format!("Copied {path}")))
}

fn save_fields(cx: &CommandCx, ext: &str) -> Vec<FormField> {
    let to = cx.path.with_extension(ext);
    let shown = to
        .strip_prefix(cx.root)
        .unwrap_or(&to)
        .display()
        .to_string();
    vec![FormField {
        label: "Save as",
        value: shown,
        toggle: false,
    }]
}

fn target(cx: &CommandCx, typed: &str) -> PathBuf {
    let p = Path::new(typed.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cx.root.join(p)
    }
}

fn file(cx: &CommandCx, v: &[String], text: String) -> FilesAnswer {
    Ok((
        CommandEdit::default(),
        vec![NewFile::text(
            target(cx, v.first().map_or("", String::as_str)),
            text,
        )],
    ))
}

fn inferred(cx: &CommandCx) -> Result<Schema, String> {
    let doc = dom::parse(cx.text);
    if !doc.errors.is_empty() {
        return Err("The document isn't well-formed".into());
    }
    Ok(generate::infer(&doc, cx.text))
}

/// The schema a document or schema file is: an XSD read, or the one its
/// references name.
fn schema_of(cx: &CommandCx) -> Result<Schema, String> {
    let doc = dom::parse(cx.text);
    let res = Resources::from_setting(
        "",
        oxide_workbench::state::cache_dir().map(|d| d.join("xml-resources")),
    );
    if doc.root().is_some_and(|r| doc.nodes[r].local() == "schema") {
        let mut s = Schema::default();
        crate::schema::read_xsd(cx.text, cx.path, &res.reader(), &mut Vec::new(), &mut s);
        return Ok(s);
    }
    match resources::schema_for(&doc, cx.text, cx.path, &res) {
        (Some(s), _) => Ok(s),
        (None, missing) => Err(missing
            .first()
            .map(|m| m.message.clone())
            .unwrap_or_else(|| "The document names no schema or DTD".into())),
    }
}

fn instance_fields(cx: &CommandCx) -> Vec<FormField> {
    let mut f = save_fields(cx, "xml");
    let root = schema_of(cx)
        .ok()
        .and_then(|s| s.order.first().cloned())
        .unwrap_or_default();
    f.push(FormField {
        label: "Root element",
        value: root,
        toggle: false,
    });
    f
}

fn instance_run(cx: &CommandCx, v: &[String]) -> FilesAnswer {
    let s = schema_of(cx)?;
    let root = v.get(1).map(|r| r.trim().to_string()).unwrap_or_default();
    let out = target(cx, v.first().map_or("", String::as_str));
    let rel = oxide_workbench::language::relative_link(&out, cx.path);
    let text = generate::instance(&s, &root, Some(&rel))
        .ok_or_else(|| format!("The schema has no element '{root}'"))?;
    file(cx, v, text)
}

fn convert_fields(cx: &CommandCx) -> Vec<FormField> {
    let mut f = save_fields(cx, "xsd");
    f.push(FormField {
        label: "As (xsd, dtd or rng)",
        value: "xsd".into(),
        toggle: false,
    });
    f
}

fn convert_run(cx: &CommandCx, v: &[String]) -> FilesAnswer {
    let s = schema_of(cx)?;
    let kind = v
        .get(1)
        .map(|k| k.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let text = match kind.as_str() {
        "xsd" => generate::to_xsd(&s),
        "dtd" => generate::to_dtd(&s),
        "rng" | "relaxng" | "relax ng" => generate::to_rng(&s),
        other => return Err(format!("'{other}' isn't xsd, dtd or rng")),
    };
    file(cx, v, text)
}

pub fn commands(extensions: Vec<&'static str>) -> CommandsContribution {
    let cmd = |action, title, run| EditorCommand {
        action,
        title,
        keys: None,
        icon: None,
        toolbar: None,
        insert: false,
        run,
        applies: None,
        menu: CommandMenu::None,
    };
    CommandsContribution {
        extensions,
        commands: vec![
            EditorCommand {
                // IntelliJ's ⌥⌘X.
                keys: Some("cmd+alt+x"),
                ..cmd(
                    EVALUATE,
                    "Evaluate XPath…",
                    CommandRun::FormFiles("Evaluate XPath", evaluate_fields, evaluate_run),
                )
            },
            EditorCommand {
                // IntelliJ's ⌘⌥⇧X (Show Unique XPath).
                keys: Some("cmd+alt+shift+x"),
                ..cmd(UNIQUE, "Copy Unique XPath", CommandRun::Copy(copy_unique))
            },
            cmd(
                GEN_DTD,
                "Generate DTD from XML File…",
                CommandRun::FormFiles(
                    "Generate DTD",
                    |cx| save_fields(cx, "dtd"),
                    |cx, v| {
                        let s = inferred(cx)?;
                        file(cx, v, generate::to_dtd(&s))
                    },
                ),
            ),
            cmd(
                GEN_XSD,
                "Generate XSD Schema from XML File…",
                CommandRun::FormFiles(
                    "Generate XSD Schema",
                    |cx| save_fields(cx, "xsd"),
                    |cx, v| {
                        let s = inferred(cx)?;
                        file(cx, v, generate::to_xsd(&s))
                    },
                ),
            ),
            cmd(
                GEN_INSTANCE,
                "Generate XML Document from XSD Schema…",
                CommandRun::FormFiles("Generate XML Document", instance_fields, instance_run),
            ),
            cmd(
                CONVERT,
                "Convert Schema…",
                CommandRun::FormFiles("Convert Schema", convert_fields, convert_run),
            ),
        ],
        hide_toolbar: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "<shop xmlns:x=\"urn:x\"><item id=\"1\"><price>2</price></item><item id=\"2\" x:k=\"v\"><price>3</price></item></shop>";

    #[test]
    fn xpath() {
        let Found::Nodes(r) = evaluate(T, "//item[@id='2']/price").unwrap() else {
            panic!()
        };
        assert_eq!(
            r.iter().map(|r| &T[r.clone()]).collect::<Vec<_>>(),
            ["<price>3</price>"]
        );
        let Found::Nodes(r) = evaluate(T, "//@x:k").unwrap() else {
            panic!()
        };
        assert_eq!(&T[r[0].clone()], "x:k=\"v\"");
        assert_eq!(
            evaluate(T, "sum(//price)").unwrap(),
            Found::Value("5".into())
        );
        assert_eq!(
            evaluate(T, "count(//item) > 1").unwrap(),
            Found::Value("true".into())
        );
        assert!(evaluate(T, "//[").is_err());
        assert_eq!(
            unique_path(T, T.rfind("<price").unwrap() + 2).as_deref(),
            Some("/shop/item[2]/price")
        );
        assert_eq!(
            unique_path(T, T.find("id=\"2\"").unwrap()).as_deref(),
            Some("/shop/item[2]/@id")
        );
    }
}
