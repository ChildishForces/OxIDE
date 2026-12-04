//! Reformat Code for XML (S25): each element on a line of its own,
//! indented by its depth; an element holding only text kept on one line;
//! mixed content, CDATA and `xml:space="preserve"` left as written;
//! attributes a space apart; at most one blank line kept between
//! siblings. A document that isn't well-formed is left alone.

use crate::dom::{self, Doc, Kind};

/// `text` reformatted, indenting by `indent`; `None` if it isn't
/// well-formed (nothing to do safely).
pub fn format(text: &str, indent: &str) -> Option<String> {
    let doc = dom::parse(text);
    if !doc.errors.is_empty() {
        return None;
    }
    let mut out = String::new();
    // Before the root: the declaration, DOCTYPE, comments, as written.
    let mut last_end = 0;
    for &t in &doc.top {
        let n = &doc.nodes[t];
        if let Some(dt) = &doc.doctype
            && dt.range.start >= last_end
            && dt.range.end <= n.start.start
        {
            push_line(&mut out, &text[dt.range.clone()], "");
        }
        match n.kind {
            Kind::Text => {}
            Kind::Element => write_element(&doc, text, t, 0, indent, &mut out),
            _ => push_line(&mut out, text[n.range()].trim(), ""),
        }
        last_end = n.range().end;
    }
    if doc.top.is_empty()
        && let Some(dt) = &doc.doctype
    {
        push_line(&mut out, &text[dt.range.clone()], "");
    }
    if text.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

fn push_line(out: &mut String, s: &str, pad: &str) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(pad);
    out.push_str(s);
}

/// A start tag with its attributes a space apart.
fn start_tag(doc: &Doc, text: &str, n: usize, close: &str) -> String {
    let node = &doc.nodes[n];
    let mut s = format!("<{}", node.name);
    for a in &node.attrs {
        // `name = "v"` → `name="v"`, its quote kept.
        let q = text[a.value_range.end..].chars().next().unwrap_or('"');
        let q = if q == '\'' { '\'' } else { '"' };
        s.push_str(&format!(" {}={q}{}{q}", a.name, a.value));
    }
    s.push_str(close);
    s
}

fn write_element(doc: &Doc, text: &str, n: usize, depth: usize, indent: &str, out: &mut String) {
    let node = &doc.nodes[n];
    let pad = indent.repeat(depth);
    if node.self_closing || node.end.is_none() {
        push_line(out, &start_tag(doc, text, n, "/>"), &pad);
        return;
    }
    let inner = node.inner();
    let kids = &node.children;
    let preserve = node
        .attr("xml:space")
        .is_some_and(|a| a.value == "preserve");
    let has_text = kids.iter().any(|c| {
        doc.nodes[*c].kind == Kind::Text && !text[doc.nodes[*c].start.clone()].trim().is_empty()
    });
    let has_elements = kids.iter().any(|c| doc.nodes[*c].kind != Kind::Text);
    let end = format!("</{}>", node.name);
    if preserve
        || (has_text && has_elements)
        || kids.iter().any(|c| doc.nodes[*c].kind == Kind::CData)
    {
        // As written inside.
        push_line(out, &start_tag(doc, text, n, ">"), &pad);
        out.push_str(&text[inner]);
        out.push_str(&end);
        return;
    }
    if !has_elements {
        let t = text[inner].trim();
        push_line(
            out,
            &format!("{}{t}{end}", start_tag(doc, text, n, ">")),
            &pad,
        );
        return;
    }
    push_line(out, &start_tag(doc, text, n, ">"), &pad);
    let mut prev_end: Option<usize> = None;
    for &c in kids {
        let cn = &doc.nodes[c];
        if cn.kind == Kind::Text {
            continue;
        }
        // One blank line kept where there were blank lines.
        if let Some(p) = prev_end
            && text[p..cn.range().start].matches('\n').count() > 1
        {
            if !out.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        match cn.kind {
            Kind::Element => write_element(doc, text, c, depth + 1, indent, out),
            _ => push_line(out, text[cn.range()].trim(), &indent.repeat(depth + 1)),
        }
        prev_end = Some(cn.range().end);
    }
    push_line(out, &end, &pad);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reformatted() {
        let t = "<?xml version=\"1.0\"?>\n<a   x = 'y'  z=\"1\"><b>text</b>\n\n\n<c><d/></c><!-- note -->\n<p>mixed <i>text</i></p></a>\n";
        assert_eq!(
            format(t, "  ").unwrap(),
            "<?xml version=\"1.0\"?>\n<a x='y' z=\"1\">\n  <b>text</b>\n\n  <c>\n    <d/>\n  </c>\n  <!-- note -->\n  <p>mixed <i>text</i></p>\n</a>\n"
        );
        assert_eq!(format("<a><b></a>", "  "), None);
        let pre = "<a><pre xml:space=\"preserve\">  x\n   y</pre></a>";
        assert!(format(pre, "  ").unwrap().contains("  x\n   y</pre>"));
    }
}
