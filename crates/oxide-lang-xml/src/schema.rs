//! What a schema allows (S25): elements, their children (content models),
//! attributes and values, read from an XSD or a DTD into one model, for
//! completion, validation and the generators. Names are matched by their
//! local part.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::dom::{self, Doc, Kind};

/// A value's kind: a built-in type, perhaps restricted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Simple {
    /// The built-in it's based on (`string`, `int`, `boolean`…).
    pub base: String,
    pub values: Vec<String>,
    pub pattern: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub min_len: Option<usize>,
    pub max_len: Option<usize>,
    /// A list of the base's values, by spaces.
    pub list: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttrDecl {
    pub name: String,
    pub required: bool,
    pub kind: Simple,
    pub default: Option<String>,
    pub fixed: Option<String>,
    pub doc: String,
    /// Where it's declared: the schema file and the name's place.
    pub at: Option<(PathBuf, Range<usize>)>,
}

/// Where elements may go: a content model.
#[derive(Clone, Debug, PartialEq)]
pub enum Particle {
    Element(Box<ElementDecl>),
    /// A global element by name (`ref`).
    Ref(String),
    Seq(Vec<Occurs>),
    Choice(Vec<Occurs>),
    All(Vec<Occurs>),
    /// `xs:any`: any element.
    Any,
    /// A named group.
    Group(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Occurs {
    pub p: Particle,
    pub min: u32,
    /// `None`: unbounded.
    pub max: Option<u32>,
}

/// An element's type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeDef {
    pub content: Option<Occurs>,
    pub attrs: Vec<AttrDecl>,
    /// Attribute groups' names, added.
    pub attr_groups: Vec<String>,
    pub any_attr: bool,
    pub mixed: bool,
    /// Text only (a simple type, or simple content).
    pub simple: Option<Simple>,
    /// A type it extends (its content first, its attributes too).
    pub base: Option<String>,
    /// Empty (`EMPTY` in a DTD).
    pub empty: bool,
    /// Anything (`ANY`, or no type).
    pub any: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeRef {
    Named(String),
    Inline(Box<TypeDef>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElementDecl {
    pub name: String,
    pub ty: TypeRef,
    pub doc: String,
    pub at: Option<(PathBuf, Range<usize>)>,
}

#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub elements: HashMap<String, ElementDecl>,
    pub types: HashMap<String, TypeDef>,
    pub groups: HashMap<String, Occurs>,
    pub attr_groups: HashMap<String, (Vec<AttrDecl>, Vec<String>)>,
    pub attributes: HashMap<String, AttrDecl>,
    pub target_ns: Option<String>,
    /// Problems reading it.
    pub errors: Vec<String>,
    /// Global elements in the order declared (the first is a likely
    /// root).
    pub order: Vec<String>,
}

const BUILTINS: &[&str] = &[
    "string",
    "normalizedString",
    "token",
    "boolean",
    "decimal",
    "integer",
    "int",
    "long",
    "short",
    "byte",
    "nonNegativeInteger",
    "positiveInteger",
    "negativeInteger",
    "nonPositiveInteger",
    "unsignedInt",
    "unsignedLong",
    "unsignedShort",
    "unsignedByte",
    "float",
    "double",
    "date",
    "dateTime",
    "time",
    "duration",
    "anyURI",
    "QName",
    "ID",
    "IDREF",
    "IDREFS",
    "NMTOKEN",
    "NMTOKENS",
    "Name",
    "NCName",
    "language",
    "base64Binary",
    "hexBinary",
    "anyType",
    "anySimpleType",
    "gYear",
    "gYearMonth",
    "gMonth",
    "gMonthDay",
    "gDay",
    "ENTITY",
    "ENTITIES",
    "NOTATION",
];

pub fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&dom::local(name))
}

impl Schema {
    /// An element's type, resolved (an extension's base merged in).
    pub fn type_of(&self, e: &ElementDecl) -> TypeDef {
        match &e.ty {
            TypeRef::Inline(t) => self.resolve(t, 0),
            TypeRef::Named(n) => self.named_type(n),
        }
    }

    pub fn named_type(&self, n: &str) -> TypeDef {
        let l = dom::local(n);
        if let Some(t) = self.types.get(l) {
            return self.resolve(t, 0);
        }
        if is_builtin(n) {
            if l == "anyType" {
                return TypeDef {
                    any: true,
                    any_attr: true,
                    ..Default::default()
                };
            }
            return TypeDef {
                simple: Some(Simple {
                    base: l.to_string(),
                    ..Default::default()
                }),
                ..Default::default()
            };
        }
        TypeDef {
            any: true,
            any_attr: true,
            ..Default::default()
        }
    }

    fn resolve(&self, t: &TypeDef, depth: usize) -> TypeDef {
        let mut out = t.clone();
        // Attribute groups.
        let mut groups = std::mem::take(&mut out.attr_groups);
        let mut seen = 0;
        while let Some(g) = groups.pop() {
            seen += 1;
            if seen > 50 {
                break;
            }
            if let Some((attrs, more)) = self.attr_groups.get(dom::local(&g)) {
                out.attrs.extend(attrs.iter().cloned());
                groups.extend(more.iter().cloned());
            }
        }
        if let Some(base) = &t.base
            && depth < 20
        {
            let b = match self.types.get(dom::local(base)) {
                Some(bt) => self.resolve(bt, depth + 1),
                None => self.named_type(base),
            };
            let mut attrs = b.attrs.clone();
            attrs.extend(out.attrs);
            out.attrs = attrs;
            out.any_attr |= b.any_attr;
            out.mixed |= b.mixed;
            if out.simple.is_none() && b.simple.is_some() && out.content.is_none() {
                out.simple = b.simple.clone();
            }
            out.content = match (b.content, out.content) {
                (Some(a), Some(c)) => Some(Occurs {
                    p: Particle::Seq(vec![a, c]),
                    min: 1,
                    max: Some(1),
                }),
                (a, c) => a.or(c),
            };
        }
        out
    }

    /// The global element named `name`.
    pub fn element(&self, name: &str) -> Option<&ElementDecl> {
        self.elements.get(dom::local(name))
    }

    /// The attributes `t` allows, its groups' included.
    pub fn attrs<'a>(&self, t: &'a TypeDef) -> &'a [AttrDecl] {
        &t.attrs
    }
}

// ---- Content models as automata ----

/// A state machine over child element names, for a content model.
#[derive(Debug, Default)]
pub struct Nfa {
    /// Per state: (label, to); `None`: an empty move.
    moves: Vec<Vec<(Option<Label>, usize)>>,
    accept: usize,
}

#[derive(Clone, Debug)]
pub enum Label {
    Name(String, Box<ElementDecl>),
    Any,
}

impl Nfa {
    fn state(&mut self) -> usize {
        self.moves.push(Vec::new());
        self.moves.len() - 1
    }

    fn edge(&mut self, a: usize, l: Option<Label>, b: usize) {
        self.moves[a].push((l, b));
    }

    /// The machine for `content` (`None`: no children).
    pub fn build(schema: &Schema, content: Option<&Occurs>) -> Nfa {
        let mut n = Nfa::default();
        let s = n.state();
        let e = n.state();
        match content {
            Some(o) => n.occurs(schema, o, s, e, 0),
            None => n.edge(s, None, e),
        }
        n.accept = e;
        n
    }

    fn occurs(&mut self, schema: &Schema, o: &Occurs, from: usize, to: usize, depth: usize) {
        if depth > 30 {
            self.edge(from, None, to);
            return;
        }
        // Up to `min` copies, then optional ones (or a loop).
        let min = o.min.min(8);
        let mut at = from;
        for _ in 0..min {
            let next = self.state();
            self.particle(schema, &o.p, at, next, depth);
            at = next;
        }
        match o.max {
            None => {
                let back = self.state();
                self.edge(at, None, back);
                self.particle(schema, &o.p, back, back, depth);
                self.edge(back, None, to);
            }
            Some(max) => {
                let extra = max.saturating_sub(min).min(8);
                for _ in 0..extra {
                    let next = self.state();
                    self.edge(at, None, to);
                    self.particle(schema, &o.p, at, next, depth);
                    at = next;
                }
                self.edge(at, None, to);
            }
        }
    }

    fn particle(&mut self, schema: &Schema, p: &Particle, from: usize, to: usize, depth: usize) {
        match p {
            Particle::Element(d) => {
                self.edge(from, Some(Label::Name(d.name.clone(), d.clone())), to)
            }
            Particle::Ref(r) => {
                let d = schema.element(r).cloned().unwrap_or(ElementDecl {
                    name: dom::local(r).to_string(),
                    ty: TypeRef::Named("anyType".into()),
                    doc: String::new(),
                    at: None,
                });
                self.edge(from, Some(Label::Name(d.name.clone(), Box::new(d))), to)
            }
            Particle::Any => self.edge(from, Some(Label::Any), to),
            Particle::Seq(items) => {
                let mut at = from;
                for (i, o) in items.iter().enumerate() {
                    let next = if i + 1 == items.len() {
                        to
                    } else {
                        self.state()
                    };
                    self.occurs(schema, o, at, next, depth + 1);
                    at = next;
                }
                if items.is_empty() {
                    self.edge(from, None, to);
                }
            }
            Particle::Choice(items) => {
                for o in items {
                    self.occurs(schema, o, from, to, depth + 1);
                }
                if items.is_empty() {
                    self.edge(from, None, to);
                }
            }
            // Any order: as a choice repeated (each once is checked apart).
            Particle::All(items) => {
                let back = self.state();
                self.edge(from, None, back);
                for o in items {
                    let one = Occurs {
                        p: o.p.clone(),
                        min: 1,
                        max: Some(1),
                    };
                    self.occurs(schema, &one, back, back, depth + 1);
                }
                self.edge(back, None, to);
            }
            Particle::Group(g) => match schema.groups.get(dom::local(g)) {
                Some(o) => {
                    let o = o.clone();
                    self.occurs(schema, &o, from, to, depth + 1)
                }
                None => self.edge(from, None, to),
            },
        }
    }

    fn closure(&self, states: &mut Vec<usize>) {
        let mut i = 0;
        while i < states.len() {
            for (l, to) in &self.moves[states[i]] {
                if l.is_none() && !states.contains(to) {
                    states.push(*to);
                }
            }
            i += 1;
        }
    }

    pub fn start(&self) -> Vec<usize> {
        let mut s = vec![0];
        self.closure(&mut s);
        s
    }

    /// The states after `name` from `states`, and the declaration it
    /// matched.
    pub fn step(&self, states: &[usize], name: &str) -> (Vec<usize>, Option<ElementDecl>) {
        let local = dom::local(name);
        let mut out = Vec::new();
        let mut decl = None;
        for s in states {
            for (l, to) in &self.moves[*s] {
                let hit = match l {
                    Some(Label::Name(n, d)) if n == local => {
                        decl.get_or_insert_with(|| (**d).clone());
                        true
                    }
                    Some(Label::Any) => true,
                    _ => false,
                };
                if hit && !out.contains(to) {
                    out.push(*to);
                }
            }
        }
        self.closure(&mut out);
        (out, decl)
    }

    pub fn accepts(&self, states: &[usize]) -> bool {
        states.contains(&self.accept)
    }

    /// Names that may come next from `states`, with their declarations,
    /// and whether any element may.
    pub fn next(&self, states: &[usize]) -> (Vec<ElementDecl>, bool) {
        let mut out: Vec<ElementDecl> = Vec::new();
        let mut any = false;
        for s in states {
            for (l, _) in &self.moves[*s] {
                match l {
                    Some(Label::Name(n, d)) if !out.iter().any(|o| &o.name == n) => {
                        out.push((**d).clone())
                    }
                    Some(Label::Any) => any = true,
                    _ => {}
                }
            }
        }
        (out, any)
    }
}

// ---- Reading an XSD ----

fn occurs_of(doc: &Doc, n: usize) -> (u32, Option<u32>) {
    let node = &doc.nodes[n];
    let min = node
        .attr("minOccurs")
        .and_then(|a| a.value.trim().parse().ok())
        .unwrap_or(1);
    let max = match node.attr("maxOccurs").map(|a| a.value.trim().to_string()) {
        Some(v) if v == "unbounded" => None,
        Some(v) => Some(v.parse().unwrap_or(1)),
        None => Some(1),
    };
    (min, max)
}

/// The text of an `xs:annotation/xs:documentation` under `n`.
fn documentation(doc: &Doc, text: &str, n: usize) -> String {
    for a in doc.elements(n) {
        if doc.nodes[a].local() == "annotation" {
            for d in doc.elements(a) {
                if doc.nodes[d].local() == "documentation" {
                    let raw = &text[doc.nodes[d].inner()];
                    let plain = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                    return dom::unescape(&plain);
                }
            }
        }
    }
    String::new()
}

struct XsdReader<'a> {
    doc: &'a Doc,
    text: &'a str,
    file: PathBuf,
}

impl XsdReader<'_> {
    fn attr(&self, n: usize, name: &str) -> Option<String> {
        self.doc.nodes[n].attr(name).map(|a| a.value.clone())
    }

    fn at(&self, n: usize) -> Option<(PathBuf, Range<usize>)> {
        let node = &self.doc.nodes[n];
        let r = node
            .attr("name")
            .map_or(node.name_range.clone(), |a| a.value_range.clone());
        Some((self.file.clone(), r))
    }

    fn simple(&self, n: usize) -> Simple {
        // `xs:simpleType`: a restriction, a list or a union.
        let mut s = Simple {
            base: "string".into(),
            ..Default::default()
        };
        for c in self.doc.elements(n) {
            match self.doc.nodes[c].local() {
                "restriction" => {
                    if let Some(b) = self.attr(c, "base") {
                        s.base = dom::local(&b).to_string();
                    }
                    for f in self.doc.elements(c) {
                        let v = self.attr(f, "value").unwrap_or_default();
                        match self.doc.nodes[f].local() {
                            "enumeration" => s.values.push(v),
                            "pattern" => s.pattern = Some(v),
                            "minInclusive" => s.min = v.parse().ok(),
                            "maxInclusive" => s.max = v.parse().ok(),
                            "minExclusive" => {
                                s.min = v.parse::<f64>().ok().map(|x| x + f64::EPSILON)
                            }
                            "maxExclusive" => {
                                s.max = v.parse::<f64>().ok().map(|x| x - f64::EPSILON)
                            }
                            "minLength" => s.min_len = v.parse().ok(),
                            "maxLength" => s.max_len = v.parse().ok(),
                            "length" => {
                                s.min_len = v.parse().ok();
                                s.max_len = s.min_len;
                            }
                            "simpleType" => {
                                let inner = self.simple(f);
                                s.base = inner.base;
                                s.values.extend(inner.values);
                            }
                            _ => {}
                        }
                    }
                }
                "list" => {
                    s.list = true;
                    if let Some(t) = self.attr(c, "itemType") {
                        s.base = dom::local(&t).to_string();
                    }
                }
                "union" => s.base = "string".into(),
                _ => {}
            }
        }
        s
    }

    fn attribute(&self, n: usize, schema: &Schema) -> AttrDecl {
        let node = &self.doc.nodes[n];
        if let Some(r) = node.attr("ref") {
            let mut a = schema
                .attributes
                .get(dom::local(&r.value))
                .cloned()
                .unwrap_or(AttrDecl {
                    name: r.value.clone(),
                    ..Default::default()
                });
            a.required = self.attr(n, "use").as_deref() == Some("required");
            return a;
        }
        let kind = match self.attr(n, "type") {
            Some(t) => match schema.types.get(dom::local(&t)) {
                Some(td) => td.simple.clone().unwrap_or_default(),
                None => Simple {
                    base: dom::local(&t).to_string(),
                    ..Default::default()
                },
            },
            None => self
                .doc
                .elements(n)
                .find(|c| self.doc.nodes[*c].local() == "simpleType")
                .map(|c| self.simple(c))
                .unwrap_or(Simple {
                    base: "string".into(),
                    ..Default::default()
                }),
        };
        AttrDecl {
            name: self.attr(n, "name").unwrap_or_default(),
            required: self.attr(n, "use").as_deref() == Some("required"),
            kind,
            default: self.attr(n, "default"),
            fixed: self.attr(n, "fixed"),
            doc: documentation(self.doc, self.text, n),
            at: self.at(n),
        }
    }

    /// A particle element (`xs:element`, `xs:sequence`…).
    fn particle(&self, n: usize, schema: &Schema) -> Option<Occurs> {
        let (min, max) = occurs_of(self.doc, n);
        let p = match self.doc.nodes[n].local() {
            "element" => match self.attr(n, "ref") {
                Some(r) => Particle::Ref(dom::local(&r).to_string()),
                None => Particle::Element(Box::new(self.element(n, schema))),
            },
            "sequence" => Particle::Seq(self.items(n, schema)),
            "choice" => Particle::Choice(self.items(n, schema)),
            "all" => Particle::All(self.items(n, schema)),
            "any" => Particle::Any,
            "group" => Particle::Group(self.attr(n, "ref").unwrap_or_default()),
            _ => return None,
        };
        Some(Occurs { p, min, max })
    }

    fn items(&self, n: usize, schema: &Schema) -> Vec<Occurs> {
        self.doc
            .elements(n)
            .filter_map(|c| self.particle(c, schema))
            .collect()
    }

    /// `xs:complexType`'s (or a type's) content.
    fn complex(&self, n: usize, schema: &Schema) -> TypeDef {
        let mut t = TypeDef {
            mixed: self.attr(n, "mixed").as_deref() == Some("true"),
            ..Default::default()
        };
        for c in self.doc.elements(n) {
            match self.doc.nodes[c].local() {
                "sequence" | "choice" | "all" | "group" => t.content = self.particle(c, schema),
                "attribute" => t.attrs.push(self.attribute(c, schema)),
                "attributeGroup" => {
                    if let Some(r) = self.attr(c, "ref") {
                        t.attr_groups.push(r);
                    }
                }
                "anyAttribute" => t.any_attr = true,
                "complexContent" | "simpleContent" => {
                    let simple = self.doc.nodes[c].local() == "simpleContent";
                    if self.attr(c, "mixed").as_deref() == Some("true") {
                        t.mixed = true;
                    }
                    for d in self.doc.elements(c) {
                        let kind = self.doc.nodes[d].local();
                        if kind != "extension" && kind != "restriction" {
                            continue;
                        }
                        let inner = self.complex(d, schema);
                        t.content = inner.content;
                        t.attrs.extend(inner.attrs);
                        t.attr_groups.extend(inner.attr_groups);
                        t.any_attr |= inner.any_attr;
                        let base = self.attr(d, "base");
                        if simple {
                            let b = base.as_deref().map(dom::local).unwrap_or("string");
                            t.simple = Some(match schema.types.get(b) {
                                Some(bt) => bt.simple.clone().unwrap_or_default(),
                                None => Simple {
                                    base: b.to_string(),
                                    ..Default::default()
                                },
                            });
                            if kind == "restriction" {
                                let r = self.simple(c);
                                if let Some(s) = t.simple.as_mut() {
                                    s.values.extend(r.values);
                                }
                            }
                        }
                        if kind == "extension" && !simple {
                            t.base = base;
                        }
                    }
                }
                _ => {}
            }
        }
        t
    }

    fn element(&self, n: usize, schema: &Schema) -> ElementDecl {
        let name = self.attr(n, "name").unwrap_or_default();
        let ty = if let Some(t) = self.attr(n, "type") {
            TypeRef::Named(t)
        } else if let Some(c) = self
            .doc
            .elements(n)
            .find(|c| self.doc.nodes[*c].local() == "complexType")
        {
            TypeRef::Inline(Box::new(self.complex(c, schema)))
        } else if let Some(c) = self
            .doc
            .elements(n)
            .find(|c| self.doc.nodes[*c].local() == "simpleType")
        {
            TypeRef::Inline(Box::new(TypeDef {
                simple: Some(self.simple(c)),
                ..Default::default()
            }))
        } else {
            TypeRef::Named("anyType".into())
        };
        ElementDecl {
            name,
            ty,
            doc: documentation(self.doc, self.text, n),
            at: self.at(n),
        }
    }
}

/// Reads schemas a schema includes or imports (`file` names it).
pub type Fetch<'a> = &'a dyn Fn(&str, &Path) -> Option<(PathBuf, String)>;

/// The XSD in `text` (from `file`), its includes and imports read through
/// `fetch` (`seen` keeps from reading one twice).
pub fn read_xsd(text: &str, file: &Path, fetch: Fetch, seen: &mut Vec<PathBuf>, into: &mut Schema) {
    if seen.contains(&file.to_path_buf()) {
        return;
    }
    seen.push(file.to_path_buf());
    let doc = dom::parse(text);
    let Some(root) = doc.root() else {
        into.errors
            .push(format!("{} has no schema", file.display()));
        return;
    };
    if doc.nodes[root].local() != "schema" {
        into.errors
            .push(format!("{} isn't an XML Schema", file.display()));
        return;
    }
    if into.target_ns.is_none() {
        into.target_ns = doc.nodes[root]
            .attr("targetNamespace")
            .map(|a| a.value.clone());
    }
    let r = XsdReader {
        doc: &doc,
        text,
        file: file.to_path_buf(),
    };
    // Includes and imports first, so names they declare resolve.
    for c in doc.elements(root) {
        let kind = doc.nodes[c].local();
        if matches!(kind, "include" | "import" | "redefine")
            && let Some(loc) = r.attr(c, "schemaLocation")
        {
            match fetch(&loc, file) {
                Some((path, t)) => read_xsd(&t, &path, fetch, seen, into),
                None => into.errors.push(format!("Can't read {loc}")),
            }
        }
    }
    // Simple types, attributes and groups before what uses them.
    for pass in 0..2 {
        for c in doc.elements(root) {
            let name = r.attr(c, "name").unwrap_or_default();
            match (pass, doc.nodes[c].local()) {
                (0, "simpleType") => {
                    let s = r.simple(c);
                    into.types.insert(
                        name,
                        TypeDef {
                            simple: Some(s),
                            ..Default::default()
                        },
                    );
                }
                (0, "attribute") => {
                    let a = r.attribute(c, into);
                    into.attributes.insert(name, a);
                }
                (0, "attributeGroup") => {
                    let mut attrs = Vec::new();
                    let mut refs = Vec::new();
                    for a in doc.elements(c) {
                        match doc.nodes[a].local() {
                            "attribute" => attrs.push(r.attribute(a, into)),
                            "attributeGroup" => refs.extend(r.attr(a, "ref")),
                            _ => {}
                        }
                    }
                    into.attr_groups.insert(name, (attrs, refs));
                }
                (1, "complexType") => {
                    let t = r.complex(c, into);
                    into.types.insert(name, t);
                }
                (1, "group") => {
                    if let Some(p) = doc.elements(c).find_map(|p| r.particle(p, into)) {
                        into.groups.insert(name, p);
                    }
                }
                _ => {}
            }
        }
    }
    for c in doc.elements(root) {
        if doc.nodes[c].local() == "element" {
            let e = r.element(c, into);
            into.order.push(e.name.clone());
            into.elements.insert(e.name.clone(), e);
        }
    }
}

// ---- Reading a DTD ----

/// A DTD content model (`(a, (b | c)*, d?)`, `(#PCDATA | a)*`).
fn dtd_model(s: &str) -> (Option<Occurs>, bool) {
    let s = s.trim();
    let mixed = s.contains("#PCDATA");
    let mut chars = s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    // Mixed content: its names, any order, any number.
    if mixed {
        chars = chars.replace("#PCDATA", "");
        let names: Vec<Occurs> = chars
            .split(['(', ')', '|', '*'])
            .filter(|n| !n.is_empty())
            .map(|n| Occurs {
                p: Particle::Ref(n.to_string()),
                min: 1,
                max: Some(1),
            })
            .collect();
        if names.is_empty() {
            return (None, true);
        }
        return (
            Some(Occurs {
                p: Particle::Choice(names),
                min: 0,
                max: None,
            }),
            true,
        );
    }
    fn group(it: &mut std::iter::Peekable<std::str::Chars>) -> Occurs {
        let mut items = Vec::new();
        let mut choice = false;
        loop {
            let mut o = match it.peek() {
                Some('(') => {
                    it.next();
                    group(it)
                }
                Some(_) => {
                    let mut name = String::new();
                    while let Some(&c) = it.peek() {
                        if matches!(c, ',' | '|' | ')' | '*' | '+' | '?') {
                            break;
                        }
                        name.push(c);
                        it.next();
                    }
                    Occurs {
                        p: Particle::Ref(name),
                        min: 1,
                        max: Some(1),
                    }
                }
                None => break,
            };
            match it.peek() {
                Some('*') => {
                    it.next();
                    o.min = 0;
                    o.max = None;
                }
                Some('+') => {
                    it.next();
                    o.max = None;
                }
                Some('?') => {
                    it.next();
                    o.min = 0;
                }
                _ => {}
            }
            items.push(o);
            match it.next() {
                Some('|') => choice = true,
                Some(',') => {}
                _ => break,
            }
        }
        let mut o = Occurs {
            p: if choice {
                Particle::Choice(items)
            } else {
                Particle::Seq(items)
            },
            min: 1,
            max: Some(1),
        };
        match it.peek() {
            Some('*') => {
                it.next();
                o.min = 0;
                o.max = None;
            }
            Some('+') => {
                it.next();
                o.max = None;
            }
            Some('?') => {
                it.next();
                o.min = 0;
            }
            _ => {}
        }
        o
    }
    let mut it = chars.chars().peekable();
    if it.peek() == Some(&'(') {
        it.next();
    }
    (Some(group(&mut it)), false)
}

/// The declarations in a DTD (an internal subset or a file), from
/// `file`; its parameter entities' text put in.
pub fn read_dtd(text: &str, file: &Path, into: &mut Schema) {
    // Parameter entities (`%name;`), declared then used.
    let mut params: HashMap<String, String> = HashMap::new();
    let mut decls: Vec<(String, usize)> = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find("<!") {
        let start = at + i;
        if text[start..].starts_with("<!--") {
            at = text[start..]
                .find("-->")
                .map_or(text.len(), |j| start + j + 3);
            continue;
        }
        let end = text[start..]
            .find('>')
            .map_or(text.len(), |j| start + j + 1);
        decls.push((text[start..end].to_string(), start));
        at = end;
    }
    for (d, _) in &decls {
        if let Some(rest) = d.strip_prefix("<!ENTITY") {
            let rest = rest.trim();
            if let Some(p) = rest.strip_prefix('%') {
                let mut parts = p.trim().splitn(2, char::is_whitespace);
                let name = parts.next().unwrap_or("").to_string();
                let val = parts
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches('>')
                    .trim();
                let val = val.trim_matches(|c| c == '"' || c == '\'').to_string();
                params.insert(name, val);
            }
        }
    }
    let expand = |s: &str| {
        let mut out = s.to_string();
        for _ in 0..5 {
            let mut changed = false;
            for (k, v) in &params {
                let key = format!("%{k};");
                if out.contains(&key) {
                    out = out.replace(&key, v);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        out
    };
    for (d, start) in decls {
        let d = expand(&d);
        let body = d.trim_start_matches("<!").trim_end_matches('>');
        let mut words = body.splitn(3, char::is_whitespace);
        let kind = words.next().unwrap_or("");
        let name = words.next().unwrap_or("").to_string();
        let rest = words.next().unwrap_or("").trim().to_string();
        let name_at = start + d.find(&name).unwrap_or(0);
        let at = Some((file.to_path_buf(), name_at..name_at + name.len()));
        match kind {
            "ELEMENT" => {
                let t = match rest.as_str() {
                    "EMPTY" => TypeDef {
                        empty: true,
                        ..Default::default()
                    },
                    "ANY" => TypeDef {
                        any: true,
                        mixed: true,
                        ..Default::default()
                    },
                    model => {
                        let (content, mixed) = dtd_model(model);
                        TypeDef {
                            content,
                            mixed,
                            simple: (mixed && !model.contains('|')).then(|| Simple {
                                base: "string".into(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        }
                    }
                };
                into.order.push(name.clone());
                let e = ElementDecl {
                    name: name.clone(),
                    ty: TypeRef::Inline(Box::new(t)),
                    doc: String::new(),
                    at,
                };
                // Attributes declared before the element keep theirs.
                let old = into.elements.remove(&name);
                let mut e = e;
                if let (Some(old), TypeRef::Inline(t)) = (old, &mut e.ty)
                    && let TypeRef::Inline(ot) = old.ty
                {
                    t.attrs = ot.attrs;
                }
                into.elements.insert(name, e);
            }
            "ATTLIST" => {
                let attrs = dtd_attrs(&rest, file, start);
                let e = into.elements.entry(name.clone()).or_insert(ElementDecl {
                    name: name.clone(),
                    ty: TypeRef::Inline(Box::default()),
                    doc: String::new(),
                    at: None,
                });
                if let TypeRef::Inline(t) = &mut e.ty {
                    t.attrs.extend(attrs);
                }
            }
            _ => {}
        }
    }
}

/// `name type default` triples of an ATTLIST.
fn dtd_attrs(s: &str, file: &Path, _at: usize) -> Vec<AttrDecl> {
    let mut out = Vec::new();
    let toks = tokens(s);
    let mut i = 0;
    while i + 1 < toks.len() {
        let name = toks[i].clone();
        let ty = toks[i + 1].clone();
        i += 2;
        let mut a = AttrDecl {
            name,
            kind: Simple {
                base: "string".into(),
                ..Default::default()
            },
            at: Some((file.to_path_buf(), 0..0)),
            ..Default::default()
        };
        if ty.starts_with('(') {
            a.kind.values = ty
                .trim_matches(|c| c == '(' || c == ')')
                .split('|')
                .map(|v| v.trim().to_string())
                .collect();
        }
        if let Some(d) = toks.get(i) {
            match d.as_str() {
                "#REQUIRED" => {
                    a.required = true;
                    i += 1;
                }
                "#IMPLIED" => i += 1,
                "#FIXED" => {
                    a.fixed = toks
                        .get(i + 1)
                        .map(|v| v.trim_matches(['"', '\'']).to_string());
                    i += 2;
                }
                v => {
                    a.default = Some(v.trim_matches(['"', '\'']).to_string());
                    i += 1;
                }
            }
        }
        out.push(a);
    }
    out
}

/// Words, quoted strings and parenthesised groups.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut it = s.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_whitespace() {
            it.next();
            continue;
        }
        let mut t = String::new();
        if c == '"' || c == '\'' {
            t.push(c);
            it.next();
            for d in it.by_ref() {
                t.push(d);
                if d == c {
                    break;
                }
            }
        } else if c == '(' {
            for d in it.by_ref() {
                if !d.is_whitespace() {
                    t.push(d);
                }
                if d == ')' {
                    break;
                }
            }
        } else {
            while let Some(&d) = it.peek() {
                if d.is_whitespace() {
                    break;
                }
                t.push(d);
                it.next();
            }
        }
        out.push(t);
    }
    out
}

/// Whether `v` is a value of kind `s`: why not, if it isn't.
pub fn check_value(s: &Simple, v: &str) -> Result<(), String> {
    let items: Vec<&str> = if s.list {
        v.split_whitespace().collect()
    } else {
        vec![v.trim()]
    };
    for v in items {
        if !s.values.is_empty() && !s.values.iter().any(|x| x == v) {
            return Err(format!(
                "'{v}' isn't one of {}",
                s.values
                    .iter()
                    .map(|x| format!("'{x}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let int = || v.parse::<i64>().is_ok();
        let ok = match s.base.as_str() {
            "boolean" => matches!(v, "true" | "false" | "1" | "0"),
            "int" | "integer" | "long" | "short" | "byte" => int(),
            "nonNegativeInteger" | "unsignedInt" | "unsignedLong" | "unsignedShort"
            | "unsignedByte" => v.parse::<u64>().is_ok(),
            "positiveInteger" => v.parse::<u64>().is_ok_and(|n| n > 0),
            "negativeInteger" => v.parse::<i64>().is_ok_and(|n| n < 0),
            "nonPositiveInteger" => v.parse::<i64>().is_ok_and(|n| n <= 0),
            "decimal" | "float" | "double" => {
                v.parse::<f64>().is_ok() || matches!(v, "INF" | "-INF" | "NaN")
            }
            "date" => {
                let p: Vec<&str> = v.split('-').collect();
                p.len() == 3 && p[0].len() == 4 && p.iter().all(|x| x.parse::<u32>().is_ok())
            }
            _ => true,
        };
        if !ok {
            return Err(format!("'{v}' isn't a valid {}", s.base));
        }
        if let Ok(n) = v.parse::<f64>()
            && (s.min.is_some_and(|m| n < m) || s.max.is_some_and(|m| n > m))
        {
            return Err(format!("'{v}' is out of range"));
        }
        let len = v.chars().count();
        if s.min_len.is_some_and(|m| len < m) || s.max_len.is_some_and(|m| len > m) {
            return Err(format!("'{v}' has the wrong length"));
        }
        if let Some(p) = &s.pattern
            && let Ok(re) = regex::Regex::new(&format!("^(?:{p})$"))
            && !re.is_match(v)
        {
            return Err(format!("'{v}' doesn't match the pattern {p}"));
        }
    }
    Ok(())
}

/// Element-only text: nothing but white space.
pub fn is_blank(doc: &Doc, text: &str, n: usize) -> bool {
    doc.nodes[n].kind != Kind::Text || text[doc.nodes[n].start.clone()].trim().is_empty()
}

/// The tests' schema (a shop), shared with the checks' tests.
#[cfg(test)]
pub fn tests_xsd() -> &'static str {
    tests::XSD
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const XSD: &str = r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:shop">
  <xs:simpleType name="size">
    <xs:restriction base="xs:string">
      <xs:enumeration value="S"/><xs:enumeration value="M"/><xs:enumeration value="L"/>
    </xs:restriction>
  </xs:simpleType>
  <xs:complexType name="base">
    <xs:sequence><xs:element name="id" type="xs:int"/></xs:sequence>
    <xs:attribute name="kind" type="xs:string"/>
  </xs:complexType>
  <xs:element name="shop">
    <xs:annotation><xs:documentation>A shop and its items.</xs:documentation></xs:annotation>
    <xs:complexType>
      <xs:sequence>
        <xs:element name="name" type="xs:string"/>
        <xs:element ref="item" minOccurs="0" maxOccurs="unbounded"/>
      </xs:sequence>
      <xs:attribute name="open" type="xs:boolean" use="required"/>
    </xs:complexType>
  </xs:element>
  <xs:element name="item">
    <xs:complexType>
      <xs:complexContent>
        <xs:extension base="base">
          <xs:sequence><xs:element name="price" type="xs:decimal"/></xs:sequence>
          <xs:attribute name="size" type="size"/>
        </xs:extension>
      </xs:complexContent>
    </xs:complexType>
  </xs:element>
</xs:schema>
"#;

    #[test]
    fn xsd_read_and_matched() {
        let mut s = Schema::default();
        read_xsd(
            XSD,
            Path::new("/s/shop.xsd"),
            &|_, _| None,
            &mut Vec::new(),
            &mut s,
        );
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        assert_eq!(s.order, ["shop", "item"]);
        assert_eq!(s.target_ns.as_deref(), Some("urn:shop"));
        let shop = s.element("shop").unwrap();
        assert_eq!(shop.doc, "A shop and its items.");
        let t = s.type_of(shop);
        assert!(t.attrs.iter().any(|a| a.name == "open" && a.required));
        let nfa = Nfa::build(&s, t.content.as_ref());
        let st = nfa.start();
        assert_eq!(
            nfa.next(&st)
                .0
                .iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>(),
            ["name"]
        );
        let (st, d) = nfa.step(&st, "name");
        assert!(d.is_some() && nfa.accepts(&st));
        let (st, d) = nfa.step(&st, "item");
        assert_eq!(d.unwrap().name, "item");
        let (st, _) = nfa.step(&st, "item");
        assert!(nfa.accepts(&st));
        assert!(nfa.step(&nfa.start(), "item").0.is_empty(), "name first");
        // An extension: the base's content, then its own; both's attributes.
        let item = s.type_of(s.element("item").unwrap());
        assert_eq!(
            item.attrs
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["kind", "size"]
        );
        assert_eq!(item.attrs[1].kind.values, ["S", "M", "L"]);
        let n = Nfa::build(&s, item.content.as_ref());
        let (st, _) = n.step(&n.start(), "id");
        let (st, _) = n.step(&st, "price");
        assert!(n.accepts(&st));
    }

    #[test]
    fn dtds_read() {
        let dtd = "<!ENTITY % body \"(title, para+)\">\n<!ELEMENT doc %body;>\n<!ELEMENT title (#PCDATA)>\n<!ELEMENT para (#PCDATA | em)*>\n<!ELEMENT em (#PCDATA)>\n<!ATTLIST doc lang CDATA #IMPLIED kind (a|b) \"a\" id ID #REQUIRED>\n";
        let mut s = Schema::default();
        read_dtd(dtd, Path::new("/d/doc.dtd"), &mut s);
        let doc = s.type_of(s.element("doc").unwrap());
        assert_eq!(
            doc.attrs
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>(),
            ["lang", "kind", "id"]
        );
        assert_eq!(doc.attrs[1].kind.values, ["a", "b"]);
        assert!(doc.attrs[2].required);
        let n = Nfa::build(&s, doc.content.as_ref());
        let (st, _) = n.step(&n.start(), "title");
        assert!(!n.accepts(&st), "a para is needed");
        let (st, _) = n.step(&st, "para");
        assert!(n.accepts(&st));
        let para = s.type_of(s.element("para").unwrap());
        assert!(para.mixed);
    }

    #[test]
    fn values_checked() {
        let int = Simple {
            base: "int".into(),
            min: Some(1.0),
            ..Default::default()
        };
        assert!(check_value(&int, "5").is_ok());
        assert!(check_value(&int, "x").is_err());
        assert!(check_value(&int, "0").is_err());
        let e = Simple {
            base: "string".into(),
            values: vec!["a".into()],
            ..Default::default()
        };
        assert_eq!(check_value(&e, "b").unwrap_err(), "'b' isn't one of 'a'");
        let p = Simple {
            base: "string".into(),
            pattern: Some("[A-Z]{2}".into()),
            ..Default::default()
        };
        assert!(check_value(&p, "AB").is_ok() && check_value(&p, "ABC").is_err());
    }
}
