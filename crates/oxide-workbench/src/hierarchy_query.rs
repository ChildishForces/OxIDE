//! A language's hierarchy from a tree-sitter query (D-491): the
//! `hierarchy.scm` a language (or plugin) ships, turned into the items the
//! gutter's markers are made from (`HierarchyItem`).
//!
//! **Captures** (a pattern's main capture says what it found; `@name` is
//! its name, `@super` the supertypes written in it):
//!
//! | Capture | Is |
//! |---|---|
//! | `@interface` | an interface (trait, protocol): marked when implemented |
//! | `@type` | a type (struct, class): marked when implemented or subclassed |
//! | `@implementation` | a block implementing its `@super`s (Rust's `impl Trait for T`, an extension): not marked itself |
//! | `@member` | an interface's required member; in a type or implementation, a candidate implementing member if it has supertypes |
//! | `@member.provided` | an interface's member with a default (overridden, not implemented); otherwise as `@member` |
//! | `@member.overriding` | a member that certainly implements or overrides one (in an implementation; with `override`) |
//! | `@member.overridable` | a type's member subtypes may override (`open`, `virtual`); also a candidate if its type has supertypes |
//! | `@member.candidate` | something that may implement an interface's (a method, or a type), wherever it is, found by the up strategy alone (a language whose interfaces are implicit, whose server answers implementation both ways) |
//! | `@member.abstract` | a type's member without a body, which subtypes implement (an abstract class's); also a candidate if its type has supertypes |
//!
//! Captures starting with `_` are a pattern's own (for predicates such as
//! `(#eq? @_m "open")`) and otherwise ignored.
//!
//! `(#set! what "type")` on a member's pattern (inside its outer
//! parentheses: wrap a top-level pattern in a group, `((…) @member (#set!
//! …))`, or it's ignored) says what it is in words
//! (default "method"). Several patterns may capture the same node: the
//! first pattern wins, as in highlights, and containers' `@super`s merge.
//! A member belongs to the innermost container around it.

use std::collections::HashMap;
use std::sync::Arc;

use oxide_syntax::tree_sitter::{Language, Node, Query, QueryCursor};
use streaming_iterator::StreamingIterator;

use crate::language::{FindHierarchy, HierarchyItem, HierarchyKind, SuperName};

/// The finder for `query` on `language`: an error if the query doesn't
/// compile or names an unknown capture.
pub fn finder(language: Language, query: &str) -> Result<FindHierarchy, String> {
    // Compiled on first use, on the worker that uses it: a big grammar's
    // query takes a long while (Swift's, D-512), which startup can't.
    let source = query.to_string();
    let cell: Arc<std::sync::OnceLock<Option<Query>>> = Arc::default();
    Ok(Arc::new(move |text: &str| {
        let query = cell.get_or_init(|| {
            compile(&language, &source)
                .map_err(|e| eprintln!("{e}"))
                .ok()
        });
        match query {
            Some(q) => find(&language, q, text),
            None => Vec::new(),
        }
    }))
}

/// `source` compiled on `language`, its captures checked.
pub fn compile(language: &Language, source: &str) -> Result<Query, String> {
    let query = Query::new(language, source).map_err(|e| format!("hierarchy query: {e}"))?;
    for name in query.capture_names() {
        // `@_name`s are a pattern's own, for its predicates.
        if !CAPTURES.contains(name) && !name.starts_with('_') {
            return Err(format!("hierarchy query: unknown capture @{name}"));
        }
    }
    Ok(query)
}

const CAPTURES: &[&str] = &[
    "interface",
    "type",
    "implementation",
    "member",
    "member.provided",
    "member.overriding",
    "member.overridable",
    "member.abstract",
    "member.candidate",
    "name",
    "super",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Container {
    Interface,
    Type,
    Implementation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Member {
    Required,
    Provided,
    Overriding,
    Overridable,
    Abstract,
    Candidate,
}

struct FoundContainer {
    /// The pattern that said what it is: the lowest wins.
    pattern: usize,
    kind: Container,
    range: std::ops::Range<usize>,
    name: Option<NamePos>,
    end_line: usize,
    supers: Vec<SuperName>,
}

struct FoundMember {
    /// The pattern that found it: the lowest wins.
    pattern: usize,
    kind: Member,
    /// Also captured `@member.overriding` (`abstract override`, `open
    /// override`): it implements one *and* may be implemented below.
    overriding: bool,
    range: std::ops::Range<usize>,
    name: NamePos,
    end_line: usize,
    what: &'static str,
}

#[derive(Clone)]
struct NamePos {
    text: String,
    line: usize,
    column: usize,
    column16: u32,
}

/// Where byte `at` of `text` is: line, char column, UTF-16 column. `node`
/// is a node on the same line before it, to start from.
fn position(text: &str, node: Node, at: usize) -> (usize, usize, u32) {
    let p = node.start_position();
    let mut line_start = node.start_byte() - p.column;
    let mut line = p.row;
    let between = &text[node.start_byte()..at];
    if let Some(nl) = between.rfind('\n') {
        line += between.matches('\n').count();
        line_start = node.start_byte() + nl + 1;
    }
    let before = &text[line_start..at];
    (
        line,
        before.chars().count(),
        before.chars().map(|c| c.len_utf16() as u32).sum(),
    )
}

fn name_at(text: &str, node: Node) -> NamePos {
    let (line, column, column16) = position(text, node, node.start_byte());
    NamePos {
        text: text[node.byte_range()].to_string(),
        line,
        column,
        column16,
    }
}

/// A supertype as written (`fmt::Display`, `Base<T>`, `pkg.Iface`): its
/// bare name and where that is, so a definition request lands on it.
fn super_name(text: &str, node: Node) -> Option<SuperName> {
    let written = &text[node.byte_range()];
    let base = written.split(['<', '(', '[']).next().unwrap_or(written);
    let start = base
        .rfind("::")
        .map(|i| i + 2)
        .or_else(|| base.rfind('.').map(|i| i + 1))
        .unwrap_or(0);
    let lead = base[start..].len() - base[start..].trim_start().len();
    let name = base[start..].trim();
    if name.is_empty() {
        return None;
    }
    let (line, _, column16) = position(text, node, node.start_byte() + start + lead);
    Some(SuperName {
        name: name.to_string(),
        line,
        column16,
    })
}

fn find(language: &Language, query: &Query, text: &str) -> Vec<HierarchyItem> {
    // A plugin's grammar (WASM) needs its parser's store.
    let mut parser = oxide_syntax::parser_for(language);
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let names = query.capture_names();
    let mut containers: Vec<FoundContainer> = Vec::new();
    let mut by_node: HashMap<usize, usize> = HashMap::new();
    let mut members: Vec<FoundMember> = Vec::new();
    let mut member_nodes: HashMap<usize, usize> = HashMap::new();
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
    while let Some(m) = matches.next() {
        let what = query
            .property_settings(m.pattern_index)
            .iter()
            .find(|p| &*p.key == "what")
            .and_then(|p| p.value.as_deref())
            .map(what_word)
            .unwrap_or("method");
        let mut main: Option<(&str, Node)> = None;
        let mut name: Option<Node> = None;
        let mut supers: Vec<Node> = Vec::new();
        for c in m.captures() {
            match names[c.index as usize] {
                "name" => name = Some(c.node),
                "super" => supers.push(c.node),
                other if other.starts_with('_') => {}
                other => main = Some((other, c.node)),
            }
        }
        let Some((cap, node)) = main else {
            continue;
        };
        let container = match cap {
            "interface" => Some(Container::Interface),
            "type" => Some(Container::Type),
            "implementation" => Some(Container::Implementation),
            _ => None,
        };
        if let Some(kind) = container {
            let supers: Vec<SuperName> =
                supers.iter().filter_map(|s| super_name(text, *s)).collect();
            match by_node.get(&node.id()) {
                Some(&i) => {
                    let c = &mut containers[i];
                    // What it is: the first pattern's say (an interface
                    // before the generic class pattern that also matches).
                    if m.pattern_index < c.pattern {
                        c.pattern = m.pattern_index;
                        c.kind = kind;
                    }
                    for s in supers {
                        if !c.supers.contains(&s) {
                            c.supers.push(s);
                        }
                    }
                    if c.name.is_none() {
                        c.name = name.map(|n| name_at(text, n));
                    }
                }
                None => {
                    by_node.insert(node.id(), containers.len());
                    containers.push(FoundContainer {
                        pattern: m.pattern_index,
                        kind,
                        range: node.byte_range(),
                        name: name.map(|n| name_at(text, n)),
                        end_line: node.end_position().row,
                        supers,
                    });
                }
            }
            continue;
        }
        let kind = match cap {
            "member" => Member::Required,
            "member.provided" => Member::Provided,
            "member.overriding" => Member::Overriding,
            "member.overridable" => Member::Overridable,
            "member.abstract" => Member::Abstract,
            "member.candidate" => Member::Candidate,
            _ => continue,
        };
        let Some(name) = name else {
            continue;
        };
        // The first pattern (in the query) to capture a member wins,
        // whatever order the matches come in.
        let found = FoundMember {
            pattern: m.pattern_index,
            kind,
            overriding: kind == Member::Overriding,
            range: node.byte_range(),
            name: name_at(text, name),
            end_line: node.end_position().row,
            what,
        };
        match member_nodes.get(&node.id()) {
            // Up and down combine: overriding, and abstract or open.
            Some(&i)
                if (members[i].kind == Member::Overriding)
                    != (found.kind == Member::Overriding)
                    && [members[i].kind, found.kind]
                        .iter()
                        .any(|k| matches!(k, Member::Abstract | Member::Overridable)) =>
            {
                let old = &mut members[i];
                old.overriding = true;
                if found.kind != Member::Overriding {
                    old.kind = found.kind;
                }
            }
            Some(&i) if members[i].pattern <= found.pattern => {}
            Some(&i) => members[i] = found,
            None => {
                member_nodes.insert(node.id(), members.len());
                members.push(found);
            }
        }
    }
    items(containers, members)
}

/// `#set! what` values as `'static` words.
fn what_word(w: &str) -> &'static str {
    match w {
        "type" => "type",
        "constant" => "constant",
        "property" => "property",
        "field" => "field",
        "event" => "event",
        "initializer" => "initializer",
        "subscript" => "subscript",
        _ => "method",
    }
}

fn items(containers: Vec<FoundContainer>, members: Vec<FoundMember>) -> Vec<HierarchyItem> {
    // Containers that are items (interfaces, types), by container index.
    let mut out: Vec<HierarchyItem> = Vec::new();
    let mut item_of: Vec<Option<usize>> = vec![None; containers.len()];
    for (i, c) in containers.iter().enumerate() {
        let kind = match c.kind {
            Container::Interface => HierarchyKind::Interface,
            Container::Type => HierarchyKind::Type,
            Container::Implementation => continue,
        };
        let Some(n) = &c.name else {
            continue;
        };
        item_of[i] = Some(out.len());
        out.push(HierarchyItem {
            line: n.line,
            column: n.column,
            column16: n.column16,
            end_line: c.end_line,
            name: n.text.clone(),
            parent: String::new(),
            kind,
            supers: c.supers.clone(),
            owner: None,
        });
    }
    for m in members {
        // A candidate needs no container: what it implements is found by
        // the up strategy alone.
        if m.kind == Member::Candidate {
            out.push(HierarchyItem {
                line: m.name.line,
                column: m.name.column,
                column16: m.name.column16,
                end_line: m.end_line,
                name: m.name.text.clone(),
                parent: String::new(),
                kind: HierarchyKind::Implementing {
                    what: m.what,
                    certain: false,
                },
                supers: Vec::new(),
                owner: None,
            });
            continue;
        }
        // The innermost container around it.
        let Some(ci) = containers
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.range.start <= m.range.start && m.range.end <= c.range.end && c.range != m.range
            })
            .min_by_key(|(_, c)| c.range.len())
            .map(|(i, _)| i)
        else {
            continue;
        };
        let c = &containers[ci];
        let owner = item_of[ci];
        let owner_name = c.name.as_ref().map(|n| n.text.clone()).unwrap_or_default();
        let first_super = c.supers.first().map(|s| s.name.clone()).unwrap_or_default();
        let mut push = |kind: HierarchyKind, parent: &str| {
            out.push(HierarchyItem {
                line: m.name.line,
                column: m.name.column,
                column16: m.name.column16,
                end_line: m.end_line,
                name: m.name.text.clone(),
                parent: parent.to_string(),
                kind,
                supers: c.supers.clone(),
                owner,
            });
        };
        let what = m.what;
        let has_supers = !c.supers.is_empty();
        if m.overriding {
            push(
                HierarchyKind::Implementing {
                    what,
                    certain: true,
                },
                &first_super,
            );
        }
        match (c.kind, m.kind) {
            (_, Member::Overriding) => {}
            (Container::Interface, Member::Required | Member::Overridable | Member::Abstract) => {
                push(
                    HierarchyKind::Member {
                        provided: false,
                        what,
                    },
                    &owner_name,
                )
            }
            (Container::Interface, Member::Provided) => push(
                HierarchyKind::Member {
                    provided: true,
                    what,
                },
                &owner_name,
            ),
            (_, Member::Overridable | Member::Abstract) => {
                if has_supers && !m.overriding {
                    push(
                        HierarchyKind::Implementing {
                            what,
                            certain: false,
                        },
                        &first_super,
                    );
                }
                push(
                    HierarchyKind::Member {
                        provided: m.kind == Member::Overridable,
                        what,
                    },
                    &owner_name,
                );
            }
            (_, Member::Required | Member::Provided) if has_supers => push(
                HierarchyKind::Implementing {
                    what,
                    certain: false,
                },
                &first_super,
            ),
            _ => {}
        }
    }
    // By position, owners renumbered.
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by_key(|&i| {
        (
            out[i].line,
            out[i].column,
            matches!(out[i].kind, HierarchyKind::Member { .. }),
        )
    });
    let mut new_index = vec![0; out.len()];
    for (new, &old) in order.iter().enumerate() {
        new_index[old] = new;
    }
    let mut sorted: Vec<HierarchyItem> = order.iter().map(|&i| out[i].clone()).collect();
    for it in &mut sorted {
        it.owner = it.owner.map(|o| new_index[o]);
    }
    sorted
}
