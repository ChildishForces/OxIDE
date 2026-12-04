//! Export (S25, IntelliJ's Markdown Export): File ▸ Export ▸ HTML…, PDF…
//! (and Word, with Pandoc: `tooling::pandoc`). HTML is pulldown-cmark's,
//! with diagrams and math drawn in as SVG, images linked or embedded, in a
//! page styled as a GitHub README; PDF is laid out by OxIDE (`pdf`).

use std::path::{Path, PathBuf};

use oxide_ui::kit::Action;
use oxide_workbench::language::{
    CommandCx, CommandEdit, CommandMenu, CommandRun, EditorCommand, FilesAnswer, FormField, NewFile,
};
use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};

pub const HTML: Action = Action::new("markdown.exportHtml");
pub const PDF: Action = Action::new("markdown.exportPdf");

pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH
}

/// The page's style: a README's.
const STYLE: &str = "body{font-family:-apple-system,BlinkMacSystemFont,\"Segoe UI\",Inter,Helvetica,Arial,sans-serif;font-size:16px;line-height:1.5;color:#1f2328;background:#fff;max-width:880px;margin:32px auto;padding:0 24px}h1,h2{border-bottom:1px solid #d1d9e0;padding-bottom:.3em}code,pre{font-family:ui-monospace,\"JetBrains Mono\",Menlo,Consolas,monospace;font-size:85%}code{background:#eff1f3;padding:.2em .4em;border-radius:6px}pre{background:#f6f8fa;padding:16px;border-radius:6px;overflow:auto}pre code{background:none;padding:0}blockquote{margin:0;padding:0 1em;color:#59636e;border-left:.25em solid #d1d9e0}table{border-collapse:collapse}th,td{border:1px solid #d1d9e0;padding:6px 13px}img{max-width:100%}.diagram,.math-display{text-align:center;margin:16px 0}a{color:#0969da}";

/// `bytes` in base64 (images embedded).
fn base64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            o.push(if k <= c.len() {
                T[(n >> (18 - 6 * k) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    o
}

/// A local image's path from the document's folder (`None`: a web one).
pub fn local_image(dir: &Path, src: &str) -> Option<PathBuf> {
    if src.contains("://") || src.starts_with("data:") || src.starts_with("//") {
        return None;
    }
    let path = src.split(['#', '?']).next()?;
    let decoded = crate::links::decode(path);
    Some(dir.join(decoded.trim_start_matches('/')))
}

fn mime(p: &Path) -> &'static str {
    match p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// An SVG to put in a page: from its `<svg`, its XML declaration left out.
fn inline_svg(svg: &str) -> &str {
    svg.find("<svg").map_or(svg, |i| &svg[i..])
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The document as a page of HTML: `title`, its folder `dir` (for images,
/// embedded when `embed`).
pub fn to_html(text: &str, dir: &Path, title: &str, embed: bool) -> String {
    let mut code: Option<(String, String)> = None;
    let events: Vec<Event> = Parser::new_ext(text, options())
        .filter_map(|e| match e {
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) => {
                        l.split([' ', ',']).next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
                None
            }
            Event::Text(t) if code.is_some() => {
                code.as_mut().unwrap().1.push_str(&t);
                None
            }
            Event::End(TagEnd::CodeBlock) => {
                let (lang, body) = code.take()?;
                // A diagram's or math's picture; else the code.
                let picture = if crate::math::NAMES.contains(&lang.as_str()) {
                    crate::math::render(&body, &oxide_workbench::language::DiagramColors::page())
                        .ok()
                } else {
                    oxide_workbench::language::render_diagram(&lang, &body).and_then(Result::ok)
                };
                Some(Event::Html(CowStr::from(match picture {
                    Some(svg) => format!("<div class=\"diagram\">{}</div>\n", inline_svg(&svg)),
                    None => {
                        let class = if lang.is_empty() {
                            String::new()
                        } else {
                            format!(" class=\"language-{}\"", escape(&lang))
                        };
                        format!("<pre><code{class}>{}</code></pre>\n", escape(&body))
                    }
                })))
            }
            Event::DisplayMath(t) => Some(Event::Html(CowStr::from(
                match crate::math::render(&t, &oxide_workbench::language::DiagramColors::page()) {
                    Ok(svg) => format!("<div class=\"math-display\">{}</div>", inline_svg(&svg)),
                    Err(_) => format!("<code>{}</code>", escape(&t)),
                },
            ))),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) if embed => {
                let url = local_image(dir, &dest_url)
                    .and_then(|p| {
                        let bytes = std::fs::read(&p).ok()?;
                        Some(format!("data:{};base64,{}", mime(&p), base64(&bytes)))
                    })
                    .map_or(dest_url, CowStr::from);
                Some(Event::Start(Tag::Image {
                    link_type,
                    dest_url: url,
                    title,
                    id,
                }))
            }
            e => Some(e),
        })
        .collect();
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, events.into_iter());
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n{body}</body>\n</html>\n",
        escape(title)
    )
}

/// The document's title: its first heading, else its file's name.
fn title(cx: &CommandCx) -> String {
    crate::links::parse(cx.text)
        .headings
        .first()
        .map(|h| h.text.clone())
        .unwrap_or_else(|| {
            cx.path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

/// Where the export goes, from the form (a path from the project's folder
/// or whole).
fn target(cx: &CommandCx, typed: &str) -> PathBuf {
    let p = Path::new(typed.trim());
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        cx.root.join(p)
    }
}

fn fields_for(cx: &CommandCx, ext: &str, extra: Option<FormField>) -> Vec<FormField> {
    let to = cx.path.with_extension(ext);
    let shown = to
        .strip_prefix(cx.root)
        .unwrap_or(&to)
        .display()
        .to_string();
    let mut v = vec![
        FormField {
            label: "Save as",
            value: shown,
            toggle: false,
        },
        FormField {
            label: "Replace a file that's there",
            value: "true".into(),
            toggle: true,
        },
    ];
    v.extend(extra);
    v
}

fn html_fields(cx: &CommandCx) -> Vec<FormField> {
    fields_for(
        cx,
        "html",
        Some(FormField {
            label: "Embed images in the page",
            value: "false".into(),
            toggle: true,
        }),
    )
}

fn pdf_fields(cx: &CommandCx) -> Vec<FormField> {
    fields_for(cx, "pdf", None)
}

fn export_html(cx: &CommandCx, v: &[String]) -> FilesAnswer {
    let path = target(cx, v.first().map_or("", String::as_str));
    let dir = cx.path.parent().unwrap_or(cx.root);
    let html = to_html(
        cx.text,
        dir,
        &title(cx),
        v.get(2).is_some_and(|e| e == "true"),
    );
    Ok((
        CommandEdit::default(),
        vec![NewFile {
            path,
            bytes: html.into_bytes(),
            replace: v.get(1).is_some_and(|r| r == "true"),
        }],
    ))
}

fn export_pdf(cx: &CommandCx, v: &[String]) -> FilesAnswer {
    let path = target(cx, v.first().map_or("", String::as_str));
    let dir = cx.path.parent().unwrap_or(cx.root);
    let bytes = crate::pdf::to_pdf(cx.text, dir, &title(cx))?;
    Ok((
        CommandEdit::default(),
        vec![NewFile {
            path,
            bytes,
            replace: v.get(1).is_some_and(|r| r == "true"),
        }],
    ))
}

/// File ▸ Export's commands.
pub fn commands() -> Vec<EditorCommand> {
    let cmd = |action, title, run| EditorCommand {
        action,
        title,
        keys: None,
        icon: None,
        toolbar: None,
        insert: false,
        run,
        applies: None,
        menu: CommandMenu::Export,
    };
    vec![
        cmd(
            HTML,
            "Markdown to HTML…",
            CommandRun::FormFiles("Export to HTML", html_fields, export_html),
        ),
        cmd(
            PDF,
            "Markdown to PDF…",
            CommandRun::FormFiles("Export to PDF", pdf_fields, export_pdf),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_pages() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-md-export-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), [1u8, 2, 3]).unwrap();
        let md = "# Title <x>\n\nSome **bold** text.\n\n![pic](a.png)\n\n```rust\nfn main() {}\n```\n\n$$\nx^2\n$$\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let page = to_html(md, &dir, "Title <x>", false);
        assert!(page.starts_with("<!DOCTYPE html>"));
        assert!(page.contains("<title>Title &lt;x&gt;</title>"));
        assert!(page.contains("<strong>bold</strong>"));
        assert!(page.contains("src=\"a.png\""));
        assert!(page.contains("class=\"language-rust\""));
        assert!(page.contains("<div class=\"math-display\"><svg"), "{page}");
        assert!(page.contains("<table>"));
        let embedded = to_html(md, &dir, "t", true);
        assert!(
            embedded.contains("src=\"data:image/png;base64,AQID\""),
            "{embedded}"
        );
        assert_eq!(base64(b"hi!"), "aGkh");
        assert_eq!(base64(b"hi"), "aGk=");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
