---
id: import-settings
title: Importing settings from another editor
group: Customizing
order: 84
summary: Bring your theme, editor font, editor options and keyboard shortcuts over from VS Code, Cursor, VSCodium, Windsurf or a JetBrains IDE.
---
Coming from another editor? OxIDE can read its settings and use them as its own. Choose **File ▸ Manage IDE Settings ▸ Import Settings…** ({{action:ide.importSettings}}), or **Import Settings…** at the bottom of the welcome screen.

![The Import Settings dialog with the editors it found (VS Code and Cursor) and what to bring over from the one chosen](screenshot:import-settings)

The dialog lists the editors whose settings it found on this computer. Choose one, untick anything you don't want, and click **Import**. The settings replace OxIDE's of the same kind, for every project, and the status bar says how many changed and what couldn't be carried over.

## Where it looks

| Editor | Its settings |
|---|---|
| VS Code, VS Code Insiders, VSCodium, Cursor, Windsurf | `settings.json` and `keybindings.json` in its `User` folder |
| IntelliJ IDEA, RustRover, PyCharm, WebStorm, GoLand, CLion, PhpStorm, Rider, RubyMine, DataGrip, DataSpell, Aqua | its newest version's settings folder |

## What comes over

- **Appearance:** light or dark theme, following the system's appearance, the IDE's zoom (VS Code) and compact mode (JetBrains).
- **Editor font:** the font and a fallback, its size, line height and ligatures.
- **Editor options:** indents, line numbers, whitespace, the right margin, the minimap, sticky lines, the caret's blinking, closing brackets and quotes, trailing spaces, reformatting and optimizing imports on save, inlay hints, completion popping up as you type.
- **Keymap:** from VS Code, OxIDE's VS Code keymap, with your own `keybindings.json` changes on top for the commands OxIDE has. From a JetBrains IDE, the keymap you use there; a keymap of your own becomes the one it's based on, plus your changes.

Settings OxIDE has no equivalent for are left out, as are shortcuts for commands it doesn't have. A theme comes over as OxIDE's Light or Dark, whichever it is closest to.
