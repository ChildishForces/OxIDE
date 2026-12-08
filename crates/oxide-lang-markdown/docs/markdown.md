---
id: markdown
title: Markdown
group: Languages
order: 60
summary: Markdown documents: headings in Structure and breadcrumbs, sections that fold, links to files and headings that complete, navigate, find and rename, the preview with images, quotes, tasks and HTML, kept level with the editor, lists and tables that keep their shape as you type, tables lined up in the editor with markers over their columns and rows, the formatting toolbar, Insert, table actions, commands run from code blocks, and Reformat Code with hard wrap and Fill Paragraph.
---
A Markdown file (`.md`, `.markdown`) opens with its preview beside it (see [File previews](doc:file-previews)). OxIDE reads Markdown itself: there's nothing to install.

## Headings and sections

A document's headings are its structure, nested by level:

- **Structure** and **File Structure** ({{action:ide.fileStructure}}) list them, each under the heading it's in, so you can jump around a long document.
- The **breadcrumbs** under the editor show the headings the caret is under.
- **Each section folds**, from its heading to its last line before the next heading of the same or a higher level. Code blocks, tables, block quotes, lists, HTML blocks and front matter fold too.
- While you scroll through a long section, its heading (and the ones it's under) stay at the top of the editor.

A heading underlined with `===` or `---` (a setext heading) is listed too, but doesn't hold the headings after it: only `#` headings make sections.

## Links to files and headings

Links between documents (`[text](guide.md#install-it)`), to headings in the same one (`[text](#usage)`), images, and reference links with their definitions (`[text][label]` and `[label]: guide.md`) are all understood:

- **Completion:** typing a link's destination offers the files and folders beside the document (after `/`, those in that folder; a path starting with `/` starts at the project's root), and after `#` the headings of the file named before it, or of this document. In `[text][` it offers the document's reference labels.
- **Navigation:** {{action:editor.gotoDeclaration}} or ⌘-click on a link opens the file it names, at the heading its `#anchor` names. On a reference link, it goes to the label's definition.
- **Find Usages** ({{action:editor.findUsages}}) on a heading lists every link to it, in every Markdown document of the project. On a link, it finds the other links to the same heading, or to the same file.
- **Rename** ({{action:refactoring.rename}}) on a heading, or on a link's `#anchor`, renames the heading and changes every link to it to the new anchor. On a reference label, it renames the label everywhere in the document.
- **Moving or renaming a file** (in the Project view) changes the links to it in every document, and a document's own relative links when it moves to another folder.

Anchors are written as GitHub writes them: the heading's words in lower case, joined by `-`, with punctuation left out (`## C++ & Rust` is `#c--rust`); a second heading with the same words gets `-1`, the next `-2`.

## The preview

The preview draws the whole document as GitHub does, as far as OxIDE's renderer draws it (there's no web browser inside OxIDE):

- **Images** from files beside the document (PNG, JPEG, GIF, WebP, BMP, ICO and SVG), at their own size or the size an `<img>` asks for, and no wider than the preview. Images on the same line (badges) sit side by side. Images on the web (`https://…`, badges and screenshots in READMEs) are downloaded, as a browser would, and kept for a while so they show offline too; until one arrives, and if it can't be fetched, its alt text shows in a box, as it does for an image that isn't found. Downloading an image sends only its address, and runs nothing of the project's, so it happens in Safe Mode too.
- **Block quotes**, with a bar down their side for each level.
- **Task lists**: `- [ ]` and `- [x]` items with checkboxes.
- **HTML** written in the document: images, line breaks, bold, italic, struck-out and underlined text, code and keys, links, headings, paragraphs (and centering with `align="center"`), rules, lists and quotes. Comments and other tags aren't shown; their text is.
- **Strikethrough** (`~~text~~`), **footnotes** and tables, and code blocks colored by their language, with diagrams drawn.
- **Math**: formulas written in TeX between `$$` and `$$`, or in a code block marked `math`, are typeset as formulas (fractions, roots, sums and integrals with their limits, matrices, `aligned` and `cases`). A formula OxIDE can't read is shown as written. Math inside a line (`$x^2$`) shows its TeX source, as code.

**Links in the preview** work too: a web link opens in your browser, a link to another file opens it in the editor (at the heading its `#anchor` names), and a link to a heading in the same document scrolls the preview to it.

**The preview scrolls with the editor**, keeping the text at the top of the editor at the top of the preview. To turn that off, clear **Sync scroll in the editor and preview** in Settings ▸ Languages & Frameworks ▸ Markdown.

![A Markdown file beside its preview: headings, a task list, a table and a code block, rendered as you type](screenshot:markdown-preview)

## Lists and tables as you type

These are the Smart Keys in Settings ▸ Editor ▸ Smart Keys ▸ Markdown, all on to start with.

**Lists:**

- **Enter** in a list item starts the next item, with the same bullet, the next number, or an empty task box. In the middle of an item, the text after the caret goes to the new item. On an empty item, it takes the bullet off and ends the list; on an empty item nested in another, it moves the item out a level instead (press it again to go out further). In a block quote, it starts the next line with the quote's `>`.
- **Backspace** just after a bullet takes the bullet off, leaving the item's text.
- **Tab** at the start of an item moves it in under the item before it (a numbered item starts its own list at `1.`); **Shift-Tab** moves it out a level.
- **Renumber list when typing** numbers a list's items again as you add or take away items. **List numerating** chooses how: **Sequentially** (1., 2., 3.), **With '1.'** (every item 1.), or **With previous number** (each new item the number before it).

**Tables:**

- **Reformat table when typing**: the columns line up again as you type in a cell, each padded to its widest cell and aligned as its delimiter row says (`:--`, `:-:`, `--:`).
- **Tab** goes to the next cell and **Shift-Tab** to the one before; Tab in the last cell adds a row.
- {{keys:editor.startNewLine}} adds a row under the caret's.
- **Enter** inside a cell writes `<br/>`, a line break the rendered table keeps (with **Insert HTML line break** off, it starts a new line).

## Formatting text

Select text and a toolbar appears over it, as in IntelliJ:

| Button | Keys | What it does |
|---|---|---|
| **Set Heading Level** | | a menu: Normal Text or Heading 1 to 6 for the selected lines |
| **Bold** | {{keys:markdown.toggleBold}} | wraps the selection in `**`, or takes them off |
| **Italic** | {{keys:markdown.toggleItalic}} | wraps it in `*` |
| **Strikethrough** | {{keys:markdown.toggleStrikethrough}} | wraps it in `~~` |
| **Code** | {{keys:markdown.toggleCode}} | wraps it in backticks |
| **Link** | {{keys:markdown.createLink}} | makes it a link's text, with the URL on the clipboard as its destination; a selected URL becomes the destination instead |
| **Unordered List**, **Ordered List**, **Checkmark List** | | make the selected lines a list of that kind, or take the list's markers off when they already are one |

The keys work without a selection too: on the word at the caret. They work only in the editor that has the focus. In Markdown files they come before what the same keys do elsewhere ({{keys:markdown.toggleBold}} is Bold here, and goes to a declaration in other files), as in IntelliJ. As in IntelliJ, bold, italic and strikethrough don't apply in a link, a code span or a code block (nor Code in a link or a code block): there the keys do what they do elsewhere, so {{keys:markdown.toggleBold}} on a link goes to its target. Bold and italic are written with `*`, or with `_` if you choose **Underscores** for **Emphasis style** in Settings ▸ Editor ▸ Smart Keys ▸ Markdown. To hide the toolbar, turn on **Markdown: hide floating toolbar** in Settings ▸ Advanced Settings.

## Inserting

{{action:editor.generate}} in a Markdown file opens **Insert**:

- **Link**: as the toolbar's Link.
- **Image…**: a dialog for the image's path, width, height, title and alt text. It writes `![alt](path)`, or an `<img>` tag when you give a size or tick **Convert to HTML** (Markdown has no way to size an image).
- **Table…**: a grid to choose the table's size, columns by rows (the header row among them), hovering or with the arrow keys; click or press Enter. The table is written lined up, the caret in its first cell.
- **Table of Contents**: a list of links to the document's headings, nested by level, between `<!-- TOC -->` comments. Run it again to bring the list up to date. A heading with `<!-- omit from toc -->` on it, or on the line above it, is left out. With the caret on a heading, {{action:editor.showIntentionActions}} offers **Omit heading from TOC**, which adds that comment, or **Include heading in TOC**, which takes it away.

Every image in the document (`![alt](path)` or an `<img>` tag) has an icon in the gutter on its line. Click it to open the **Image…** dialog filled in from that image: change its path, size, title or alt text, or tick **Convert to HTML**, and the image is rewritten in place.

Drag files from the Project view, or from another app, into a document to link them where you let go: a picture as an image (`![name](path)`), anything else as a link (`[name](path)`), with its path relative to the document. A picture from outside the project is copied into the document's folder first (under a new name if one there already has its name), so the link keeps working.

## Exporting and importing

**File ▸ Export** has **Markdown to HTML…** and **Markdown to PDF…** for the Markdown file you're editing. Each asks where to save (beside the document to start with, a path from the project's folder or a full one) and whether to replace a file that's there.

- **HTML** is a page of its own, styled as a README on GitHub, with diagrams and math drawn into it as pictures. Its images link to their files, or, with **Embed images in the page** ticked, are put inside the page so it can be sent on its own.
- **PDF** is laid out by OxIDE on A4 pages: headings, paragraphs with bold, italic, code and clickable links, lists and task lists, quotes, code blocks, tables, rules, images, and diagrams and math as pictures. Text is set in Inter, which is embedded in the file, and code in a monospaced font from your computer (Menlo, DejaVu Sans Mono or Consolas).

With **Pandoc** installed (it's found on your `PATH` or where Homebrew puts it), the Project view's right-click menu has **Export to Word (DOCX)** on a Markdown file and **Import as Markdown** on a Word document. Each makes its file beside the original (under a new name if one is there already); an imported document's pictures go into a `media` folder beside it. The status bar says when it's done.

## Comments

{{action:editor.commentWithLineComment}} comments out each selected line as `[//]: # (…)`, a link reference that no Markdown renderer shows, so the comment stays out of the page and needs no closing line. Press it again to uncomment them. {{action:editor.commentWithBlockComment}} wraps the selection in `<!-- … -->` instead.

## Tables in the editor

A table is shown lined up in the editor, as in IntelliJ, even when its text isn't:

![A table in the editor: its columns lined up, a marker over each column and before each row, and the menu of a column's marker](screenshot:markdown-table)

- **Align table cells visually** (Settings ▸ Languages & Frameworks ▸ Markdown, on): each column is drawn as wide as its widest cell, a short cell padded as its delimiter row aligns it (`:--`, `:-:`, `--:`), and the delimiter row with dashes. The text doesn't change: what's in the file is what you typed. To line the text itself up, use **Reformat table** (below) or **Reformat table when typing** (above).
- **Table inlays** (Settings ▸ Editor ▸ Inlay Hints, under Markdown, on): a marker over each column and one before each row. Click a column's for **Move Column Left** and **Right**, **Insert Column Left** and **Right**, **Select Column Cells**, **Align Left**, **Center** and **Right**, and **Remove Column**; a row's for **Move Row Up** and **Down**, **Insert Row Above** and **Below**, **Select Row**, and **Remove Row**. The caret goes into the column's or row's first cell, and what can't be done there (the header row moved, the only column removed) is grayed out.
- **Soft wrap leaves tables whole:** with soft wrap on (as it is for Markdown files), a table's rows stay one line each, however wide; a table wider than the editor scrolls sideways instead, as far as its widest row. Other long lines still wrap. This holds whether or not tables are drawn lined up.
- **Incorrect table formatting** (an inspection, a weak warning, in Settings ▸ Editor ▸ Inspections under Markdown): a table whose text isn't lined up is underlined; {{action:editor.showIntentionActions}} on it offers **Reformat table**, and Code Cleanup reformats every one.

## Table actions

With the caret in a table, {{action:editor.showIntentionActions}} offers what to do with its rows and columns, and so does Find Action (and the markers' menus, above):

- **Insert row above** and **below**, **Insert column left** and **right**;
- **Move row up** and **down**, **Move column left** and **right**;
- **Align column left**, **center** and **right** (again to take the alignment off);
- **Remove row** and **Remove column**;
- **Reformat table**, which lines the table up (offered only when it isn't).

**Select Row** and **Select Column Cells** (a selection in each of the column's cells, to type in them all at once) are in Find Action.

## Editing code blocks in their own language

Code blocks are colored in their language. To edit one with that language's help (completion, problems, navigation, quick-fixes), put the caret in it, press {{action:editor.showIntentionActions}} and choose **Edit Rust Fragment** (or the block's language), or use **Edit Code Fragment** from {{action:ide.findAction}}. The block's code opens in a tab of its own, as a file of its language, without the block's indentation. What you type there goes back into the block as you type, indented as it was, and changes you make in the block show in the fragment's tab. Close the tab when you're done. The language is the block's first word after the fence (`rust`, `ts`, `python`, `json`, `sh`…).

## Running commands from code blocks

A shell code block (` ```sh `, `bash`, `zsh`, `shell` or `console`) gets a ▶ in the gutter beside each command, and one on its first line that runs all of them in turn. In a `console` block only the lines starting with `$ ` are commands; the others are output. A command continued with `\` on the next lines is run whole.

Clicking ▶ (or {{action:run.runContext}} on the line) runs the command as it's written (spaces in quotes kept) through your shell, in the document's folder, as a **Shell Command** configuration you can save and change in Edit Configurations. In Settings ▸ Languages & Frameworks ▸ Markdown, **Run commands from** chooses the document's folder or the project's, and **Detect commands that can be run right from Markdown files** turns the ▶s off; each project's windows keep their own. A block's ▶ runs its commands in turn and stops at the first that fails; when your shell isn't a POSIX one (fish, csh), they run in `/bin/sh`.

## Reformat, wrapping and Fill Paragraph

{{action:editor.reformatCode}} formats a Markdown document as Settings ▸ Editor ▸ Code Style ▸ Markdown says:

- **Wrapping:** **Hard wrap at** (0, the editor's right margin), **Wrap long text** (off: Reformat Code doesn't wrap), **Wrap on typing**, **Wrap text inside block quotes**, **Keep line breaks inside text blocks** (on: only long lines are broken; off: a paragraph's lines are joined and filled again), **Insert block quote arrows** (a quote's lines without `>` get one), **Format tables** and the **Table style** (Aligned, Compact or Tight).
- **Blank lines:** around headings, around block elements (code blocks, tables, rules, HTML), and between paragraphs (the most kept).
- **Spaces:** exactly one between words, after a heading's `#`s, after a list marker and after a quote's `>`.

Code blocks (in quotes and list items too), HTML, front matter (`---` YAML and `+++` TOML), `$$` math, setext headings and link definitions are left as they are, and so are tables and headings inside quotes and list items. A file's line endings, and whether it ends with a newline, are kept. Reformatting a selection ({{action:editor.reformatCode}} with text selected) formats only the blocks the selection touches: whole paragraphs, lists, quotes or tables. With **Wrap on typing** on, a line breaks as you type past the margin, the next line starting where a list item's text starts or with a quote's `>`.

{{action:editor.fillParagraph}} (in the Edit menu) joins the paragraph at the caret (or the list item, or the quote's paragraph) and fills it to the margin, whatever **Wrap long text** says.
