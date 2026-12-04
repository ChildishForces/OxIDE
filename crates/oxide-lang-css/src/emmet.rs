//! Emmet's stylesheet abbreviations (S23, IntelliJ's Emmet), expanded with
//! Tab at the start of a declaration: a property's abbreviation, then
//! its value: numbers with units (`m10` → `margin: 10px;`, `w50p` →
//! `width: 50%;`, `p10-20` → `padding: 10px 20px;`, `e`/`r`/`x` for
//! em/rem/ex), a keyword after `:` or joined (`d:f`, `df` → `display:
//! flex;`), a colour (`c#3` → `color: #333;`), `!` for `!important`. A
//! property without a value leaves a tab stop for it.

/// Properties by abbreviation.
const PROPS: &[(&str, &str)] = &[
    ("ac", "align-content"),
    ("ai", "align-items"),
    ("as", "align-self"),
    ("b", "bottom"),
    ("bd", "border"),
    ("bdb", "border-bottom"),
    ("bdc", "border-color"),
    ("bdl", "border-left"),
    ("bdr", "border-right"),
    ("bdrs", "border-radius"),
    ("bdt", "border-top"),
    ("bdw", "border-width"),
    ("bg", "background"),
    ("bgc", "background-color"),
    ("bgi", "background-image"),
    ("bgp", "background-position"),
    ("bgr", "background-repeat"),
    ("bgsz", "background-size"),
    ("br", "border-radius"),
    ("bxsh", "box-shadow"),
    ("bxz", "box-sizing"),
    ("c", "color"),
    ("cl", "clear"),
    ("cnt", "content"),
    ("cur", "cursor"),
    ("d", "display"),
    ("ff", "font-family"),
    ("fl", "float"),
    ("fs", "font-style"),
    ("fw", "font-weight"),
    ("fx", "flex"),
    ("fxb", "flex-basis"),
    ("fxd", "flex-direction"),
    ("fxg", "flex-grow"),
    ("fxs", "flex-shrink"),
    ("fxw", "flex-wrap"),
    ("fz", "font-size"),
    ("g", "gap"),
    ("gtc", "grid-template-columns"),
    ("gtr", "grid-template-rows"),
    ("h", "height"),
    ("jc", "justify-content"),
    ("l", "left"),
    ("lh", "line-height"),
    ("ls", "letter-spacing"),
    ("lis", "list-style"),
    ("m", "margin"),
    ("mah", "max-height"),
    ("maw", "max-width"),
    ("mb", "margin-bottom"),
    ("mih", "min-height"),
    ("miw", "min-width"),
    ("ml", "margin-left"),
    ("mr", "margin-right"),
    ("mt", "margin-top"),
    ("o", "outline"),
    ("op", "opacity"),
    ("ord", "order"),
    ("ov", "overflow"),
    ("ovx", "overflow-x"),
    ("ovy", "overflow-y"),
    ("p", "padding"),
    ("pb", "padding-bottom"),
    ("pl", "padding-left"),
    ("pos", "position"),
    ("pr", "padding-right"),
    ("pt", "padding-top"),
    ("r", "right"),
    ("t", "top"),
    ("ta", "text-align"),
    ("td", "text-decoration"),
    ("ti", "text-indent"),
    ("trf", "transform"),
    ("trs", "transition"),
    ("tt", "text-transform"),
    ("v", "visibility"),
    ("va", "vertical-align"),
    ("w", "width"),
    ("ws", "white-space"),
    ("z", "z-index"),
];

/// Keyword values by property and abbreviation.
const KEYWORDS: &[(&str, &[(&str, &str)])] = &[
    (
        "display",
        &[
            ("b", "block"),
            ("i", "inline"),
            ("ib", "inline-block"),
            ("f", "flex"),
            ("if", "inline-flex"),
            ("g", "grid"),
            ("n", "none"),
            ("t", "table"),
            ("c", "contents"),
        ],
    ),
    (
        "position",
        &[
            ("a", "absolute"),
            ("r", "relative"),
            ("f", "fixed"),
            ("s", "static"),
            ("st", "sticky"),
        ],
    ),
    (
        "text-align",
        &[
            ("c", "center"),
            ("l", "left"),
            ("r", "right"),
            ("j", "justify"),
        ],
    ),
    (
        "font-weight",
        &[
            ("b", "bold"),
            ("n", "normal"),
            ("l", "lighter"),
            ("br", "bolder"),
        ],
    ),
    (
        "font-style",
        &[("i", "italic"), ("n", "normal"), ("o", "oblique")],
    ),
    (
        "justify-content",
        &[
            ("c", "center"),
            ("sb", "space-between"),
            ("sa", "space-around"),
            ("se", "space-evenly"),
            ("fs", "flex-start"),
            ("fe", "flex-end"),
        ],
    ),
    (
        "align-items",
        &[
            ("c", "center"),
            ("fs", "flex-start"),
            ("fe", "flex-end"),
            ("s", "stretch"),
            ("b", "baseline"),
        ],
    ),
    (
        "align-self",
        &[
            ("c", "center"),
            ("fs", "flex-start"),
            ("fe", "flex-end"),
            ("s", "stretch"),
        ],
    ),
    (
        "flex-direction",
        &[
            ("r", "row"),
            ("c", "column"),
            ("rr", "row-reverse"),
            ("cr", "column-reverse"),
        ],
    ),
    ("flex-wrap", &[("w", "wrap"), ("nw", "nowrap")]),
    (
        "overflow",
        &[
            ("h", "hidden"),
            ("a", "auto"),
            ("s", "scroll"),
            ("v", "visible"),
        ],
    ),
    (
        "cursor",
        &[
            ("p", "pointer"),
            ("d", "default"),
            ("t", "text"),
            ("m", "move"),
        ],
    ),
    (
        "text-decoration",
        &[("n", "none"), ("u", "underline"), ("l", "line-through")],
    ),
    (
        "text-transform",
        &[
            ("u", "uppercase"),
            ("l", "lowercase"),
            ("c", "capitalize"),
            ("n", "none"),
        ],
    ),
    ("box-sizing", &[("bb", "border-box"), ("cb", "content-box")]),
    ("visibility", &[("h", "hidden"), ("v", "visible")]),
    (
        "white-space",
        &[("nw", "nowrap"), ("p", "pre"), ("n", "normal")],
    ),
    ("float", &[("l", "left"), ("r", "right"), ("n", "none")]),
    (
        "clear",
        &[("b", "both"), ("l", "left"), ("r", "right"), ("n", "none")],
    ),
];

/// Properties whose numbers have no unit.
const UNITLESS: &[&str] = &[
    "line-height",
    "opacity",
    "z-index",
    "font-weight",
    "order",
    "flex",
    "flex-grow",
    "flex-shrink",
];

fn unit(u: &str) -> Option<&'static str> {
    Some(match u {
        "" => "px",
        "p" => "%",
        "e" => "em",
        "r" => "rem",
        "x" => "ex",
        "px" => "px",
        "vw" => "vw",
        "vh" => "vh",
        "fr" => "fr",
        _ => return None,
    })
}

/// A number with its unit: `10`, `-5`, `1.5e`, `50p`.
fn number(s: &str, unitless: bool) -> Option<String> {
    let digits = s
        .char_indices()
        .take_while(|(i, c)| c.is_ascii_digit() || *c == '.' || (*i == 0 && *c == '-'))
        .last()
        .map(|(i, c)| i + c.len_utf8())?;
    let (n, u) = s.split_at(digits);
    if n == "-" || n.is_empty() {
        return None;
    }
    if n.trim_start_matches('-') == "0" && u.is_empty() {
        return Some("0".into());
    }
    if unitless && u.is_empty() {
        return Some(n.to_string());
    }
    Some(format!("{n}{}", unit(u)?))
}

/// A colour: `#3` → `#333`, `#fc` → `#fcfcfc`, `#abc`, `#a1b2c3`.
fn colour(s: &str) -> Option<String> {
    let hex = s.strip_prefix('#')?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(match hex.len() {
        1 => format!("#{}", hex.repeat(3)),
        2 => format!("#{}", hex.repeat(3)),
        3 | 4 | 6 | 8 => format!("#{hex}"),
        _ => return None,
    })
}

/// `rest` as `prop`'s value, if it is one.
fn value(prop: &str, rest: &str) -> Option<String> {
    let rest = rest.strip_prefix(':').unwrap_or(rest);
    if rest.is_empty() {
        return Some(String::new());
    }
    if let Some(c) = colour(rest) {
        return Some(c);
    }
    // The property's own keywords first (`pos:a` is `absolute`).
    if let Some((_, kw)) = KEYWORDS.iter().find(|(p, _)| *p == prop)
        && let Some((_, v)) = kw.iter().find(|(k, _)| *k == rest)
    {
        return Some((*v).to_string());
    }
    if rest == "a" {
        return Some("auto".into());
    }
    // Numbers joined by `-` (a leading `-` is a sign): `10-20`, `-5--10`.
    let unitless = UNITLESS.contains(&prop);
    let mut parts = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = rest.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        let sign = ch == '-' && (cur.is_empty() || chars.get(i.wrapping_sub(1)) == Some(&'-'));
        if ch == '-' && !sign {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    parts.push(cur);
    let values: Option<Vec<String>> = parts
        .iter()
        .map(|p| {
            if p == "a" {
                Some("auto".to_string())
            } else {
                number(p, unitless)
            }
        })
        .collect();
    values.map(|v| v.join(" "))
}

/// `abbr` expanded to a declaration (an LSP snippet), if it's one.
pub fn expand(abbr: &str) -> Option<String> {
    let (abbr, important) = match abbr.strip_suffix('!') {
        Some(a) => (a, " !important"),
        None => (abbr, ""),
    };
    if abbr.is_empty() || !abbr.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }
    // The longest property abbreviation the rest is a value for.
    let mut best: Option<(usize, String, String)> = None;
    for (key, prop) in PROPS {
        if let Some(rest) = abbr.strip_prefix(key)
            && let Some(v) = value(prop, rest)
            && best.as_ref().is_none_or(|(n, ..)| key.len() > *n)
        {
            best = Some((key.len(), (*prop).to_string(), v));
        }
    }
    let (_, prop, v) = best?;
    Some(if v.is_empty() {
        format!("{prop}: $1{important};$0")
    } else {
        format!("{prop}: {v}{important};$0")
    })
}

/// Emmet for stylesheets: the platform's abbreviation hook.
pub fn contribution(
    extensions: Vec<&'static str>,
) -> oxide_workbench::language::AbbreviationContribution {
    oxide_workbench::language::AbbreviationContribution {
        extensions,
        expand: |line, _unit| before_caret(line),
        wrap: None,
    }
}

/// The abbreviation before the caret: the line's text before it, when
/// that's all an abbreviation (a declaration's start), and the snippet.
pub fn before_caret(line: &str) -> Option<(usize, String)> {
    let start = line.len() - line.trim_start().len();
    let abbr = &line[start..];
    if abbr.contains(char::is_whitespace) {
        return None;
    }
    Some((start, expand(abbr)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarations_expand() {
        let x = |a: &str| expand(a).unwrap();
        assert_eq!(x("m10"), "margin: 10px;$0");
        assert_eq!(x("p10-20"), "padding: 10px 20px;$0");
        assert_eq!(x("w50p"), "width: 50%;$0");
        assert_eq!(x("fz1.5r"), "font-size: 1.5rem;$0");
        assert_eq!(x("mt-5"), "margin-top: -5px;$0");
        assert_eq!(x("m0-a"), "margin: 0 auto;$0");
        assert_eq!(x("df"), "display: flex;$0");
        assert_eq!(x("d:ib"), "display: inline-block;$0");
        assert_eq!(x("pos:a"), "position: absolute;$0");
        assert_eq!(x("jc:sb"), "justify-content: space-between;$0");
        assert_eq!(x("c#3"), "color: #333;$0");
        assert_eq!(x("bgc#fc0"), "background-color: #fc0;$0");
        assert_eq!(x("lh1.5"), "line-height: 1.5;$0");
        assert_eq!(x("z10"), "z-index: 10;$0");
        assert_eq!(x("w!"), "width: $1 !important;$0");
        assert_eq!(x("ta:c"), "text-align: center;$0");
        assert_eq!(x("bdrs4"), "border-radius: 4px;$0");
        // Not declarations: a selector, a word.
        assert_eq!(expand("div"), None);
        assert_eq!(expand("hello"), None);
        assert_eq!(before_caret("  df").unwrap().0, 2);
        assert_eq!(before_caret("a df"), None);
    }
}
