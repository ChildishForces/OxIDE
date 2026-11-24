# The workbench (`oxide-workbench`) and the app (`oxide`)

The IDE frame, built on `kit` (D-074). It never names a language: tool windows, highlighters and status segments are **contributions**. Generic ones come from the app, language ones from Language Profiles (D-070).

```text
┌──┬───────────┬──────────────────────────┬───────────┬──┐
│  │           │ tabs                     │           │  │
│s │  left     │ editor                   │  right    │s │
│t │  tool     │                          │  tool     │t │
│r │  windows  │                          │  windows  │r │
│i ├───────────┴──────────────────────────┴───────────┤i │
│p │ bottom tool windows                              │p │
├──┴──────────────────────────────────────────────────┴──┤
│ status bar                                              │
└─────────────────────────────────────────────────────────┘
```

## Layout

- **Docking areas.** Three `kit` splits (`split`, D-073), nested:
  - `(left | (editors | right)) / bottom`, between the stripes: the bottom tool windows span all three columns and push them up (D-128).
  - The left column is `left / left split` (D-220): IntelliJ's second group of left tool windows (Structure) sits under the first (Project, Commit). Either fills the column alone; both share it, in equal halves at first (D-221). Dragging the divider sets the lower one's share of the column; when the column's height changes, both keep their shares (D-222). The share is what's remembered.

  Each area's pane is the split's sized, collapsible side, so showing or hiding an area slides it (180 ms). The splits are assembled inside-out with `WidgetTree::detach`.
- **Tool windows.** A `ToolWindow` has an id, title, `Anchor` (left, bottom, right, or `LeftSplit`: the left column's lower half, D-220), a stripe icon (with a short label as the fallback), optional keys, `open` at start, a `content` builder, and an optional `title_accessory` builder: a widget placed in the header after the title, with the header's height and the width left (D-130; the Terminal's session tabs).
  - Its content is wrapped in a header (its title, 13 px bold, D-189) and put in its area's deck.
  - An area shows one tool window at a time; the others are `set_hidden`.
  - Its toggle action is `toolwindow.<id>`. Keys are bound, it's listed in View › Tool Windows, and Find Action finds it.
- **Toggle (IntelliJ):**
  - if the tool window isn't shown, or is shown but not focused, the action shows it and focuses its first focusable widget;
  - if it's shown and focused, it hides the area and focuses the editor;
  - ⌘⇧F12 hides all.
- **Tool windows' headers over their trees (D-223, D-227).** A tool window whose body is a `TreeView` (Project, Structure) lays its header over the body: the rows start below it (`TreeView::set_inset_top`) and scroll up under it. By default the header is opaque (a `Panel` on its own layer, `over_content`, so the rows' text can't draw over it) with a hairline (`theme::SHELL`, the editor's gutter hairline's colour, D-228) under it once the rows are scrolled down (`set_top_hairline`). **Settings ▸ Appearance ▸ Blur the edges of tool windows' content (experimental)** (`appearance.blur_panel_edges`, off) makes it a progressive backdrop blur (kit-spike's, D-138/D-139) and adds the same blur upside down at the foot, 28 px, drawn by the tree view itself (`set_foot`, D-224): its strength is the scroll left over its height (D-226), and the scrollbar is drawn after it, sharp over it. Rows scrolled into view by keys stay clear of both. Other tool windows keep their plain header. **Settings ▸ Appearance ▸ Show indent guides in trees** (`appearance.tree_indent_guides`, off) draws a faint vertical line under each expanded node's chevron, down through its children, in every tool window's tree, however deep it sits (D-229, D-237). Trees scroll sideways when rows are wider than the view (D-227): the horizontal bar shows while scrolling sideways, with the mouse near the bottom, and on a resize that leaves rows wider than the view.
- **Clipped rows in full (D-230).** In trees that opt in (`TreeView::expanding`: Project and the Find window, not Structure; D-240), moving the mouse over a row whose label runs past the view's right edge shows the whole row at once (icon and label) over it and past the edge, as RustRover's expandable items: a rounded box the shape of the selection's highlight, on its colour when selected, else outlined in `theme::SHELL` only past the edge (D-239, D-240). A selected row's highlight itself spans the whole row when it's wider than the view. `TreeView` answers `Widget::expansion`, and the tree shows an `ExpansionView` overlay that lets the mouse through to the row. Moving off the row, a click, a key or a scroll closes it.
- **Editor tabs (D-230, D-231).** A tab's tooltip is its file's full path (`~` for home). A right-click opens IntelliJ's tab menu (a kit `ContextMenu`), with the rows OxIDE does: Close (⌘W), Close Other Tabs, Close All Tabs, Close Unmodified Tabs (greyed when they don't apply), Close Tabs to the Left / to the Right (when there are any); Copy Path/Reference… ▸ Absolute Path, Path From Project Root, File Name; Split Right, Split and Move Right, Split Down, Split and Move Down; Open In ▸ Finder (Explorer, File Manager elsewhere; `oxide_ui::reveal_in_file_manager`); Local History ▸ Show History, Revert to Revision….
- **Header controls (D-241).** A tool window's header shows its controls on the right while it's hovered or focused (`WindowDelegate::hover_changed`): its own (`Controls::custom`, e.g. Project's Select Opened File, Expand All, Collapse All), then Options (⋮: Move To ▸ Left Top / Left Bottom / Bottom / Right, Hide) and Hide (—), either of which a window can turn off. Move To moves the content and the stripe button and is remembered per project. ⇧⎋ hides the focused tool window.
- **Context menus and file operations (D-244).** A right-click in the project tree selects the row and opens its menu (`TreeView::on_menu`): New ▸ File / Directory, Copy Path/Reference… ▸, Rename… (⇧F6), Delete… (⌫; not for the project folder), Open In ▸ Finder / Terminal. ⇧F6 and ⌫ act on the selection while the tree is focused, and the header's + (`project.new`) makes a file or folder in the selected folder. A right-click in the editor moves the caret (not inside the selection) and the workbench opens IntelliJ's editor menu (`EditorView::take_context_menu`, then `Workbench::show_editor_menu`), its rows greyed by the usual validation. Names are asked in the status bar's prompt (Rename's with the name selected without its extension, D-248). New File makes folders on the way and opens the file. Delete asks, closes them and moves the file or folder to the Trash (`oxide_ui::move_to_trash`, macOS only so far; elsewhere it deletes nothing).
- **Several files (D-251).** The Project tree selects several rows (⌘-click, ⇧-click, ⇧↑/⇧↓; `TreeView::multi_select`); its menu, ⌫, ⌘X, ⌘C, ⌘V and drops act on all of them (`TreeView::selected_paths`, without rows inside a selected folder); Rename on one.
- **Moving files (D-248).** Rename, Cut then Paste (⌘X, ⌘V in the tree, or the menu's rows) and dragging a row onto a folder (`TreeView::on_drop`; a file's row stands for its folder) all go through one move (`Workbench::start_move`): the files' open documents are saved; every running server that asks for it (`workspace.fileOperations.willRename`) is sent `workspace/willRenameFiles` and its edits are applied first (rust-analyzer: the `mod` line and `crate::` paths naming a moved module), waiting up to 1.5 s (`MOVE_WAIT`, the UI never blocks; `poll_move` in `will_draw` and `wake`); then the files move, and the servers get `workspace/didRenameFiles` and `didChangeWatchedFiles` (the files created and deleted). Open tabs follow their files in place, keeping their editor, text, caret and undo (`EditorArea::retarget`), along with which view is a document's primary, remembered folds and breakpoints; a changed extension reopens the file instead (its language may change). The analysis sees an editor whose path changed and closes the old URI and opens the new one. The files the edits changed are saved, so a build run then (rust-analyzer's check on save) sees the files as moved. Copy then Paste copies (folders whole); where the name is taken it asks for one, offering a free one (`main_copy.rs`). Not into itself, not over an existing file. The path of a cut or copied file goes on the system clipboard too.
- **Stripes.** A button per tool window (its tooltip: the window's name and shortcut, `Commit ⌘0`; D-164): left and right tool windows on their side's stripe, then the left split ones after a short line (IntelliJ's second group), bottom ones at the foot of the left stripe (IntelliJ's new UI). The left column slides in when the first of its two opens and out when the last closes (Hide All Tool Windows slides it out with both); while it shows, the other one slides in under or over it, or out, the one left growing to fill the column. An empty stripe is hidden. Buttons dispatch the toggle action; a click hides a shown tool window even when it isn't focused (keys focus it first), and a tool window with nothing focusable hides on any toggle (D-121). Each shows its tool window's icon centred in its highlight, at IntelliJ's stripe icon size (20, compact 16; Project, Problems, Find from `oxide_ui::icons`; the Rust profile's Cargo icon is intellij-rust's, D-120). Buttons are IntelliJ Islands' `StripeToolbar.Button.size`, 37×40 (compact 32×32), stacked with no gap; the highlight is the button less its icon padding (5,5,5,2 top, left, bottom, right; compact 4,5,4,3; mirrored on the right stripe), rounded 6 (compact 4) (D-188). While the window is in the background the buttons' icons and highlight are drawn at 0.55 opacity, as RustRover's (D-249; the workbench repaints both stripes when the window's focus changes).
- **Editor area** (`EditorArea`):
  - a `TabBar` over one `EditorView` per document, with only the selected one shown, so each keeps its caret, scroll and undo;
  - opening a file that's already open selects its tab;
  - closing **saves** a modified file (IntelliJ autosaves) and selects a neighbour;
  - duplicate names get their folder in the tab title;
  - modified dots update per tab.
  - editing essentials (D-251): ⌘/ and ⌥⌘/ comment with the language's syntax (`CommentContribution`, `EditorView::set_comment_tokens`); ⇧⌥↑/↓ move lines; ⌃⇧J joins lines; ⇧⌘U toggles case (all in the editor and `oxide-text`). ⌥↑/⌥↓ (Extend/Shrink Selection) and ⇧⌘↑/↓ (Move Statement) use the syntax tree (`oxide_syntax::selection_ranges`, `statement_swap`): the workbench works out the result, hands it to the editor (`prepare_selection`, `prepare_swap`) and sends the action again so the edit goes through the editor's action path; without a tree Move Statement moves the line. Bookmarks (F3) are kept by the workbench by file and line, drawn by the editor in the gutter's icon column and moved by its edits (`set_bookmarks`/`bookmarks`, synced each frame: an edited editor's moved marks win); ⌘F3 lists them and ⌘E lists recent files in `list_popup::ListPopup` (a titled `TreeView` with speed search). Both are remembered per project and follow moved files;
  - selections are drawn as RustRover's rounded ones (D-245), grey (`theme::EDITOR_SELECTION_INACTIVE`) while the editor or its window doesn't have the focus (D-247): each row runs from the selection's start to its end on that line, plus a character's width for a selected newline, and its corners are rounded (3 px) where the outline turns outwards, where the row above or below doesn't cover them; inward corners, where a neighbour runs on past a row's start or end, are filleted with the same radius (D-246: a ring quad whose inner edge is the arc, clipped to the corner's square; the rows' edges sit on device pixels so it meets them exactly). A row's corners depend on its neighbours, so the editor works out the selection's extent on every row in view and the rows just past it (`selection_spans`) before drawing; a row with mixed corners is drawn a quarter at a time, split on device pixels.
- **Coding agents** (`agents.rs` with `agents/log.rs` and `agents/panes.rs`, ADR 0014, D-259 to D-264, laid out as JetBrains Air's, the log as OpenIDEA's): the **Agent Sessions** window on the right (New Session, a split button whose ▾ picks the agent and offers Configure Agents…; the project, "Opened as project", with its sessions newest first, each with its agent's icon and how long ago ("2m", "4w") and a menu to Rename… or Delete…; Settings at the bottom, opening Settings ▸ Tools ▸ AI Agents), shown only while an agent is on. A chat's tab is its session's title with its agent's icon, spinning while the agent works. An empty chat centres the composer (the project above it; the agent, model and mode under it); then a header (the project, its branch, Review Code +a −r with ▾ for Undo All) sits over the transcript, and the composer is at the bottom. A session is a chat tab in the editor area. **Its log** (`agents/log.rs`, D-264) is a model of entries (your messages, replies, thoughts, tool calls with their times, permission requests, the plan, notes) shown as rows: two or more steps in a row fold into one line ("Edited 2 files · Ran 3 commands · Read 4 files +12 −3", shimmering with what's running while the agent works); a finished turn folds its work between your message and its last reply ("… · 2 messages +40 −3 1m 12s"), unless something in it failed or waits; opened, steps are lines (kind icon, title, +a −r, duration, ✓) that open to their diffs (Review, Undo) or output. Your messages are bubbles at the right; a turn's final reply is signed "14:05 · 1m 12s"; a working line ("Running a command… 11s") ends the log while the agent works. `Log::sync` rebuilds only rows whose inputs changed and streams a reply's text in place. References (issues, pull requests, commits linked on GitHub or GitLab) and artifacts (websites, documents written or named) show as pills above the composer, each a menu (Open, Copy, Add to Message). The **meters** under the composer show the context used, the account's limits the agent reports (`AgentContribution::limits`; Claude Code's 5-hour and weekly windows from the adapter's `_meta`), cost and time worked. The **Changes sidebar** (`agents/panes.rs`) sits at the chat's right (a split; shows once there are changes, Review Code toggles it): Whole Session or Last Turn, each file coloured by what happened to it with its +a −r, double-click for its diff, a menu to roll it back (confirmed), Rollback All. Then the queued prompts (each with ✕) and a composer box (attachment chips; the agent's slash commands as you type `/`; the field, where Enter sends, or queues while the session starts or the agent works, and ⇧Enter starts a line; + for an open file or a selection; ↑ to send, ■ to stop), with flat model and mode pickers and the context used under it. Review Code opens a diff tab per file. Add to Agent Chat (the editor's menu) puts the selection, else the file, on the last chat's prompt. Attachments go as ACP resource links, a selection as embedded text when the agent takes it. Undo and Review work from the agent's reported edits, whole-file or partial (`agents::revert`): an edit is swapped back only where it's found once, else it says the file changed since. Agents speak ACP (`oxide-acp`), one process each, started when needed; sessions are remembered in the project's state folder (`agents.json`) and loaded from the agent when reopened. The agents' file reads and writes go through the workbench (open editors first; Local History keeps what a write replaced); Review and Undo use the diffs the agent reports. Agents are contributions (`AgentContribution`: `oxide-agent-claude` for Claude Code, on by default; `oxide-agent-codex`, `-gemini`, `-opencode`, off by default), plus a custom agent whose name and command come from Settings; each has an `agents.<id>.enabled` setting. `agents::program_dirs`/`installed_or_npx` find their programs (`PATH`, Homebrew, nvm, `~/.local/bin`).
- **Title bar.** The project's name centred; the Git branch at the left (`branch_widget.rs`, D-257: a click opens the branches popup); the run widget at the right (ADR 0010).
- **Status bar.** Left: breadcrumbs (or a status message). Right: background work and problems, then the file's `line:column`, line separator, encoding and indent, then the profiles (see *File format in the status bar*).

## Actions (IntelliJ macOS keys)

| Action | Keys |
|---|---|
| `toolwindow.project` (Project) | ⌘1 |
| `toolwindow.problems` (Problems) | ⌘6 |
| `editor.closeTab` | ⌘W |
| `editor.nextTab` / `editor.previousTab` | ⌃→ / ⌃←, ⌘⇧] / ⌘⇧[ |
| `toolwindow.hideAll` | ⌘⇧F12 |
| `file.saveAll` | ⌘S |
| `ide.searchEverywhere` | ⇧⇧ |
| `ide.gotoFile` / `ide.gotoClass` / `ide.gotoSymbol` | ⇧⌘O / ⌘O / ⌥⌘O |
| `ide.findAction` (Search Everywhere's Actions tab) | ⇧⌘A |
| `editor.gotoDeclaration` (Declaration or Usages) | ⌘B, ⌘-click |
| `editor.gotoImplementation` / `editor.gotoTypeDeclaration` | ⌥⌘B / ⇧⌘B |
| `ide.back` / `ide.forward` | ⌘[ / ⌘] |
| `editor.quickDocumentation` / `editor.parameterInfo` | F1 / ⌘P |
| `editor.showIntentionActions` (Code menu) | ⌥↩ |
| `refactoring.rename` (Refactor menu) | ⇧F6 |
| `editor.showUsages` (Edit menu) | ⌥⌘F7 |
| `editor.findUsages` (Edit menu) | ⌥F7 |
| `editor.find` / `editor.replace` (Edit menu) | ⌘F / ⌘R |
| `ide.findInPath` (Find in Files, Edit menu) | ⇧⌘F |
| `ide.replaceInPath` (Replace in Files, Edit menu) | ⇧⌘R |
| `find.openInFindWindow` (in the popup) | ⌘⏎ |
| `editor.reformatCode` (Reformat Code, Code menu) | ⌥⌘L |
| `toolwindow.terminal` (Terminal) / `terminal.newSession` | ⌥F12 / ⌘T |
| `run.run` / `run.runContext` / `run.stop` (Run menu); `toolwindow.run` | ⌃R / ⌃⇧R / ⌘F2; ⌘4 |
| `editor.findNext` / `editor.findPrevious` | ⌘G, F3 / ⇧⌘G, ⇧F3 |
| `toolwindow.find` (Find tool window) | ⌘3 |

## Multiple carets (D-211)

IntelliJ's multiple carets and column selection (Edit ▸ Multiple Carets):
- **Adding them:** ⌥⇧-click adds a caret (or removes the one there); ⌥-drag selects a column, a selection per line clamped to short lines; ⌃G (Add Selection for Next Occurrence) selects the word at the caret, then each next match (whole words if it's a word, wrapping round); ⌃⇧G unselects the newest; ⌃⌘G selects all occurrences; ⌥⇧G puts a caret at the end of each selected line; Clone Caret Above / Below (no keys: IntelliJ's is a double-⌥ gesture).
- **Using them:** typing, deleting, new lines, tab, moves (each caret keeps its goal column), Duplicate and Delete Line work at every caret, as one undo step that restores every caret. Carets that meet become one; the newest is the primary (where the view follows and the input method composes). Copy takes every selection, a line each (or the carets' lines with no selection); pasting as many lines as there are carets puts one at each. Escape drops the others, keeping the newest.
- **More (D-213):** a completion goes in at every caret where the same prefix was typed (the snippet's tab stops stay with the primary). Column selection past short lines puts their carets in virtual space, at the column; typing pads those lines with spaces first. Column Selection Mode (⌘⇧8, Edit ▸ Multiple Carets) makes ⇧-moves grow a block of columns and a plain drag select columns (⌥-drag then selects normally). ⌥ tapped, then held, with ↑ / ↓ clones the caret above or below (IntelliJ's gesture). The input method composes at the primary and commits at every caret; Parameter Info follows the primary (as IntelliJ's).
- **How:** `Buffer` keeps the other carets beside `sel` (`extra`); `each_caret` runs a command at each, last in the text first, mapping the others through its edits. The editor draws every selection and caret (all blinking together) and its view state includes them, so each caret's rows repaint.

## Code folding (D-212)

IntelliJ's folding (Code ▸ Folding): ⌘- collapses the innermost block at the caret (again: the one around it), ⌘= expands the fold on the caret's line, ⌘⇧- collapses every block and ⌘⇧= expands all. (In a tree, ⌘= and ⌘- stay its Expand All / Collapse All: the editor's actions are tried first and aren't handled there.)
- **What folds (D-214):** the blocks the syntax tree gives for sticky headers (the language's scope kinds) that span lines, from their body (the `{` line, so a signature over several lines stays in view); kinds a language says fold on their own (Rust: block comments) and runs of kinds on consecutive lines (Rust: line comments, doc comments included, and `use` lines); and the language server's folding ranges where the tree has none starting on that line. Through `Scopes::blocks_in` plus `EditorView::set_fold_ranges`. The placeholder shows the last line after the `…` only when it's a closing delimiter (`}`, `*/`).
- **Remembered** per file in the project's state (the latest 300 files): reopening a file collapses its folds again once its blocks are known, those still matching one. A fold keeps its first line and hides the rest, through the closing line. As RustRover's, one chip shows the folded part: the opening delimiter ending the first line (taken out of the line), three dots, and the last line if it's only a closing delimiter: `{...}`, `/** ...*/`, or `...` for a run of comments or imports (D-216). A click on it opens it.
- **The gutter:** a column for fold markers before the code (14 px, only in editors with blocks): ▸ on a collapsed fold always, ▾ on every block while the mouse is over the gutter; a click folds or unfolds. Only the markers' cells repaint when the mouse comes and goes.
- **Moving:** Up, Down and the page keys go by the rows shown, over folds; Left and Right jump across one. A caret that ends up inside a fold some other way (a search, a go-to, an edit) opens it. Folds move with edits (a marker over the hidden text) and go when their lines merge.
- **How:** rows are lines with the folded ones left out (`oxide_text::Folded`: binary searches over the hidden ranges, so thousands of folds stay cheap). Every line-to-pixel conversion in the editor goes through it (`row_of`, `line_of_row`, `row_count`): drawing, hit-testing, scrolling, sticky headers, the minimap, the error stripe and the gutter's marks; the buffer's moves use the same map.

## Rendered doc comments (D-215)

IntelliJ's rendered view of doc comments: a doc comment's Markdown shown formatted in place of its lines (View ▸ Toggle Rendered View, ⌃⌥Q; View ▸ Render All Doc Comments for the file, again to show them all as text).
- **Which:** runs of lines with the language's doc comment prefixes (`Grammar::with_doc_comments`; Rust: `///` and `//!`, not `////`), and block doc comments (`with_doc_block_comments`; Rust: `/** */` and `/*! */`, middle lines' leading `*` dropped; D-216), through `Scopes::doc_blocks_in`, with the markers taken off.
- **How it looks** (RustRover's, D-216): a guide bar where the comment starts, then prose in the UI font and the muted green of doc comments, wrapped to the editor's width (list items hang under their text), bold, italics, inline code, links; code blocks on a darker background, coloured by the language (`set_doc_styler`); rules; a blank row between blocks. No line numbers on its rows; a pencil in the gutter on its first row shows it as text again. Raw doc comments get a book there while the mouse is over the gutter, to render them.
- **Carets** don't go into it: Up and Down go over it, Left and Right across; ⌃⌥Q on the item's line below it (or in a raw one) toggles it; a caret that ends up inside it some other way shows it as text. A click on it follows a link (web links open in the browser), nothing else.
- **How:** a rendered doc comment is an opaque region of the row map (`oxide_text::Region`: its lines shown as its rendering's rows), so drawing, hit-testing, scrolling and the minimap follow; `oxide_ui::kit::widgets::render_rows` turns Markdown into rows (the hover popup's parser).

## Soft wrap (D-217)

View ▸ Soft-Wrap (IntelliJ's EditorToggleUseSoftWraps) wraps long lines at the editor's width; files matching `editor.soft_wrap_files` (`*.md; *.txt; *.rst; *.adoc` by default) open wrapped.
- **Breaks:** at the last space that fits (the space stays on the row), else mid-word; later rows indented to the line's own indent (at most half the width), as IntelliJ's. No horizontal scrolling while it's on.
- **Rows:** a wrapped line is a region of the row map (its later rows as `extra`), so drawing, scrolling, the minimap, hit-testing and folds work by rows. Line numbers on a line's first row only. Up and Down go by rows, keeping the column within the row; the caret draws on the row its column is in.
- **Cost:** the breaks (`oxide_text::WrapMap`) are kept per line: worked out in full for a new width (only lines longer than it are read, from the lengths the buffer keeps), then only for the lines edits touched (`Buffer::take_wrap_dirty`). Turning it on and typing in a 200,000-line file stays under the stall threshold.

## File structure (D-218)

Each symbol has a visibility mark after its icon, as IntelliJ's (D-233): outlined padlocks as RustRover's (D-234): green with its shackle open to the right for public, amber closed for restricted (Rust's `pub(crate)`, `pub(super)`, `pub(in …)`), red closed for private, and none where visibility isn't the symbol's own (impl blocks, enum variants, members of traits and of trait impls). The language reads its modifiers (`Grammar::with_visibility`, `oxide_syntax::Visibility` on each `Symbol`); the tree draws the mark (`TreeView::set_node_marks`).

The active file's symbols as a tree, from its syntax tree (the symbols breadcrumbs use, with their languages' icons): constants, types with their fields, functions, impls with their methods, modules, nested.
- **File Structure** (Navigate ▸ File Structure, ⌘F12): a popup near the top, the tree expanded with the symbol around the caret selected, focused for speed search; Enter or a double-click goes to a symbol, Escape or a click outside closes.
- **The Structure tool window** (left, ⌘7): the same tree, rebuilt when the text changes (at most every 250 ms, only while it shows), following the caret.
- **How:** `structure::outline` walks `Syntax::symbol_children` breadth first (8 deep, 5,000 symbols at most); the project tree's `TreeView` shows it, with icons per node (`set_node_icons`), opening any node by id (`on_open_node`) and `select_node` expanding the ancestors.

## Code navigation (D-082)

- **Go to Declaration / Implementation / Type Declaration** ask the active editor's language server (`textDocument/definition`, `implementation`, `typeDefinition`). The request is queued by the action and sent after the frame's `didChange`, so the server has the text on screen. The answer is used only if the caret and text haven't changed since.
- **One target:** jump to it. **Several:** a chooser under the caret (one row per line: its code and `file:line`). **None:** "Cannot find declaration to go to" in the status bar until the next action.
- **⌘-click** goes to the declaration. **⌘ over a word** underlines it as a link once it's known to resolve (D-084): the editor proposes the word (`link_probe`), the workbench asks the server for its definition, and `confirm_link` underlines it if the mouse is still there. Words in comments, strings and prose never get it. The window re-sends hover when modifiers change, so the underline follows ⌘ without a mouse move.
- **Usages** (D-098): Show Usages (⌥⌘F7) asks `textDocument/references` (without the declaration). One usage jumps there; several open the chooser, this file's first, then by path and line. **⌘B on a declaration** (its only definition is the name under the caret) shows its usages instead, IntelliJ's "Declaration or Usages".
- **Build** (`build.rs`, D-252): the workbench's own tool window at the bottom (a hammer on the stripe), IntelliJ's Build view. A tab per kind of run (a profile's project sync is **Sync**; its × drops the run, D-255), each its last run: down the left the run's controls (Rerun and Stop, the profile's actions from `BuildEvent::Started`, enabled when they apply; Expand All, Collapse All; D-254), then a tree (a headline, "Sync app: finished" or "failed: why", then each step, each with a status icon; at each row's right end, in right-aligned muted columns, when it ended and how long it took, `TreeView::set_node_details`, D-253; long rows show in full on hover), a divider dragged to resize (`split`, a `SHELL` hairline), and on the right the tools' output in a console as the Run window's (command lines italic grey, standard error red) with its controls in a vertical strip at the far right: Soft-Wrap, Scroll to End, Clear All. Profiles report runs from their background tasks as `profile::BuildEvent`s (`BackgroundTask::build_events`: started, step, step done, output, finished); a run that fails shows the window. "Nothing to show" until there's a run.
- **Find Usages** (⌥F7, D-099) puts the same references in the **Find** tool window (`usages.rs`, the workbench's own tool window at the bottom, ⌘3), laid out as IntelliJ's (D-232): a tree (a `TreeView` with its root hidden, rows of their own styles and some without icons) of **Targets** (what was searched: "Usages of 'x' in Project") and **Usages in Project** (Find in Files: **Found occurrences in Project**) with its count, then **Unclassified** (reads and writes aren't told apart yet), the module, each folder (`src`, `src/routes`) and, only where a folder has usages in several files, each file; each usage its line number (muted) and its line's code, coloured by its language one line at a time (`Syntax::code_styler`), the usage bold in the plain text colour. A hairline (`theme::SHELL`) under the header (D-235). A vertical toolbar on the left: Rerun (D-236: Find Usages asks again from where it was asked, opening that spot; Find in Files searches its scope again on a worker; the results replace the tab), Previous and Next Occurrence (select and open), Expand All, Collapse All, and Preview Source (on by default): the selected usage's file on the right (a `SHELL` hairline between, grabbed 10 px wide), read-only, at the usage (selected), coloured once parsed on a worker as Find in Files' preview; "Select item to preview" otherwise. All open and the first usage selected; Enter or a double-click goes there (`WorkbenchHandle::open_at`, remembered for Back). Without results the window is unavailable: its stripe button hidden and ⌘3 off (closing the last tab hides it). The Run window stays available without runs and says "Nothing to show" (D-239). The Debug window, until a session, shows how to start one: the gutter's Run icon, a run configuration (⌃⌥D, a link to the Debug… chooser) and a help link (D-239).
- **Back / Forward** (⌘[ / ⌘]): every jump (go-to, Search Everywhere) remembers where it left, up to 100 places; a new jump clears Forward.
- **Files outside the project** (library sources) open **read-only** (`Buffer::read_only`; the status bar says so, and autosave can't touch them). They're served by the project's running language server rather than starting one of their own.

## Hover and Quick Documentation (D-085)

- **Hover:** the editor notes the word under the mouse and when the mouse came to rest there; after `HOVER_DELAY` (500 ms) it wakes with a one-cell timed repaint, and `hover_request` gives the char to ask about, once per rest. Not while dragging, nor over a problem (it has its own tooltip).
- **Quick Documentation** (F1, View menu) asks at the caret (or just before it, after typing a word). "No documentation found" goes to the status bar.
- `hover.rs` asks the server (`textDocument/hover`) and shows the Markdown in kit's `DocPopup` under the word, with code blocks highlighted by the contributed grammars (`Syntax::code_styler`).
- **The popup closes** when the text, caret or scroll changes, on Escape and on a click elsewhere. Moving the mouse off the word closes it only after 300 ms off both the word and the popup (`GRACE`), and never while the mouse is over it: the way to the popup crosses other words (D-086). A one-pixel timed repaint wakes the check if the mouse then stops.
- **Links in the popup:** web links (`http`/`https`) open in the browser (`oxide_ui::open_url`); `file://` links (with `#L12`) open in the editor.
- **⌘-click in the popup** (D-087): identifiers in code blocks and inline code are underlined under ⌘ and go to their declaration. The popup's text isn't a source file, so when it opens the workbench asks for the hovered item's definition. A ⌘-clicked name is then looked up at the places it occurs, best first, trying the next whenever the server finds nothing: near that definition (its signature, or the doc comment above), then near where you hovered in your own code (D-088). The hovered name itself goes straight to the definition. Once the ⌘-click is done (a jump, or nothing found) the popup closes, as does a `file://` link's jump; web links leave it open.

## Context actions: ⌥Enter (D-095)

- **Asking:** ⌥Enter (Code → Show Context Actions) asks the active editor's server for code actions at the caret or selection (`textDocument/codeAction`). The request goes out after the frame's `didChange`, with the server's problems on those lines as context. The answer is used only if the text and caret haven't changed since. Nothing comes back: "No context actions here" in the status bar.
- **The list** (`intentions.rs`) opens under the caret and closes completion and Parameter Info. Quick fixes come first, the server's preferred ones leading; then refactorings, source actions and generators, in the server's order. Each kind has its badge (fix `!` red, refactor `R` amber, source `S` blue, other `+` green). Disabled actions aren't listed.
- **Choosing one** applies its edit. rust-analyzer sends edits only on request (`codeAction/resolve`); that answer counts only if the text hasn't changed.
- **Applying** (`workspace_edit.rs`) is all or nothing. Every file is checked first:
  - inside the project;
  - an open editor still at the version the server saw, with nothing typed since;
  - not read-only;
  - a file on disk exists, unless the edit creates it.

  Then:
  - an open file changes in its editor (one undo step, caret kept);
  - any other file changes on disk, which rust-analyzer's own file watcher picks up.

  An edit that renames or deletes files is refused for now.
- **One other file** (e.g. "Generate function" in another module): that file opens in a tab first, so the change happens in its editor (undoable) and the caret lands on what was added.
- **Edits made for you aren't typing:** completion and Parameter Info ignore them (`edited_for_user`).

## Rename: ⇧F6 (D-097)

IntelliJ's in-place rename (`rename.rs`):
- **Asking:** ⇧F6 asks the server what can be renamed at the caret (`textDocument/prepareRename`, after the frame's `didChange`). Nothing renameable: the server's reason goes to the status bar ("Can't rename this: …").
- **Editing in place:** the name becomes editable where it stands: kit's `InlineEdit`, placed exactly over it (`Placement::At`) in the editor's font, selected so typing replaces it. Escape or a click elsewhere cancels.
- **Enter** sends `textDocument/rename`. Its edits are applied like a code action's (`workspace_edit`, D-095): open files in their editor (one undo step each), others on disk. The status bar says how many files changed. The buffer isn't touched while you type, so occurrences don't update live (IntelliJ updates those in the same file).

## Project view icons (D-112)

The Project tool window shows IntelliJ's New UI icons. Languages and profiles contribute file icons (`file_icons`, by exact name, then extension): the Rust language's `.rs` icon and the Rust profile's `Cargo.toml` and `Cargo.lock` icons, all intellij-rust's. Anything else gets the platform's generic icon for its type (`oxide_ui::icons::for_file`).

## Title bar (D-111)

On macOS the app asks the host for a transparent title bar (`HostOptions::transparent_titlebar`): the content runs under it and the title text is hidden. The title bar is as tall as IntelliJ's header and its traffic lights are laid out as the JetBrains Runtime does, with layout constraints: centred vertically, the first half the bar's height from the left, then every 20 px (`platform::set_title_bar`; AppKit's own layout in full screen; D-190). The workbench keeps a title row at the top of the shell, IntelliJ's header height (40 px, compact 32; `CustomHeader.kt`) or the system title bar's if taller, with the project's name centred (13 px, compact 12). The host remakes the title bar when the density changes (D-188, D-190). The system's title bar stays on top, so dragging the window and double-click to zoom are AppKit's own.

## Shell and islands (D-108)

The window is a shell (`theme::SHELL`, #26282b) with the editor groups and the three tool-window areas on it as **islands**, all one darker colour (`theme::BG` = `PANEL` = `GUTTER`, #1b1c1e; popups are lighter, `theme::POPUP` #2b2d30, D-119): rounded panels (radius 10, IntelliJ's `Island.arc` 20; D-134) with 6 px of shell between them (`Island.borderWidth`) and half that between them and the stripes and header, as IntelliJ insets islands by half their border. The tool-window stripes and the status bar sit on the shell, without borders. A stripe is a button wide plus that half gap: 37 + 3 = 40 px; the islands start 43 px down (the 40 px header and 3) (D-188, superseding D-133's rails); the status bar is thinner, 27 px (RustRover's 25 plus a pixel above and below; `STATUS_BAR`, D-148, D-149). Splits between islands are gaps, not lines; tool-window areas collapse and open on a spring.

## Splits (D-106, D-107)

- **Window → Split Right / Split Down** show the current file again in a new editor group beside or below the current one. Both are views of **one document**: shared text and undo history, each with its own caret, scroll and hints. **Unsplit** closes the current group; **⌥⇥** (Goto Next Splitter) moves between groups.
- **The current group** (`Workbench::editors`) is where files open and tab actions apply; the others sit in `other_groups`. A click into another group's editor or tab bar makes it current. Closing a group's last tab removes the group. Opening a file that's open in another group adds a view of that document, never a second copy of its text.
- **Language servers and the syntax layer see one view per file** (its primary, kept while it's open). Other views map to it (`Analysis::aliases`) for requests, and diagnostics and inlay hints reach every view. Each frame, views whose text changed through another view catch up and repaint (`EditorView::sync_shared`), and restyle.
- **Limits:** splits run one way (the first split's direction; nesting later); the remembered state keeps each group's tabs but not the split itself.

## Remembered state (D-105)

`state.rs` keeps what OxIDE remembers in the app's data folder, never in the project: macOS `~/Library/Application Support/OxIDE`, Linux `$XDG_DATA_HOME/oxide`, Windows `%APPDATA%\OxIDE`, or `OXIDE_STATE_DIR`.
- **`projects/<FNV hash of the root>/workspace.json`:** the open tabs with each caret (line, UTF-16 column) and scroll, the active tab, and per docking area the tool window shown and the pane's size. Saved on quit and when switching to another app (with autosave); restored at startup before files named on the command line open (they come on top). Files that no longer exist are skipped.
- **`recent.json`:** projects opened, newest first, at most 20 (for a future Welcome screen / Open Recent).
- Written atomically (temporary file, then rename); unreadable files are ignored.

## Problems (D-104)

The workbench's own **Problems** tool window (bottom, ⌘6; `problems.rs`) shows IntelliJ's "File" view. It lists the active file's errors and warnings from its language server: errors first, then by line, each with a severity mark, the message's first line and `:line:col`. Enter or a double-click goes there. It follows the active tab and every diagnostics update (`Analysis::diagnostics_generation`).

## Inlay hints (D-101)

The active editor shows the server's inlay hints (`textDocument/inlayHint`): types after bindings and chains, parameter names before arguments. They're grey on a darker rounded background, as in IntelliJ.
- **Asked for** the visible lines plus 100 either side, once the server has loaded the workspace and after the frame's `didChange`; asked again when the text changes, the view scrolls past what's covered, or the server sends `workspace/inlayHint/refresh`. Answers apply only to the version on screen.
- **Between answers** each hint is held by a buffer marker, so it moves with the text while you type.
- **Drawing** (`oxide_editor::inlay`): a line with hints is shaped as a display line with the labels spliced in. Every position (caret, selection, squiggles, links, snippet stops, clicks) maps between buffer and display bytes. The caret sits before a type hint and after a parameter-name hint, and a click on a hint lands where it sits.
- **The Rust language** turns off rust-analyzer's closing-brace hints (RustRover doesn't show them).

## Find and replace in the file (D-115)

⌘F opens the find bar (`find.rs`) in the current editor group, under its tab bar, seeded with a one-line selection. Typing searches the whole file as you go, highlights every match (`EditorView::set_search`), and selects the first from the selection's start. The count shows "3/12". Enter / ⌘G go to the next match, ⇧Enter / ⇧⌘G to the previous, both wrapping; Escape or × closes and clears the highlights. Options: match case (`Cc`), whole words (`W`), regex (`.*`); case-insensitive by default, as IntelliJ. ⌘R adds a replace row: **Replace** replaces the current match and moves on; **Replace All** is one undo step. In regex mode `$1` expands. Matching uses the `regex` crate (plain text escaped, whole words as `\b…\b`), at most 10,000 matches. The bar searches again whenever the text changes.

## Find and Replace in Files (D-116, D-191)

⇧⌘F (Find in Files) and ⇧⌘R (Replace in Files) open IntelliJ's popup (`find_in_files.rs`) in a **window of its own** (ADR 0013), so it can be moved anywhere, including outside the IDE and onto another screen. It looks exactly as an in-window popup does (its corners, border and shadow are drawn by OxIDE, not the system; D-198). It's dragged by its header and resized at its edges, and it stays above the IDE's window. It opens where it was last (remembered per project, `windows.find_in_files` in the workspace state); the first time, it's about 680 × 560 px, centred near the top of the IDE. It's seeded with a one-line selection. A click back in the IDE closes it unless it's pinned:

- **Header:** the title, the count ("13 matches in 4 files", or "Indexing…" until the file list is ready), **File mask** (comma-separated name patterns with `*` and `?`, `!` to exclude: `*.rs, !*_test.rs`; typing one turns it on), the **search context** (the funnel: Anywhere, In Comments, In String Literals, Except Comments, Except String Literals, Except Comments and String Literals; highlighted while one's on; D-199), and a pin (highlighted while pinned; Enter leaves the popup open).
- **The query:** a `SearchField` with recent searches (the icon at its start; the last 20 this session), Clear, and Match Case, Words and Regex (`find::Query`). Replace in Files adds the replacement under it, with Preserve Case. An invalid pattern turns the field's border red.
- **Scope:** In Project (every file Search Everywhere indexed, so excluded folders stay out), Directory (a folder under the project or anywhere else, and everything in it), or Scope (Open Files, Current File).
- **Matches:** one row each: the line from its first non-blank (around the match on a long line), the match highlighted, and the file and line number on the right; virtualized, with a scrollbar. ↑ ↓ ⇞ ⇟ in the field move through them, a click selects, a double-click or Enter opens one (the popup closes unless pinned).
- **Preview:** the selected match's file (name and folder above it, on the popup's background, under a hairline) in a read-only editor, coloured as an open one (parsed on a worker, with the interim colours until it lands, then highlighted a row at a time as drawn; D-208), the match selected and every match highlighted. With no matches the list says "Type search query to find in files" or "Nothing found".
- **Footer:** **Open results in new tab**, and Open in Find Window (⌘⏎, disabled with no matches): the matches in the Find tool window, as occurrences (`Usages::show_titled`), in the current tab or a new one. The Find window keeps each search's results in a tab in its header (closed with its ×; Find Usages replaces the current tab). Replace in Files adds Replace (the selected match) and Replace All, which asks first: files that aren't open change on disk, past Undo. Replacing finds each match again in the file's current text, expands `$1` in regex mode, applies through the language-server edit path (open files change in their editor, one undo step each; `workspace_edit::apply`), then searches again.

Searching runs in the background, cancelling the previous search, as the query, options, context, mask or scope change. With a search context, a file with matches is parsed on the search thread (`Syntax::classifier`: spans whose captures start `comment`, or `string` or `character`, injected languages' too) and matches outside the context are dropped; files with no grammar are all code. The project's trigram index (`oxide-index`, ADR 0012) says which files can match; only those are read, on every core, along with open editors' unsaved text in place of the file on disk. Files over 2 MB and anything not UTF-8 or UTF-16 are skipped. Matching is line by line, up to 5,000 matches, which stream in as they're found and are sorted by file at the end. The last search's matches stay listed until the new search's first ones arrive (or it ends with none), so the list doesn't blink empty as you type; an invalid pattern keeps them (D-195). The index builds on its own thread when the project opens ("Indexing files" among the background tasks; until it's ready every file is read), follows the watcher's changes, and is kept in the project's state folder, so reopening checks it against the disk rather than building it again. Escape or a click outside closes the popup.

## Terminal (D-129)

The Terminal tool window (bottom, ⌥F12; `terminal.rs`, over the `oxide-terminal` crate) runs your login shell (`$SHELL -l`) in the project root, one session per tab ("Local", "Local (2)", …), a tab showing a spinner while a command runs in it (the pty's foreground process group isn't the shell's; checked on output and input, never polled). The tabs and + are its title accessory, on the header row after "Terminal" (an inline `TabBar`, as wide as its tabs):
- **Tabs** are small tabs in the title row; the selected one stays grey with the focus in a session, as RustRover's terminal (editor tabs turn blue; D-146).
- **Sessions:** opening the tool window with none starts one. + after the tabs, or ⌘T (anywhere), adds one; a tab's ×, or ⌘W with the focus in the terminal, closes one; a shell that exits closes its tab, and the last one closing hides the tool window.
- **The model** is alacritty_terminal's (`Session`): VT parsing, the grid, 10,000 lines of scrollback, selection, and its pty, whose I/O thread parses output and wakes the UI. `TERM=xterm-256color`, `COLORTERM=truecolor`.
- **Drawing** (`TerminalView`): each row is one shaped line in the editor's monospace font on its pixel grid, cached until the row changes, with background runs as quads, then the cursor (block, beam or underline; hollow when unfocused). Colours: 16 ANSI colours approximating IntelliJ's New UI dark console, the 256-colour cube and greys, truecolor, and colours programs set. Only rows the terminal reports damaged repaint. The font list continues with Nerd Fonts (MesloLGS NF, Symbols Nerd Font Mono, …), so prompts like powerlevel10k get their icons when one is installed.
- **Input:** typed text and IME commits go to the shell. Keys the keymap turns into actions are sent as a terminal would send them: Enter, Tab, ⇧Tab, Backspace, Delete, Escape, arrows (application cursor mode honoured), ⌥←/→ as word motion, ⌘←/→ as ⌃A/⌃E, ⌥⌫ and ⌘⌫. ⌃-letters, F-keys and other unbound keys are mapped directly, ⌥ as Meta. ⌘C copies the selection, ⌘V pastes (bracketed when the program asks), ⌘A selects all, ⌘↑/⌘↓ jump through the scrollback. Typing scrolls back to the bottom.
- **Mouse:** drag to select (double-click words, triple-click lines); the wheel scrolls the scrollback, or sends arrows to full-screen programs (less, vim) on the alternate screen. Programs that ask for the mouse (vim's `mouse=a`, htop) get clicks, drags, motion and the wheel as SGR or legacy reports; ⇧ still selects (D-135).
- **Links** (D-135): ⌘ over a link underlines it and shows a pointing hand, ⌘-click opens it. Programs' OSC 8 hyperlinks first, then URLs in the text (`http(s)://`, `file://`), then file paths that exist relative to the shell's start folder (or absolute), with `:line[:col]` as compilers print them, opened in the editor at that place.
- **Rows** use the font's own line height (ascent + descent), so box drawing joins up; every row's baseline sits at the same place even when fallback glyphs (a prompt's Nerd Font icons) would make it taller, and each row is clipped to its cell. The caret blinks while focused (timed redraws of its cell; output and typing restart it).

## Run configurations (D-142, ADR 0010, D-170)

- **Configurations** (`run_configs.rs`): a name, a type and the type's values, plus environment variables (`A=1;B=two`). **Shared** ones are stored in the project, in `.oxide/run.toml` (a `[[configuration]]` table each; paths under the project written as `$PROJECT_DIR$`); the rest, the **temporary** ones and the selection go in the workspace state. A ▶ makes a temporary configuration (or selects the one with the same values); the five newest temporary ones are kept until saved.
- **Detected configurations** (D-175): a type may say what the project suggests (`ConfigType::detect`, run on a worker thread when the project opens and again when Run/Debug Configurations opens). Cargo's come from `cargo metadata --no-deps` (about 20 ms): `cargo run <bin>` for each binary of each workspace member, then `cargo test <package>` for each member, by name, all in the project root. They're listed first and aren't saved; one with the name of a saved configuration is left out (the saved one overrides it). Edited in the dialog, a detected configuration becomes the user's (saved, overriding it), as its note says; it can't be removed (it would come back), but it can be copied. With nothing selected, the first one is.
- **Types** (`run_configs::ConfigType`): fields (text, choice, toggle, with defaults), the command they make, a debug plan if the type can debug, and a configuration for a language's runnable. Languages contribute them (`LanguageContributions::config_types`, ADR 0011); the platform adds **Program** (any executable, its arguments, a working directory; not debuggable yet).
- **Cargo** (`oxide-lang-rust/src/run.rs`): the command (`cargo`), its arguments and a working directory (relative to the project; empty for its root). From a ▶: `fn main` in a binary or example → `run --package P --bin B` (`--example E`); a `#[test]` (any `#[…test]` attribute) → `test --package P --lib|--bin B|--test T -- module::path::name --exact`; a `mod` holding tests → its tests. The target comes from where the file sits in its package, the module path from the file's place under `src/` plus inline `mod` blocks. Debugging the configuration derives the build from its command (`run` → `build`, `test` → `test --no-run`) and passes what follows `--` to the program.
- **Finding ▶s** (`RunMarkers`: `find`, plain text in, then `mark` on the UI thread): files under 2,000 lines on the frame after an edit (about 0.2 ms); bigger ones on a worker with a snapshot of the text, shown once found for the text on screen (D-205).
- **The title bar's run widget** (`run_widget.rs`), right-aligned, at IntelliJ's sizes: 30 px tall with 30 px buttons and 20 px icons (compact 26, 26 and 16; `RunWidget.toolbarHeight`, `actionButtonWidth`, `MainToolbar.Button.iconSize`), the chooser inset 10 and 6 px (D-188): the selected configuration (its type's icon and name; a dropdown listing them all, with Save for a temporary one), Run, Debug, and Stop while something runs; tooltips name what each does. As in RustRover (D-178), while the selected configuration runs or is debugged, Run becomes Rerun on a filled green button, and Stop is a filled red button; both icons white.
- **Run/Debug Configurations** (Run ▸ Edit Configurations…, and the last row of the dropdown and the Run…/Debug… popups; `run_configs_dialog.rs`), IntelliJ's dialog (D-173): on the left, Add (a type to choose), Remove, Copy, Move Up and Move Down over a tree with a group per type (a chevron opens and closes it; temporary configurations dimmed). On the right, a two-column form: the name with Store as project file; the type's heading and fields (placeholders such as "Project root", help under the field); environment variables; the debug adapter for a debuggable type (the language's adapters, "Default" being its first); and the command line it runs, wrapped, or why it can't. A temporary configuration says where it came from and offers Save. Below: Run and Debug (apply, close, then run or debug the selected one), Cancel, Apply (enabled once something changed) and OK. Applying tidies names (an empty one becomes "Unnamed", a repeat gets "(2)"), keeps the selection through renames and rewrites `.oxide/run.toml` (removed when nothing is shared).
- **A ▶ click** opens a menu below it: Run 'name' and, when the type can debug, Debug 'name'.
- **The Run tool window** (bottom, ⌘4; `run.rs`, `console.rs`), IntelliJ's console (D-176, D-181): a small tab per configuration in the title row, a green ▶ before its name; a toolbar (Rerun, Debug, Stop | Find, Scroll to the End, Clear All | the gear: Edit Configurations at that run's configuration; IntelliJ's icons, tooltips, Stop enabled while it runs), between hairlines (D-177); then the output. Each run is a `console::Program` on pipes (its own process group) and its output a `ConsoleDoc` shown in a **read-only editor** (`EditorView::read_only`), so it scrolls as the editor does (pixel by pixel, momentum, the scrollbar, blits), not by terminal lines, and stops with its last line at the bottom (no scrolling past the end, D-182); it follows the output while the view is at the end and stays put when scrolled up. The command line comes first, italic and grey; standard output as it comes (its ANSI colours kept, other escapes dropped, a carriage return rewriting its line) and standard error in red; `file:line` links are underlined and open with a click. What's typed goes to the program: echoed in green at the end, Backspace edits it, Return sends the line, ⌃C interrupts, ⌃D ends the input. Find is a field in the toolbar's row: typing finds the newest match (any case), Enter or ⌘G the one above, ⇧⌘G below, Escape closes it. When the program ends, "Process finished with exit code N" (128 + the signal when killed: ⌃C is 130), and the tab stays. Running a configuration again reuses its tab, ending the old process and its group; quitting ends them all. The console keeps the last 50,000 lines.
- **The test runner** (D-185, `test_runner.rs`), IntelliJ's: a configuration whose type reads its output as tests (`ConfigType::tests`; Cargo's when it runs `cargo test`) shows, in its Run tab, the test tree on the left under its toggles (Show Passed, Show Ignored | Expand All, Collapse All): a node per module segment, each test running (a spinner, timed redraws), passed, failed or ignored with its time, groups rolled up, a failure's way opened. On the right, the status ("Tests failed: 1, passed: 2 of 4 tests – 5 ms"), a progress strip (red once a test fails) and the output: the run's for the root, the selected test's (or module's) own otherwise, a failure in red with its `file:line` link. Double-click or Enter goes to the test's source (a ▶ for it, in an open editor or the project's files); a right-click offers Run, Debug and Go to Source (Run and Debug make a configuration for those tests, `ConfigType::for_tests`). The main toolbar's **Rerun Failed Tests** runs just the failed ones in the same tab. Each ▶ in the gutter shows its test's latest result (IntelliJ's run-success or run-error mark; a module's from its tests'; `ConfigType::test_id` names a ▶'s test), kept until that test runs again. The language reads the output (`TestOutput` → `TestEvent`s): Rust's runs `cargo test` with libtest's JSON events (`-Z unstable-options --format json --report-time --show-output`, `RUSTC_BOOTSTRAP=1`, as intellij-rust does), each test started then finished while running in parallel, and falls back to libtest's plain `test name ... ok` lines.
- **Actions:** Run (⌃R) and Debug (⌃D) the selected configuration (else the ▶ at or above the caret); Run Context Configuration (⌃⇧R) and Debug Context Configuration (⌃⇧D) the ▶ at or above the caret; Run… (⌃⌥R) and Debug… (⌃⌥D) choose from a popup; Stop (⌘F2) stops the debug session first, else the shown run; ⌘R in the Run window reruns, as in IntelliJ.

## Debugger (ADR 0009, D-165 to D-167)

- **Who does what:** a language contributes its **debug adapter** (`language::DebugAdapter`: the files it takes, its `adapterID`, the executable from settings, its part of `launch`; Rust: `lldb-dap`, setting `rust.debugger.path`). A profile contributes a **debug runner** (`profile::DebugRunner`) that turns a runnable into a `DebugPlan`: what to build first, and the `launch` arguments worked out from the build's standard output on a worker thread (Cargo: `cargo build`/`cargo test --no-run` with JSON messages, the executable from the last `compiler-artifact`, the test's name with `--exact --nocapture`, and the toolchain's Rust formatters as `initCommands`). The platform (`oxide-dap`, `debug.rs`) never names either.
- **Breakpoints** (`debug::Breakpoints`): a click on a line number or Run ▸ Toggle Line Breakpoint (⌘F8) toggles one, in any file a language's adapter takes. The editor draws them in place of their line numbers, right-aligned where the numbers end (`EditorView::set_breakpoints`; D-242, superseding D-168's column; red, hollow when the adapter couldn't place one, amber for log points); with the mouse over a number (a pointing hand) a faint dot fades in in its place over 0.09 s (D-243) and moves them with edits; the workbench follows the editor's lines and sends a file's set again when it changes.
- **A session** (`debug::Session`): build (its standard error into the Console) → start the adapter (`oxide_dap::find_adapter`) → `initialize` → `launch` → on `initialized`, every file's breakpoints, then `configurationDone`. On `stopped`: the stack; the first frame with source is selected, shown in the editor with the **execution line** (`set_execution_line`), and its scopes fetched: Locals at the top level, other scopes (Globals, Registers) as rows to open. `output` goes to the Console; `terminated` or the adapter exiting ends it.
- **The Debug tool window** (bottom, ⌘5): Debugger and Console tabs in the title row; between hairlines, a toolbar in IntelliJ's groups (Resume, Pause, Stop | Step Over, Into, Out, Run to Cursor | Evaluate, View Breakpoints; each enabled when it applies); the **Frames** list under a thread picker (the program's threads; choosing one shows its stack), IntelliJ's `function:line, file`, the full name as a tooltip, a click or ↑/↓ selecting a frame; a hairline; the **Variables** tree under a watch field (an expression and Enter adds a watch): the watches first (in their own colour, evaluated at every stop and frame change, an error shown as the value; Delete removes one), then the locals, then other scopes (`name = value  type`; a chevron, a double-click or →/← expands, children fetched on demand). The Console is a read-only editor that follows its end.
- **While stopped** (D-179): each local's value at the end of the first line of the stopped function that mentions it (IntelliJ's inline values; the function found by its name above the execution line); resting the mouse on an expression shows its value in a small tree (the hovered word with the dotted path before it, `todo.tags`), instead of documentation; **Evaluate Expression** (⌥F8) opens a field with the selection or the expression at the caret, evaluated as it's entered, its result a tree, and Add to Watches; **Run to Cursor** (⌥F9) goes on to the caret's line (a temporary breakpoint, unseen, dropped at the next stop).
- **Editing breakpoints** (D-180, `debug_breakpoints.rs`): right-clicking a line number opens its breakpoint's popup (adding one if there's none): Enabled, Condition, Hit count, Log a message instead of stopping; More (⇧⌘F8) and Done. **View Breakpoints** (⇧⌘F8) lists them all by file and line (a checkbox each, the folder muted) beside the same form, with Remove (or Delete) and Go to Source (or a double-click). Edits apply as they're made and are sent to the session at once. Breakpoints and watches are remembered with the project (the workspace state; paths relative to the project).
- **Actions** (Run menu): Debug (⌃D) debugs the last debugged runnable (else the one at the caret), Debug Context Configuration (⌃⇧D) the ▶ at or above the caret; Step Over (F8), Step Into (F7), Step Out (⇧F8), Resume Program (⌥⌘R), Pause Program; Stop (⌘F2) stops the debug session first, else a run.

## Breadcrumbs (D-143)

The status bar's left side is IntelliJ's navigation bar (`breadcrumbs.rs`): the project (with the module icon), the folders (bare, as RustRover's) and the file (with its icon), then the symbols around the caret, separated by chevrons, e.g. `axum-service › src › routes › todos.rs › router()`. Symbols come from the grammar's symbol kinds (`Grammar::with_symbols`; the Rust language's: modules, impls, traits, functions with `()`, structs, enums, unions, macros with `!`, type aliases, consts, statics, enum variants, fields), labelled by their `name` (an `impl` by its header, e.g. `impl<T> Display for Thing<T>`), with the language's icon for each (`LanguageContributions::symbol_icons`, by node kind and the kind of the symbol around it: a function in an `impl` is a method).

Clicking a crumb lists what's inside it in a popup above it (D-145), as IntelliJ's navigation bar does, with the next crumb along selected: a folder's folders then files (excluded folders left out; choosing a folder lists that one in the same place, choosing a file opens it), a file's top-level symbols, a symbol's members (`SyntaxDoc::symbol_children`: the nearest symbols below it, not their members). A symbol with nothing inside goes straight to its line. When the path is wider than the bar, crumbs collapse from the left behind `…`; the last always shows. A message (a save, an error) replaces the crumbs while it shows.

## File format in the status bar (D-146)

The right of the status bar is a row of segments (`status.rs`), IntelliJ's widgets: background work and `Workbench::status_segments`, problems, then for the active file `13:19`, `LF`, `UTF-8` and `4 spaces`, then the active profiles. The file's segments are buttons, highlighted on hover:
- **Position:** Go to Line:Column (⌘L, Navigate ▸ Line/Column…), a popup over the editor's top: `line` or `line:column`, 1-based, with the caret's position as the hint. Back returns.
- **Line separator:** LF, CRLF or CR. Text is `\n` in memory whatever the file has (`oxide_text::read_text` on every read: opening, reloading, conflicts, results in closed files); a file saves with its own separator (`oxide_text::encode`). Choosing another converts the file: a change to save, so autosave writes it.
- **Encoding:** UTF-8 with or without a byte-order mark, or UTF-16LE/BE (recognised by their BOM; D-150), kept on saving; choosing another converts the file. Other encodings still don't open. Find in Files, previews and edits to closed files read UTF-16 too, and edits to closed files keep the file's separator and encoding.
- **Indent:** detected when the file opens (tabs if most indented lines start with one, else the most common step: 2, 4 or 8 spaces; 4 if it can't tell), and used by Tab, Enter after `{` and Backspace in leading spaces. The popup changes it for the file (not a change to save). Tab characters are drawn as spaces to the next stop (the indent width, 4 by default; D-150): the display line, as for inlay hints, has the tab as a space plus an unlabelled insert, so positions don't move; the caret at a tab is drawn at its start.

## Minimap (D-147)

A hairline (`theme::SHELL`) separates the gutter from the code: the gutter's last column, so it doesn't scroll (D-163). Editors show a minimap between the text and the scrollbar, with a hairline on its left in the editor/tabs separator colour (D-149) (`EditorView::set_minimap`; View ▸ Minimap toggles it for every editor, remembered per project). Each line is drawn as blocks, 1 px per character and 2 px per line, in its syntax colours (runs of non-blank characters of one colour, at 65%), up to 98 columns. For a file taller than the editor the minimap scrolls with it, proportionally, so its last line arrives with the editor's last scroll position. A lighter slider covers the lines in view (brighter on hover and while dragged); dragging it scrolls, keeping it under the mouse, and a press elsewhere centres it there.

- **Colours** are cached per line text (a line's colours follow its text) and pulled in batches of the lines not seen yet; a parse or semantic tokens landing clears the cache (`EditorView::styles_changed`).
- **Damage:** the minimap is its own column (beside the track), repainted on scrolling and on edits; it never rides a blit.
- **Cost:** its blocks are cached per line text. When styles change (a parse or semantic tokens land) the old blocks stay on screen and are pulled again 48 lines a frame (`MINI_RESTYLE_ROWS`, with timed repaints) rather than all at once (D-205).

## Git (ADR 0007, D-151 to D-153)

`oxide-git` reads the repository with gitoxide and writes through the user's `git`; the workbench's `git.rs` runs reads on a `git-reader` thread and each write on a thread of its own, applying results on the UI thread.

- **Status** refreshes on every file-watcher batch, including changes to Git's own `HEAD`, index and refs (the watcher reports those though it leaves `.git` out otherwise), so commits and branch switches made in the terminal show up. File names take IntelliJ's status colours (Darcula's: modified blue `#6897BB`, added green `#629755`, untracked red `#D1675A`, conflicted `#D5756C`) in the Project tree (`TreeView::set_colors`) and the editor tabs (`TabItem::color`).
- **Change markers:** each open file is diffed against its text at `HEAD` whenever its text changes (on the reader, from a rope clone; the `HEAD` text is cached until `HEAD` moves), and the hunks become gutter markers (`EditorView::set_change_markers`) for that version of the text only: a 3 px bar at the gutter's right edge, green for added lines, blue for modified, a grey mark between lines for deleted ones. Markers below an edit move with it until the next diff. Clicking one shows IntelliJ's popup: Rollback (the lines go back to `HEAD`'s, as one undo step) and Show Diff, then the lines as they were.
- **Diff viewer** (Git ▸ Show Diff, or from a change's popup): a tab with `HEAD` on the left (read-only, syntax-coloured for files under 5,000 lines) and a live view of the document on the right (editable; edits are the document's). Changed lines are tinted, the words that changed in modified lines brighter (`oxide_git::word_changes`), and a divider joins each change across the two sides. Scrolling either side scrolls the other through the hunks (`diff::map_line`), so changes stay level; the diff updates as you type.
- **Commit tool window** (⌘0 on the left stripe, after Project; ⌘K opens it with the message focused; D-154), IntelliJ's non-modal one: a toolbar (Refresh, Rollback, Show Diff), the changed files with checkboxes in two groups (Changes, ticked by default; Unversioned Files, not), each with its icon, status colour and folder; a group's box ticks or unticks all of it. Double-click or Enter on a file shows its diff. Below: Amend (ticking it on an empty message fills in the last commit's), the message (a plain editor: no gutter, a "Commit Message" placeholder), and Commit / Commit and Push…. Committing saves every editor first, stages the ticked files (tracked ones with `git add -u`, so a tracked file under an ignored folder still commits; new ones with `git add`), commits them alone (`git commit -- paths`, whatever else is staged) and, for Commit and Push, pushes (setting the upstream the first time). Rollback undoes the selected file, else the ticked ones.
- **Log** (the Git tool window, ⌘9 at the bottom; D-155): every branch's history newest first (up to 2,000 commits, by commit time), with IntelliJ's graph (a lane per line of history, the main line kept on the left: `oxide_git::graph`; lines drawn as small quads since quads are the only shape), branch and tag labels at the end of the subject (the current branch bold), author and date (`Today 14:02`, `Yesterday 09:30`, else the date, in the author's time zone). Selecting a commit shows its message, author, id and files (a merge's against its first parent); double-click or Enter on a file opens what the commit changed in it, both sides read-only. It reloads with status (after commits, branch switches, fetches).
- **Annotate with Git Blame** (Git menu; D-156): an annotation column before the line numbers, `22/11/2026 Chris` (the commit's date and the author's first name) for each line, from gitoxide's blame at `HEAD`, mapped through the file's current hunks so lines changed since show none (`git::head_lines`). It follows edits; choosing it again hides it. Clicking an annotation selects its commit in the Log.
- **Branches:** the status bar's `Git: main` segment (IntelliJ's classic UI widget; the New UI puts it in the title bar) or Git ▸ Branches… opens a popup: New Branch… (asks a name, creates it from `HEAD` and switches), local branches (the current one marked), remote ones (switching creates a local branch tracking it).
- **Without a repository** (D-158) the Commit and Git tool windows and the Git menu are still there: the windows say the project isn't in a Git repository and offer Create Git Repository… (also in the Git menu; it runs `git init` in the project folder). Each status refresh looks for a repository again, so one created from there or with `git init` in a terminal (the watcher sees `.git/HEAD` appear) switches everything on: status, change markers, the windows, the branch segment.
- **Git operations** show in the background tasks indicator while they run, and their outcome in the status bar.
- **Git menu:** Commit… (⌘K), Show Diff, Annotate with Git Blame, Branches…, Fetch, Pull, Push (⌘⇧K). Operations report git's last line (or its error) in the status bar, and status refreshes after each.

## Settings (ADR 0008, D-159 to D-162)

`settings.rs` holds them. A setting is declared once (`SettingDef`: dotted key, title, help, page, kind, default, whether a project may override it): the platform's in `settings::platform()`, languages' and profiles' through their contributions (`settings`, plus `server_config`: how settings configure a language server, applied over it in order by `language::configured`). Values come from the project's overrides (kept in its remembered state), else `settings.toml` in OxIDE's data folder, else the default. The file holds only what differs from the defaults, as nested tables, and keeps keys nothing declares; a watcher on it reloads it when edited by hand (a bad file keeps the values and says why in the status bar). Every change bumps a version; each frame, if it moved, `apply_settings` pushes the values out:

| Key | What it does |
|---|---|
| `appearance.breadcrumbs` | breadcrumbs in the status bar |
| `editor.font.size`, `editor.font.line_height` | the editor font and line height (every editor, diffs too; `EditorView::set_font`) |
| `editor.minimap` | the minimap (View ▸ Minimap sets it) |
| `editor.sticky_lines`, `editor.sticky_lines_max` | sticky lines, and how many |
| `editor.caret_blink` | caret blinking |
| `editor.inlay_hints` | asking for inlay hints at all |
| `editor.indent.kind`, `.size`, `.detect` (per project) | a new file's indent, unless detection is on and the file shows its own |
| `git.path` | the `git` run for writes |
| `git.fetch_on_start`, `git.signoff` (per project) | fetch when the project opens; `--signoff` on commits |
| `git.status_colors`, `git.change_markers` | file name colours; gutter change markers |
| `rust.server.path`, `rust.inlay.*` (Rust language) | rust-analyzer's executable and hint kinds |
| `cargo.check_on_save`, `cargo.check_command` (per project), `cargo.sync_on_change` (Cargo profile) | Clippy or check on save; syncing on manifest changes |

**The Settings dialog** (⌘,, OxIDE ▸ Settings…; `settings_dialog.rs`, D-161), IntelliJ's: a dimmed window, a search field and the tree of pages on the left (every prefix of every page path, IntelliJ's top groups in its order, Keymap among them), the page on the right, and Edit settings.toml / Cancel / Apply / OK below (Enter is OK, Escape Cancel). A page is generated from the declarations (declarative views, ADR 0003, hosted with `view::host` and taken down with `Hosted::remove` when another page shows, so no row keeps another's state): a checkbox, a number or text field, or a pop-up button for a choice (D-184), its help under it, and "For this project only" where a project may override it. A group shows all its pages' settings under headings; a search shows every matching setting, by title, help, key or page. Edits go to a draft copy of the settings; Apply and OK adopt it (`Settings::adopt`), save `settings.toml` and the project's state. Edit settings.toml applies, closes, and opens the file in an editor.

**The Keymap page** (`keymap_page.rs`, D-162): every action with a title, sorted, with its shortcuts in macOS notation (changed ones in blue), searchable by name, id or shortcut. Add Shortcut… then press the keys (it needs ⌘, ⌃ or ⌥, or a function key; Escape stops); a shortcut another action had moves (the page says from where). Remove Shortcuts clears the action's; Reset brings back its defaults. Overrides are an action's whole list of keystrokes, kept in `settings.toml` under `[keymap]`. The window asks the delegate each frame (`WindowDelegate::keymap`); the workbench rebuilds the keymap from its defaults plus the overrides when they change, and the native menu is rebuilt so its shortcuts match.

A changed server command or server settings restarts that server (`Analysis::reconfigure`). Profiles' background tasks hear `settings_changed`.

## Mouse cursor in the editor

Dragging the scrollbar's thumb scrolls (it follows the mouse from where it was grabbed); a press elsewhere in the track centres the thumb there (D-146).

## Density: compact mode

**View ▸ Appearance ▸ Compact Mode**, or **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Compact mode** (`appearance.compact`, off by default), switches to IntelliJ's compact density live (D-188). `theme::metrics()` holds both sets of sizes, taken from IntelliJ Islands Dark (and the themes it inherits from), each cited there: the header (40 / 32), stripe buttons, highlights and icons, header toolbar buttons and the run widget, the islands' gap and corners, and tree rows (24 / 22). Widgets that size themselves read `theme::metrics()` when they lay out and draw; `Workbench::apply_density` re-applies the rest (the header band, the stripes, the splits' gaps, the islands' corners) and repaints.

When the widest line is wider than the editor, a horizontal scrollbar shows over the bottom of the text (the shared `Scrollbars`, D-187) while the view scrolls sideways or the mouse is near the bottom, and hides 2 s later (D-192): drag its thumb, or press the track to page sideways. The project tree and the terminal (over its scrollback) have vertical bars of the same kind. **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Show scrollbars** (on by default) hides every scrollbar's thumb; the editor's error stripe stays.

As IntelliJ: an I-beam over the text, the arrow over the gutter, the scrollbar and sticky headers, and a pointing hand over a gutter icon (▶) or a ⌘-hovered link (`EditorView::update_cursor`, on every mouse move, after the link under the mouse is known).

## Sticky headers (D-141)

As the editor scrolls into a block, the block's first line sticks to the top of the editor, one header per level, so you can see how deep you are (IntelliJ's sticky lines):
- **Which blocks:** the grammar's scope kinds, contributed by the language (`Grammar::with_scopes`; the Rust language's: `mod`, `impl`, `trait`, `fn`, `struct`, `enum`, `union`, `macro_rules!`, `if`, `match`, `for`, `while`, `loop`, closures). `scopes_at(line)` walks from the line's first non-blank character up the syntax tree, keeping multi-line nodes of those kinds. The workbench hands the editor a `Scopes` provider over the document's tree (shared with split views); the editor stays language-free.
- **The stack:** for each level in turn, the line under the headers so far is looked up; its block at that level gets a header if the block's first line has scrolled above the slot. At most 5. Each header is pushed up by its block's last line, so it leaves with the block and the closing brace is never hidden.
- **Drawing:** each header is its line drawn as in the editor (number, syntax colours) on the editor's background, on its own layer, deepest first, so an outer header covers an inner one sliding under it. The last header has the light line that also separates the editor from its tabs (`theme::SHELL`) and a very slight shadow; the others have neither. Clicking a header goes to its line.
- **Damage:** headers are fixed over scrolled rows. A scroll repaints the header area as it was and as it will be, and wherever the blit lays its old pixels; an edit that changes the stack repaints it; a parse that lands and changes it is caught when drawing and repainted the next frame. editor-spike's verifier scrolls 900, 1, 7, 20, 333, −3 and −400 px with headers showing, all with 0 differing pixels.

## Reformat Code (D-124)

⌥⌘L asks the document's language server to format it, after that frame's edits reach the server. With a selection it asks for the selection only (`textDocument/rangeFormatting`). If the server refuses (rust-analyzer does without nightly rustfmt's range support), it formats the whole file, as IntelliJ does. The edits apply as one undo step, with the caret held by a marker, and only if the text hasn't changed since the request. "Already formatted" when there's nothing to change. Saving never reformats (Chris's choice). rust-analyzer formats with rustfmt.

## Background tasks (D-118)

As in RustRover, long-running work shows at the right of the status bar (`background.rs`):
- **The indicator** shows the first task's title, "+N" for any others, and a progress bar. Clicking it, or Window ▸ Show Background Tasks (`ide.showBackgroundTasks`, IntelliJ's `ShowProcessWindow`), opens a popup above it. The popup lists every task with its bar and what it's working on (e.g. "4/90 (core) · 4%"). It closes on a second click, on a click elsewhere, or when the last task ends.
- **Sources,** gathered on each frame and wake:
  - the file index while it's built;
  - each language server while it starts, then each of its work-done progress tokens (`LspEvent::Progress` carries the token, since several run at once), titled with the server's command, e.g. "rust-analyzer: Indexing";
  - profiles' `BackgroundTask::progress` (the Rust profile: "Syncing Cargo project").

  The language servers' own state is in the Language Services popup beside it (D-123).
- **Drawing:** nothing repaints while the tasks don't change. A task that gives no percentage gets an indeterminate bar, a sliding segment that redraws only the bar's rect at about 30 fps, only while it's shown. The indicator stays 500 ms after the last task ends, so a server moving from one phase to the next doesn't make it flicker.

## Language Services (D-123)

Beside the background tasks indicator, a `{}` button (`services.rs`) with a dot for the language servers' worst state: green when ready, amber while starting or working, red when one wasn't found or exited. Clicking it, or Window ▸ Show Language Services (`ide.showLanguageServices`), opens a popup listing each server: the name and version it reports, its state (e.g. "Ready (loaded in 2.7 s)", "Indexing 4/90 (core)") and its project folder, with a **Restart** button. Window ▸ Restart Language Servers (`ide.restartLanguageServers`) restarts them all.

**Restarting** (`Analysis::restart`): the old client is dropped on a thread, since its `Drop` sends `shutdown`/`exit` and waits up to 500 ms for the process. A new one is spawned for the same command and root, and the server's state is reset (starting, no progress, no token legend). Requests in flight to the old server are forgotten, and so are its documents, so the next `sync` opens them on the new one with their current text. Diagnostics, tokens and hints come again once it's ready.

## Changes on disk (D-117)

The workbench watches the project folder (`watch.rs`, the `notify` crate: FSEvents, inotify or ReadDirectoryChangesW), so changes made by other apps (git, a formatter, another editor) show up as in IntelliJ:
- **Batches:** a debounce thread sends one batch once events stop for 100 ms, and wakes the UI. Paths inside excluded folders (`.git`, profiles' build output) are dropped there.
- **Files created, removed or renamed:** that thread rescans the Project view's tree and the file index, and the UI thread swaps them in (`TreeView::set_tree` keeps expanded folders, the selected path and the scroll; `Search::set_files`).
- **Open documents:** one with no unsaved edits reloads as a single minimal edit (`watch::splice`), so carets, markers and undo history around the change stay, and the language server gets a small `didChange`. One with unsaved edits asks with IntelliJ's **File Cache Conflict** dialog (D-126; one file at a time, re-checked before asking): **Load File System Changes** replaces the text as one undo step; **Keep Memory Changes** (the default, and Escape) keeps it, to be saved over the file. A **deleted** file's tab closes, unless it has unsaved edits (it stays, and saving recreates the file). Our own saves are recognised by `Buffer::saved_hash`, a hash of the text last saved or loaded, even if you've typed since.
- **Profiles** get `BackgroundTask::files_changed`. The Rust profile syncs Cargo again when a `Cargo.toml` changes (not `Cargo.lock`, which syncing itself may write).
- **Language servers aren't told:** rust-analyzer watches the disk itself when the client doesn't register watchers.

## Parameter Info (D-090)

⌘P (View menu), typing `(` or `,` in a call, or accepting a completion that inserts a call (`with_capacity(capacity)`), asks the server for the signature (`textDocument/signatureHelp`) after that frame's `didChange`, and shows it above the caret as a `DocPopup` (`DocPopup::signatures`): each signature in code font, coloured by the document's grammar (`Syntax::code_styler`), with everything but the current parameter faded toward the background and the current parameter bold. While open it stays where it opened as the caret moves along the line (typing arguments), as in IntelliJ. A `(` or `,` anywhere in what was typed since the last look counts (a fast `(0` arrives in one frame). While it's open, every edit or caret move asks again (as a retrigger), so the bold follows the caret; an empty answer, Escape, a click elsewhere or switching tabs closes it. ⌘P with nothing to show says "No parameters to show". Answers apply only if the caret and text haven't changed (`params.rs`).

## Search Everywhere (D-081)

IntelliJ's New UI popup (kit's `SearchPopup`) with the tabs All, Classes, Files, Symbols and Actions; each shortcut opens it on its tab, Tab/⇧Tab switch. `search.rs` answers it:
- **Files:** the project's paths are listed once on a background thread at startup, leaving out excluded folders (generic ones from the app, plus profiles' `Contributions::excluded_dirs`, e.g. the Rust profile's `target`; the Project view uses the same list). A matcher thread matches each query, keeping only the latest, splitting big indexes across cores. File names match; a query with `/` matches the relative path; shallower files and shorter names win ties. An empty query lists the open editors as Recent Files.
- **Classes and Symbols:** `workspace/symbol` on every running language server, cancelled when the query changes, merged, de-duplicated and ranked by the same fuzzy matcher. Classes keeps the type kinds (class, enum, interface, struct). Only symbols inside the project show, IntelliJ's default.
- **Actions:** Find Action's entries, matched by title; choosing one dispatches it.
- **The All tab** shows a few of each, in sections: Classes, Files, Symbols, Actions.
- **Choosing** a file opens it; a symbol opens its file with the caret on it, scrolled to the top third (`EditorView::go_to`).

## Opening files

Tool-window content gets a `WorkbenchHandle`. `handle.open(path)` queues a file, and the workbench opens it in `will_draw`, on the next frame. The Project view (`TreeView::on_open`) uses it: Enter or a double-click on a file opens it; on a folder, they expand it.

## Languages and profiles (D-070, ADR 0006)

Language-specific features come in two kinds, and the platform names neither:
- **Languages** (`oxide_workbench::language`, crates `oxide-lang-<name>`): what the IDE knows about a language. Every installed language is active in every project.
- **Profiles** (`oxide_workbench::profile`, crates `oxide-profile-<name>`): a build tool's features, activated when they detect the project.

```rust
trait Language {
    fn id(&self) -> &'static str;                    // "rust"
    fn name(&self) -> &'static str;                  // "Rust"
    fn contributions(&self) -> LanguageContributions;
}

trait LanguageProfile {
    fn id(&self) -> &'static str;           // "rust"
    fn name(&self) -> &'static str;         // "Rust"
    fn detect(&self, root: &Path) -> bool;  // does it fit this project?
    fn activate(&self, root: &Path) -> Contributions;
    fn project_root(&self, file: &Path) -> Option<PathBuf>; // D-127
}
```

`LanguageContributions` holds:
- grammars (with queries, scopes and symbols) and fallback highlighters;
- icons for its source files;
- its language server (command, default settings, workspace root per file, semantic token captures);
- **runnables:** for a file's path and text, the lines that can be run (`Main`, `Test { path }`, `TestGroup { path }`, paths within the file);
- its **debug adapter** (ADR 0009);
- **run configuration templates** (`config_types`, ADR 0011): how its programs and tests run and debug with its tools, and the configuration each runnable makes. They're the only part of a language crate that may run tools (`src/run.rs`).

Profile `Contributions` hold:
- tool windows;
- actions with titles and keys;
- **background tasks**;
- excluded folders (build output);
- icons for the tool's project files;
- **server settings** by `language_id`, deep-merged over the language's own (`language::tune_servers`).

A task is started on the first frame with a `Waker` and does its work on its own thread. It's polled on the UI thread when woken (and each frame) to apply results and report status-bar text, and it handles the profile's actions.

The app merges every installed language's contributions, activates every profile whose `detect` matches, tunes the servers, and pairs runnables with the languages' configuration types (`language::run_markers`: a runnable no type makes a configuration of gets no ▶):
- **`oxide-lang-rust`:** tree-sitter-rust with OxIDE's queries, scopes and symbols; the `.rs` icon; rust-analyzer rooted at the workspace it would load (`workspace_root`), with checking on save off; runnables from a line scan; lldb-dap; the Cargo configuration type.
- **`oxide-lang-markdown`:** the block and inline grammars (for `.md` files and doc-comment injections).
- **`oxide-profile-rust`** detects `Cargo.toml` and contributes:
  - the **Cargo** tool window (right): packages and targets;
  - **Cargo sync** (`cargo --version`, then `cargo metadata`, on a worker thread, at start, when a manifest changes and via *Sync Cargo Project*), reported as build events in the Build window's Sync tab (D-252), not the status bar;
  - the `Cargo.toml`/`Cargo.lock` icons and the `target` folder excluded;
  - Clippy on save.
- TypeScript is next: a language crate, plus a profile per tool (npm, Deno, …).

**The boundary is enforced:** `crates/oxide-workbench/tests/profile_boundary.rs` fails if a platform crate's code names a language or its tools (`cargo`, `rust-analyzer`, `typescript`, …), or if a language crate runs a process or names a build tool's command (`"cargo"`, `clippy`, …) outside its run configuration templates (`src/run.rs`).

## Language servers and completion (D-076)

`Analysis` runs the language servers that languages contribute (`LanguageServer`, tuned by profiles): one per (server, workspace root), started when its first matching document opens.
- **Reconciled each frame** against the open documents: new ones get `didOpen` (and their buffer starts recording changes), closed ones get `didClose`.
- **Edits** go out as one incremental `didChange` per frame with a new version, followed by a diagnostics pull. Results apply only to the version they were computed for.
- **Saves** are noticed by the saved-text hash changing (`Analysis::send_saves`, each frame and right after the save on switching apps) and sent as `didSave`. The Rust profile's server settings have rust-analyzer run `cargo clippy` then (D-125). Its results come pushed (`publishDiagnostics`) and are merged with the pulled ones, without duplicates. They were computed for the file as saved, so each is placed in the text kept at the save (`Buffer::saved_text`, a rope clone plus the splice number), mapped through edits made since (`Buffer::map_from`), and held by a marker so it follows later edits until the next check replaces the set. Its progress shows in the background tasks.
- **Completion** serves the active editor: requested after identifier characters, `.` or `::`, or on ⌃Space; a new request cancels the previous one; results show only if caret and version still match. The lookup (`Completion`) takes arrows and Enter/Tab first (D-083):
  - **filtering:** fuzzy and camel-hump (`oxide_ui::fuzzy`): an exact match of what was typed first, then prefix matches, then the rest, the server's `sortText` within each; an exact match is selected, else the server's preselected item;
  - **rows:** a kind badge, the label with matches highlighted, `labelDetails.detail` muted after it (`(…)`, `(use std::…)`), and the type on the right;
  - **accepting** makes the server's edits: its `textEdit` range (extended to the caret), its text as an LSP snippet with tab stops, and `additionalTextEdits`, all in one undo step (`EditorView::apply_completion`). Snippets start a session: the stops are outlined, Tab/⇧Tab move between them, Escape or leaving the stop ends it;
  - **auto-imports** come lazily: the item is resolved (`completionItem/resolve`) after accepting and its import applied when it arrives, if the text hasn't changed since or the import is above the completion. That edit isn't taken as typing;
  - **documentation** for the selected item shows beside the lookup (D-090): its type as a code block in the document's language, then its docs, in a `DocPopup` placed with `Placement::Beside` (right of the lookup, else left, wrapped to the room there and never above the lookup's top, so the line being typed stays visible). It never takes keys, and follows the selection.
- **Status bar:** the active file's problem count, then each server's state (indexing progress, "ready in N s").

## Syntax highlighting (D-077)

Profiles contribute grammars (`GrammarContribution`: extensions, plus a loader for the tree-sitter language and its highlights query). The workbench's `Syntax`:
- **opens each matching document:** files up to 5,000 lines are parsed at once if that takes at most 16 ms (`PARSE_NOW_BUDGET`; the parse gives up when it runs out, D-209), so they're coloured on the first frame; bigger or slower ones parse on `oxide-syntax`'s thread. The grammars' queries are compiled on a `grammars` thread as soon as `Syntax` is made (Rust's take 12 ms), so the first frame finds them ready (D-206);
- **gives the editor a `LineStyles`:** the editor pulls styles for exactly the rows it draws;
- **feeds each frame's edits** (the same drained change log the language server gets) to the document's tree with `Tree::edit` at once, and to the syntax thread for a re-parse. A document opened this frame already has them in its text, so they're not applied again (a tree a step ahead of its text garbles every re-parse after it, D-205);
- **adopts each finished parse** and repaints only the rows it changed. The syntax thread applies edits that arrived during a parse to the tree it sends, so the UI replays at most the newest few; the old tree is freed on a background thread (`oxide_syntax::drop_elsewhere`: freeing a 200,000-line tree takes 10–80 ms).

**Injections** (D-080): a grammar may bring an `injections.scm`. The Rust language's injects Markdown into doc comments (one document per block of `///` lines, markers excluded) and Rust into macro bodies, and its Markdown grammar injects inline Markdown and fenced code blocks by their info string. Grammars are found by name (`GrammarContribution::names`), loaded lazily on whichever thread needs them first. `oxide-syntax` parses injected layers on the syntax thread and returns them with each parse. `highlight_layers` gives the document's own spans plus one layer per (grammar, depth), and `syntax_theme::layer_styles` paints them in order, keeping the colour below where a style has none.

Capture names map to Darcula colours in `syntax_theme` (`keyword`, `string`, `comment`, `comment.documentation`, `function`, `function.method`, `function.macro`, `type`, `constant`, `property`, `attribute`, `lifetime`, `error`, …), falling back by prefix.

### Semantic tokens (D-078)

The language server's semantic tokens are painted over the grammar's colours (`semantic.rs`).
- **When:** `Analysis` asks for whole-document tokens once the server is ready (before that, every name would be unresolved): for each document when it opens, after each change, and when the server sends `workspace/semanticTokens/refresh`. A newer request cancels the older one.
- **Which version:** a result is used only if it's for the document version last sent *and* the buffer has no unsent edits.
- **Mapping:** each token's type and modifiers become a capture name through the server's `LanguageServer::semantic_capture` (cached per type/modifier pair). Profiles map their server's own types and fall back to `standard_semantic_capture` (LSP's standard types). `None` keeps the grammar's colour (punctuation, operators); a capture with no theme colour means the plain text colour (a local variable that the grammar guessed was a type).
- **Edits:** rows an edit touches drop their tokens, so the grammar's colours show there until fresh tokens arrive (~8 ms warm), and the rows below shift with the edit.
- **Repaint:** only visible rows whose colours changed.
- Documents without a grammar still get a `LineStyles`, so semantic tokens alone colour them.
- **Styles** (D-079): `syntax_theme` maps captures to a `Highlight` (colour or none, bold, italic, underline, strikethrough). Layers merge with `Highlight::over`: a colourless style keeps the colour below. Semantic tokens always set a colour, and LSP's `deprecated` modifier adds a strikethrough. IntelliJ's conventions: statics in italics (`constant.static`), mutable bindings underlined (`variable.mutable`), deprecated items struck through.

## Local History (D-219)

`history.rs` keeps each file's text when an editor first sees it and whenever it's saved (any way), unless it's the same as the last revision, in the project's state folder (`history/log.jsonl` plus `history/blobs/`, a text once per hash; in memory without a state folder). Revisions older than five days go when the project opens. `run_history` (each frame) compares each editor's saved hash with the last one it saw. File ▸ Local History ▸ Show History lists the active file's revisions (a `status::Choices` popup) and opens the chosen one in the diff viewer; Revert to Revision… replaces the editor's text with it as one undo step.

## Saving

As in IntelliJ, nothing asks to be saved and nothing is lost. The workbench saves modified files when a tab closes, when the window loses focus (switching apps) and when the app quits (`WindowDelegate::window_focus_changed`, `will_exit`). ⌘S saves all.

## The app

```sh
cargo run --release -p oxide-app -- [DIR | FILE] [FILE…] [--snapshot out.png]
```

The project root is the folder given; for a file, the project a profile says it belongs to (`LanguageProfile::project_root`; the Rust profile answers with its Cargo workspace), else the nearest folder above it with `.git`, else its folder (`profile::project_root`, D-127). Further files open in tabs. The Project view excludes `.git`, `target`, `node_modules` and `.idea`.
