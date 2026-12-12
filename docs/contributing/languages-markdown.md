# Markdown and diagrams

This guide covers `oxide-lang-markdown` (Markdown's grammar, its in-process language server, preview, smart keys, commands, tables, formatting and export) and the diagram languages drawn in documents: `oxide-lang-mermaid` and `oxide-lang-plantuml`, plus TeX math. The language model and the shared diagram contribution are in [languages.md](languages.md); the preview's place in the editor is in [`../workbench.md`](../workbench.md); live previews in general are [ADR 0015](../adr/0015-live-previews.md).

## The grammar, outline and folding

- Markdown's block and inline grammars (tree-sitter-md 0.5) are their own language crate, used for `.md` files and for doc-comment injections in other languages (Rust's). Inline content is a combined injection and needs Helix's `include-unnamed-children` to see `**` and backticks (D-080, D-144).
- Markdown is far slower to parse per line than Rust, which is why opening a file has a 16 ms parse budget (D-209).
- tree-sitter-md's `section` nodes are Markdown's symbols (labeled by heading text through `Grammar::with_labels`, kinds `h1`…`h6`, a heading icon) and scopes, so they list in Structure, File Structure and breadcrumbs, fold, and give sticky headers. Fenced code, block quotes, tables, HTML blocks, front matter and lists fold too. tree-sitter-md makes sections only for ATX (`#`) headings, so setext headings are leaves that don't fold. Icons: the Markdown plugin's New UI editor-action icons (Apache-2.0, `oxide-lang-markdown/icons` with a README); `heading.svg` is OxIDE's own (D-670).
- Comments use `[//]: # (…)` (no renderer shows it) through `CommentContribution::line_wrap`; block comments stay `<!-- -->`. Omit/Include heading in TOC intentions write `<!-- omit from toc -->` (D-929).
- Pairs: brackets and backticks, but no `"` (D-583).

## The Markdown language server

- Links are served by OxIDE's own Markdown language server, run in process (`src/server.rs`, `links.rs`; `register_in_process`). Why not marksman: it's pure Rust in the language's crate with nothing to install, it reads links as the preview does (pulldown-cmark), and anchors as GitHub writes them (D-671).
- It serves: incremental sync; completion of paths (relative, or `/` for the root; folders re-trigger completion, D-685), `#anchors` of a file or this one, and reference labels; definition (a file, the heading an anchor names, a reference definition); references (a heading's or a file's links in every document); prepareRename and rename of a heading's text plus every link's anchor (GitHub's `-1` numbering kept) and of reference labels; `workspace/willRenameFiles` (links to moved files and a moved document's own relative links). It searches under the repository root, skipping hidden folders, `node_modules`, `target`, `build`, `dist`, `out`, `vendor` (D-671).
- The server keeps the document list and texts (`Disk`) and re-reads only when the client reports changed files (the server has `watch_files`, D-478's `didChangeWatchedFiles`); closing a document drops its kept text; the walk deduplicates with a `HashSet`. Markdown's `root_for` never makes the home folder a root (a dotfiles `.git` there made the server walk the whole home folder), and the server never walks the home folder or above. Renaming a heading with an explicit `{#id}` changes only its text (`Heading::explicit_id`); a link inside a heading is followed before the heading (D-688).

## The preview

### Rendering

- `DocPopup`'s parser is a `Reader` over pulldown-cmark with tasks and footnotes, keeping each block's source offset. It draws block quotes (a 16 px indent a level, secondary text, a 3 px bar per level), task checkboxes, strikethrough, footnotes and images (`Block::Images`: a wrapping row with bottoms aligned, centered under `align="center"`, natural size or `<img width/height>`, capped to the column) (D-672).
- Images load through an owner-set `ImageLoader` (`DocPopup::set_images`): the workbench's `editors::PreviewImages` decodes files beside the document on a worker with the `image` crate; SVG is parsed on the UI thread and rasterized at the shown width; a missing image shows alt text in a box; linked images are clickable (D-672).
- Raw HTML is read by a small tokenizer (`html_tokens`, entities decoded) for `img`, `br`, `b/strong`, `i/em`, `s/del`, `u/ins`, `code/kbd`, `a`, `h1`–`h6`, `p/div/center`, `hr`, `blockquote`, `ul/ol/li`, `summary`, `td/th`; comments, `script` and `style` are dropped; whitespace is collapsed (D-672).
- Links: web links open in the browser; other files open at the anchor's heading (`PreviewContribution::anchor_line`); `#section` scrolls the preview (`heading_top` accepts GitHub's anchors) (D-672).
- Fenced code blocks are colored by their language's grammar through the syntax layer's `code_styler` (D-384, D-385).
- A `DocPopup` keeps its Markdown and re-reads it in `theme_changed`, so colors follow a theme switch (D-688).

### Web images

- The preview fetches web images (`web_images.rs`; `![…](https://…)`, `<img src="https://…">`, `//host/…` as HTTPS) as IntelliJ's browser-based preview does: through `oxide-net` on workers, at most four at once, never on the UI thread; a GET with OxIDE's User-Agent and `Accept: image/*`, nothing about the user or document; 16 MB an image, 30 s, 10 redirects; HTTP allowed. SVG is recognized by its bytes (badges are often extension-less); rasters are decoded with `image` on the worker, SVG parsed on the UI thread. While loading or on failure it shows the alt text with the picture icon (D-768, replacing D-672's "web images aren't fetched", following the maintainer's answer in D-766).
- Cache: in memory for the session (64 MB, oldest out first, shared by previews) and on disk at `cache/web-images/<sha256 of URL>` (written whole and renamed; used without asking for an hour, at any age offline; the folder kept within 32 MB) (D-768).
- It's off until the app calls `web_images::set_enabled`: tests never fetch, and headless snapshots fetch only with `OXIDE_WEB_IMAGES=1`. Safe Mode doesn't stop it (fetching and decoding runs no project code). Not built: a setting to turn it off (IntelliJ has none), HTTP caching headers, animated GIFs (the first frame shows) (D-768).

### Scroll sync

- The preview scrolls with the editor, one way, when `PreviewContribution::sync_scroll` names an enabled setting (Markdown's **Sync scroll in the editor and preview**, on). `EditorArea::sync_previews`, on a scroll or text change in Editor and Preview mode, finds the byte at the editor's top row and puts its block (`DocPopup::y_of_source`, interpolated) at the preview's top with `ScrollView::scroll_to_y`: a blit, so only the exposed strip and scrollbar repaint (D-673, D-688).

## Smart keys, commands and insertions

- Markdown's key hook (`keys.rs`, `table.rs`; IntelliJ's Smart Keys ▸ Markdown, all eight settings on, plus Emphasis style): Enter continues lists (the same bullet, the next number with renumbering, an empty task box) and `>` quotes; Enter on an empty top-level item ends the list, and on an empty nested item moves it out a level (keeping marker and task box, numbered after the parent; IntelliJ's `MarkdownListEnterHandlerDelegate`); Backspace after a bullet removes it; Tab/⇧Tab nest and unnest at the text column (a task box counts as text; a numbered item nested restarts at 1). Nothing happens inside fenced code (D-674, D-686).
- Keys must stay cheap: `keys::handle` first asks the line alone whether the key could do anything (a letter in prose returns at once); only then does `fence_open` scan the rope's chunks with `memchr`, skipping lines that can't be fences and reading fences as CommonMark does (a closing fence of the same character and at least as long; backtick info strings have no backticks). Measured (optimized test profile, 100,001 lines, caret at the end): a letter 2.5 µs, Enter in a list item 0.57 ms, down from 34 ms for any key (D-682).
- Commands (`commands.rs`, IntelliJ's `Markdown.Toolbar.Floating`): Set Heading Level (Normal, 1–6), Bold ⌘B, Italic ⌘I, Strikethrough ⌘⇧S, Code ⌘⇧C toggles (on the caret's word without a selection; end whitespace stays outside; `*` isn't taken off `**`), Link ⌘⇧U (the selection as text with the clipboard's URL, or a selected URL as destination), Unordered/Ordered/Checkmark List (toggles). Emphasis style is honored; **Markdown: hide floating toolbar** is in Advanced Settings (D-675).
- The toggles don't apply in link text, labels, destinations, autolinks, code spans or fences (IntelliJ's `BaseToggleStateAction.isSelected`; `styles_apply`; `code_apply` allows a code span so Code can unwrap it), and a command that doesn't apply returns false so the keymap's next action runs: ⌘B on a link is Go to Declaration. Menus still show them enabled on a link (validated without the text) (D-684).
- Generate (⌘N) in a file whose language has `insert` commands opens **Insert** (a `ContextMenu`) instead of code actions, as IntelliJ adds `Markdown.InsertGroup` to Generate: **Table…** (`GridPicker`, 8 × 8, writes an aligned table as its own block, caret in the first cell), **Image…** (`FormDialog`: Path, Width, Height, Title, Alt text, Convert to HTML; writes `![alt](path "title")` or `<img …/>`), **Table of Contents** (between `<!-- TOC -->` comments, updated in place; `<!-- omit from toc -->` headings excluded), Link (D-676).
- Drops and images: dropped files become `![stem](path)` or `[name](path)` (relative, encoded; pictures from outside copied beside the document under a free name). An image gutter icon (`GutterLinkIcon::Image`, `GutterTarget::Command`) on each `![…](…)`/`<img>` opens a filled Configure Image dialog (D-1009).
- Edit Code Fragment: ⌥⏎ Edit <Language> Fragment opens the fenced block at the caret as a file in the cache (`fragments/<host hash>/<name>-<n>.<ext>`), dedented; each frame (by buffer versions) syncs whichever side changed, re-indented; the link goes when the tab closes. Markdown contributes fenced blocks (``` and ~~~, any indent, nesting) in 37 languages. Assistance inside the block itself would need virtual documents with mapped positions: not built (D-1013).

## Tables

- `table::find` (outside fenced code: a header, a delimiter of as many cells, then rows with a pipe) is Markdown's `TableFinder` for the platform's `oxide_editor::table`, which names no language: it lays tables out once per version, lining cells up as drawn, with column and row markers (the table inlays) whose click opens their actions. D-677 had left the visual alignment and the markers out because the editor had no inlay buttons over text (D-677, D-1092, maintainer).
- Tables realign as you type (IntelliJ's Aligned style); Tab/⇧Tab move between cells (a new row past the last), ⇧Enter adds a row, Enter in a cell writes `<br/>` (D-674).
- Table actions: Insert Row Above/Below, Insert Column Left/Right, Move Row/Column, Align Column Left/Center/Right (again clears), Remove Row/Column, Reformat Table (offered only when unaligned), Select Row, Select Column Cells; all in Find Action, and the editing ones also ⌥Enter intentions in a table (`IntentionContribution`) (D-677).
- Settings **Align table cells visually** and **Table inlays** (Languages & Frameworks ▸ Markdown and Inlay Hints; both on, as IntelliJ's). The marker menus follow IntelliJ's order (column: Move Left/Right, Insert Left/Right, Select Column Cells | Align Left/Center/Right | Remove Column; row: Move Up/Down, Insert Above/Below, Select Row | Remove Row). Move and Remove Row/Column apply only where they'd do something, so menus and Find Action gray them out. The inspection **Incorrect table formatting** (`MarkdownIncorrectTableFormatting`, a weak warning, fix "Reformat table") is in Code Cleanup (D-1092, maintainer).

## Formatting

- Reformat Code (`format.rs`) follows IntelliJ's Code Style ▸ Markdown (Editor ▸ Code Style ▸ Markdown): Wrapping (Hard wrap at, 0 = the right margin; Wrap long text off; Wrap on typing off; Wrap text inside block quotes; Keep line breaks inside text blocks; Insert block quote arrows; Format tables; Table style Aligned/Compact/Tight), Blank lines (around headers, around block elements, between paragraphs; 1 each), Spaces (between words, after the header symbol, list marker and blockquote marker). It's served by the Markdown server's `textDocument/formatting` and `rangeFormatting` (one edit for the changed lines), the style pushed by a `ServerConfig` (`format::configure`), so Reformat Code, reformat on save and commit checks all use it. Wrap on typing breaks at the last space before the margin, continuing at a list item's text column or with `>`. "Use fixed indents for sublists" and Tabs and Indents aren't Markdown settings here (D-679).
- Formatting must never change code or meaning: lines are classified from pulldown-cmark's blocks (`format::classify`, the preview's options plus `+++` front matter and math), not line heuristics. Code blocks, HTML blocks, front matter (`---` and `+++`) and paragraphs holding display math are kept wherever they are; tables, rules and headings inside a quote or list item are too; link reference definitions are kept as written. No blank line is added inside a quote or list item, and none is ever removed where there was one. Code spans run to the next backtick run of the same length (`code_spans`); a link destination is kept whole from `](` to its matching `)`. CRLF and a missing last newline are kept. Range formatting formats only the top-level blocks the range touches (`format::top_blocks`) as a document of their own (D-681).
- Fill Paragraph fills the paragraph, list item or quote paragraph, keeping markers, continuation indents and `>`s, whatever Wrap long text says (D-680).

## Running commands from documents

- `RunnableKind::Command { command }` is a command line written in a file. Markdown's runnables are the commands in ` ```sh `/`bash`/`zsh`/`shell`/`console`/`shell-session`/`fish`/`ksh` blocks (`\` continuations joined, comments skipped; in `console` only `$ ` lines), the fence line getting all of them. They run through a **Shell Command** configuration type (command, working directory): a single command through `$SHELL -c` (`cmd /C` on Windows); several lines under `set -e`, in `/bin/sh` when `$SHELL` isn't POSIX (fish, csh, nu). Commands are kept exactly as written (only continuations joined) (D-678, D-687).
- Settings, per project root (`run::observe` reads `Settings::root`): Detect commands that can be run right from Markdown files (on); Run commands from: Markdown file parent directory (the default) or Project directory. Unlike IntelliJ, commands aren't matched against Run Anything providers: every command is a shell command (D-678, D-687).

## Export

- File ▸ Export ▸ Markdown to HTML… (pulldown-cmark; diagrams and math as inline SVG in page colors; images linked or embedded) and Markdown to PDF… (`pdf.rs`, `pdf-writer` 0.15, the maintainer's choice: OxIDE's own A4 layout, Inter embedded as CID fonts with ToUnicode, links as URI annotations, images with alpha, diagrams rasterized at 2×; fonts aren't subset, so a PDF is about 650 KB). Word goes through a Pandoc profile (`tooling/pandoc.rs`, active where Pandoc is installed): Export to Word (DOCX) and Import as Markdown (D-1017, maintainer for pdf-writer).

## Diagrams and math

The diagram contribution itself (`DiagramContribution`, `DiagramColors`) is described in [languages.md](languages.md#diagrams).

### Mermaid (`oxide-lang-mermaid`)

- Mermaid uses **merman** (pure Rust, MIT OR Apache-2.0, following mermaid.js 12) with no default features, so its EPL-2.0 ELK layout is excluded; Mermaid's `base` theme; the `resvg_safe` pipeline. The renderer is kept per thread and remade only when colors change. A diagram that fails shows its source with merman's message in red; copied text keeps the fenced source. `.mmd`/`.mermaid` files get a preview; `%%` comments. merman grew the stripped binary from 54.1 MB to 78.1 MB (fewer diagram types would shrink it) (D-384, maintainer).

### PlantUML (`oxide-lang-plantuml`)

- The maintainer chose the local jar: nothing is sent to a PlantUML server. ```` ```plantuml ````/`puml` blocks and `.puml`/`.plantuml`/`.iuml`/`.pu` files are previewed. PlantUML 1.2026.10's MIT edition (18.3 MB, its GitHub release digest pinned; MIT rather than GPL to keep what OxIDE runs simply licensed) is unpacked into `downloads/` after `language::request_tool` asks, and run as `java -cp <dir> net.sourceforge.plantuml.Run -tsvg -pipe` (`-darkmode` in dark themes) with `JAVA_HOME`'s Java, macOS's `java_home`, `PATH` (not macOS's stub) or a downloaded runtime. Each diagram is drawn once on a worker, cached in memory and on disk by text and theme; errors come back as PlantUML's picture (D-1015, maintainer).

### TeX math

- Display math (`$$…$$`, ```` ```math ````/`latex`/`tex`) is typeset as SVG by `latex-rust` 2.1.1 (pure Rust, MIT OR Apache-2.0; STIX Two Math, OFL-1.1, built in; 3.x needs Rust 1.99) through the diagrams path (`DiagramContribution` `math`), in the theme's text color; about 0.4 ms per formula. `DocPopup` enables pulldown-cmark's math only where diagrams draw. Inline math shows as code: there are no inline boxes for pictures (D-1014).

## Superseded and historical decisions

- D-672 (part): web images weren't fetched, pending the maintainer's answer; D-766 answered and D-768 fetches them.
