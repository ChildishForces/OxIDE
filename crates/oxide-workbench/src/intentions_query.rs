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

/// The engine's intentions (S23, Settings ▸ Editor ▸ Intentions) that a
/// language's query `query` makes possible: the `if` ones with `@if`, the
/// conditional expression's with `@ternary`, the operator's with
/// `@binary`.
pub fn catalogue(query: &str) -> Vec<crate::language::IntentionInfo> {
    let info = |id: &str, title: &str, description: &str| crate::language::IntentionInfo {
        id: id.into(),
        title: title.into(),
        description: description.into(),
        ..Default::default()
    };
    let has = |c: &str| query.contains(&format!("@{c}"));
    let mut out = Vec::new();
    if has("if") {
        out.push(info(
            "invert-if",
            "Invert 'if' condition",
            "With the caret in an 'if' that has an 'else' block: negates the condition and swaps the two blocks, so the code does the same thing.",
        ));
        out.push(info(
            "merge-ifs",
            "Merge nested 'if's",
            "An 'if' whose block holds only another 'if', neither with an 'else', becomes one 'if' with both conditions joined by 'and'.",
        ));
        if has("ternary") {
            out.push(info(
                "if-to-ternary",
                "Replace 'if else' with '?:'",
                "An 'if' whose branches each assign the same target, or each return, becomes one assignment or return of a conditional expression.",
            ));
        }
    }
    if has("ternary") {
        out.push(info(
            "invert-ternary",
            "Invert conditional expression",
            "Negates a conditional expression's condition and swaps its two branches.",
        ));
        out.push(info(
            "ternary-to-if",
            "Replace '?:' with 'if else'",
            "A conditional expression that's returned or assigned becomes an 'if' statement returning or assigning each branch.",
        ));
    }
    if has("binary") {
        out.push(info(
            "flip-binary",
            "Flip binary operator",
            "With the caret on a comparison or logical operator: swaps its operands, turning the operator round ('<' becomes '>'), when neither operand has a side effect.",
        ));
        out.push(info(
            "de-morgan",
            "Apply De Morgan's law",
            "With the caret on '&&' or '||': rewrites the expression by De Morgan's law, '!a || !b' for '!(a && b)', simplifying negations as it goes.",
        ));
    }
    out
}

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
    "unwrap",
    "unwrap.body",
];

/// The finder for `query` on `language`, writing as `syntax` says: an
/// error if the query doesn't compile or names an unknown capture.
pub fn finder(
    language: Language,
    query: &str,
    syntax: IntentionSyntax,
) -> Result<FindIntentions, String> {
    let query = lazy(language.clone(), query);
    Ok(Arc::new(move |text: &str, at: Range<usize>| {
        let Some(query) = query.get() else {
            return Vec::new();
        };
        let mut parser = oxide_syntax::parser_for(&language);
        let Some(tree) = parser.parse(text, None) else {
            return Vec::new();
        };
        find(&tree, query, &syntax, text, at)
    }))
}

/// A query compiled on first use, on the worker that uses it (a big
/// grammar's takes a long while: Swift's 0.5 s, which startup can't,
/// D-512); a failure is said once and gives `None`.
struct Lazy {
    language: Language,
    source: String,
    cell: std::sync::OnceLock<Option<Query>>,
}

impl Lazy {
    fn get(&self) -> Option<&Query> {
        self.cell
            .get_or_init(|| {
                compile(&self.language, &self.source)
                    .map_err(|e| eprintln!("{e}"))
                    .ok()
            })
            .as_ref()
    }
}

fn lazy(language: Language, source: &str) -> Arc<Lazy> {
    Arc::new(Lazy {
        language,
        source: source.to_string(),
        cell: std::sync::OnceLock::new(),
    })
}

/// `source` compiled on `language`, its captures checked.
pub fn compile(language: &Language, source: &str) -> Result<Query, String> {
    let query = Query::new(language, source).map_err(|e| format!("intentions query: {e}"))?;
    for name in query.capture_names() {
        if !CAPTURES.contains(name) && !name.starts_with('_') {
            return Err(format!("intentions query: unknown capture @{name}"));
        }
    }
    Ok(query)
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

    /// Whether binary `n`'s tree contradicts precedence: an operand that
    /// binds looser than its operator without parentheses, or a parent
    /// binding tighter (a grammar's mistake: tree-sitter-swift reads
    /// `a < b && c` as `a < (b && c)`). Such a node isn't rewritten.
    fn bogus(&self, n: Node<'t>) -> bool {
        let Some(Shape::Binary { left, right, .. }) = self.shapes.get(&n.id()).copied() else {
            return false;
        };
        let p = self.prec(n);
        if self.prec(left) < p || self.prec(right) < p {
            return true;
        }
        n.parent().is_some_and(|q| {
            matches!(self.shapes.get(&q.id()), Some(Shape::Binary { .. })) && self.prec(q) > p
        })
    }

    /// `n` negated, simplified, and how tightly the result binds.
    fn negate(&self, n: Node<'t>) -> (String, Prec) {
        let n = self.unparen(n);
        let sy = self.syntax;
        if self.bogus(n) {
            return (format!("{}({})", sy.not, self.src(n)), Prec::Atom);
        }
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

    fn unit(&self) -> &'a str {
        unit(self.text)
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
                caret: None,
            });
        }
        // `if (c) { return a; } else { return b; }`, or an assignment to
        // the same target in both: one statement with a ternary (D-509).
        if let (Some(else_), Some(ternary)) = (else_.filter(|_| !elseif), self.syntax.ternary)
            && let (Some(a), Some(b)) = (self.only_statement(then), self.only_statement(else_))
        {
            let c = self.src(self.unparen(cond));
            let sy = self.syntax;
            let written = match (self.shapes.get(&a.id()), self.shapes.get(&b.id())) {
                (Some(Shape::Return { value: x }), Some(Shape::Return { value: y })) => {
                    let t = fill(
                        ternary,
                        &[('c', c), ('a', self.src(*x)), ('b', self.src(*y))],
                    );
                    Some(fill(sy.return_stmt, &[('x', &t)]))
                }
                (
                    Some(Shape::Assign {
                        target: t1,
                        value: x,
                    }),
                    Some(Shape::Assign {
                        target: t2,
                        value: y,
                    }),
                ) if self.src(*t1) == self.src(*t2) => {
                    let t = fill(
                        ternary,
                        &[('c', c), ('a', self.src(*x)), ('b', self.src(*y))],
                    );
                    Some(fill(sy.assign_stmt, &[('v', self.src(*t1)), ('x', &t)]))
                }
                _ => None,
            };
            if let Some(w) = written {
                out.push(Intention {
                    id: "if-to-ternary",
                    title: "Replace 'if else' with '?:'".into(),
                    edits: vec![(n.byte_range(), w)],
                    caret: None,
                });
            }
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
                    caret: None,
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
            caret: None,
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
                fill(sy.return_stmt, &[('x', self.src(then))]),
                fill(sy.return_stmt, &[('x', self.src(else_))]),
            ),
            Some(Shape::Assign { target, value }) if self.unparen(value).id() == n.id() => (
                parent,
                fill(
                    sy.assign_stmt,
                    &[('v', self.src(target)), ('x', self.src(then))],
                ),
                fill(
                    sy.assign_stmt,
                    &[('v', self.src(target)), ('x', self.src(else_))],
                ),
            ),
            _ => return,
        };
        let c = self.unparen(cond);
        let written = fill(
            sy.if_else,
            &[
                ('c', self.src(c)),
                ('t', &then_s),
                ('e', &else_s),
                ('i', self.indent_of(stmt)),
                ('u', self.unit()),
            ],
        );
        out.push(Intention {
            id: "ternary-to-if",
            title: "Replace '?:' with 'if else'".into(),
            edits: vec![(stmt.byte_range(), written)],
            caret: None,
        });
    }

    /// The one statement a branch holds: itself if it's a statement shape,
    /// else a block's only named child.
    fn only_statement(&self, n: Node<'t>) -> Option<Node<'t>> {
        if matches!(
            self.shapes.get(&n.id()),
            Some(Shape::Return { .. } | Shape::Assign { .. })
        ) {
            return Some(n);
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        match kids.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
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
        if self.bogus(n) {
            return;
        }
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
                    caret: None,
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
                caret: None,
            });
        }
    }
}

/// A file's indent unit: its first indented line's indent, else four
/// spaces.
fn unit(text: &str) -> &str {
    text.lines()
        .map(|l| &l[..l.len() - l.trim_start_matches([' ', '\t']).len()])
        .find(|ws| !ws.is_empty())
        .unwrap_or("    ")
}

/// The leading whitespace of a line.
fn leading(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Surround With (D-507): the selection's whole lines (the caret's line
/// without one) in each of `templates`, indented one level inside.
pub fn surround(
    text: &str,
    sel: Range<usize>,
    templates: &[crate::language::SurroundTemplate],
) -> Vec<Intention> {
    let start = text[..sel.start.min(text.len())]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    // A selection ending at a line's start doesn't take that line.
    let mut end_at = sel.end.min(text.len());
    if end_at > sel.start && text[..end_at].ends_with('\n') {
        end_at -= 1;
    }
    let end = text[end_at..].find('\n').map_or(text.len(), |i| end_at + i);
    let lines: Vec<&str> = text[start..end].split('\n').collect();
    let indent = leading(lines[0]);
    let unit = unit(text);
    templates
        .iter()
        .map(|t| {
            let mut out = String::new();
            out.push_str(indent);
            let caret_in_head = t.head.find("$0");
            out.push_str(&t.head.replace("$0", ""));
            for l in &lines {
                out.push('\n');
                if !l.trim().is_empty() {
                    out.push_str(unit);
                    out.push_str(l);
                }
            }
            let mut caret = caret_in_head.map(|i| start + indent.len() + i);
            if !t.tail.is_empty() {
                for tl in t.tail.split('\n') {
                    out.push('\n');
                    out.push_str(indent);
                    if let Some(i) = tl.find("$0") {
                        caret = Some(start + out.len() + i);
                    }
                    out.push_str(&tl.replace("$0", ""));
                }
            }
            Intention {
                id: "surround",
                title: t.title.to_string(),
                edits: vec![(start..end, out)],
                caret: caret.or(Some(start)),
            }
        })
        .collect()
}

/// Unwrap/Remove's finder for `query` on `language` (D-507): for each
/// `@unwrap` statement around the caret, innermost first, the statement
/// replaced by its `@unwrap.body`'s contents, one level less indented.
/// `(#set! title "else")` names what's unwrapped (default: the
/// statement's first word).
pub fn unwrapper(language: Language, query: &str) -> Result<FindIntentions, String> {
    let query = lazy(language.clone(), query);
    Ok(Arc::new(move |text: &str, at: Range<usize>| {
        let Some(query) = query.get() else {
            return Vec::new();
        };
        let mut parser = oxide_syntax::parser_for(&language);
        let Some(tree) = parser.parse(text, None) else {
            return Vec::new();
        };
        unwraps(&tree, query, text, at)
    }))
}

fn unwraps(tree: &Tree, query: &Query, text: &str, at: Range<usize>) -> Vec<Intention> {
    let names = query.capture_names();
    let mut cursor = QueryCursor::new();
    let at = at.start.min(text.len());
    cursor.set_byte_range(at..at + 1);
    let mut found: Vec<(Node, Node, String, usize)> = Vec::new();
    let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
    while let Some(m) = matches.next() {
        let mut stmt = None;
        let mut body = None;
        for c in m.captures() {
            match names[c.index as usize] {
                "unwrap" => stmt = Some(c.node),
                "unwrap.body" => body = Some(c.node),
                _ => {}
            }
        }
        let (Some(stmt), Some(body)) = (stmt, body) else {
            continue;
        };
        if !(stmt.start_byte() <= at && at <= stmt.end_byte()) {
            continue;
        }
        let word = query
            .property_settings(m.pattern_index)
            .iter()
            .find(|p| &*p.key == "title")
            .and_then(|p| p.value.as_deref().map(str::to_string))
            .unwrap_or_else(|| {
                text[stmt.byte_range()]
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap_or("")
                    .to_string()
            });
        if found
            .iter()
            .any(|f| f.0.id() == stmt.id() && f.1.id() == body.id())
        {
            continue;
        }
        found.push((stmt, body, word, m.pattern_index));
    }
    // One per statement: the branch the caret is in, else (on its keyword
    // or condition) the first pattern's.
    let inside = |b: &Node| b.start_byte() <= at && at <= b.end_byte();
    let mut kept: Vec<(Node, Node, String, usize)> = Vec::new();
    for f in &found {
        let rivals: Vec<&(Node, Node, String, usize)> =
            found.iter().filter(|g| g.0.id() == f.0.id()).collect();
        let best = rivals
            .iter()
            .find(|g| inside(&g.1))
            .or_else(|| rivals.iter().min_by_key(|g| g.3))
            .unwrap();
        if best.1.id() == f.1.id() && !kept.iter().any(|k| k.0.id() == f.0.id()) {
            kept.push(f.clone());
        }
    }
    let mut found = kept;
    // Innermost first.
    found.sort_by_key(|(s, ..)| std::cmp::Reverse(s.start_byte()));
    let line_indent = |b: usize| {
        let s = text[..b].rfind('\n').map_or(0, |i| i + 1);
        leading(&text[s..]).len()
    };
    found
        .into_iter()
        .flat_map(|(stmt, body, word, _)| {
            let mut c = body.walk();
            let kids: Vec<Node> = body.named_children(&mut c).collect();
            let content = match (kids.first(), kids.last()) {
                (Some(a), Some(b)) => {
                    let less =
                        line_indent(a.start_byte()).saturating_sub(line_indent(stmt.start_byte()));
                    let mut out = String::new();
                    for (i, l) in text[a.start_byte()..b.end_byte()].split('\n').enumerate() {
                        if i > 0 {
                            out.push('\n');
                            out.push_str(&l[leading(l).len().min(less)..]);
                        } else {
                            out.push_str(l);
                        }
                    }
                    // Without whitespace a list's node may end with.
                    out.truncate(out.trim_end().len());
                    out
                }
                _ => String::new(),
            };
            let unwrap = Intention {
                id: "unwrap",
                title: format!("Unwrap '{word}...'"),
                edits: vec![(stmt.byte_range(), content)],
                caret: Some(stmt.start_byte()),
            };
            // IntelliJ's "Remove": the statement gone, body and all (not
            // an else branch, which is its if's). Alone on its lines,
            // they go too.
            let remove = (word != "else").then(|| {
                let line_start = text[..stmt.start_byte()].rfind('\n').map_or(0, |i| i + 1);
                let alone_before = text[line_start..stmt.start_byte()].trim().is_empty();
                let rest = &text[stmt.end_byte()..];
                let eol = rest
                    .find('\n')
                    .map_or(text.len(), |i| stmt.end_byte() + i + 1);
                let alone_after = text[stmt.end_byte()..eol].trim().is_empty();
                let range = if alone_before && alone_after {
                    line_start..eol
                } else {
                    stmt.byte_range()
                };
                Intention {
                    id: "remove",
                    title: format!("Remove '{word}...'"),
                    caret: Some(range.start),
                    edits: vec![(range, String::new())],
                }
            });
            std::iter::once(unwrap).chain(remove)
        })
        .collect()
}

/// `template` with its `$`-placeholders filled (`$$` is a `$`).
pub fn fill(template: &str, values: &[(char, &str)]) -> String {
    let mut out = String::new();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('$') => {
                chars.next();
                out.push('$');
            }
            Some(k) if values.iter().any(|v| v.0 == k) => {
                chars.next();
                out.push_str(values.iter().find(|v| v.0 == k).unwrap().1);
            }
            _ => out.push('$'),
        }
    }
    out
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
