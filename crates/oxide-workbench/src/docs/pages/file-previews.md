---
id: file-previews
title: File previews, tables and viewers
group: Editing
order: 25
summary: Rendered previews beside the editor for files whose language offers one, comma- and tab-separated files as editable tables, diagrams drawn in previews, and viewers for images, fonts, archives and binary files.
---
Some files read better rendered than as source. When a file's language offers a preview, its tab shows the text and the rendered result side by side, and the preview follows every change you make. Data files with values separated by commas or tabs open beside an editable table in the same way.

Which files have previews depends on the languages installed; see [Languages](doc:reference-languages). For live previews of user interfaces, built and run as you type, see [Live previews](doc:live-preview).

## Previews beside the editor

A file whose language offers a preview opens split in two: the editor on the left and the rendered document on the right, half each. Drag the divider between them to give either more room.

The preview renders headings at sizes by level, lists and task lists, emphasis and struck-out text, inline code, tables, block quotes, footnotes, images from files beside the document and from the web, and the HTML a document holds as far as OxIDE can draw it, and colors code blocks by their own language. It's drawn again as you type, so it always shows the text in the editor, saved or not. Only the parts you changed are redrawn, so typing stays fast in long documents.

Links in the preview open: web pages in your browser, other files in the editor, and a link to a heading in the same document scrolls the preview there. A language may keep its preview scrolled level with the editor; its page in the Languages group says so.

## The preview's layout and look

Settings ▸ Editor ▸ Previews sets how rendered previews (documents and diagrams) look, in every tab:

- **Preview layout**: **Beside the editor** (the default) or **Below the editor**. Open tabs turn at once.
- **Preview font size**: points added to the preview's text, which **Increase Preview Font Size**, **Decrease Preview Font Size** and **Reset Preview Font Size** (in {{action:ide.findAction}}) change too.
- **Custom CSS file** and **Custom CSS rules**: a style sheet, from the project's folder or a full path, then rules of your own after it. OxIDE draws previews itself rather than in a browser, so it takes only what it can draw from them: in a `body` rule, `font-size` (`px`, `pt` or `em`), `font-family` (the first family named), `color` and `background`; in a `code` or `pre` rule, `font-family` and `font-size`. Everything else in the style sheet is left out.

## Choosing what the tab shows

A previewed file's tab has a header across the top, as the image and font viewers do. On the left, a line about the file: what it is (for example, "Markdown · 1,939 words", "Mermaid · sequence diagram" or "SVG · 64 × 48"), a table's rows and columns, then its lines and size, updated as you type. On the right, three buttons choose the view; the one showing is highlighted, and each names its view when you hover it:

| View | What it shows |
|---|---|
| **Editor** | the source alone |
| **Editor and Preview** | both, side by side (the default); its icon shows the preview below the editor when the preview is set to go there |
| **Preview** | the rendered document alone, filling the tab |

The header stays in every view, with the editor or the preview below it, so nothing covers the editor's top right (where the problems count is). The preview isn't drawn while it's hidden.

## Diagrams in documents

In a preview, a code block written in a diagram language is drawn as the diagram itself: flowcharts, sequence diagrams, class and state diagrams, charts and more, depending on the languages installed. Diagrams are drawn in the theme's colors, and drawn again when you switch theme.

- **A diagram that can't be drawn** shows its source, with the reason in red under it, so you can fix the mistake.
- **Copying** from the preview keeps the diagram's source text.
- **Diagram files** of their own open with a preview of the diagram too.
- In the editor, [rendered doc comments](doc:completion#rendered-doc-comments) show a diagram's source as code.

A wide diagram is scaled down to fit the preview's width.

## SVG pictures

An SVG file opens as its XML, with the picture beside it, as a document's preview is. The picture is redrawn as you edit. A small picture (an icon) is drawn larger than its own size so you can see it.

## Shaders

A shader file whose language has a live preview opens with the shader drawn beside it, on a plane or a sphere, with its uniforms editable in a panel under the picture. Its language's page in the Languages group says which files are drawn and how.

## Images, fonts, archives and binary files

Files that aren't text open in a viewer in their tab instead of the editor. The line at the top says what the file is.

- **Images** (PNG, JPEG, GIF, WebP, BMP, ICO) are fitted to the tab when they're larger, and shown at their own size when they're not. Transparent parts show a checkerboard. **Zoom Out**, **Zoom In**, **Actual Size** (1:1) and **Fit** are the buttons at the right of the toolbar (rest the pointer on one for its name). Scrolling zooms in and out on what's under the pointer, with a mouse's wheel or a trackpad, and so does pinching on a trackpad. To have scrolling with two fingers on a trackpad move the picture instead, turn on **Trackpad scrolling moves images instead of zooming** in Settings ▸ Appearance & Behavior ▸ Appearance (a Magic Mouse counts as a trackpad). The buttons zoom keeping what's at the middle of the tab there. Once the picture is larger than the tab, drag it to move around it (the pointer becomes a hand); it stops with a little room past its edges.
- **Apple icon files** (ICNS) open as an image. One file holds the same icon at many sizes: the largest is shown first, and the menu in the toolbar picks another, named as macOS names them (`512×512@2x`), with an icon's dark, template or selected looks after the plain ones. The toolbar says the size in pixels and how that picture is stored.
- **Fonts** (TTF, OTF, TTC, OTC) open as a page in the font itself, in sections you can fold or open by clicking their titles: **Preview** (the alphabet in capitals and small letters, and the digits), **Example** (a sentence at sizes from 12 to 72), and **Repertoire** (every character the font has, each on a tile). The toolbar says the font's name and size. A collection (TTC) has a menu at the right of the toolbar to choose which of its styles to show. A variable font has a slider in the toolbar for each of its axes (weight, optical size, width, slant…), with the value beside it: the page is drawn at the values you choose.
- **Archives** (zip, jar, war, whl, nupkg, vsix, apk, epub, tar, tar.gz) list their files and folders, with each file's unpacked size.
- **Godot packs** (PCK) list their files the same way, and the line at the top says which version of the engine made the pack. A file that's encrypted, or that a patch removes or holds only the changes of, says so beside its size. A pack whose list of files is itself encrypted can't be listed without its key: the line at the top says how many files it has, over its bytes in the hex view.
- **Any other file that isn't text** opens in a hex view: each row is the offset, 16 bytes in hexadecimal, and those bytes as ASCII. You can select, copy and search in it, but not edit it. For a file larger than 4 MB, the first 4 MB are shown.
- **A file its viewer can't read** (a broken image, font or archive, or an empty one) still opens: the line at the top says what was wrong, and the file's bytes are shown in the hex view.

Viewers aren't reopened with the project's other tabs when you open it again.

**Jump to External Editor** ({{action:images.editExternally}}) opens the image in its tab, or the image selected in the Project view (where it's also in the right-click menu), in another program for editing. Choose the program in Settings ▸ Editor ▸ Images ▸ **External editor**: a program's path, or on macOS an app's (`/Applications/Preview.app`). Left empty, the image opens in the system's default program for it.

## Images a file names

With the caret on the path of an image in a file (an `src="…"`, a stylesheet's `url(…)`, a Markdown image), {{action:editor.quickDefinition}} shows the image in a popup, with its size in pixels, its type and how big the file is. The path is read from the file's folder, or from the project's folder when it starts with `/`.

## Dropping files into the editor

Drag a file from the Project view, or from another app, onto an editor. If the file's language knows what to make of it, that goes in where you let go: in an HTML file, a tag for it, and in Markdown, a link to it. Otherwise the file opens in a tab of its own, which is also what happens when you drop a file from another app elsewhere in the window. On the Project view, it's [copied into the project](doc:project-view#dragging-files-between-apps).

## Tables for comma- and tab-separated files

A file of values separated by commas or tabs opens with its text on the left and the same data as a table on the right. Its view buttons are named **Text**, **Text and Table** and **Table**.

![A CSV file beside its table view: a row per line, a column per field, with Filter rows above](screenshot:table-view)

Both sides are the same file: a change in the table is written into the text at once, and a change in the text shows in the table. The file keeps its own style when the table writes it: its separator, its line endings and its quoting (values are quoted only where they need it). A table you haven't changed writes back exactly the same text.

- **The separator** is worked out from the file: tab-separated files by their extension, and comma-separated files from their first lines (commas, semicolons, tabs or `|`, whichever splits them evenly).
- **The header row** is guessed: a first row with no numbers, over columns that hold numbers or distinct values, is taken as the header. Without one, columns are called "Column 1", "Column 2" and so on.

## Editing in a table

| To | Do this |
|---|---|
| Select a cell | click it |
| Select a range | ⇧-click, or drag |
| Select whole rows | click or drag the row numbers |
| Move | the arrow keys (with ⇧ to extend the selection); Tab and ⇧Tab move across |
| Edit a cell | double-click it, or press Enter; typing replaces the cell's value |
| Finish editing | Enter, which also moves down; Escape cancels |
| Clear the selected cells | Backspace |
| Copy and paste | {{action:copy}} and {{action:paste}}, as tab-separated text, so cells go to and from spreadsheets |
| Undo and redo | {{action:undo}} and {{action:redo}}: the table shares the text's history, and each table change undoes in one step |

## Rows, columns and the header

Right-click in the table for:

- **Copy** and **Paste**;
- **Insert Row Above**, **Insert Row Below** and **Delete Rows**;
- **Insert Column Left**, **Insert Column Right**, **Rename Column…** and **Delete Column** (right-click a column's header to act on that column);
- **Use First Row as Header**, or **First Row Isn't a Header**, when the guess was wrong. Your choice is kept as you edit;
- **Export Table to Clipboard** and **Export Table to File**: see below.
- **Configure Format…** and **Format ▸**: see below.

## The file's format

The table reads the file as its text shows it: the language works out the separator, the quoting and the line endings, and writes edits back the same way. When the guess is wrong, or the file is written another way, right-click in the table:

- **Format ▸** offers the language's presets (for delimited files: CSV, TSV, pipe- and semicolon-separated) and **As the File Shows (Detected)**, which goes back to the guess.
- **Configure Format…** sets each part, as the language offers them. For delimited files: the value separator and the record separator (type `\t` for a tab, `\n` or `\r\n` for a line break), the quote character (empty: values are never quoted), how quotes inside values are escaped (doubled, or with a backslash), when values are quoted on writing (as needed, always or never), a NULL text (cells with exactly that text show as `<null>`), a prefix and suffix around each row, the start of comment lines (kept where they are, but not rows), whether the first row is the header (auto, yes or no) and whether to trim the space around values.

The format is kept for the file in the project's settings (**Settings ▸ Editor ▸ File Types ▸ Table formats**, a line per file), and the table reads the file again with it at once.

## Large files

A large file (over 4 MB) is read into its table in the background, so typing in its text never waits for it: the table catches up a moment later. Editing a cell writes only that row's text, in place, however large the file (a cell's edit in a 100 MB file takes a few milliseconds); inserting or deleting rows or columns, or changing the header, writes the whole text, as before.

## Exporting a table

**Export Table to Clipboard** and **Export Table to File** (in the table's right-click menu) write the whole table, its header and every row, in another format: **CSV**, **TSV**, **Markdown** (a table), **HTML Table**, **JSON** (an array of objects, one per row, keyed by the columns' titles) or **SQL Inserts** (an `INSERT` statement per row into a table named after the file; empty values are `NULL`, numbers aren't quoted). Without a header the columns are titled Column 1, Column 2, …. Export Table to File asks where to save it, named after the file.

Sorting and filtering change only what the table shows: the export has every row in the file's order.

## Sorting, filtering and resizing a table

- **Sort:** click a column's header to sort by it, ascending; click again for descending, and a third time to go back to the file's order.
- **Filter:** type in the field above the table to show only the rows that contain the text.
- **Resize:** drag the right edge of a column's header.

Sorting and filtering change only what the table shows, never the order of rows in the file.

## Limits of tables

The table reads the whole file again after each change to the text, which is quick for the files people edit by hand (thousands of rows) but slow for very large exports. Lines starting with `#` are read as rows, not comments.
