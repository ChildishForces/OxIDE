---
id: keymaps
title: Other editors' keymaps
group: Customizing
order: 83
summary: Use the keyboard shortcuts of VS Code, Sublime Text, Eclipse, Xcode, Visual Studio or another editor instead of IntelliJ's macOS keymap.
---
If your fingers know another editor's shortcuts, OxIDE can use them. Choose the keymap at the top of **Settings ▸ Keymap**; it applies when you click **Apply** or **OK**.

## The keymaps

| Keymap | What it is |
|---|---|
| macOS | IntelliJ's macOS keymap, OxIDE's own (the default) |
| IntelliJ IDEA Classic | IntelliJ's older macOS keymap |
| macOS System Shortcuts | IntelliJ's macOS keymap, without the shortcuts that clash with the system's |
| VS Code (macOS) | Visual Studio Code's |
| Sublime Text (macOS) | Sublime Text's |
| Eclipse (macOS) | Eclipse's |
| Xcode | Xcode's |
| Visual Studio for Mac | Visual Studio for Mac's |
| Visual Studio (macOS) | Visual Studio's, on a Mac keyboard |
| ReSharper (macOS) | ReSharper's |
| Qt Creator (macOS) | Qt Creator's |

They are JetBrains' own keymaps from IntelliJ IDEA Community, so they give OxIDE's actions the keys those editors' users get in IntelliJ. A keymap only changes the actions it gives other keys; every other action keeps its macOS shortcut.

Some keymaps use two-stroke shortcuts, such as VS Code's ⌘K, ⌘C for Comment with Line Comment: press ⌘K, let go, then press ⌘C. While OxIDE waits for the second stroke, the status bar lists what it can finish. See [Two-stroke shortcuts](doc:keymap#two-stroke-shortcuts).

## Your changes

Shortcuts you add or remove on the Keymap page apply on top of whichever keymap you choose, and stay when you switch to another one. **Reset** on an action brings back the chosen keymap's shortcut.

## A keymap from a plugin

A plugin can offer keymaps of its own, which then show in the same list. See [Writing a plugin](doc:plugins).
