//! JSONPath (`jsonPath(obj, "$.a[0].b")`), as Jayway's JsonPath reads it
//! (IntelliJ's HTTP Client is Java): `$`, `.name`, `['name']`,
//! `["a","b"]`, `[n]` (negative from the end), `[a,b]`, `[start:end:step]`,
//! `*`, `..` (deep scan), filters `[?(@.price < 10 && @.ok)]` with
//! `== != < <= > >= =~` (a `/regex/` reduced to its literal prefix test is
//! not offered: `=~` compares `/…/` patterns with `*` and `.` wildcards),
//! and `.length()` and the like as Jayway's functions `length()`,
//! `size()`, `min()`, `max()`, `avg()`, `sum()`, `keys()`.
//!
//! A definite path (names and single indexes only) gives its value, or
//! `undefined` when nothing's there; an indefinite one gives a list.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
enum Seg {
    Name(String),
    Names(Vec<String>),
    Index(i64),
    Indexes(Vec<i64>),
    Slice(Option<i64>, Option<i64>, i64),
    Wild,
    Deep(Box<Seg>),
    Filter(Expr),
    Func(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Or(Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Cmp(Operand, String, Operand),
    Exists(Operand),
}

#[derive(Clone, Debug, PartialEq)]
enum Operand {
    /// `@…` (relative) or `$…` (from the root).
    Path(bool, Vec<Seg>),
    Lit(Value),
}

/// Evaluate `path` on `doc`: `Ok(None)` for a definite path that finds
/// nothing (`undefined`).
pub fn eval(doc: &Value, path: &str) -> Result<Option<Value>, String> {
    let segs = parse(path)?;
    // A function at the end gives its value, as Jayway's do.
    let definite = matches!(segs.last(), Some(Seg::Func(_)))
        || segs
            .iter()
            .all(|s| matches!(s, Seg::Name(_) | Seg::Index(_)));
    let found = select(doc, doc, &segs);
    if definite {
        Ok(found.into_iter().next())
    } else {
        Ok(Some(Value::Array(found)))
    }
}

fn select(root: &Value, doc: &Value, segs: &[Seg]) -> Vec<Value> {
    let mut cur: Vec<Value> = vec![doc.clone()];
    for seg in segs {
        let mut next = Vec::new();
        if let Seg::Func(f) = seg {
            let v = func(f, &cur);
            cur = v.into_iter().collect();
            continue;
        }
        for v in &cur {
            step(root, v, seg, &mut next);
        }
        cur = next;
    }
    cur
}

fn func(name: &str, cur: &[Value]) -> Option<Value> {
    let nums = |v: &Value| -> Vec<f64> {
        match v {
            Value::Array(a) => a.iter().filter_map(Value::as_f64).collect(),
            _ => Vec::new(),
        }
    };
    let v = cur.first()?;
    let num = |f: f64| serde_json::Number::from_f64(f).map(Value::Number);
    match name {
        "length" | "size" => match v {
            Value::Array(a) => Some(Value::from(a.len())),
            Value::Object(o) => Some(Value::from(o.len())),
            Value::String(s) => Some(Value::from(s.chars().count())),
            _ => None,
        },
        "keys" => match v {
            Value::Object(o) => Some(Value::Array(o.keys().cloned().map(Value::String).collect())),
            _ => None,
        },
        "min" => nums(v).into_iter().reduce(f64::min).and_then(num),
        "max" => nums(v).into_iter().reduce(f64::max).and_then(num),
        "sum" => num(nums(v).iter().sum()),
        "avg" => {
            let n = nums(v);
            (!n.is_empty())
                .then(|| n.iter().sum::<f64>() / n.len() as f64)
                .and_then(num)
        }
        _ => None,
    }
}

fn index(len: usize, i: i64) -> Option<usize> {
    let i = if i < 0 { len as i64 + i } else { i };
    (0..len as i64).contains(&i).then_some(i as usize)
}

fn step(root: &Value, v: &Value, seg: &Seg, out: &mut Vec<Value>) {
    match seg {
        Seg::Name(n) => {
            if let Some(x) = v.get(n) {
                out.push(x.clone());
            }
        }
        Seg::Names(ns) => {
            for n in ns {
                if let Some(x) = v.get(n) {
                    out.push(x.clone());
                }
            }
        }
        Seg::Index(i) => {
            if let Value::Array(a) = v
                && let Some(j) = index(a.len(), *i)
            {
                out.push(a[j].clone());
            }
        }
        Seg::Indexes(is) => {
            if let Value::Array(a) = v {
                for i in is {
                    if let Some(j) = index(a.len(), *i) {
                        out.push(a[j].clone());
                    }
                }
            }
        }
        Seg::Slice(start, end, st) => {
            if let Value::Array(a) = v {
                let len = a.len() as i64;
                let norm = |x: i64| if x < 0 { (len + x).max(0) } else { x.min(len) };
                let st = if *st == 0 { 1 } else { *st };
                if st > 0 {
                    let (mut i, e) = (norm(start.unwrap_or(0)), norm(end.unwrap_or(len)));
                    while i < e {
                        out.push(a[i as usize].clone());
                        i += st;
                    }
                } else {
                    let mut i = start.map_or(len - 1, |s| norm(s).min(len - 1));
                    let e = end.map_or(-1, norm);
                    while i > e && i >= 0 {
                        out.push(a[i as usize].clone());
                        i += st;
                    }
                }
            }
        }
        Seg::Wild => match v {
            Value::Array(a) => out.extend(a.iter().cloned()),
            Value::Object(o) => out.extend(o.values().cloned()),
            _ => {}
        },
        Seg::Deep(inner) => {
            step(root, v, inner, out);
            match v {
                Value::Array(a) => a.iter().for_each(|x| step(root, x, seg, out)),
                Value::Object(o) => o.values().for_each(|x| step(root, x, seg, out)),
                _ => {}
            }
        }
        Seg::Filter(e) => {
            let items: Vec<&Value> = match v {
                Value::Array(a) => a.iter().collect(),
                Value::Object(o) => o.values().collect(),
                _ => Vec::new(),
            };
            for x in items {
                if test(root, x, e) {
                    out.push(x.clone());
                }
            }
        }
        Seg::Func(_) => {}
    }
}

fn operand(root: &Value, at: &Value, o: &Operand) -> Option<Value> {
    match o {
        Operand::Lit(v) => Some(v.clone()),
        Operand::Path(from_root, segs) => {
            let base = if *from_root { root } else { at };
            select(root, base, segs).into_iter().next()
        }
    }
}

fn test(root: &Value, at: &Value, e: &Expr) -> bool {
    match e {
        Expr::Or(a, b) => test(root, at, a) || test(root, at, b),
        Expr::And(a, b) => test(root, at, a) && test(root, at, b),
        Expr::Not(a) => !test(root, at, a),
        Expr::Exists(o) => operand(root, at, o).is_some_and(|v| v != Value::Bool(false)),
        Expr::Cmp(a, op, b) => {
            let (Some(x), Some(y)) = (operand(root, at, a), operand(root, at, b)) else {
                return op == "!=";
            };
            compare(&x, op, &y)
        }
    }
}

fn compare(x: &Value, op: &str, y: &Value) -> bool {
    use std::cmp::Ordering;
    let ord = match (x, y) {
        (Value::Number(a), Value::Number(b)) => a.as_f64().partial_cmp(&b.as_f64()),
        (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
        _ => (x == y).then_some(Ordering::Equal),
    };
    match op {
        "==" => x == y || ord == Some(Ordering::Equal),
        "!=" => !(x == y || ord == Some(Ordering::Equal)),
        "<" => ord == Some(Ordering::Less),
        "<=" => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
        ">" => ord == Some(Ordering::Greater),
        ">=" => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
        "=~" => match (x, y) {
            (Value::String(s), Value::String(p)) => glob(p, s),
            _ => false,
        },
        "in" => y.as_array().is_some_and(|a| a.contains(x)),
        "nin" => y.as_array().is_some_and(|a| !a.contains(x)),
        _ => false,
    }
}

/// `=~ /pattern/flags`: a regular expression with `.`, `.*`, `^`, `$`
/// and literal characters (the patterns filters use), `i` for any case.
fn glob(pat: &str, s: &str) -> bool {
    let (p, flags) = match pat.strip_prefix('/').and_then(|r| r.rsplit_once('/')) {
        Some((p, f)) => (p, f),
        None => (pat, ""),
    };
    let fold = flags.contains('i');
    let (p, s) = if fold {
        (p.to_lowercase(), s.to_lowercase())
    } else {
        (p.to_string(), s.to_string())
    };
    let anchored_start = p.starts_with('^');
    let anchored_end = p.ends_with('$') && !p.ends_with("\\$");
    let core = p.trim_start_matches('^');
    let core = if anchored_end {
        &core[..core.len() - 1]
    } else {
        core
    };
    let pc: Vec<char> = core.chars().collect();
    let sc: Vec<char> = s.chars().collect();
    fn m(p: &[char], s: &[char], end: bool) -> bool {
        if p.is_empty() {
            return !end || s.is_empty();
        }
        if p.len() >= 2 && p[1] == '*' {
            let c = p[0];
            let mut i = 0;
            loop {
                if m(&p[2..], &s[i..], end) {
                    return true;
                }
                if i < s.len() && (c == '.' || s[i] == c) {
                    i += 1;
                } else {
                    return false;
                }
            }
        }
        let (c, rest) = if p[0] == '\\' && p.len() > 1 {
            (Some(p[1]), &p[2..])
        } else if p[0] == '.' {
            (None, &p[1..])
        } else {
            (Some(p[0]), &p[1..])
        };
        !s.is_empty() && c.is_none_or(|c| s[0] == c) && m(rest, &s[1..], end)
    }
    if anchored_start {
        m(&pc, &sc, anchored_end)
    } else {
        (0..=sc.len()).any(|i| m(&pc, &sc[i..], anchored_end))
    }
}

// The parser.

struct P<'a> {
    s: &'a [u8],
    i: usize,
    text: &'a str,
}

fn parse(path: &str) -> Result<Vec<Seg>, String> {
    let t = path.trim();
    let mut p = P {
        s: t.as_bytes(),
        i: 0,
        text: t,
    };
    if p.peek() == Some(b'$') {
        p.i += 1;
    }
    let segs = p.segs(false)?;
    if p.i < p.s.len() {
        return Err(format!("Unexpected '{}' in JSONPath {path}", &t[p.i..]));
    }
    Ok(segs)
}

impl P<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ws(&mut self) {
        while self.peek().is_some_and(|c| c == b' ') {
            self.i += 1;
        }
    }

    fn name(&mut self) -> String {
        let start = self.i;
        while self.peek().is_some_and(|c| {
            c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'-' || c >= 0x80
        }) {
            self.i += 1;
        }
        self.text[start..self.i].to_string()
    }

    /// Segments; in a filter, stop at an operator or `)`.
    fn segs(&mut self, in_filter: bool) -> Result<Vec<Seg>, String> {
        let mut out = Vec::new();
        loop {
            match self.peek() {
                Some(b'.') if self.s.get(self.i + 1) == Some(&b'.') => {
                    self.i += 2;
                    let inner = if self.peek() == Some(b'[') {
                        self.bracket()?
                    } else if self.peek() == Some(b'*') {
                        self.i += 1;
                        Seg::Wild
                    } else {
                        Seg::Name(self.name())
                    };
                    out.push(Seg::Deep(Box::new(inner)));
                }
                Some(b'.') => {
                    self.i += 1;
                    if self.peek() == Some(b'*') {
                        self.i += 1;
                        out.push(Seg::Wild);
                    } else if self.peek() == Some(b'[') {
                        out.push(self.bracket()?);
                    } else {
                        let n = self.name();
                        if n.is_empty() {
                            return Err("A name is missing after '.'".into());
                        }
                        if self.peek() == Some(b'(') && self.s.get(self.i + 1) == Some(&b')') {
                            self.i += 2;
                            out.push(Seg::Func(n));
                        } else {
                            out.push(Seg::Name(n));
                        }
                    }
                }
                Some(b'[') => out.push(self.bracket()?),
                Some(c) if !in_filter && c.is_ascii_alphabetic() && out.is_empty() => {
                    // `a.b` without `$.`.
                    out.push(Seg::Name(self.name()));
                }
                _ => return Ok(out),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let q = self.peek().ok_or("A quote is missing")?;
        self.i += 1;
        let mut s = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            if c == q {
                return Ok(s);
            }
            if c == b'\\' {
                if let Some(n) = self.peek() {
                    self.i += 1;
                    s.push(n as char);
                }
                continue;
            }
            // Multi-byte characters: copy their bytes through the text.
            let start = self.i - 1;
            let mut end = self.i;
            while end < self.s.len() && !self.text.is_char_boundary(end) {
                end += 1;
            }
            s.push_str(&self.text[start..end]);
            self.i = end;
        }
        Err("A string isn't closed".into())
    }

    fn int(&mut self) -> Option<i64> {
        self.ws();
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        self.text[start..self.i].parse().ok()
    }

    fn bracket(&mut self) -> Result<Seg, String> {
        self.i += 1; // [
        self.ws();
        let seg = match self.peek() {
            Some(b'*') => {
                self.i += 1;
                Seg::Wild
            }
            Some(b'\'' | b'"') => {
                let mut names = vec![self.string()?];
                self.ws();
                while self.peek() == Some(b',') {
                    self.i += 1;
                    self.ws();
                    names.push(self.string()?);
                    self.ws();
                }
                if names.len() == 1 {
                    Seg::Name(names.remove(0))
                } else {
                    Seg::Names(names)
                }
            }
            Some(b'?') => {
                self.i += 1;
                self.ws();
                let paren = self.peek() == Some(b'(');
                if paren {
                    self.i += 1;
                }
                let e = self.or()?;
                self.ws();
                if paren {
                    if self.peek() != Some(b')') {
                        return Err("A filter's ')' is missing".into());
                    }
                    self.i += 1;
                }
                Seg::Filter(e)
            }
            _ => {
                let a = self.int();
                self.ws();
                if self.peek() == Some(b':') {
                    self.i += 1;
                    let b = self.int();
                    self.ws();
                    let st = if self.peek() == Some(b':') {
                        self.i += 1;
                        self.int().unwrap_or(1)
                    } else {
                        1
                    };
                    Seg::Slice(a, b, st)
                } else {
                    let mut is = vec![a.ok_or("An index is missing")?];
                    while self.peek() == Some(b',') {
                        self.i += 1;
                        is.push(self.int().ok_or("An index is missing")?);
                        self.ws();
                    }
                    if is.len() == 1 {
                        Seg::Index(is[0])
                    } else {
                        Seg::Indexes(is)
                    }
                }
            }
        };
        self.ws();
        if self.peek() != Some(b']') {
            return Err("A ']' is missing".into());
        }
        self.i += 1;
        Ok(seg)
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut e = self.and()?;
        loop {
            self.ws();
            if self.s[self.i..].starts_with(b"||") {
                self.i += 2;
                e = Expr::Or(Box::new(e), Box::new(self.and()?));
            } else {
                return Ok(e);
            }
        }
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        loop {
            self.ws();
            if self.s[self.i..].starts_with(b"&&") {
                self.i += 2;
                e = Expr::And(Box::new(e), Box::new(self.unary()?));
            } else {
                return Ok(e);
            }
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        self.ws();
        if self.peek() == Some(b'!') && self.s.get(self.i + 1) != Some(&b'=') {
            self.i += 1;
            return Ok(Expr::Not(Box::new(self.unary()?)));
        }
        if self.peek() == Some(b'(') {
            self.i += 1;
            let e = self.or()?;
            self.ws();
            if self.peek() != Some(b')') {
                return Err("A ')' is missing".into());
            }
            self.i += 1;
            return Ok(e);
        }
        let a = self.operand()?;
        self.ws();
        for op in ["==", "!=", "<=", ">=", "=~", "<", ">", " in ", " nin "] {
            let o = op.trim();
            let rest = &self.s[self.i..];
            if rest.starts_with(o.as_bytes())
                && (op.trim() == op || rest.get(o.len()) == Some(&b' '))
            {
                self.i += o.len();
                let b = self.operand()?;
                return Ok(Expr::Cmp(a, o.to_string(), b));
            }
        }
        Ok(Expr::Exists(a))
    }

    fn operand(&mut self) -> Result<Operand, String> {
        self.ws();
        match self.peek() {
            Some(b'@') | Some(b'$') => {
                let root = self.peek() == Some(b'$');
                self.i += 1;
                Ok(Operand::Path(root, self.segs(true)?))
            }
            Some(b'\'' | b'"') => Ok(Operand::Lit(Value::String(self.string()?))),
            Some(b'/') => {
                let start = self.i;
                self.i += 1;
                while self.peek().is_some_and(|c| c != b'/') {
                    self.i += 1;
                }
                self.i += 1;
                while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    self.i += 1;
                }
                Ok(Operand::Lit(Value::String(
                    self.text[start..self.i.min(self.s.len())].to_string(),
                )))
            }
            Some(b'[') => {
                // A list literal: `[1, 'a']`.
                let start = self.i;
                let mut depth = 0;
                while let Some(c) = self.peek() {
                    self.i += 1;
                    if c == b'[' {
                        depth += 1;
                    } else if c == b']' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                let lit = self.text[start..self.i].replace('\'', "\"");
                serde_json::from_str(&lit)
                    .map(Operand::Lit)
                    .map_err(|e| format!("A list isn't one: {e}"))
            }
            _ => {
                let start = self.i;
                while self.peek().is_some_and(|c| {
                    c.is_ascii_alphanumeric() || c == b'.' || c == b'-' || c == b'+'
                }) {
                    self.i += 1;
                }
                let w = &self.text[start..self.i];
                serde_json::from_str::<Value>(w)
                    .map(Operand::Lit)
                    .map_err(|_| format!("Unexpected '{w}' in a filter"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn jayway_examples() {
        let doc = json!({"store": {"book": [
            {"category": "reference", "author": "Nigel Rees", "title": "Sayings of the Century", "price": 8.95},
            {"category": "fiction", "author": "Evelyn Waugh", "title": "Sword of Honour", "price": 12.99},
            {"category": "fiction", "author": "J. R. R. Tolkien", "title": "The Lord of the Rings", "isbn": "0-395-19395-8", "price": 22.99}
        ], "bicycle": {"color": "red", "price": 19.95}}, "expensive": 10});
        let e = |p: &str| eval(&doc, p).unwrap();
        assert_eq!(
            e("$.store.book[0].title"),
            Some(json!("Sayings of the Century"))
        );
        assert_eq!(e("$['store']['bicycle'].color"), Some(json!("red")));
        assert_eq!(
            e("$.store.book[-1].author"),
            Some(json!("J. R. R. Tolkien"))
        );
        assert_eq!(e("$.nothing"), None);
        assert_eq!(
            e("$.store.book[*].author")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(e("$..author").unwrap().as_array().unwrap().len(), 3);
        assert_eq!(e("$.store..price").unwrap().as_array().unwrap().len(), 4);
        assert_eq!(
            e("$..book[?(@.isbn)].title"),
            Some(json!(["The Lord of the Rings"]))
        );
        assert_eq!(e("$..book[?(@.price < 10)].price"), Some(json!([8.95])));
        assert_eq!(
            e("$..book[?(@.price <= $['expensive'])].title"),
            Some(json!(["Sayings of the Century"]))
        );
        assert_eq!(
            e("$..book[?(@.author =~ /.*REES/i)].price"),
            Some(json!([8.95]))
        );
        assert_eq!(e("$..book[0,1].price"), Some(json!([8.95, 12.99])));
        assert_eq!(e("$..book[:2].price"), Some(json!([8.95, 12.99])));
        assert_eq!(e("$..book[1:].price"), Some(json!([12.99, 22.99])));
        assert_eq!(e("$..book.length()"), Some(json!(3)));
        assert_eq!(
            e("$.store.book[?(@.category == 'fiction' && @.price > 20)].title"),
            Some(json!(["The Lord of the Rings"]))
        );
        assert!(eval(&doc, "$.store[").is_err());
    }
}
