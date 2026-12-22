---
id: editor
title: The editor
group: Editing
order: 20
summary: Typing, selecting and multiple carets, line operations, comments, folding, soft wrap, sticky lines, the minimap, inlay hints, bookmarks, the file's format, editor tabs and splits, and files changing on disk.
---
The editor is where you read and change files. Its keys and behavior follow IntelliJ's on macOS. This page covers editing itself; [Code completion](doc:completion), [Code actions and refactoring](doc:code-actions) and [Find and replace](doc:find-replace) have pages of their own.

## Typing and moving the caret

- **Moving:** the arrow keys move the caret; with ⌥ they move by word, and with ⌘ to the start or end of the line ({{keys:moveToBeginningOfLine}}, {{keys:moveToEndOfLine}}) or of the file ({{keys:moveToBeginningOfDocument}}, {{keys:moveToEndOfDocument}}). Home goes to the line's first non-blank character, then to the start of the line.
- **Brackets and quotes in pairs:** typing `(`, `[`, `{` or `"` adds the closing one after the caret, where only space or a closing bracket follows. Typing the closing one steps over it, Backspace between an empty pair deletes both, and Enter between a pair puts the closing one on a line of its own. Typed with text selected, they surround it instead. Each language says which characters pair (single quotes and backticks too in many; none in plain text). Turn them off in **Settings ▸ Editor ▸ Smart Keys**.
- **Indenting:** Tab, Enter and Backspace follow the file's indent: Enter after an opening brace indents the new line, and Backspace in a line's leading spaces removes one indent step. The indent the file uses shows in the status bar (see [File format in the status bar](doc:editor#file-format-in-the-status-bar)).
- **Deleting:** {{action:deleteWordBackward}} deletes back to the start of the word, and {{action:deleteWordForward}} on to its end.
- **Virtual space:** with **Settings ▸ Editor ▸ General ▸ Virtual Space ▸ Allow placement of caret after end of line** on, the caret can stand past the end of a line, as in IntelliJ: → goes on past the end, ↑ and ↓ keep their column on shorter lines, and a click past a line's end puts the caret there. Typing there fills the line with spaces up to the caret; Backspace there steps back without deleting.
- **CamelHumps:** with **Settings ▸ Editor ▸ Smart Keys ▸ Use "CamelHumps" words** on, moving and deleting by word stop at the humps of a name, as in IntelliJ: `parseHTTPRequest` is `parse`, `HTTP` and `Request`, and `my_var_name` stops at each underscore. The **in Different "CamelHumps" Mode** actions (Move Caret to Next or Previous Word, with selection or without, Delete to Word Start or End) do the other: by humps with the setting off, whole words with it on. They have no keys in the default keymap; give them some on the [Keymap](doc:keymap) page (some of the predefined keymaps bind them to ⌃← and ⌃→).
- **Undo and redo:** {{action:undo}} and {{action:redo}}. Commands that change several places at once (a rename, Replace All, a reformat) undo in one step.
- **New lines:** {{action:editor.startNewLine}} starts a new line below the caret's, wherever the caret is on its line, and {{action:editor.startNewLineBefore}} one above it; both indent it. In a plain text box (a commit message), {{keys:editor.startNewLine}} is an ordinary new line.
- **Complete Current Statement:** {{action:editor.completeStatement}} closes the brackets the line leaves open and ends the statement (with `;` in languages that use one), putting the caret at its end. A statement starting with a word that takes a block (`if`, `fn`, `for`…) gets its braces, the caret inside them. On a line that's complete already, it starts a new line.
- **Clipboard:** {{action:cut}}, {{action:copy}} and {{action:paste}}. Copy with nothing selected copies the line; pasting that goes in above the caret's line, as a whole line. Several lines pasted in code move to the caret line's indent, keeping their own indents relative to each other. **Edit ▸ Paste Special** has {{action:editor.pasteFromHistory}}, which lists what you've copied in editors (newest first) to paste one, and {{action:editor.pasteSimple}}, which pastes the text exactly as it is.
- **Moving by page and paragraph:** {{action:editor.moveToPageTop}} and {{action:editor.moveToPageBottom}} put the caret on the first or last line in view, keeping its column; {{action:editor.moveToPageTopWithSelection}} and {{action:editor.moveToPageBottomWithSelection}} select as they go. **Move Caret to Next Paragraph** and **Previous Paragraph** go to the blank line after or before the paragraph the caret is in (with selection too); they have no keys until you give them some on the [Keymap](doc:keymap) page.
- **Scrolling to the caret:** {{action:editor.scrollToCenter}} scrolls so the caret's line is in the middle of the editor.
- **Going to a line:** {{action:editor.gotoLine}} (**Navigate ▸ Line/Column…**) asks for `line` or `line:column`. {{action:ide.back}} takes you back afterwards.

## Selecting text

- **With the mouse:** drag to select. Double-click selects a word, triple-click a line. ⇧-click extends the selection to where you click. With CamelHumps on, a double-click selects the hump under the mouse (**Settings ▸ Editor ▸ General ▸ Mouse Control ▸ Honor "CamelHumps" words settings when selecting on double click**).
- **With keys:** add ⇧ to any caret movement to select as you move. {{action:selectAll}} selects the whole file.
- Selections have rounded corners, and turn gray while the editor or its window doesn't have the focus.

## Extend and shrink selection

{{action:editor.extendSelection}} selects the word at the caret, then the expression, statement or block around it, growing a step each time you press it. {{action:editor.shrinkSelection}} goes back a step. Both follow the structure of the code, from the language's grammar. They're in the **Edit** menu.

## Multiple carets

You can edit in several places at once. The commands are in **Edit ▸ Multiple Carets**:

| To | Do this |
|---|---|
| Add a caret, or remove one | ⌥⇧-click |
| Add a selection, keeping the others | ⌥⇧-drag |
| Add a word as a selection | ⌥⇧-double-click |
| Select a column | ⌥-drag |
| Add another column (rectangular) selection | ⌥⇧⌘-drag |
| Select the word at the caret, then each next occurrence | {{action:editor.selectNextOccurrence}} |
| Unselect the newest occurrence | {{action:editor.unselectPreviousOccurrence}} |
| Select every occurrence | {{action:editor.selectAllOccurrences}} |
| Skip this occurrence and select the next one instead | {{action:editor.findNext}}, after selecting occurrences |
| Put a caret at the end of each selected line | {{action:editor.addCaretsToLineEnds}} |
| Add a caret above or below | {{action:editor.cloneCaretAbove}}, {{action:editor.cloneCaretBelow}}, or tap ⌥, then hold it and press ↑ or ↓ |
| Turn column selection on or off | {{action:editor.toggleColumnMode}} |

- **What works at every caret:** typing, deleting, new lines, Tab, caret movement, Duplicate and Delete Line, completion and the input method. Each command undoes in one step that restores every caret.
- **Copy and paste:** copying takes every selection, a line each. Pasting as many lines as there are carets puts one line at each caret.
- **Occurrences** match whole words when the selection is a word, and wrap round the end of the file.
- **Column selection** past the end of short lines puts their carets at the column; typing there pads those lines with spaces. In Column Selection Mode, ⇧ with the arrow keys grows a block, and a plain drag selects columns (⌥-drag then selects normally).
- Carets that meet merge into one. Escape goes back to a single caret.

![Every occurrence of `state` selected with a caret of its own after Add Selection for Next Occurrence, ready to be changed at once](screenshot:multiple-carets)

## Line operations

| Command | What it does |
|---|---|
| {{action:editor.duplicateLine}} | copies the selection, or the caret's line, just after it |
| {{action:editor.deleteLine}} | deletes the lines the selection or caret is on |
| {{action:editor.moveLineUp}} / {{action:editor.moveLineDown}} | moves the lines up or down past the next line |
| {{action:editor.moveStatementUp}} / {{action:editor.moveStatementDown}} | moves the whole statement, function or item at the caret past its neighbor; where the language has no grammar, it moves the line |
| {{action:editor.joinLines}} | joins the selected lines, or the caret's line with the next: the line break and indent become one space, and a comment marker on the joined line goes when the line before is a comment too |
| **Fill Paragraph** (Edit menu) | in a comment, joins the comment's paragraph at the caret (the lines around it with the same indent and the same marker, so `///` and `//` stay apart, up to blank lines) and wraps it again at the right margin; in a plain-text file, the paragraph. Code is never filled. A language may fill its own way (its page says so) |
| {{action:editor.toggleCase}} | makes the selection (or the word at the caret) upper case, or lower case if it has no lower-case letters |
| **Sort Lines** / **Reverse Lines** (Edit menu) | sorts the selected lines, or reverses their order; with nothing selected, the whole file's. One undo step |
| **Transpose** (Edit menu) | swaps the characters either side of the caret and moves past them; at the end of a line, its last two |
| {{action:editor.autoIndentLines}} | indents the selected lines (or the caret's) by the brackets the line above leaves open, a level less for a line starting with a closing bracket, as Enter would; {{action:editor.reformatCode}} is the language-aware way |
| {{action:editor.moveElementLeft}} / {{action:editor.moveElementRight}} | swaps the element at the caret in a comma-separated list (an argument, a parameter, an array's item) with the one before or after it; the caret goes with it |

Duplicate, Delete, Join and Toggle Case are in the **Edit** menu; Move Line and Move Statement in the **Code** menu.

## Commenting code

- {{action:editor.commentWithLineComment}} comments the selected lines (or the caret's line) with the language's line comment, at their common indent, and moves the caret down a line when nothing is selected. Pressing it on lines that are all commented uncomments them. For a language without line comments, it wraps each line in block comments.
- {{action:editor.commentWithBlockComment}} wraps the selection in a block comment, or unwraps it if it's one comment already. With no selection it inserts an empty block comment with the caret inside.

Each language supplies its own comment syntax. Both commands are in the **Code** menu.

## Code folding

Folding hides a block so you see the code around it. The commands are in **Code ▸ Folding**:

| Command | What it does |
|---|---|
| {{action:editor.collapseRegion}} | folds the innermost block at the caret; again, the block around it |
| {{action:editor.expandRegion}} | unfolds the fold on the caret's line |
| {{action:editor.collapseAllRegions}} | folds every block in the file |
| {{action:editor.expandAllRegions}} | unfolds everything |
| {{action:editor.collapseRegionRecursively}} | folds the block at the caret and every block inside it |
| {{action:editor.expandRegionRecursively}} | unfolds the block at the caret and everything inside it |
| **Expand to Level ▸ 1 to 5** | in the block at the caret, opens that many levels and folds the ones deeper |
| **Expand All to Level ▸ 1 to 5** | the same for the whole file: at level 1 the top-level blocks (a module's functions, a class) are open and everything inside them folded |
| **Expand Doc Comments** / **Collapse Doc Comments** | unfolds or folds every doc comment in the file |
| {{action:editor.collapseSelection}} | folds the selected lines under the first of them |
| {{action:editor.gotoCustomRegion}} | lists the file's custom regions, to go to one |

- **The gutter:** with the mouse over the gutter, ▾ marks every block you can fold; click it to fold. A folded block shows ▸; click it to unfold. **Settings ▸ Editor ▸ Code Folding ▸ Show fold arrows** can show the ▾ arrows **Always** instead, and turning off **Show code folding outline** removes the arrows' column (blocks still fold from the keyboard and the **Folding** menu).
- **What folds:** blocks that span lines, runs of comments and imports, and anything else the language or its language server marks as foldable. So do **custom regions**: a comment starting `region` (with a name after it, if you like) and a later one starting `endregion`, such as `// region Helpers` … `// endregion`; regions nest. C#'s `#region` and NetBeans' `<editor-fold desc="…">` work too. A multi-line signature stays in view: a block folds from its opening line.
- **A folded block** shows as a chip on its first line, such as `{...}`. Click the chip to unfold it. If there's an error inside, the chip turns red.
- **Moving past folds:** ↑, ↓ and the page keys skip over folded lines; ← and → jump across a fold. A caret that lands inside a fold some other way (a search, a go-to) opens it.
- **Remembered:** folds are kept per file, and reopening a file folds the same blocks again.
- **Folded by default:** the first time a file opens, **Settings ▸ Editor ▸ Code Folding ▸ Fold by Default** folds its **Imports** and **File header** (a comment at its top, such as a license; both on by default), its **Documentation comments** and its **Custom folding regions** (both off). This works where the file's language server says which blocks are which; a block holding the caret stays open. After that, the file opens as you left it.

## Soft wrap

**View ▸ Soft-Wrap** ({{action:editor.toggleSoftWrap}}) wraps long lines at the editor's width in the current editor, instead of scrolling sideways. Lines break at the last space that fits, and the wrapped rows are indented to the line's own indent. ↑ and ↓ move by rows on screen. Line numbers show on each line's first row only.

Some files open wrapped: those matching **Settings ▸ Editor ▸ General ▸ Soft-wrap these files**, a list of name patterns separated by `;` (documentation and plain-text files by default).

## Sticky lines

As you scroll into a block, its first line sticks to the top of the editor, one line for each level you're inside, so you can see where you are. When the block ends, its header scrolls away with it. Click a sticky line to go to it. Right-click them for **Configure Sticky Lines…**, **Disable for** the file's language, or **Disable**.

Which blocks get headers depends on the language (functions, types, loops and the like). Turn sticky lines off, or change how many can stack (up to 10; 5 by default), in **Settings ▸ Editor ▸ General ▸ Sticky Lines**, where **Not for these languages** lists the languages turned off.

## The minimap

The minimap, between the text and the scrollbar, draws the whole file in miniature, in its syntax colors. A lighter slider covers the part on screen: drag it to scroll, or click elsewhere in the minimap to jump there.

**View ▸ Minimap** ({{action:editor.toggleMinimap}}) shows or hides it in every editor. The setting is **Settings ▸ Editor ▸ General ▸ Show the minimap**.

## Inlay hints

Inlay hints are small gray labels the language server adds to the code: the types of variables and expressions, and the names of parameters before arguments. They aren't part of the text: the caret steps around them, and they move with the text as you type until the server sends fresh ones.

Turn them off in **Settings ▸ Editor ▸ Inlay Hints ▸ Show inlay hints**. A language may have settings of its own for which kinds of hints show.

## Usages and authors over declarations

Over each function, type, field and other declaration the Structure window lists, a line shows how many places use it ("3 usages", as the language server counts them) and who wrote most of it, from Git's blame ("Ann Lee +2" when two others changed it too). The author is shown once for each commit: over the first declaration that commit wrote most of, so a file written in one go has its author once, at the top, and a later change shows its author where it is. Click the usages to find them, or the author to show blame for the file; click the author again to hide it.

Usages are counted for what's on screen once the language server has loaded the project, and again a moment after you stop typing. The caret goes over these lines; they aren't text.

Over a trait, an interface, a protocol or an abstract class, and over their members, the line also says how many implementations it has ("2 implementations", from the language server); click it to go to them, as {{action:editor.gotoImplementation}} does.

Turn each off in **Settings ▸ Editor ▸ Inlay Hints**: **Show usages over declarations**, **Show authors over declarations** and **Show implementations over declarations**.

## Breadcrumbs

The left of the status bar shows where you are: the project, the folders and the file, then the code around the caret (the function inside the type inside the module, for example). Click a crumb to list what's inside it and jump there. See [Breadcrumbs](doc:navigation).

**Settings ▸ Appearance & Behavior ▸ Appearance ▸ Navigation bar** chooses where they show: **In status bar** (the default), **Top** (a bar of their own under the title bar, its popups opening downwards), or **Don't show**. **Show breadcrumbs in the status bar** turns them off there too.

**Jump to Navigation Bar** ({{action:ide.jumpToNavigationBar}}) opens the last crumb's list (what's around the caret) from the keyboard: ↑↓ and Enter choose, Esc closes. With the bar hidden, the list opens at the top of the editors.

## A language's toolbar

Some languages put a toolbar at the top of their files' editors, above the text (it stays put as the text scrolls): buttons to run what the file holds, choices such as the environment it runs with, and links to files it uses. Each editor has its own, so a file split in two shows it in both. Rest the pointer on a button for its name; a choice opens a menu with the current one ticked.

## Bookmarks

A bookmark marks a line so you can come back to it.

- {{action:editor.toggleBookmark}} adds a bookmark on the caret's line, or removes it. A bookmark icon shows in the gutter.
- {{action:ide.showBookmarks}} lists every bookmark in the project. Type to filter the list, and press Enter to go to one.

Bookmarks move with the lines as you edit, follow files you move or rename, and are remembered with the project. Both commands are in **Navigate ▸ Bookmarks**.

## Recent files

{{action:ide.recentFiles}} (**View ▸ Recent Files**) lists the files you've had open recently. Type to filter, and press Enter to open one.

## File format in the status bar

The right of the status bar shows the current file's format. Each part is a button:

- **Position** (`13:19`): the caret's line and column. Click it to go to a line (the same as {{action:editor.gotoLine}}).
- **Line separator** (`LF`): LF, CRLF or CR. OxIDE keeps the file's own separator when it saves. Choose another to convert the file; the change saves like any edit.
- **Encoding** (`UTF-8`): UTF-8 with or without a byte-order mark, or UTF-16 (little- or big-endian). OxIDE keeps the encoding when it saves; choose another to convert the file. A language can add a binary format its files come in, edited as text: such a file shows the format's name here, saves in it, and converts to or from it in the same menu; its language's page says which. Files in other encodings don't open yet.
- **Indent** (`4 spaces`): detected when the file opens: tabs if most indented lines start with a tab, otherwise the most common step of 2, 4 or 8 spaces. Choose another to change how Tab, Enter and Backspace indent in this file; this doesn't change the file's text.

New files, and files whose indent can't be detected, use **Settings ▸ Editor ▸ Code Style ▸ Indents** (**Indent with**, **Indent size**, and **Detect and use existing file indents**). These settings can differ per project. Each language also has a page of its own under **Settings ▸ Editor ▸ Code Style** (as in IntelliJ): its **Tabs and Indents** (**Indent with** and **Indent size**, over the general ones) and **Wrapping** (**Hard wrap at**: the right margin's column for its files, over the one in Appearance). EditorConfig still has the last word.

**By language** on the same page gives a language its own indent, one entry per line: the file extension (or a file's whole name), a colon, then `tabs` or `spaces` and the size, such as `go: tabs 4`, `md: spaces 2` or `Makefile: tabs 8`.

### EditorConfig

With **Enable EditorConfig support** on (the default), a project's [`.editorconfig`](https://editorconfig.org) files set a file's style, over the settings above. OxIDE reads the `.editorconfig` in the file's folder and those above it, nearer ones winning, up to one that says `root = true`, and applies:

- `indent_style`, `indent_size` (or `tab`) and `tab_width`: the indent, over detection too;
- `trim_trailing_whitespace`: whether trailing spaces go when the file is saved;
- `insert_final_newline`: whether the file ends with a line break when it's saved (`false` takes any away);
- `max_line_length`: the file's right margin.

`end_of_line` and `charset` don't change a file that already exists: OxIDE keeps its line separator and encoding. A file's `.editorconfig` is read when it opens.

## Editor tabs

Each open file is a tab, and tabs stay open until you close them. To keep their number down, set **Settings ▸ Editor ▸ General ▸ Editor Tabs ▸ Tab limit** (0, the default, is no limit; IntelliJ's is 10): past it, the tab you looked at least recently closes as another opens; pinned tabs and ones with unsaved edits stay. The selected tab shows its close button; on any other, hover over it and it widens to show one. A dot marks a tab with unsaved changes, and when two open files share a name, their tabs show their folders too. Hover over a tab to see the file's full path.

- **Switching:** click a tab, or use {{action:editor.nextTab}} and {{action:editor.previousTab}}.
- **Closing:** {{action:editor.closeTab}}, a tab's ×, or a middle-click on the tab. Closing saves the file and selects a neighboring tab. {{action:ide.reopenClosedTab}} opens the last tab you closed again, with the caret where it was; press it again for the one before.
- **Pinning:** **Pin Tab** ({{action:editor.pinTab}}, also in the tab menu and **Window ▸ Editor Tabs**) keeps a tab at the left, with the other pinned ones. Its × becomes a pin; click the pin to unpin it. **Close Other Tabs**, **Close Unmodified Tabs** and closing to the left or right leave pinned tabs open; **Close All but Pinned** closes the rest.
- **The preview tab:** with **Settings ▸ Editor ▸ General ▸ Enable preview tab** on, a file clicked once in the Project view opens in a preview tab, its name in italics. The next file you preview replaces it, until you edit it, pin it or open it with a double-click. Space in the Project view previews the selected file whether the setting is on or not, keeping the focus in the tree.
- **Reordering:** drag a tab along the tab bar. Drag it onto another editor group to move it there.
- **Arranging tabs:** **Settings ▸ Editor ▸ General ▸ Editor Tabs** sets **Tab placement** (above the editor, below it, in a column at its left or right, or **None**: no tabs, switching files with Recent Files instead), what happens **When tabs don't fit in one row** (scroll the row sideways, squeeze the tabs narrower, or show multiple rows), the **Close button position** (at the right, shown on the current and the hovered tab; at the left, on every tab; or none, closing with the middle button, the menu or {{keys:editor.closeTab}}), **Sort tabs alphabetically**, and **Open new tabs at the end** (off, a file opens in a tab right after the current one).
- **⌥-click a close button** to close every other tab in the group instead (pinned ones stay).
- **The tab menu:** right-click a tab for **Pin Tab** (or **Unpin Tab**), **Close**, **Close Other Tabs**, **Close All Tabs**, **Close All but Pinned**, **Close Unmodified Tabs**, **Close Tabs to the Left** and **Close Tabs to the Right**; **Copy Path/Reference… ▸** (the paths the Project view's menu has, and **Copy Reference**); the split commands; **Open In ▸ Finder** and **Open In ▸ File Path ▸** (the file and each folder above it, to show one in the Finder); and **Local History ▸**.

## Splitting the editor

Split the editor to see two files side by side, or two parts of the same file:

- **Window ▸ Split Right** ({{action:editor.splitRight}}) and **Window ▸ Split Down** ({{action:editor.splitDown}}) show the current tab again in a new editor group beside or below. The tab menu also has **Split and Move Right** and **Split and Move Down**, which move the tab instead of copying it.
- **The same file in two groups** is one document: the text and undo history are shared, while each view has its own caret and scroll position.
- **Dragging a tab to an edge:** drag a tab onto the left, right, top or bottom edge of a group's editor (its outer quarter) and a highlight shows the half it would take; let go there to split that group, with the tab in the new half.
- **From the Project view:** {{action:editor.openInRightSplit}} (**Open in Right Split**) opens the selected file in the group to the right of the current one, splitting it if there's none.
- **Between two groups:** **Window ▸ Editor Tabs ▸ Move to Opposite Group** moves the current tab into the other group, and **Open in Opposite Group** opens it there too.
- **Moving between groups:** {{action:editor.nextSplitter}} and {{action:editor.previousSplitter}}, or click into the group you want. Files open in the group you used last.
- **Closing a group:** **Window ▸ Unsplit** ({{action:editor.unsplit}}), or close its last tab. **Window ▸ Editor Tabs ▸ Unsplit All** closes every group but the current one. With more than one group, each tab bar has a button at its right that closes all of its tabs.
- **Resizing:** drag the gap between groups, or use **Window ▸ Editor Tabs ▸ Stretch Editor to Left**, **Right**, **Top** and **Bottom** to move the nearest gap on that side a step (give them keys on the [Keymap](doc:keymap) page). Splits can nest: split a group again to divide it further.
- Diff, merge and agent chat tabs can't show twice, so splitting one moves it to the new group.

### A tab in a window of its own

**Open in New Window** ({{action:editor.openInNewWindow}}, also in the tab's menu) shows the current file in a window of its own, beside the IDE's: another view of it, as a split is, so the text and undo history stay shared. **Move Tab to New Window** (the tab's menu) moves the tab there instead, and dragging a tab out of the IDE's window and letting go does the same where you let go. The window holds an editor group like any other: open more files in it, drag tabs between it and the IDE's window, split it. Drag its header to move it and its edges to resize it; the × in its header closes its tabs (saving them) and the window. Closing its last tab closes it too.

The arrangement is remembered with the project: reopening it brings back its splits (their sizes and each group's tabs) and its editor windows, where they were.

## The mouse in the editor

- The pointer is an I-beam over the text, an arrow over the gutter, the scrollbar and sticky lines, and a pointing hand over a gutter icon (such as a run marker) or a link.
- **⌘-click** a name to go to its declaration. Holding ⌘ over a name underlines it as a link once OxIDE knows it leads somewhere. See [Navigation](doc:navigation).
- **Resting the mouse** on a name shows its documentation, and on a problem shows its message. See [Hover and Quick Documentation](doc:completion#hover-and-quick-documentation).
- **Dragging text:** press in the selection and drag it to move it; a caret shows where it will go. Hold ⌥ as you let go to copy it instead. Let go in another editor (a split, or another file beside this one) and it goes there, moved out of this one unless ⌥ copied it; let go on the Debug window's watches and it becomes a watch. Turn dragging off with **Settings ▸ Editor ▸ General ▸ Mouse Control ▸ Enable Drag'n'Drop functionality in editor**: a press in the selection then starts a new one.
- **⌥-click while a tooltip shows** (on a button, a gutter icon, anything with one) copies the tooltip's text to the clipboard.
- **Right-click** moves the caret (unless you click inside the selection) and opens the editor's menu: Show Context Actions, the clipboard, Find Usages, **Refactor ▸**, **Folding ▸**, **Go To ▸**, the run markers' Run and Debug, Reformat Code, Copy Path/Reference (with **Copy Reference**, {{keys:ide.copyReference}}: the file's path from the project's root and the caret's line, such as `src/main.rs:12`), **Open In ▸**, **Local History ▸** and **Git ▸**.
- **The scrollbar:** rest the mouse on it and a lens beside it shows the lines at that point of the file, with their numbers (over a problem's mark, the problem's message instead); turn it off with **Settings ▸ Editor ▸ General ▸ Appearance ▸ Show code lens on scrollbar hover**. Drag its thumb, or click the track to jump there. When lines are wider than the editor, a horizontal scrollbar shows at the bottom while you scroll sideways or move the mouse near it. The thumb doesn't show while the whole file fits. **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Show scrollbars** hides the scrollbars' thumbs; the marks for problems stay.

## Fonts and the caret

Set the editor's font size and line height in **Settings ▸ Editor ▸ Font**. They apply to every editor, diffs included. **Settings ▸ Editor ▸ General ▸ Caret blinks** turns blinking off.

## LightEdit

`oxide -e FILE` (or `--edit`) opens files in **LightEdit** mode, as IntelliJ's `-e` does: a window of their own with just the editor, without the project around them. Nothing of a project runs there (no language servers, version control, build tools or agents), the tool windows and run configurations are hidden, and nothing about the window is remembered. Editing, syntax colors, search and replace, and the rest of the editor work as usual. More files opened with `-e` join the same window; add `--wait` to use it as `$EDITOR` (the command returns once you close the files).

A banner over the editor says it's LightEdit; its **Open Project** opens the file's project in a window of its own, as `oxide FILE` would.

## Files changed on disk

OxIDE watches the project folder, so changes made by other programs (Git, a formatter, another editor) show up at once:

- **A file you haven't changed** reloads in place, changing only what changed on disk, so your caret, bookmarks and undo history are kept.
- **A file with unsaved changes** asks what to do, in the **File Cache Conflict** dialog: **Load File System Changes** replaces your text with the file's (one undo step brings yours back); **Keep Memory Changes** (the default, and Escape) keeps your text, which is then saved over the file.
- **A deleted file's tab closes**, unless it has unsaved changes. Then the tab stays, and saving it creates the file again.
- **New, removed and renamed files** appear in the Project view and in search straight away.

## Read-only files

Files outside the project, such as library sources you reach with Go to Declaration, open read-only: the status bar says so, and they're never saved. Diffs' old sides and consoles are read-only too.

A project file that's read-only on disk opens read-only as well. **File ▸ File Properties ▸ Toggle Read-Only Attribute** makes the file you're editing read-only (on disk too, so other programs see it) or writable again. It doesn't change files outside the project.
