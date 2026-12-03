//! Search Everywhere's calculator (S23, IntelliJ's): a query that's an
//! arithmetic expression shows its value. Numbers (`1_000`, `0x1f`,
//! `1.5e3`), `+ - * / %`, `^` or `**` for powers, brackets, `pi` and `e`,
//! and `sqrt abs sin cos tan asin acos atan ln log log2 exp floor ceil
//! round min max`.

/// The value of `text`, if it's an expression worth showing: one with an
/// operator or a function (a bare number isn't a calculation).
pub fn evaluate(text: &str) -> Option<f64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let tokens = lex(t)?;
    let calculates = tokens
        .iter()
        .any(|k| matches!(k, Tok::Op(_) | Tok::Ident(_)) || matches!(k, Tok::Open));
    if !calculates || tokens.len() < 2 {
        return None;
    }
    let mut p = Parser { tokens, at: 0 };
    let v = p.sum()?;
    (p.at == p.tokens.len() && v.is_finite()).then_some(v)
}

/// How a value is shown: whole numbers without a point, others to 12
/// significant digits, trailing zeros dropped.
pub fn show(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let s = format!("{v:.12}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    Open,
    Close,
    Comma,
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            if c == '0' && matches!(chars.get(i + 1), Some('x' | 'X')) {
                i += 2;
                while i < chars.len() && (chars[i].is_ascii_hexdigit() || chars[i] == '_') {
                    i += 1;
                }
                let digits: String = chars[start + 2..i].iter().filter(|c| **c != '_').collect();
                out.push(Tok::Num(i64::from_str_radix(&digits, 16).ok()? as f64));
                continue;
            }
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            if i < chars.len() && matches!(chars[i], 'e' | 'E') {
                let mut j = i + 1;
                if j < chars.len() && matches!(chars[j], '+' | '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    i = j;
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = chars[start..i].iter().filter(|c| **c != '_').collect();
            out.push(Tok::Num(text.parse().ok()?));
        } else if c.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphanumeric() {
                i += 1;
            }
            out.push(Tok::Ident(
                chars[start..i].iter().collect::<String>().to_lowercase(),
            ));
        } else if c == '*' && chars.get(i + 1) == Some(&'*') {
            out.push(Tok::Op('^'));
            i += 2;
        } else if "+-*/%^×÷".contains(c) {
            out.push(Tok::Op(match c {
                '×' => '*',
                '÷' => '/',
                c => c,
            }));
            i += 1;
        } else if c == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if c == ')' {
            out.push(Tok::Close);
            i += 1;
        } else if c == ',' {
            out.push(Tok::Comma);
            i += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

struct Parser {
    tokens: Vec<Tok>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.tokens.get(self.at).cloned();
        self.at += 1;
        t
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(Tok::Op(c @ ('+' | '-'))) = self.peek().cloned() {
            self.at += 1;
            let r = self.product()?;
            v = if c == '+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        while let Some(Tok::Op(c @ ('*' | '/' | '%'))) = self.peek().cloned() {
            self.at += 1;
            let r = self.unary()?;
            v = match c {
                '*' => v * r,
                '/' => v / r,
                _ => v % r,
            };
        }
        Some(v)
    }

    fn unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.at += 1;
                Some(-self.unary()?)
            }
            Some(Tok::Op('+')) => {
                self.at += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    /// Powers bind tighter than a leading minus and go right to left.
    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if let Some(Tok::Op('^')) = self.peek() {
            self.at += 1;
            let exp = self.unary()?;
            return Some(base.powf(exp));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::Open => {
                let v = self.sum()?;
                (self.next()? == Tok::Close).then_some(v)
            }
            Tok::Ident(name) => match name.as_str() {
                "pi" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                f => {
                    if self.next()? != Tok::Open {
                        return None;
                    }
                    let mut args = vec![self.sum()?];
                    while self.peek() == Some(&Tok::Comma) {
                        self.at += 1;
                        args.push(self.sum()?);
                    }
                    if self.next()? != Tok::Close {
                        return None;
                    }
                    let a = args[0];
                    Some(match (f, args.len()) {
                        ("sqrt", 1) => a.sqrt(),
                        ("abs", 1) => a.abs(),
                        ("sin", 1) => a.sin(),
                        ("cos", 1) => a.cos(),
                        ("tan", 1) => a.tan(),
                        ("asin", 1) => a.asin(),
                        ("acos", 1) => a.acos(),
                        ("atan", 1) => a.atan(),
                        ("ln", 1) => a.ln(),
                        ("log", 1) => a.log10(),
                        ("log2", 1) => a.log2(),
                        ("exp", 1) => a.exp(),
                        ("floor", 1) => a.floor(),
                        ("ceil", 1) => a.ceil(),
                        ("round", 1) => a.round(),
                        ("min", _) => args.iter().copied().fold(f64::INFINITY, f64::min),
                        ("max", _) => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        _ => return None,
                    })
                }
            },
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_arithmetic() {
        assert_eq!(evaluate("2 + 3 * 4"), Some(14.0));
        assert_eq!(evaluate("(2 + 3) * 4"), Some(20.0));
        assert_eq!(evaluate("2^10"), Some(1024.0));
        assert_eq!(evaluate("2 ** 3 ** 2"), Some(512.0), "right to left");
        assert_eq!(evaluate("-2^2"), Some(-4.0));
        assert_eq!(evaluate("17 % 5"), Some(2.0));
        assert_eq!(evaluate("0x1f + 1_000"), Some(1031.0));
        assert_eq!(evaluate("1.5e3 / 2"), Some(750.0));
        assert_eq!(evaluate("sqrt(16) + max(1, 7, 3)"), Some(11.0));
        assert!((evaluate("sin(pi / 2)").unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(show(evaluate("10 / 4").unwrap()), "2.5");
        assert_eq!(show(evaluate("1 / 3").unwrap()), "0.333333333333");
        assert_eq!(show(1024.0), "1024");
        // Not calculations: names, a bare number, nonsense.
        assert_eq!(evaluate("todo"), None);
        assert_eq!(evaluate("42"), None);
        assert_eq!(evaluate("main.rs"), None);
        assert_eq!(evaluate("2 +"), None);
        assert_eq!(evaluate("1 / 0"), None, "not finite");
    }
}
