# ADR 0002: Keymap, actions and the responder chain

- **Status:** accepted (maintainer, 2026-11-21)
- **Builds on:** ADR 0001 (AppKit-style widgets), D-053

## Context

Keys reach `kit` widgets the way `keyDown:` reaches AppKit views: the first responder gets the event, and unhandled events bubble to ancestors and then to the window delegate. Three AppKit layers are missing, and an IDE needs all three:

1. **A key-equivalent pass.** Today a Cmd-shortcut goes to the focused widget first, so any widget can accidentally swallow an application shortcut.
2. **Action messages.** AppKit's `interpretKeyEvents:` turns keys into commands (`moveUp:`, `insertNewline:`, `copy:`) that travel the responder chain, and `validateMenuItem:` asks who can handle them. Our widgets hard-code raw keys instead: the editor matches arrow keys itself.
3. **A keymap.** IntelliJ's action system is a keymap from keystrokes to action IDs, resolved against the focused component's context, with per-action enabled state. Menus, toolbars, Find Action and keymap import (PLAN §2.8) all depend on it.

Two smaller gaps: a widget can't refuse to lose focus (`resignFirstResponder`), and the chain ends at the window delegate.

## Decision

### Actions

`Action` is a string ID. Command names follow **AppKit's standard selectors** for text and navigation commands, because they're familiar, complete and tool-independent:
- navigation and selection: `moveUp`, `moveDown`, `moveLeft`, `moveRight`, `moveWordLeft`, `moveToBeginningOfLine`, `moveToEndOfDocument`, `pageDown`, and each `*AndModifySelection` variant;
- editing: `deleteBackward`, `deleteWordBackward`, `insertNewline`, `insertTab`, `insertBacktab`, `cancelOperation`;
- clipboard and undo: `selectAll`, `copy`, `cut`, `paste`, `undo`, `redo`.

IDE commands are namespaced (`editor.duplicateLine`, `tree.expandAll`, `file.saveAll`, `debug.flashRepaints`). The keymap importer will map IntelliJ action IDs (`EditorUp`, `$Copy`, `EditorDuplicate`…) onto these.

### Keymap

`Keymap` maps a `Keystroke` (modifiers plus a base key) to an ordered list of actions.
- **Keystrokes:** parsed from strings like `"cmd+shift+z"`; built from winit events using the key *without* modifiers, so Shift+Z still matches `shift+z`.
- **Default keymap:** a built-in macOS keymap mirrors IntelliJ's macOS defaults for the commands we implement.
- **Later:** two-stroke chords and importing IntelliJ's keymap XML.

### Dispatch order for a key press

1. **Mapped keystroke → actions.** For each mapped action, in order, the action goes:
   1. to key-taking overlays, deepest-first inside each (a lookup popup handles `moveDown`);
   2. to the first responder, then up its ancestors to the root widget;
   3. to the window (`KitWindow` built-ins such as `insertTab` → next key view, `debug.flashRepaints`);
   4. to the window delegate;
   5. to the application responder.

   The first that handles it wins. Unlike AppKit, all mapped keys (Cmd-shortcuts and plain command keys) take this path *before* raw delivery. That covers both `performKeyEquivalent:` and `interpretKeyEvents:` with one rule: **a keystroke the keymap knows about is a command, not text.**
2. **Unmapped keystroke → raw `KeyDown`** along the same chain. Widgets that take text (the editor, text fields, the tree's speed search) insert `key.text` here. Printable characters without Cmd or Ctrl are never mapped.
3. **IME events** go to the first responder, as now.

### Validation

`Widget::validate(action) -> bool` answers "would you handle this right now?". `WidgetTree::validate_action` walks the same chain to find the handler. Menus, toolbars and Find Action will use it to show enabled states.

### Focus

`Widget::can_resign_focus()` lets a widget refuse to lose focus, like `resignFirstResponder` returning NO. A refused focus change is dropped.

## Consequences

- **Widgets implement `perform(action)`** for commands and keep raw `KeyDown` handling only for text input.
  - The editor, tree, list, popup list, text field and button are ported.
  - Their behaviour becomes **unit-testable by sending actions**, which also fixes the gap noted in D-053: winit's `KeyEvent` can't be constructed in tests, but actions can.
- **Shortcut changes follow IntelliJ:**
  - Expand all / Collapse all become `cmd+=` / `cmd+-`;
  - the debug repaint flash moves off `cmd+shift+f`, which is IntelliJ's Find in Path, to `cmd+alt+shift+f`.
- **Menus and Find Action** can be built on `validate_action` and the keymap without further framework changes.
