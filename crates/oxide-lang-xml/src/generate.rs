//! Tools ▸ XML Actions (S25, IntelliJ's): a schema inferred from a
//! document (as a DTD or an XSD), a schema converted (DTD, XSD, RELAX NG),
//! and a sample document made from a schema. All go through one model
//! (`schema::Schema`).

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::dom::{self, Doc, Kind};
use crate::schema::{AttrDecl, ElementDecl, Occurs, Particle, Schema, Simple, TypeDef, TypeRef};

/// The kind of every value seen: the narrowest built-in they all are.
fn infer_simple(values: &[String]) -> String {
    let all = |f: &dyn Fn(&str) -> bool| !values.is_empty() && values.iter().all(|v| f(v.trim()));
    if all(&|v| v.parse::<i64>().is_ok()) {
        "integer".into()
    } else if all(&|v| v.parse::<f64>().is_ok()) {
        "decimal".into()
    } else if all(&|v| matches!(v, "true" | "false")) {
        "boolean".into()
    } else if all(&|v| {
        let p: Vec<&str> = v.split('-').collect();
        p.len() == 3 && p[0].len() == 4 && p.iter().all(|x| x.parse::<u32>().is_ok())
    }) {
        "date".into()
    } else {
        "string".into()
    }
}

/// What a document's elements were seen with: their children in order
/// (each with how few and how many times), attributes (and in how many),
/// text.
#[derive(Default)]
struct Seen {
    count: usize,
    children: Vec<(String, u32, Option<u32>)>,
    attrs: Vec<(String, usize, Vec<String>)>,
    texts: Vec<String>,
    mixed: bool,
}

/// A schema for documents like `doc` (IntelliJ's Generate DTD and XSD
/// from an instance): each element by the children, attributes and text
/// it has; a child always there is required, one seen more than once
/// repeats; an attribute on every one is required.
pub fn infer(doc: &Doc, text: &str) -> Schema {
    let mut seen: HashMap<String, Seen> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for (i, n) in doc.nodes.iter().enumerate() {
        if n.kind != Kind::Element {
            continue;
        }
        let name = n.name.clone();
        if !order.contains(&name) {
            order.push(name.clone());
        }
        let s = seen.entry(name).or_default();
        s.count += 1;
        // Children: counted in this element.
        let mut counts: Vec<(String, u32)> = Vec::new();
        for c in doc.elements(i) {
            let cn = doc.nodes[c].name.clone();
            match counts.iter_mut().find(|(n, _)| *n == cn) {
                Some(x) => x.1 += 1,
                None => counts.push((cn, 1)),
            }
        }
        // Merged with what others had: missing here means optional.
        for (cn, k) in &counts {
            match s.children.iter_mut().find(|(n, ..)| n == cn) {
                Some(x) => {
                    x.1 = x.1.min(*k);
                    if *k > 1 {
                        x.2 = None;
                    }
                }
                None => {
                    let min = if s.count == 1 { *k } else { 0 };
                    s.children
                        .push((cn.clone(), min.min(1), if *k > 1 { None } else { Some(1) }));
                }
            }
        }
        for x in s.children.iter_mut() {
            if !counts.iter().any(|(n, _)| *n == x.0) {
                x.1 = 0;
            }
        }
        for a in &n.attrs {
            if a.name.starts_with("xmlns") || a.name.starts_with("xsi:") {
                continue;
            }
            match s.attrs.iter_mut().find(|(n, ..)| *n == a.name) {
                Some(x) => {
                    x.1 += 1;
                    x.2.push(a.value.clone());
                }
                None => s.attrs.push((a.name.clone(), 1, vec![a.value.clone()])),
            }
        }
        let has_elements = !counts.is_empty();
        for c in &n.children {
            let cn = &doc.nodes[*c];
            if cn.kind == Kind::Text {
                let t = text[cn.start.clone()].trim();
                if !t.is_empty() {
                    if has_elements {
                        s.mixed = true;
                    }
                    s.texts.push(dom::unescape(t));
                }
            }
        }
    }
    let mut schema = Schema::default();
    for name in &order {
        let s = &seen[name];
        let attrs = s
            .attrs
            .iter()
            .map(|(n, k, values)| AttrDecl {
                name: n.clone(),
                required: *k == s.count,
                kind: Simple {
                    base: infer_simple(values),
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        let t = if s.children.is_empty() {
            TypeDef {
                attrs,
                simple: (!s.texts.is_empty()).then(|| Simple {
                    base: infer_simple(&s.texts),
                    ..Default::default()
                }),
                empty: s.texts.is_empty(),
                ..Default::default()
            }
        } else {
            let items = s
                .children
                .iter()
                .map(|(n, min, max)| Occurs {
                    p: Particle::Ref(n.clone()),
                    min: *min,
                    max: *max,
                })
                .collect();
            TypeDef {
                attrs,
                mixed: s.mixed,
                content: Some(Occurs {
                    p: Particle::Seq(items),
                    min: 1,
                    max: Some(1),
                }),
                ..Default::default()
            }
        };
        schema.order.push(name.clone());
        schema.elements.insert(
            name.clone(),
            ElementDecl {
                name: name.clone(),
                ty: TypeRef::Inline(Box::new(t)),
                doc: String::new(),
                at: None,
            },
        );
    }
    schema
}

fn suffix(o: &Occurs) -> &'static str {
    match (o.min, o.max) {
        (0, None) => "*",
        (_, None) => "+",
        (0, Some(1)) => "?",
        _ => "",
    }
}

fn dtd_particle(o: &Occurs, schema: &Schema, out: &mut String) {
    match &o.p {
        Particle::Ref(n) => out.push_str(dom::local(n)),
        Particle::Element(d) => out.push_str(&d.name),
        Particle::Any => out.push_str("ANY"),
        Particle::Group(g) => match schema.groups.get(dom::local(g)) {
            Some(inner) => dtd_particle(inner, schema, out),
            None => out.push_str("ANY"),
        },
        Particle::Seq(items) | Particle::Choice(items) | Particle::All(items) => {
            let sep = if matches!(o.p, Particle::Seq(_)) {
                ", "
            } else {
                " | "
            };
            out.push('(');
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(sep);
                }
                dtd_particle(it, schema, out);
            }
            out.push(')');
            if matches!(o.p, Particle::All(_)) {
                out.push('*');
            }
        }
    }
    out.push_str(suffix(o));
}

/// Every element a schema can have in a document: global ones and those
/// declared inside others.
fn all_elements(schema: &Schema) -> Vec<(String, TypeDef)> {
    let mut out: Vec<(String, TypeDef)> = Vec::new();
    let mut todo: Vec<ElementDecl> = schema
        .order
        .iter()
        .filter_map(|n| schema.elements.get(n).cloned())
        .collect();
    while let Some(d) = todo.first().cloned() {
        todo.remove(0);
        if out.iter().any(|(n, _)| *n == d.name) {
            continue;
        }
        let t = schema.type_of(&d);
        fn locals(o: &Occurs, into: &mut Vec<ElementDecl>, schema: &Schema, depth: usize) {
            if depth > 20 {
                return;
            }
            match &o.p {
                Particle::Element(d) => into.push((**d).clone()),
                Particle::Seq(v) | Particle::Choice(v) | Particle::All(v) => {
                    for i in v {
                        locals(i, into, schema, depth + 1);
                    }
                }
                Particle::Group(g) => {
                    if let Some(i) = schema.groups.get(dom::local(g)) {
                        locals(i, into, schema, depth + 1);
                    }
                }
                _ => {}
            }
        }
        if let Some(c) = &t.content {
            locals(c, &mut todo, schema, 0);
        }
        out.push((d.name.clone(), t));
    }
    out
}

/// The schema as a DTD.
pub fn to_dtd(schema: &Schema) -> String {
    let mut out = String::new();
    for (name, t) in all_elements(schema) {
        let model = if t.empty {
            "EMPTY".to_string()
        } else if t.any {
            "ANY".to_string()
        } else if let Some(c) = &t.content {
            if t.mixed {
                let mut names = Vec::new();
                fn names_of(o: &Occurs, into: &mut Vec<String>) {
                    match &o.p {
                        Particle::Ref(n) => into.push(dom::local(n).to_string()),
                        Particle::Element(d) => into.push(d.name.clone()),
                        Particle::Seq(v) | Particle::Choice(v) | Particle::All(v) => {
                            v.iter().for_each(|i| names_of(i, into))
                        }
                        _ => {}
                    }
                }
                names_of(c, &mut names);
                names.dedup();
                format!("(#PCDATA | {})*", names.join(" | "))
            } else {
                let mut m = String::new();
                dtd_particle(c, schema, &mut m);
                if !m.starts_with('(') {
                    m = format!("({m})");
                }
                m
            }
        } else {
            "(#PCDATA)".to_string()
        };
        let _ = writeln!(out, "<!ELEMENT {name} {model}>");
        if !t.attrs.is_empty() {
            let _ = write!(out, "<!ATTLIST {name}");
            for a in &t.attrs {
                let ty = if a.kind.values.is_empty() {
                    "CDATA".to_string()
                } else {
                    format!("({})", a.kind.values.join("|"))
                };
                let def = match (&a.fixed, a.required, &a.default) {
                    (Some(f), ..) => format!("#FIXED \"{f}\""),
                    (_, true, _) => "#REQUIRED".into(),
                    (_, _, Some(d)) => format!("\"{d}\""),
                    _ => "#IMPLIED".into(),
                };
                let _ = write!(out, "\n    {} {ty} {def}", a.name);
            }
            out.push_str(">\n");
        }
    }
    out
}

fn xsd_type(s: &Simple) -> String {
    format!("xs:{}", if s.base.is_empty() { "string" } else { &s.base })
}

fn xsd_attrs(t: &TypeDef, pad: &str, out: &mut String) {
    for a in &t.attrs {
        let use_ = if a.required { " use=\"required\"" } else { "" };
        if a.kind.values.is_empty() {
            let _ = writeln!(
                out,
                "{pad}<xs:attribute name=\"{}\" type=\"{}\"{use_}/>",
                a.name,
                xsd_type(&a.kind)
            );
        } else {
            let _ = writeln!(out, "{pad}<xs:attribute name=\"{}\"{use_}>", a.name);
            let _ = writeln!(out, "{pad}  <xs:simpleType>");
            let _ = writeln!(
                out,
                "{pad}    <xs:restriction base=\"{}\">",
                xsd_type(&a.kind)
            );
            for v in &a.kind.values {
                let _ = writeln!(out, "{pad}      <xs:enumeration value=\"{v}\"/>");
            }
            let _ = writeln!(out, "{pad}    </xs:restriction>");
            let _ = writeln!(out, "{pad}  </xs:simpleType>");
            let _ = writeln!(out, "{pad}</xs:attribute>");
        }
    }
}

fn occurs_attrs(o: &Occurs) -> String {
    let mut s = String::new();
    if o.min != 1 {
        let _ = write!(s, " minOccurs=\"{}\"", o.min);
    }
    match o.max {
        None => s.push_str(" maxOccurs=\"unbounded\""),
        Some(1) => {}
        Some(m) => {
            let _ = write!(s, " maxOccurs=\"{m}\"");
        }
    }
    s
}

fn xsd_particle(o: &Occurs, pad: &str, out: &mut String) {
    let occ = occurs_attrs(o);
    match &o.p {
        Particle::Ref(n) => {
            let _ = writeln!(out, "{pad}<xs:element ref=\"{}\"{occ}/>", dom::local(n));
        }
        Particle::Element(d) => {
            let _ = writeln!(out, "{pad}<xs:element ref=\"{}\"{occ}/>", d.name);
        }
        Particle::Any => {
            let _ = writeln!(out, "{pad}<xs:any{occ} processContents=\"lax\"/>");
        }
        Particle::Group(g) => {
            let _ = writeln!(out, "{pad}<xs:group ref=\"{}\"{occ}/>", dom::local(g));
        }
        Particle::Seq(v) | Particle::Choice(v) | Particle::All(v) => {
            let tag = match o.p {
                Particle::Seq(_) => "sequence",
                Particle::Choice(_) => "choice",
                _ => "all",
            };
            let _ = writeln!(out, "{pad}<xs:{tag}{occ}>");
            for i in v {
                xsd_particle(i, &format!("{pad}  "), out);
            }
            let _ = writeln!(out, "{pad}</xs:{tag}>");
        }
    }
}

/// The schema as an XSD: each element global, referred to by `ref`.
pub fn to_xsd(schema: &Schema) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xs:schema xmlns:xs=\"http://www.w3.org/2001/XMLSchema\" elementFormDefault=\"qualified\">\n",
    );
    for (name, t) in all_elements(schema) {
        if let (Some(simple), true) = (&t.simple, t.attrs.is_empty()) {
            let _ = writeln!(
                out,
                "  <xs:element name=\"{name}\" type=\"{}\"/>",
                xsd_type(simple)
            );
            continue;
        }
        let _ = writeln!(out, "  <xs:element name=\"{name}\">");
        let mixed = if t.mixed { " mixed=\"true\"" } else { "" };
        let _ = writeln!(out, "    <xs:complexType{mixed}>");
        if let Some(s) = &t.simple {
            let _ = writeln!(out, "      <xs:simpleContent>");
            let _ = writeln!(out, "        <xs:extension base=\"{}\">", xsd_type(s));
            xsd_attrs(&t, "          ", &mut out);
            let _ = writeln!(out, "        </xs:extension>");
            let _ = writeln!(out, "      </xs:simpleContent>");
        } else {
            if let Some(c) = &t.content {
                // A lone name still needs a group around it.
                let wrapped = match c.p {
                    Particle::Seq(_) | Particle::Choice(_) | Particle::All(_) => c.clone(),
                    _ => Occurs {
                        p: Particle::Seq(vec![c.clone()]),
                        min: 1,
                        max: Some(1),
                    },
                };
                xsd_particle(&wrapped, "      ", &mut out);
            } else if t.any {
                let _ = writeln!(
                    out,
                    "      <xs:sequence><xs:any minOccurs=\"0\" maxOccurs=\"unbounded\" processContents=\"lax\"/></xs:sequence>"
                );
            }
            xsd_attrs(&t, "      ", &mut out);
        }
        let _ = writeln!(out, "    </xs:complexType>");
        let _ = writeln!(out, "  </xs:element>");
    }
    out.push_str("</xs:schema>\n");
    out
}

fn rng_particle(o: &Occurs, pad: &str, out: &mut String) {
    let wrap = match (o.min, o.max) {
        (0, None) => Some("zeroOrMore"),
        (_, None) => Some("oneOrMore"),
        (0, Some(1)) => Some("optional"),
        _ => None,
    };
    let inner_pad = if wrap.is_some() {
        format!("{pad}  ")
    } else {
        pad.to_string()
    };
    if let Some(w) = wrap {
        let _ = writeln!(out, "{pad}<{w}>");
    }
    match &o.p {
        Particle::Ref(n) => {
            let _ = writeln!(out, "{inner_pad}<ref name=\"{}\"/>", dom::local(n));
        }
        Particle::Element(d) => {
            let _ = writeln!(out, "{inner_pad}<ref name=\"{}\"/>", d.name);
        }
        Particle::Any | Particle::Group(_) => {
            let _ = writeln!(out, "{inner_pad}<text/>");
        }
        Particle::Seq(v) | Particle::Choice(v) | Particle::All(v) => {
            let tag = match o.p {
                Particle::Seq(_) => "group",
                Particle::Choice(_) => "choice",
                _ => "interleave",
            };
            let _ = writeln!(out, "{inner_pad}<{tag}>");
            for i in v {
                rng_particle(i, &format!("{inner_pad}  "), out);
            }
            let _ = writeln!(out, "{inner_pad}</{tag}>");
        }
    }
    if let Some(w) = wrap {
        let _ = writeln!(out, "{pad}</{w}>");
    }
}

/// The schema as RELAX NG (its XML syntax).
pub fn to_rng(schema: &Schema) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<grammar xmlns=\"http://relaxng.org/ns/structure/1.0\" datatypeLibrary=\"http://www.w3.org/2001/XMLSchema-datatypes\">\n",
    );
    if let Some(root) = schema.order.first() {
        let _ = writeln!(out, "  <start>\n    <ref name=\"{root}\"/>\n  </start>");
    }
    for (name, t) in all_elements(schema) {
        let _ = writeln!(
            out,
            "  <define name=\"{name}\">\n    <element name=\"{name}\">"
        );
        for a in &t.attrs {
            let attr = if a.kind.values.is_empty() {
                format!(
                    "<attribute name=\"{}\"><data type=\"{}\"/></attribute>",
                    a.name, a.kind.base
                )
            } else {
                let vals: String = a
                    .kind
                    .values
                    .iter()
                    .map(|v| format!("<value>{v}</value>"))
                    .collect();
                format!(
                    "<attribute name=\"{}\"><choice>{vals}</choice></attribute>",
                    a.name
                )
            };
            if a.required {
                let _ = writeln!(out, "      {attr}");
            } else {
                let _ = writeln!(out, "      <optional>{attr}</optional>");
            }
        }
        if t.mixed {
            let _ = writeln!(out, "      <mixed>");
        }
        match (&t.content, &t.simple) {
            (Some(c), _) => rng_particle(c, "      ", &mut out),
            (None, Some(s)) => {
                let _ = writeln!(out, "      <data type=\"{}\"/>", s.base);
            }
            (None, None) if t.empty => {
                let _ = writeln!(out, "      <empty/>");
            }
            _ => {
                let _ = writeln!(out, "      <text/>");
            }
        }
        if t.mixed {
            let _ = writeln!(out, "      </mixed>");
        }
        let _ = writeln!(out, "    </element>\n  </define>");
    }
    out.push_str("</grammar>\n");
    out
}

/// A value of kind `s` for a sample.
fn sample(s: &Simple) -> String {
    if let Some(v) = s.values.first() {
        return v.clone();
    }
    match s.base.as_str() {
        "boolean" => "true".into(),
        "int" | "integer" | "long" | "short" | "byte" | "nonNegativeInteger" | "unsignedInt"
        | "unsignedLong" | "unsignedShort" | "unsignedByte" => {
            s.min.map_or("0".into(), |m| (m.ceil() as i64).to_string())
        }
        "positiveInteger" => "1".into(),
        "decimal" | "float" | "double" => "0.0".into(),
        "date" => "2026-01-01".into(),
        "dateTime" => "2026-01-01T00:00:00".into(),
        "time" => "00:00:00".into(),
        "anyURI" => "http://example.com".into(),
        _ => String::new(),
    }
}

/// A sample document of `root` from `schema` (Generate XML Document from
/// XSD Schema): required attributes with sample values, required children
/// (choices' first), `depth` levels at most.
pub fn instance(schema: &Schema, root: &str, schema_file: Option<&str>) -> Option<String> {
    let d = schema.element(root)?.clone();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    write_instance(schema, &d, 0, schema_file, &mut out);
    Some(out)
}

fn write_instance(
    schema: &Schema,
    d: &ElementDecl,
    depth: usize,
    file: Option<&str>,
    out: &mut String,
) {
    let pad = "  ".repeat(depth);
    let t = schema.type_of(d);
    let _ = write!(out, "{pad}<{}", d.name);
    if depth == 0
        && let Some(f) = file
    {
        match &schema.target_ns {
            Some(ns) => {
                let _ = write!(
                    out,
                    " xmlns=\"{ns}\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:schemaLocation=\"{ns} {f}\""
                );
            }
            None => {
                let _ = write!(
                    out,
                    " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"{f}\""
                );
            }
        }
    }
    for a in t.attrs.iter().filter(|a| a.required) {
        let v = a
            .fixed
            .clone()
            .or_else(|| a.default.clone())
            .unwrap_or_else(|| sample(&a.kind));
        let _ = write!(out, " {}=\"{v}\"", a.name);
    }
    let mut kids: Vec<ElementDecl> = Vec::new();
    fn required(o: &Occurs, schema: &Schema, into: &mut Vec<ElementDecl>, depth: usize) {
        if o.min == 0 || depth > 20 {
            return;
        }
        for _ in 0..o.min.min(3) {
            match &o.p {
                Particle::Element(d) => into.push((**d).clone()),
                Particle::Ref(r) => {
                    if let Some(d) = schema.element(r) {
                        into.push(d.clone());
                    }
                }
                Particle::Seq(v) | Particle::All(v) => {
                    for i in v {
                        required(i, schema, into, depth + 1);
                    }
                }
                Particle::Choice(v) => {
                    if let Some(first) = v.first() {
                        let mut one = first.clone();
                        one.min = one.min.max(1);
                        required(&one, schema, into, depth + 1);
                    }
                }
                Particle::Group(g) => {
                    if let Some(i) = schema.groups.get(dom::local(g)) {
                        required(i, schema, into, depth + 1);
                    }
                }
                Particle::Any => {}
            }
        }
    }
    if let Some(c) = &t.content {
        required(c, schema, &mut kids, 0);
    }
    if kids.is_empty() || depth > 12 {
        match &t.simple {
            Some(s) => {
                let _ = writeln!(out, ">{}</{}>", sample(s), d.name);
            }
            None => out.push_str("/>\n"),
        }
        return;
    }
    out.push_str(">\n");
    for k in &kids {
        write_instance(schema, k, depth + 1, None, out);
    }
    let _ = writeln!(out, "{pad}</{}>", d.name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{read_dtd, read_xsd};
    use std::path::Path;

    const DOC: &str = "<shop open=\"true\"><name>A</name><item id=\"1\"><price>2.5</price></item><item id=\"2\" size=\"L\"><price>3</price></item></shop>";

    #[test]
    fn schemas_inferred_and_written() {
        let s = infer(&dom::parse(DOC), DOC);
        let dtd = to_dtd(&s);
        assert!(dtd.contains("<!ELEMENT shop (name, item+)>"), "{dtd}");
        assert!(dtd.contains("<!ELEMENT price (#PCDATA)>"));
        assert!(
            dtd.contains("id CDATA #REQUIRED") && dtd.contains("size CDATA #IMPLIED"),
            "{dtd}"
        );
        // Read back, it accepts the document.
        let mut back = Schema::default();
        read_dtd(&dtd, Path::new("/g.dtd"), &mut back);
        let (problems, _) = crate::check::validate(&dom::parse(DOC), DOC, &back);
        assert!(problems.is_empty(), "{problems:?}");
        let xsd = to_xsd(&s);
        let mut back = Schema::default();
        read_xsd(
            &xsd,
            Path::new("/g.xsd"),
            &|_, _| None,
            &mut Vec::new(),
            &mut back,
        );
        assert!(back.errors.is_empty());
        let (problems, _) = crate::check::validate(&dom::parse(DOC), DOC, &back);
        assert!(problems.is_empty(), "{xsd}\n{problems:?}");
        let price = back.type_of(back.element("price").unwrap());
        assert_eq!(price.simple.unwrap().base, "decimal");
        let rng = to_rng(&s);
        assert!(
            rng.contains("<start>\n    <ref name=\"shop\"/>") && rng.contains("<oneOrMore>"),
            "{rng}"
        );
    }

    #[test]
    fn samples_made() {
        let mut s = Schema::default();
        read_xsd(
            crate::schema::tests_xsd(),
            Path::new("/s/shop.xsd"),
            &|_, _| None,
            &mut Vec::new(),
            &mut s,
        );
        let doc = instance(&s, "shop", Some("shop.xsd")).unwrap();
        assert!(doc.contains("<shop xmlns=\"urn:shop\""), "{doc}");
        assert!(doc.contains(" open=\"true\""));
        assert!(doc.contains("<name></name>"));
        // Valid against it (namespaces aside).
        let d = dom::parse(&doc);
        let (problems, _) = crate::check::validate(&d, &doc, &s);
        assert!(problems.is_empty(), "{doc}\n{problems:?}");
    }
}
