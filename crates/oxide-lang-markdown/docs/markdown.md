---
id: markdown
title: Markdown
group: Languages
order: 60
summary: Markdown documents: headings in Structure and breadcrumbs, sections that fold, links to files and headings that complete, navigate, find and rename, the preview with images, quotes, tasks and HTML, kept level with the editor, and lists and tables that keep their shape as you type.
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

- **Images** from files beside the document (PNG, JPEG, GIF, WebP, BMP, ICO and SVG), at their own size or the size an `<img>` asks for, and no wider than the preview. Images on the same line (badges) sit side by side. An image that isn't found, or one on the web, shows its alt text in a box: images aren't downloaded.
- **Block quotes**, with a bar down their side for each level.
- **Task lists**: `- [ ]` and `- [x]` items with checkboxes.
- **HTML** written in the document: images, line breaks, bold, italic, struck-out and underlined text, code and keys, links, headings, paragraphs (and centring with `align="center"`), rules, lists and quotes. Comments and other tags aren't shown; their text is.
- **Strikethrough** (`~~text~~`), **footnotes** and tables, and code blocks coloured by their language, with diagrams drawn.

**Links in the preview** work too: a web link opens in your browser, a link to another file opens it in the editor (at the heading its `#anchor` names), and a link to a heading in the same document scrolls the preview to it.

**The preview scrolls with the editor**, keeping the text at the top of the editor at the top of the preview. To turn that off, clear **Sync scroll in the editor and preview** in Settings ▸ Languages & Frameworks ▸ Markdown.

## Lists and tables as you type

These are the Smart Keys in Settings ▸ Editor ▸ Smart Keys ▸ Markdown, all on to start with.

**Lists:**

- **Enter** in a list item starts the next item, with the same bullet, the next number, or an empty task box. In the middle of an item, the text after the caret goes to the new item. On an empty item, Enter takes its bullet off and ends the list. In a block quote, Enter starts the next line with the quote's `>`.
- **Backspace** just after a bullet takes the bullet off, leaving the item's text.
- **Tab** at the start of an item moves it in under the item before it (a numbered item starts its own list at `1.`); **⇧Tab** moves it out a level.
- **Renumber list when typing** numbers a list's items again as you add or take away items. **List numerating** chooses how: **Sequentially** (1., 2., 3.), **With '1.'** (every item 1.), or **With previous number** (each new item the number before it).

**Tables:**

- **Reformat table when typing**: the columns line up again as you type in a cell, each padded to its widest cell and aligned as its delimiter row says (`:--`, `:-:`, `--:`).
- **Tab** goes to the next cell and **⇧Tab** to the one before; Tab in the last cell adds a row.
- **⇧Enter** adds a row under the caret's.
- **Enter** inside a cell writes `<br/>`, a line break the rendered table keeps (with **Insert HTML line break** off, Enter starts a new line).
