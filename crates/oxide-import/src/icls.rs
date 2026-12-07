//! IntelliJ colour schemes (S21): Import Scheme and Export Scheme on
//! Settings ▸ Editor ▸ Color Scheme. An `.icls` file is XML: a scheme's
//! name and parent, its `<colors>` (`CARET_COLOR` = `bbbbbb`) and its
//! `<attributes>` (`DEFAULT_KEYWORD`'s foreground, background, effect and
//! font type). Reading one gives an OxIDE theme (TOML) that extends the
//! built-in theme nearest its parent and sets what the file sets that
//! OxIDE has; writing one gives the scheme's editor colours and syntax.
//!
//! The keys are IntelliJ's (`IntelliJ Community`'s `CodeInsightColors`,
//! `DefaultLanguageHighlighterColors`, `EditorColors`), with a few of
//! its language-specific attributes that OxIDE's captures have names for.

use oxide_render::Color;

/// IntelliJ's colour keys and OxIDE's theme keys.
const COLORS: &[(&str, &str)] = &[
    ("CARET_COLOR", "editor.caret"),
    ("CARET_ROW_COLOR", "editor.current_line"),
    ("LINE_NUMBERS_COLOR", "editor.line_number"),
    (
        "LINE_NUMBER_ON_CARET_ROW_COLOR",
        "editor.line_number_current",
    ),
    ("SELECTION_BACKGROUND", "editor.selection"),
    ("GUTTER_BACKGROUND", "editor.gutter"),
    ("RIGHT_MARGIN_COLOR", "editor.right_margin"),
    ("WHITESPACES", "editor.whitespace"),
    ("METHOD_SEPARATORS_COLOR", "editor.method_separator"),
    ("ADDED_LINES_COLOR", "editor.change_added"),
    ("MODIFIED_LINES_COLOR", "editor.change_modified"),
    ("DELETED_LINES_COLOR", "editor.change_deleted"),
    (
        "WHITESPACES_MODIFIED_LINES_COLOR",
        "editor.change_whitespace",
    ),
    ("INDENT_GUIDE", "ui.indent_guide"),
];

/// Attributes whose background (or effect) is a colour key.
const BACKGROUNDS: &[(&str, &str)] = &[
    ("SEARCH_RESULT_ATTRIBUTES", "editor.find_match"),
    ("IDENTIFIER_UNDER_CARET_ATTRIBUTES", "editor.usage"),
    (
        "WRITE_IDENTIFIER_UNDER_CARET_ATTRIBUTES",
        "editor.usage_write",
    ),
    ("EXECUTIONPOINT_ATTRIBUTES", "editor.execution_line"),
];
const EFFECTS: &[(&str, &str)] = &[
    ("ERRORS_ATTRIBUTES", "editor.error"),
    ("WARNING_ATTRIBUTES", "editor.warning"),
    ("TYPO", "editor.typo"),
];

/// Attributes and OxIDE's capture names.
const SYNTAX: &[(&str, &str)] = &[
    ("DEFAULT_KEYWORD", "keyword"),
    ("DEFAULT_STRING", "string"),
    ("DEFAULT_NUMBER", "number"),
    ("DEFAULT_LINE_COMMENT", "comment"),
    ("DEFAULT_DOC_COMMENT", "comment.documentation"),
    ("DEFAULT_FUNCTION_DECLARATION", "function"),
    ("DEFAULT_INSTANCE_METHOD", "function.method"),
    ("DEFAULT_CLASS_NAME", "type"),
    ("DEFAULT_INTERFACE_NAME", "type.interface"),
    ("DEFAULT_CONSTANT", "constant"),
    ("DEFAULT_STATIC_FIELD", "constant.static"),
    ("DEFAULT_INSTANCE_FIELD", "property"),
    ("DEFAULT_METADATA", "attribute"),
    ("DEFAULT_LABEL", "label"),
    ("DEFAULT_PARAMETER", "variable.parameter"),
    ("DEFAULT_LOCAL_VARIABLE", "variable"),
    ("DEFAULT_VALID_STRING_ESCAPE", "escape"),
    ("DEFAULT_OPERATION_SIGN", "operator"),
    ("DEFAULT_TAG", "tag"),
    ("DEFAULT_PREDEFINED_SYMBOL", "variable.builtin"),
    // Language-specific ones OxIDE's captures name.
    ("RUST_MACRO", "function.macro"),
    ("RUST_LIFETIME", "lifetime"),
    ("RUST_TYPE_PARAMETER", "type.parameter"),
    ("MARKDOWN_HEADER_LEVEL_1", "markup.heading"),
    ("MARKDOWN_LINK_TEXT", "markup.link.text"),
    ("MARKDOWN_CODE_SPAN", "markup.raw"),
];

/// `RRGGBB` (IntelliJ's, no `#`; shorter values are left-padded).
fn parse(v: &str) -> Option<Color> {
    let v = v.trim().trim_start_matches('#');
    if v.is_empty() || v.len() > 8 {
        return None;
    }
    let n = u32::from_str_radix(v, 16).ok()?;
    Some(if v.len() > 6 {
        Color::hex(n >> 8).with_alpha((n & 0xff) as f32 / 255.0)
    } else {
        Color::hex(n)
    })
}

fn hex(c: Color) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// An `.icls` file's scheme as an OxIDE theme's TOML: its name (or
/// `fallback`), extending the built-in nearest its parent.
pub fn to_theme(icls: &str, fallback: &str) -> Result<String, String> {
    let doc = roxmltree::Document::parse(icls).map_err(|e| format!("not a color scheme: {e}"))?;
    let scheme = doc.root_element();
    if scheme.tag_name().name() != "scheme" {
        return Err("not a color scheme: no <scheme>".into());
    }
    let name = scheme
        .attribute("name")
        .filter(|n| !n.trim().is_empty())
        .unwrap_or(fallback)
        .trim()
        .to_string();
    let parent = scheme.attribute("parent_scheme").unwrap_or("Default");
    let child = |tag: &str| scheme.children().find(|n| n.has_tag_name(tag));
    let mut colors: Vec<(&str, Color)> = Vec::new();
    if let Some(c) = child("colors") {
        for o in c.children().filter(|n| n.has_tag_name("option")) {
            let (Some(k), Some(v)) = (o.attribute("name"), o.attribute("value")) else {
                continue;
            };
            if let (Some((_, key)), Some(col)) = (COLORS.iter().find(|(i, _)| *i == k), parse(v)) {
                colors.push((key, col));
            }
        }
    }
    let mut syntax: Vec<(&str, String)> = Vec::new();
    let mut editor_text = None;
    let mut editor_bg = None;
    if let Some(a) = child("attributes") {
        for o in a.children().filter(|n| n.has_tag_name("option")) {
            let Some(k) = o.attribute("name") else {
                continue;
            };
            let Some(value) = o.children().find(|n| n.has_tag_name("value")) else {
                continue;
            };
            let field = |f: &str| {
                value
                    .children()
                    .find(|n| n.has_tag_name("option") && n.attribute("name") == Some(f))
                    .and_then(|n| n.attribute("value"))
            };
            let fg = field("FOREGROUND").and_then(parse);
            let bg = field("BACKGROUND").and_then(parse);
            let effect = field("EFFECT_COLOR").and_then(parse);
            let font = field("FONT_TYPE")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if k == "TEXT" {
                editor_text = fg;
                editor_bg = bg;
                continue;
            }
            if let (Some((_, key)), Some(c)) = (BACKGROUNDS.iter().find(|(i, _)| *i == k), bg) {
                colors.push((key, c));
            }
            if let (Some((_, key)), Some(c)) =
                (EFFECTS.iter().find(|(i, _)| *i == k), effect.or(fg))
            {
                colors.push((key, c));
            }
            if let Some((_, cap)) = SYNTAX.iter().find(|(i, _)| *i == k) {
                let mut parts = Vec::new();
                if let Some(c) = fg {
                    parts.push(format!("color = \"#{}\"", hex(c)));
                }
                if font & 1 != 0 {
                    parts.push("bold = true".into());
                }
                if font & 2 != 0 {
                    parts.push("italic = true".into());
                }
                if !parts.is_empty() {
                    syntax.push((cap, format!("{{ {} }}", parts.join(", "))));
                }
            }
        }
    }
    if let Some(c) = editor_text {
        // Code's colour where no token colours it, and the editor's text
        // (D-1079).
        colors.push(("editor.text", c));
        colors.push(("editor.code", c));
    }
    // Dark or light: the parent's, else the editor's background.
    let dark = match parent {
        "Darcula" | "High contrast" | "Dark" => true,
        "Default" | "IntelliJ Light" | "Light" | "Classic Light" => false,
        _ => editor_bg.is_none_or(|c| (c.r + c.g + c.b) / 3.0 < 0.5),
    };
    let base = match parent {
        "Darcula" => "Darcula",
        "High contrast" => "High Contrast",
        "Default" | "IntelliJ Light" | "Classic Light" => "IntelliJ Light",
        _ if dark => "Dark",
        _ => "Light",
    };
    let mut out = format!(
        "# Imported from an IntelliJ color scheme ({parent}).\nname = {:?}\nextends = {base:?}\ndark = {dark}\n",
        name
    );
    // Colours by table.
    let mut tables: Vec<(&str, Vec<String>)> = Vec::new();
    let mut put = |key: &str, line: String| {
        let (t, k) = key.split_once('.').unwrap_or(("ui", key));
        let line = format!("{k} = {line}");
        match tables.iter_mut().find(|(n, _)| *n == t) {
            Some((_, v)) => {
                v.retain(|l| !l.starts_with(&format!("{k} =")));
                v.push(line)
            }
            None => tables.push((
                match t {
                    "editor" => "editor",
                    "ui" => "ui",
                    _ => "editor",
                },
                vec![line],
            )),
        }
    };
    for (key, c) in &colors {
        put(key, format!("\"#{}\"", hex(*c)));
    }
    for (t, lines) in &tables {
        out.push_str(&format!("\n[{t}]\n{}\n", lines.join("\n")));
    }
    if !syntax.is_empty() {
        out.push_str("\n[syntax]\n");
        for (cap, style) in &syntax {
            out.push_str(&format!("{cap:?} = {style}\n"));
        }
    }
    Ok(out)
}

/// A theme as an `.icls` file, for IntelliJ to import.
pub fn from_theme(t: &oxide_ui::theme::Theme) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
    };
    let mut out = format!(
        "<scheme name=\"{}\" version=\"142\" parent_scheme=\"{}\">\n  <colors>\n",
        esc(&t.name),
        if t.dark { "Darcula" } else { "Default" }
    );
    for (k, key) in COLORS {
        if let Some(c) = t.color(key) {
            out.push_str(&format!(
                "    <option name=\"{k}\" value=\"{}\" />\n",
                hex(c)
            ));
        }
    }
    out.push_str("  </colors>\n  <attributes>\n");
    let opt = |name: &str, fields: Vec<(&str, String)>| {
        let mut s = format!("    <option name=\"{name}\">\n      <value>\n");
        for (f, v) in fields {
            s.push_str(&format!("        <option name=\"{f}\" value=\"{v}\" />\n"));
        }
        s.push_str("      </value>\n    </option>\n");
        s
    };
    if let (Some(fg), Some(bg)) = (t.color("editor.code"), t.color("ui.background")) {
        out.push_str(&opt(
            "TEXT",
            vec![("FOREGROUND", hex(fg)), ("BACKGROUND", hex(bg))],
        ));
    }
    for (k, key) in BACKGROUNDS {
        if let Some(c) = t.color(key) {
            out.push_str(&opt(k, vec![("BACKGROUND", hex(c))]));
        }
    }
    for (k, key) in EFFECTS {
        if let Some(c) = t.color(key) {
            out.push_str(&opt(
                k,
                vec![("EFFECT_COLOR", hex(c)), ("EFFECT_TYPE", "2".into())],
            ));
        }
    }
    for (k, cap) in SYNTAX {
        let Some(Some(s)) = t.syntax(cap) else {
            continue;
        };
        let mut fields = Vec::new();
        if let Some(c) = s.color {
            fields.push(("FOREGROUND", hex(c)));
        }
        let font = u8::from(s.bold) | (u8::from(s.italic) << 1);
        if font != 0 {
            fields.push(("FONT_TYPE", font.to_string()));
        }
        if !fields.is_empty() {
            out.push_str(&opt(k, fields));
        }
    }
    out.push_str("  </attributes>\n</scheme>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEME: &str = r#"<scheme name="Monokai &amp; Me" version="142" parent_scheme="Darcula">
  <colors>
    <option name="CARET_COLOR" value="f8f8f0" />
    <option name="SELECTION_BACKGROUND" value="49483e" />
    <option name="UNKNOWN_KEY" value="123456" />
  </colors>
  <attributes>
    <option name="TEXT">
      <value>
        <option name="FOREGROUND" value="f8f8f2" />
        <option name="BACKGROUND" value="272822" />
      </value>
    </option>
    <option name="DEFAULT_KEYWORD">
      <value>
        <option name="FOREGROUND" value="f92672" />
        <option name="FONT_TYPE" value="1" />
      </value>
    </option>
    <option name="ERRORS_ATTRIBUTES">
      <value>
        <option name="EFFECT_COLOR" value="ff0000" />
        <option name="EFFECT_TYPE" value="2" />
      </value>
    </option>
  </attributes>
</scheme>"#;

    #[test]
    fn a_scheme_becomes_a_theme_and_back() {
        let toml = to_theme(SCHEME, "x").unwrap();
        let (t, warnings) =
            oxide_ui::theme::Theme::parse(&toml, "x", oxide_ui::theme::builtin).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}\n{toml}");
        assert_eq!(t.name, "Monokai & Me");
        assert!(t.dark);
        assert_eq!(t.color("editor.caret"), Some(Color::hex(0xf8f8f0)));
        assert_eq!(t.color("editor.text"), Some(Color::hex(0xf8f8f2)));
        assert_eq!(t.color("editor.code"), Some(Color::hex(0xf8f8f2)));
        assert_eq!(t.color("editor.error"), Some(Color::hex(0xff0000)));
        let kw = t.syntax("keyword").unwrap().unwrap();
        assert_eq!(kw.color, Some(Color::hex(0xf92672)));
        assert!(kw.bold && !kw.italic);
        // Not Darcula's own: the rest extends it.
        assert_eq!(
            t.color("ui.panel"),
            oxide_ui::theme::builtin("Darcula")
                .unwrap()
                .color("ui.panel")
        );
        // And back: IntelliJ reads what we write.
        let icls = from_theme(&t);
        let again = to_theme(&icls, "y").unwrap();
        let (t2, _) = oxide_ui::theme::Theme::parse(&again, "y", oxide_ui::theme::builtin).unwrap();
        assert_eq!(t2.name, "Monokai & Me");
        assert_eq!(t2.color("editor.caret"), t.color("editor.caret"));
        assert_eq!(t2.syntax("keyword"), t.syntax("keyword"));
        assert!(to_theme("<nope/>", "x").is_err());
    }
}
