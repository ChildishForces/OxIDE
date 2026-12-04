//! Images in a document (S25, IntelliJ's Markdown plugin's):
//!
//! - **Files dropped in** (from the Project view or another app): a
//!   picture as `![name](path)`, anything else as `[name](path)`, its path
//!   relative to the document. A picture from outside the project is
//!   copied beside the document first.
//! - **The image gutter icon** on each image's line (`![…](…)` or
//!   `<img>`): Configure Image, the Image dialog filled in from it, its
//!   answer replacing it.

use std::ops::Range;
use std::path::Path;

use oxide_workbench::language::{
    DropInsert, DropRequest, GutterLink, GutterLinkIcon, GutterTarget, free_name, relative_link,
};

use crate::links::{LinkKind, encode, parse};

const PICTURES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "ico", "avif",
];

fn is_picture(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PICTURES.contains(&e.to_ascii_lowercase().as_str()))
}

/// A file dropped into a document.
pub fn drop_link(r: &DropRequest) -> Option<DropInsert> {
    if r.file.is_dir() {
        return None;
    }
    let picture = is_picture(r.file);
    // A picture from elsewhere: brought in beside the document.
    let copy_to = (picture && !r.file.starts_with(r.root))
        .then(|| free_name(r.doc.parent().unwrap_or(r.root), r.file));
    let target = copy_to.as_deref().unwrap_or(r.file);
    let path = encode(&relative_link(r.doc, target));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = if picture {
        let stem = target
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("![{stem}]({path})")
    } else {
        format!("[{name}]({path})")
    };
    Some(DropInsert { text, copy_to })
}

/// An image as the Image dialog shows it: where it is and its fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub range: Range<usize>,
    pub path: String,
    pub width: String,
    pub height: String,
    pub title: String,
    pub alt: String,
    pub html: bool,
}

/// Every image in `text`: Markdown's (inline) and `<img>` tags.
pub fn images(text: &str) -> Vec<Image> {
    let mut out: Vec<Image> = parse(text)
        .links
        .into_iter()
        .filter(|l| l.kind == LinkKind::Image && !l.dest_range.is_empty())
        .map(|l| {
            let src = &text[l.range.clone()];
            // `![alt](dest "title")`.
            let alt = src
                .strip_prefix("![")
                .and_then(|s| s.split_once("](").map(|(a, _)| a.to_string()))
                .unwrap_or_default();
            let after = &text[l.dest_range.end..l.range.end];
            let title = after
                .trim()
                .trim_end_matches(')')
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .to_string();
            Image {
                range: l.range.clone(),
                path: crate::links::decode(&l.dest),
                title,
                alt,
                ..Default::default()
            }
        })
        .collect();
    let mut from = 0;
    while let Some(i) = text[from..].find("<img") {
        let start = from + i;
        let Some(len) = text[start..].find('>') else {
            break;
        };
        let end = start + len + 1;
        let tag = &text[start..end];
        let attr = |name: &str| attribute(tag, name).unwrap_or_default();
        out.push(Image {
            range: start..end,
            path: attr("src"),
            width: attr("width"),
            height: attr("height"),
            title: attr("title"),
            alt: attr("alt"),
            html: true,
        });
        from = end;
    }
    out.sort_by_key(|i| i.range.start);
    out
}

/// An HTML attribute's value (`name="v"` or `name='v'`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let v = rest[1..].trim_start();
        let q = v.chars().next()?;
        if q == '"' || q == '\'' {
            let end = v[1..].find(q)?;
            return Some(v[1..1 + end].replace("&quot;", "\""));
        }
        let end = v.find(|c: char| c.is_whitespace() || c == '>' || c == '/');
        return Some(v[..end.unwrap_or(v.len())].to_string());
    }
    None
}

/// The image the caret (or selection) is in.
pub fn image_at(text: &str, at: Range<usize>) -> Option<Image> {
    images(text)
        .into_iter()
        .find(|i| i.range.start <= at.start && at.end <= i.range.end && at.start < i.range.end)
}

/// The image gutter icons.
pub fn gutter(_path: &Path, text: &str, _root: &Path) -> Vec<GutterLink> {
    images(text)
        .into_iter()
        .map(|i| GutterLink {
            line: text[..i.range.start].matches('\n').count(),
            icon: GutterLinkIcon::Image,
            tip: if i.path.is_empty() {
                "Configure Image…".into()
            } else {
                format!("Configure Image… ({})", i.path)
            },
            target: GutterTarget::Command {
                action: "markdown.insertImage",
                at: i.range.start,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_and_images() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-md-drop-{stamp}"));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("docs/shot.png"), b"x").unwrap();
        let doc = dir.join("docs/guide.md");
        fn req<'a>(doc: &'a Path, dir: &'a Path, file: &'a Path) -> DropRequest<'a> {
            DropRequest {
                doc,
                root: dir,
                file,
                text: "",
                at: 0,
            }
        }
        let inside = dir.join("img/my shot.png");
        let d = drop_link(&req(&doc, &dir, &inside)).unwrap();
        assert_eq!(d.text, "![my shot](../img/my%20shot.png)");
        assert_eq!(d.copy_to, None);
        let notes = dir.join("notes.txt");
        assert_eq!(
            drop_link(&req(&doc, &dir, &notes)).unwrap().text,
            "[notes.txt](../notes.txt)"
        );
        // From outside the project: copied beside the document, a free name.
        let outside = std::env::temp_dir().join("elsewhere/shot.png");
        let d = drop_link(&req(&doc, &dir, &outside)).unwrap();
        assert_eq!(d.copy_to, Some(dir.join("docs/shot-1.png")));
        assert_eq!(d.text, "![shot-1](shot-1.png)");

        let t = "# A\n\n![Logo](img/a%20b.png \"The logo\")\n\n<img src=\"x.png\" width=\"40\" alt='X'>\n";
        let all = images(t);
        assert_eq!(all.len(), 2);
        assert_eq!(
            (
                all[0].alt.as_str(),
                all[0].path.as_str(),
                all[0].title.as_str()
            ),
            ("Logo", "img/a b.png", "The logo")
        );
        assert_eq!(
            (
                all[1].path.as_str(),
                all[1].width.as_str(),
                all[1].alt.as_str(),
                all[1].html
            ),
            ("x.png", "40", "X", true)
        );
        let g = gutter(&doc, t, &dir);
        assert_eq!(g.iter().map(|l| l.line).collect::<Vec<_>>(), [2, 4]);
        let at = t.find("Logo").unwrap();
        assert_eq!(image_at(t, at..at).unwrap().range, all[0].range);
        assert_eq!(image_at(t, 0..0), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
