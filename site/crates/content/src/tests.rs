use super::*;

#[test]
fn anchors_are_the_ides() {
    assert_eq!(anchor_of("Multiple carets"), "multiple-carets");
    assert_eq!(
        anchor_of("  Find & Replace — in files "),
        "find-replace-in-files"
    );
    assert_eq!(anchor_of("`oxide mcp` (stdio)"), "oxide-mcp-stdio");
    assert_eq!(anchor_of("C++ / Rust_2"), "c-rust-2");
}

#[test]
fn doc_links_become_site_urls() {
    assert_eq!(
        doc_href("doc:git#branches").as_deref(),
        Some("/docs/git#branches")
    );
    assert_eq!(doc_href("doc:git").as_deref(), Some("/docs/git"));
    assert_eq!(doc_href("https://example.com"), None);
}

#[test]
fn headings_links_code_and_html() {
    let (html, toc, links) = render(
        "Intro with <folder> and [Git](doc:git#branches).\n\n\
         ## Opening a `project`\n\nText.\n\n### At a line\n\n\
         ```sh\noxide --line 42 src/main.rs\n```\n\n\
         ```\nplain <b>\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n",
    );
    assert_eq!(
        toc,
        vec![
            DocHeading {
                level: 2,
                text: "Opening a project".into(),
                anchor: "opening-a-project".into()
            },
            DocHeading {
                level: 3,
                text: "At a line".into(),
                anchor: "at-a-line".into()
            },
        ]
    );
    assert_eq!(links, vec!["doc:git#branches".to_string()]);
    assert!(html.contains("<h2 id=\"opening-a-project\">"), "{html}");
    assert!(html.contains("href=\"#opening-a-project\""), "{html}");
    assert!(html.contains("href=\"/docs/git#branches\""), "{html}");
    // Raw HTML is text.
    assert!(html.contains("&lt;folder&gt;"), "{html}");
    assert!(html.contains("plain &lt;b&gt;"), "{html}");
    // A fenced block keeps its language; tables scroll in a wrapper.
    assert!(html.contains("data-lang=\"sh\""), "{html}");
    assert!(html.contains("<div class=\"table\"><table>"), "{html}");
}

#[test]
fn plain_words() {
    assert_eq!(
        plain("Press **Find** (`⇧⌘A`) and see [Git](doc:git)."),
        "Press Find (⇧⌘A) and see Git."
    );
    assert_eq!(
        plain("- **Compare** lists the commits.\n  - For a file, one.\n"),
        "Compare lists the commits. For a file, one."
    );
}

/// The real export: it parses, groups come in the IDE's order, and every
/// `doc:` link names a page (and a heading of it) that exists.
#[test]
fn the_export_is_whole() {
    let d = docs();
    assert!(d.pages.len() > 30, "{} pages", d.pages.len());
    assert!(d.get("welcome").is_some() && d.get("getting-started").is_some());
    let nav = d.nav();
    let order: Vec<usize> = nav
        .iter()
        .map(|g| {
            GROUPS
                .iter()
                .position(|x| *x == g.title)
                .unwrap_or(GROUPS.len())
        })
        .collect();
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "groups out of order or split: {nav:?}"
    );
    let mut broken = Vec::new();
    for p in &d.pages {
        for link in &p.links {
            let rest = link.strip_prefix("doc:").expect("doc link");
            let (id, section) = rest.split_once('#').unwrap_or((rest, ""));
            match d.get(id) {
                None => broken.push(format!("{}: {link} (no page)", p.id)),
                Some(target) => {
                    if !section.is_empty() && !target.toc.iter().any(|h| h.anchor == section) {
                        broken.push(format!("{}: {link} (no section)", p.id));
                    }
                }
            }
        }
        // `{{host}}` is a request file's variable (written `{{=host}}`), not
        // a placeholder.
        assert!(
            !["{{action:", "{{keys:", "{{oxide}}"]
                .iter()
                .any(|x| p.markdown.contains(x)),
            "{}: a placeholder left",
            p.id
        );
    }
    assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
}

/// `public/search-index.json` is the one this export makes (`npm run
/// content` writes both).
#[test]
fn the_search_index_is_current() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../public/search-index.json"
    );
    let on_disk =
        std::fs::read_to_string(path).expect("public/search-index.json: run `npm run content`");
    let made = serde_json::to_string(&docs().search_index()).unwrap();
    assert!(
        on_disk == made,
        "public/search-index.json is stale: run `npm run content`"
    );
}

#[test]
fn the_home_pages_exist() {
    let d = docs();
    assert_eq!(
        d.highlights().len(),
        HIGHLIGHTS.len(),
        "a highlight names no page"
    );
    assert!(d.languages().len() >= 10);
}

#[test]
fn shortcuts_are_key_caps() {
    let caps = |s: &str| {
        shortcut_html(s).map(|h| {
            // The caps' words, in order.
            let mut out = Vec::new();
            for part in h.split("<kbd class=\"key\">").skip(1) {
                let inner = part.split("</kbd>").next().unwrap();
                let words: String = inner.rsplit('>').next().unwrap().to_string();
                out.push(words);
            }
            out.join(" ")
        })
    };
    assert_eq!(caps("⇧⌘A").as_deref(), Some("Cmd Shift A"));
    assert_eq!(caps("⌥⌘L").as_deref(), Some("Cmd Option L"));
    assert_eq!(caps("⌃Space").as_deref(), Some("Ctrl Space"));
    assert_eq!(caps("⌘↩").as_deref(), Some("Cmd Enter"));
    assert_eq!(caps("F7").as_deref(), Some("F7"));
    assert_eq!(caps("⇥").as_deref(), Some("Tab"));
    assert_eq!(caps("⌥⇧6, F").as_deref(), Some("Option Shift 6 F"));
    assert_eq!(caps("⇧⇧").as_deref(), Some("Shift Shift"));
    // Code that isn't a shortcut stays code.
    for code in ["A", "git", "x", "Fix", "F", "⌘ and more", "-r", "a, b"] {
        assert_eq!(shortcut_html(code), None, "{code}");
    }
    let (html, _, _) = render("Press `⇧⌘A`, or run `git`.");
    assert!(html.contains("class=\"shortcut\" title=\"⇧⌘A\""), "{html}");
    assert!(html.contains("<code>git</code>"), "{html}");
}

#[test]
fn every_page_has_a_date() {
    for p in &docs().pages {
        assert_eq!(p.modified.len(), 10, "{}: {:?}", p.id, p.modified);
    }
}

#[test]
fn screenshots_show_each_themes_picture() {
    let shots = [Shot {
        name: "commit-window".into(),
        width: 1320,
        height: 1520,
        scale: 2.0,
        video: false,
    }];
    let (html, _, _) = render_with(
        "The window:\n\n![The Commit tool window](screenshot:commit-window)\n\nMore.",
        &shots,
        &[],
    );
    assert!(
        html.contains(&format!("src=\"{SHOTS}/commit-window.light.png\" alt=\"The Commit tool window\" width=\"660\" height=\"760\"")),
        "{html}"
    );
    assert!(
        html.contains("class=\"shot-dark\"") && html.contains("commit-window.dark.png"),
        "{html}"
    );
    assert_eq!(
        plain("See ![The Commit tool window](screenshot:x) here."),
        "See here."
    );
    assert_eq!(shot_names("![a](screenshot:x) and ![b](pic.png)"), ["x"]);
}

/// A shot with a video has both themes' videos over their pictures, which
/// have their logical size, the videos not loaded until played.
#[test]
fn a_shot_with_a_video_shows_it() {
    let shots = [Shot {
        name: "shader-preview".into(),
        width: 1708,
        height: 1312,
        scale: 2.0,
        video: true,
    }];
    let (html, _, _) = render_with("![A shader, live](screenshot:shader-preview)", &shots, &[]);
    assert!(
        html.contains(&format!(
            "<img src=\"{SHOTS}/shader-preview.light.png\" alt=\"\" width=\"854\" height=\"656\" loading=\"lazy\" decoding=\"async\"><video src=\"{SHOTS}/shader-preview.light.mp4\""
        )),
        "{html}"
    );
    assert!(
        html.contains("shader-preview.dark.mp4") && html.contains("class=\"film shot-dark\""),
        "{html}"
    );
    assert!(
        html.contains("aria-label=\"A shader, live\" muted loop playsinline preload=\"none\""),
        "{html}"
    );
    // A poster would go blank before the first frame (Safari).
    assert!(!html.contains("poster="), "{html}");
}

/// Every screenshot a page names came with the export, its pictures (and
/// videos) are in `public/screenshots/docs`, and every file there is shown.
#[test]
fn every_screenshot_is_there() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../public/screenshots/docs");
    let mut shown = std::collections::HashSet::new();
    let mut problems = Vec::new();
    for p in &docs().pages {
        for name in &p.shown {
            if !p.screenshots.iter().any(|s| &s.name == name) {
                problems.push(format!("{}: {name} isn't in the export", p.id));
            }
            let video = p.screenshots.iter().any(|s| &s.name == name && s.video);
            for theme in ["light", "dark"] {
                let mut files = vec![format!("{name}.{theme}.png")];
                if video {
                    files.push(format!("{name}.{theme}.mp4"));
                }
                for f in files {
                    if !std::path::Path::new(&format!("{dir}/{f}")).is_file() {
                        problems.push(format!("{}: no {f}", p.id));
                    }
                    shown.insert(f);
                }
            }
        }
    }
    for f in std::fs::read_dir(dir)
        .map(|d| d.flatten().collect::<Vec<_>>())
        .unwrap_or_default()
    {
        let f = f.file_name().to_string_lossy().into_owned();
        if !shown.contains(&f) {
            problems.push(format!("{f} isn't shown by any page"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// OxIDE's tokens colour a block when they spell its code; a block they
/// don't spell (the export is older than the page) shows plain.
#[test]
fn code_takes_oxides_tokens() {
    let tokens = CodeTokens {
        lang: "toml".into(),
        lines: vec![vec![
            ("name".into(), Some("s2".into())),
            (" = ".into(), None),
            ("\"x\"".into(), Some("s3".into())),
        ]],
    };
    let md = "```toml\nname = \"x\"\n```\n\n```text\nplain <b>\n```\n";
    let (html, _, _) = render_with(md, &[], &[Some(tokens.clone()), None]);
    assert!(
        html.contains("<code><span class=\"s2\">name</span> = <span class=\"s3\">&quot;x&quot;</span>\n</code>"),
        "{html}"
    );
    assert!(html.contains("plain &lt;b&gt;"), "{html}");
    let (stale, _, _) = render_with("```toml\nother = 1\n```\n", &[], &[Some(tokens)]);
    assert!(stale.contains("<code>other = 1\n</code>"), "{stale}");
}

/// `src/styles/code.css` is the one this export makes (`npm run content`).
#[test]
fn the_code_css_is_current() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/styles/code.css");
    let on_disk =
        std::fs::read_to_string(path).expect("src/styles/code.css: run `npm run content`");
    assert!(
        on_disk == docs().code_css(),
        "src/styles/code.css is stale: run `npm run content`"
    );
    assert!(docs().code_css().contains(".s1 {"), "no classes");
}

/// A settings page's place in the tree (OxIDE's D-1047): repeated headings
/// get their own anchors, as OxIDE gives them; search shows the path.
#[test]
fn nested_and_repeated_headings() {
    let md = "## Editor\n\n### Code Style\n\n#### Rust\n\nTabs.\n\n## Languages\n\n### Rust\n\nServer.\n";
    let (html, toc, _) = render(md);
    assert!(
        html.contains("<h4 id=\"rust\">") && html.contains("<h3 id=\"rust-1\">"),
        "{html}"
    );
    let levels: Vec<(u8, &str)> = toc.iter().map(|h| (h.level, h.anchor.as_str())).collect();
    assert_eq!(
        levels,
        [
            (2, "editor"),
            (3, "code-style"),
            (4, "rust"),
            (2, "languages"),
            (3, "rust-1")
        ]
    );
    let s = sections("Settings", md);
    let shown: Vec<(&str, &str)> = s.iter().map(|(h, a, _)| (h.as_str(), a.as_str())).collect();
    assert!(
        shown.contains(&("Editor › Code Style › Rust", "rust")),
        "{shown:?}"
    );
    assert!(shown.contains(&("Languages › Rust", "rust-1")), "{shown:?}");
}

/// No page with a figure shows a text drawing: a drawing still on its page
/// is as the site's picture has it, so the picture shows (when OxIDE redraws
/// one, redraw the picture and copy the new text beside it in `figures/`).
/// A page may have no drawing left, once OxIDE has a picture of its own there
/// (the tool windows' has, a screenshot, since OxIDE's D-1116).
#[test]
fn the_figures_are_current() {
    for f in figures::FIGURES {
        let page = docs().get(f.page).expect(f.page);
        assert!(
            !page.html.contains("┌──"),
            "{}'s drawing has changed: redraw {}.svg",
            f.page,
            f.page
        );
    }
}

#[test]
fn a_drawing_becomes_its_picture() {
    let drawing = figures::FIGURES[0].drawing;
    let (html, _, _) = render(&format!("```text\n{drawing}```\n"));
    assert!(html.starts_with("<figure class=\"figure\"><svg"), "{html}");
    // Other text stays text.
    let (html, _, _) = render("```text\n┌─┐\n└─┘\n```\n");
    assert!(html.contains("┌─┐"), "{html}");
}
