//! OxIDE's own ⌥Enter intentions from a tree-sitter query (D-505): a
//! language's `intentions.scm` picks out the shapes an intention works on,
//! its [`IntentionSyntax`] says how it writes operators and statements, and
//! the transforms here are the same for every language.
//!
//! **Captures** (a shape's main capture, then its parts):
//!
//! | Capture | Parts | Is |
//! |---|---|---|
//! | `@if` | `@if.condition`, `@if.then`, `@if.else` (a block), `@if.elseif` (an else that's another if) | an if statement |
//! | `@ternary` | `@ternary.condition`, `@ternary.then`, `@ternary.else` | a conditional expression |
//! | `@binary` | `@binary.left`, `@binary.operator`, `@binary.right` | a binary expression |
//! | `@not` | `@not.operand` | a logical not |
//! | `@paren` | `@paren.inner` | a parenthesized expression |
//! | `@true`, `@false` | | boolean literals |
//! | `@effect` | | something with a side effect (a call, an assignment, `await`): operands containing one aren't swapped |
//! | `@return` | `@return.value` | a return statement |
//! | `@assign` | `@assign.target`, `@assign.value` | an assignment statement |
//!
//! **Intentions** (IntelliJ's names):
//! - **Invert 'if' condition** (`invert-if`): an if with an else block,
//!   the caret in its head: the condition negated, the branches swapped.
//! - **Merge nested 'if's** (`merge-ifs`): an if whose then block holds
//!   only another if, neither with an else: one if, conditions joined.
//! - **Invert conditional expression** (`invert-ternary`): the condition
//!   negated, the branches swapped.
//! - **Replace '?:' with 'if else'** (`ternary-to-if`): a ternary that's
//!   a return's value or an assignment's.
//! - **Flip '<'** (`flip-binary`): the caret on a comparison's or a
//!   logical operator's token, its operands without side effects.
//! - **Apply De Morgan's law** (`de-morgan`): the caret on `&&` / `||`.
//!
//! Negation simplifies as it goes: `!x` becomes `x`, a comparison its
//! opposite, `a && b` becomes `!a || !b`, a boolean literal the other.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use oxide_syntax::tree_sitter::{Language, Node, Query, QueryCursor, Tree};
use streaming_iterator::StreamingIterator;

use crate::language::{FindIntentions, Intention, IntentionSyntax};

const CAPTURES: &[&str] = &[
    "if",
    "if.condition",
    "if.then",
    "if.else",
    "if.elseif",
    "ternary",
    "ternary.condition",
    "ternary.then",
    "ternary.else",
    "binary",
    "binary.left",
    "binary.operator",
    "binary.right",
    "not",
    "not.operand",
    "paren",
    "paren.inner",
    "true",
    "false",
    "effect",
    "return",
    "return.value",
    "assign",
    "assign.target",
    "assign.value",
];

/// The finder for `query` on `language`, writing as `syntax` says: an
/// error if the query doesn't compile or names an unknown capture.
pub fn finder(
    language: Language,
    query: &str,
    syntax: IntentionSyntax,
) -> Result<FindIntentions, String> {
    let query = Query::new(&language, query).map_err(|e| format!("intentions query: {e}"))?;
    for name in query.capture_names() {
        if !CAPTURES.contains(name) && !name.starts_with('_') {
            return Err(format!("intentions query: unknown capture @{name}"));
        }
    }
    let query = Arc::new(query);
    Ok(Arc::new(move |text: &str, at: Range<usize>| {
        let mut parser = oxide_syntax::parser_for(&language);
        let Some(tree) = parser.parse(text, None) else {
            return Vec::new();
        };
        find(&tree, &query, &syntax, text, at)
    }))
}

/// A shape found, by its parts.
#[derive(Clone, Copy)]
enum Shape<'t> {
    If {
        cond: Node<'t>,
        then: Node<'t>,
        else_: Option<Node<'t>>,
        elseif: bool,
    },
    Ternary {
        cond: Node<'t>,
        then: Node<'t>,
        else_: Node<'t>,
    },
    Binary {
        left: Node<'t>,
        op: Node<'t>,
        right: Node<'t>,
    },
    Not {
        operand: Node<'t>,
    },
    Paren {
        inner: Node<'t>,
    },
    Bool(bool),
    Return {
        value: Node<'t>,
    },
    Assign {
        target: Node<'t>,
        value: Node<'t>,
    },
}

/// How tightly an expression the engine writes binds, loosest first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Prec {
    Or,
    And,
    /// A comparison, or another binary expression.
    Binary,
    /// A not, a literal, a name, a call…: never needs parentheses.
    Atom,
}

struct Ctx<'a, 't> {
    text: &'a str,
    syntax: &'a IntentionSyntax,
    shapes: HashMap<usize, Shape<'t>>,
    effects: Vec<Range<usize>>,
}

fn find(
    tree: &Tree,
    query: &Query,
    syntax: &IntentionSyntax,
    text: &str,
    at: Range<usize>,
) -> Vec<Intention> {
    let root = tree.root_node();
    let at = at.start.min(text.len())..at.end.min(text.len()).max(at.start.min(text.len()));
    // Only the top-level item around the caret is looked at.
    // A selection by its last character: tree-sitter widens a range that
    // ends where a node ends to the node's parent.
    let last = if at.is_empty() { at.end } else { at.end - 1 };
    let Some(here) = root.descendant_for_byte_range(at.start, last) else {
        return Vec::new();
    };
    let mut top = here;
    while let Some(p) = top.parent() {
        if p.id() == root.id() {
            break;
        }
        top = p;
    }
    let names = query.capture_names();
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(top.byte_range());
    let mut ctx = Ctx {
        text,
        syntax,
        shapes: HashMap::new(),
        effects: Vec::new(),
    };
    let mut matches = cursor.matches(query, root, text.as_bytes());
    while let Some(m) = matches.next() {
        let mut parts: HashMap<&str, Node> = HashMap::new();
        for c in m.captures() {
            parts.insert(names[c.index as usize], c.node);
        }
        let get = |k: &str| parts.get(k).copied();
        let shape = if let Some(n) = get("if") {
            get("if.condition").zip(get("if.then")).map(|(cond, then)| {
                (
                    n,
                    Shape::If {
                        cond,
                        then,
                        else_: get("if.else"),
                        elseif: get("if.elseif").is_some(),
                    },
                )
            })
        } else if let Some(n) = get("ternary") {
            match (
                get("ternary.condition"),
                get("ternary.then"),
                get("ternary.else"),
            ) {
                (Some(cond), Some(then), Some(else_)) => {
                    Some((n, Shape::Ternary { cond, then, else_ }))
                }
                _ => None,
            }
        } else if let Some(n) = get("binary") {
            match (
                get("binary.left"),
                get("binary.operator"),
                get("binary.right"),
            ) {
                (Some(left), Some(op), Some(right)) => Some((n, Shape::Binary { left, op, right })),
                _ => None,
            }
        } else if let Some(n) = get("not") {
            get("not.operand").map(|operand| (n, Shape::Not { operand }))
        } else if let Some(n) = get("paren") {
            get("paren.inner").map(|inner| (n, Shape::Paren { inner }))
        } else if let Some(n) = get("true") {
            Some((n, Shape::Bool(true)))
        } else if let Some(n) = get("false") {
            Some((n, Shape::Bool(false)))
        } else if let Some(n) = get("return") {
            get("return.value").map(|value| (n, Shape::Return { value }))
        } else if let Some(n) = get("assign") {
            get("assign.target")
                .zip(get("assign.value"))
                .map(|(target, value)| (n, Shape::Assign { target, value }))
        } else {
            if let Some(n) = get("effect") {
                ctx.effects.push(n.byte_range());
            }
            None
        };
        if let Some((n, s)) = shape {
            // An if keeps the fullest match (the one with its else).
            match (ctx.shapes.get(&n.id()), &s) {
                (Some(Shape::If { else_: Some(_), .. }), Shape::If { else_: None, .. })
                | (Some(Shape::If { elseif: true, .. }), Shape::If { elseif: false, .. }) => {}
                _ => {
                    ctx.shapes.insert(n.id(), s);
                }
            }
        }
    }
    let mut out = Vec::new();
    // The shapes around the caret, innermost first.
    let mut node = Some(here);
    let mut seen_if = false;
    let mut seen_ternary = false;
    let mut seen_binary = false;
    while let Some(n) = node {
        match ctx.shapes.get(&n.id()).copied() {
            Some(Shape::If {
                cond,
                then,
                else_,
                elseif,
            }) if !seen_if => {
                // In its head: the keyword and condition, not its blocks.
                if at.start < then.start_byte() {
                    seen_if = true;
                    ctx.if_intentions(n, cond, then, else_, elseif, &mut out);
                }
            }
            Some(Shape::Ternary { cond, then, else_ }) if !seen_ternary => {
                seen_ternary = true;
                ctx.ternary_intentions(n, cond, then, else_, &mut out);
            }
            Some(Shape::Binary { left, op, right }) if !seen_binary => {
                let on_op = at.start >= op.start_byte() && at.end <= op.end_byte();
                let covers = at.start <= n.start_byte() && at.end >= n.end_byte() && !at.is_empty();
                if on_op || covers {
                    seen_binary = true;
                    ctx.binary_intentions(n, left, op, right, &mut out);
                }
            }
            _ => {}
        }
        node = n.parent();
    }
    out
}

impl<'a, 't> Ctx<'a, 't> {
    fn src(&self, n: Node) -> &'a str {
        &self.text[n.byte_range()]
    }

    fn is_op(&self, op: &str, ops: &[&str]) -> bool {
        ops.contains(&op)
    }

    /// The node itself, without parentheses around it.
    fn unparen(&self, mut n: Node<'t>) -> Node<'t> {
        while let Some(Shape::Paren { inner }) = self.shapes.get(&n.id()) {
            n = *inner;
        }
        n
    }

    /// How tightly `n` binds as written.
    fn prec(&self, n: Node) -> Prec {
        match self.shapes.get(&n.id()) {
            Some(Shape::Binary { op, .. }) => {
                let op = self.src(*op);
                if self.is_op(op, self.syntax.or) {
                    Prec::Or
                } else if self.is_op(op, self.syntax.and) {
                    Prec::And
                } else {
                    Prec::Binary
                }
            }
            // A ternary binds looser than anything here.
            Some(Shape::Ternary { .. }) => Prec::Or,
            _ => Prec::Atom,
        }
    }

    fn wrap(&self, (s, p): (String, Prec), at_least: Prec) -> String {
        if p < at_least { format!("({s})") } else { s }
    }

    /// `n` negated, simplified, and how tightly the result binds.
    fn negate(&self, n: Node<'t>) -> (String, Prec) {
        let n = self.unparen(n);
        let sy = self.syntax;
        match self.shapes.get(&n.id()).copied() {
            Some(Shape::Not { operand }) => {
                let inner = self.unparen(operand);
                (self.src(inner).to_string(), self.prec(inner))
            }
            Some(Shape::Bool(b)) => (if b { sy.false_ } else { sy.true_ }.to_string(), Prec::Atom),
            Some(Shape::Binary { left, op, right }) => {
                let o = self.src(op);
                if self.is_op(o, sy.and) {
                    let (l, r) = (self.negate(left), self.negate(right));
                    (format!("{} {} {}", l.0, sy.write_or, r.0), Prec::Or)
                } else if self.is_op(o, sy.or) {
                    let l = self.wrap(self.negate(left), Prec::And);
                    let r = self.wrap(self.negate(right), Prec::And);
                    (format!("{l} {} {r}", sy.write_and), Prec::And)
                } else if let Some(neg) = opposite(sy.negated, o) {
                    (
                        format!("{} {neg} {}", self.src(left), self.src(right)),
                        Prec::Binary,
                    )
                } else {
                    (format!("{}({})", sy.not, self.src(n)), Prec::Atom)
                }
            }
            Some(Shape::Ternary { .. }) => (format!("{}({})", sy.not, self.src(n)), Prec::Atom),
            _ => (format!("{}{}", sy.not, self.src(n)), Prec::Atom),
        }
    }

    /// Whether `n` has no side effects, by its syntax.
    fn pure(&self, n: Node) -> bool {
        let r = n.byte_range();
        !self
            .effects
            .iter()
            .any(|e| e.start >= r.start && e.end <= r.end)
    }

    /// The text of `n`, its lines after the first `less` columns further
    /// left (moved out of a block that's going).
    fn dedent(&self, n: Node, less: usize) -> String {
        let mut out = String::new();
        for (i, line) in self.src(n).split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
                let ws = line.len() - line.trim_start_matches([' ', '\t']).len();
                out.push_str(&line[ws.min(less)..]);
            } else {
                out.push_str(line);
            }
        }
        out
    }

    /// The leading whitespace of `n`'s line.
    fn indent_of(&self, n: Node) -> &'a str {
        let start = self.text[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        let line = &self.text[start..];
        &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
    }

    /// The file's indent unit: its first indented line's indent, else
    /// four spaces.
    fn unit(&self) -> &'a str {
        self.text
            .lines()
            .map(|l| &l[..l.len() - l.trim_start_matches([' ', '\t']).len()])
            .find(|ws| !ws.is_empty())
            .unwrap_or("    ")
    }

    fn if_intentions(
        &self,
        n: Node<'t>,
        cond: Node<'t>,
        then: Node<'t>,
        else_: Option<Node<'t>>,
        elseif: bool,
        out: &mut Vec<Intention>,
    ) {
        if let Some(else_) = else_.filter(|_| !elseif) {
            out.push(Intention {
                id: "invert-if",
                title: "Invert 'if' condition".into(),
                edits: vec![
                    (cond.byte_range(), self.negate(cond).0),
                    (then.byte_range(), self.src(else_).to_string()),
                    (else_.byte_range(), self.src(then).to_string()),
                ],
            });
        }
        // An if holding only another if, neither with an else.
        if else_.is_none() && !elseif {
            let mut c = then.walk();
            let inner: Vec<Node> = then.named_children(&mut c).collect();
            if let [only] = inner.as_slice()
                && let Some(Shape::If {
                    cond: c2,
                    then: t2,
                    else_: None,
                    elseif: false,
                }) = self.shapes.get(&only.id()).copied()
            {
                let sy = self.syntax;
                let a = self.wrap((self.src(cond).into(), self.prec(cond)), Prec::And);
                let b = self.wrap((self.src(c2).into(), self.prec(c2)), Prec::And);
                let less = self.indent_of(*only).len() - self.indent_of(n).len();
                out.push(Intention {
                    id: "merge-ifs",
                    title: "Merge nested 'if's".into(),
                    edits: vec![
                        (cond.byte_range(), format!("{a} {} {b}", sy.write_and)),
                        (then.byte_range(), self.dedent(t2, less)),
                    ],
                });
            }
        }
    }

    fn ternary_intentions(
        &self,
        n: Node<'t>,
        cond: Node<'t>,
        then: Node<'t>,
        else_: Node<'t>,
        out: &mut Vec<Intention>,
    ) {
        let mut edits = vec![
            (cond.byte_range(), self.negate(cond).0),
            (then.byte_range(), self.src(else_).to_string()),
            (else_.byte_range(), self.src(then).to_string()),
        ];
        // Written in source order (Python's `a if c else b` puts the
        // condition between).
        edits.sort_by_key(|e| e.0.start);
        out.push(Intention {
            id: "invert-ternary",
            title: "Invert conditional expression".into(),
            edits,
        });
        // As a return's value or an assignment's: an if/else statement
        // (the statement is its parent, or the assignment's).
        let sy = self.syntax;
        let mut up = n.parent().map(|p| self.outer_paren(p));
        let mut parent = None;
        for _ in 0..2 {
            let Some(p) = up else { break };
            if matches!(
                self.shapes.get(&p.id()),
                Some(Shape::Return { .. } | Shape::Assign { .. })
            ) {
                parent = Some(p);
                break;
            }
            up = p.parent();
        }
        let Some(parent) = parent else {
            return;
        };
        let (stmt, then_s, else_s) = match self.shapes.get(&parent.id()).copied() {
            Some(Shape::Return { value }) if self.unparen(value).id() == n.id() => (
                parent,
                (sy.return_stmt)(self.src(then)),
                (sy.return_stmt)(self.src(else_)),
            ),
            Some(Shape::Assign { target, value }) if self.unparen(value).id() == n.id() => (
                parent,
                (sy.assign_stmt)(self.src(target), self.src(then)),
                (sy.assign_stmt)(self.src(target), self.src(else_)),
            ),
            _ => return,
        };
        let c = self.unparen(cond);
        let written = (sy.if_else)(
            self.src(c),
            &then_s,
            &else_s,
            self.indent_of(stmt),
            self.unit(),
        );
        out.push(Intention {
            id: "ternary-to-if",
            title: "Replace '?:' with 'if else'".into(),
            edits: vec![(stmt.byte_range(), written)],
        });
    }

    /// `p`, or the statement it's in if it's only parentheses around a
    /// value.
    fn outer_paren(&self, mut p: Node<'t>) -> Node<'t> {
        while matches!(self.shapes.get(&p.id()), Some(Shape::Paren { .. }))
            && let Some(up) = p.parent()
        {
            p = up;
        }
        p
    }

    fn binary_intentions(
        &self,
        n: Node<'t>,
        left: Node<'t>,
        op: Node<'t>,
        right: Node<'t>,
        out: &mut Vec<Intention>,
    ) {
        let sy = self.syntax;
        let o = self.src(op);
        let logical = self.is_op(o, sy.and) || self.is_op(o, sy.or);
        if self.pure(left) && self.pure(right) {
            let flipped = if logical {
                Some(o)
            } else {
                opposite(sy.flipped, o)
            };
            if let Some(f) = flipped {
                out.push(Intention {
                    id: "flip-binary",
                    title: format!("Flip '{o}'"),
                    edits: vec![
                        (left.byte_range(), self.src(right).to_string()),
                        (op.byte_range(), f.to_string()),
                        (right.byte_range(), self.src(left).to_string()),
                    ],
                });
            }
        }
        if logical {
            // `a && b` → `!(!a || !b)`; inside `!( … )`, the not goes.
            let negated = self.negate(n);
            let mut target = n;
            let mut up = n.parent();
            while let Some(p) = up {
                match self.shapes.get(&p.id()) {
                    Some(Shape::Paren { .. }) => up = p.parent(),
                    Some(Shape::Not { .. }) => {
                        target = p;
                        break;
                    }
                    _ => break,
                }
            }
            let text = if target.id() == n.id() {
                format!("{}({})", sy.not, negated.0)
            } else {
                // Parentheses only if its parent binds tighter.
                let parent = target
                    .parent()
                    .map_or(Prec::Or, |p| match self.shapes.get(&p.id()) {
                        Some(Shape::Binary { .. }) => self.prec(p),
                        Some(Shape::Not { .. }) => Prec::Atom,
                        _ => Prec::Or,
                    });
                self.wrap(negated, parent)
            };
            out.push(Intention {
                id: "de-morgan",
                title: "Apply De Morgan's law".into(),
                edits: vec![(target.byte_range(), text)],
            });
        }
    }
}

/// `op`'s partner in `pairs` (looked up both ways round).
fn opposite<'s>(pairs: &[(&'s str, &'s str)], op: &str) -> Option<&'s str> {
    pairs.iter().find_map(|&(a, b)| {
        if a == op {
            Some(b)
        } else if b == op {
            Some(a)
        } else {
            None
        }
    })
}

/// `text` with `edits` (byte ranges, in order, not overlapping) applied.
pub fn apply(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let mut out = text.to_string();
    for (r, t) in edits.iter().rev() {
        out.replace_range(r.clone(), t);
    }
    out
}
