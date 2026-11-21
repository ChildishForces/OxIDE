# The workbench (`oxide-workbench`) and the app (`oxide`)

The IDE frame, built on `kit` (D-074). It never names a language: tool windows, highlighters and status segments are **contributions**. Generic ones come from the app, language ones from Language Profiles (D-070).

```text
┌──┬───────────┬──────────────────────────┬───────────┬──┐
│  │           │ tabs                     │           │  │
│s │  left     │ editor                   │  right    │s │
│t │  tool     │                          │  tool     │t │
│r │  windows  ├──────────────────────────┤  windows  │r │
│i │           │ bottom tool windows      │           │i │
├──┴───────────┴──────────────────────────┴───────────┴──┤
│ status bar                                              │
└─────────────────────────────────────────────────────────┘
```

## Layout

- **Docking areas.** Three `kit` splits (`split`, D-073), nested:
  - `left | (center | right)`;
  - center is `editor / bottom`.

  Each area's pane is the split's sized, collapsible side, so showing or hiding an area slides it (180 ms). The splits are assembled inside-out with `WidgetTree::detach`.
- **Tool windows.** A `ToolWindow` has an id, title, `Anchor` (left, bottom or right), stripe label, optional keys, `open` at start, and a `content` builder.
  - Its content is wrapped in a header (title) and put in its area's deck.
  - An area shows one tool window at a time; the others are `set_hidden`.
  - Its toggle action is `toolwindow.<id>`. Keys are bound, it's listed in View › Tool Windows, and Find Action finds it.
- **Toggle (IntelliJ):**
  - if the tool window isn't shown, or is shown but not focused, the action shows it and focuses its first focusable widget;
  - if it's shown and focused, it hides the area and focuses the editor;
  - ⌘⇧F12 hides all.
- **Stripes.** A button per tool window: left and right tool windows on their side's stripe, bottom ones at the foot of the left stripe (IntelliJ's new UI). An empty stripe is hidden. Buttons dispatch the toggle action.
- **Editor area** (`EditorArea`):
  - a `TabBar` over one `EditorView` per document, with only the selected one shown, so each keeps its caret, scroll and undo;
  - opening a file that's already open selects its tab;
  - closing **saves** a modified file (IntelliJ autosaves) and selects a neighbour;
  - duplicate names get their folder in the tab title;
  - modified dots update per tab.
- **Status bar.** Left: the active file and caret (or the editor's status message). Right: `Workbench::status_segments` (contributed).

## Actions (IntelliJ macOS keys)

| Action | Keys |
|---|---|
| `toolwindow.project` (Project) | ⌘1 |
| `toolwindow.problems` (Problems) | ⌘6 |
| `editor.closeTab` | ⌘W |
| `editor.nextTab` / `editor.previousTab` | ⌃→ / ⌃←, ⌘⇧] / ⌘⇧[ |
| `toolwindow.hideAll` | ⌘⇧F12 |
| `file.saveAll` | ⌘S |

## Opening files

Tool-window content gets a `WorkbenchHandle`. `handle.open(path)` queues a file, and the workbench opens it in `will_draw`, on the next frame. The Project view (`TreeView::on_open`) uses it: Enter or a double-click on a file opens it; on a folder, they expand it.

## The app

```sh
cargo run --release -p oxide-app -- [DIR | FILE] [--snapshot out.png]
```

The project root is the folder, or the nearest folder above the file with `.git`. The Project view excludes `.git`, `target`, `node_modules` and `.idea`.
