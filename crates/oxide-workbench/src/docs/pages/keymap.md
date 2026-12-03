---
id: keymap
title: Keymap
group: Customizing
order: 82
summary: OxIDE's IntelliJ macOS keymap, and how to find an action's shortcut, add or remove shortcuts and reset them on the Keymap page in Settings.
---
OxIDE's keyboard shortcuts are IntelliJ's default macOS keymap, so if you've used IntelliJ IDEA or another JetBrains IDE on a Mac, your shortcuts already work. You can change any of them on the **Keymap** page in Settings. For every action and its current shortcut, see the [actions reference](doc:reference-actions).

## Choosing a keymap

The **Keymap** list at the top of the Keymap page chooses which keys OxIDE uses: its own macOS keymap (the default), one of the predefined keymaps from other editors and plugins, or one of your own. A predefined keymap only changes the actions it gives other keys; the rest keep the default ones. Your own changes on this page apply on top of whichever keymap you choose. Which predefined keymaps there are, and what they're based on, is on a page of their own in this documentation (search for "keymaps").

## The default keymap

Every command in OxIDE is an action with a title, and most have IntelliJ's macOS shortcut. A few to start with:

| Action | |
|---|---|
| Find any action by name | {{action:ide.findAction}} |
| Search for anything | {{action:ide.searchEverywhere}} |
| Open a file by name | {{action:ide.gotoFile}} |
| Open Settings | {{action:ide.settings}} |

The keymap is called **macOS**; it's the only one so far. You can see it checked in the gear's **Keymap ▸** menu at the right of the title bar.

Shortcuts shown anywhere in OxIDE are the ones in effect: menus, Find Action, tooltips and these documentation pages all show your shortcuts once you've changed them.

## Finding an action's shortcut

- Press {{keys:ide.findAction}} and type part of the action's name: each match shows its shortcut.
- Or open the **Keymap** page and search for it.

## Opening the Keymap page

Open **Settings ▸ Keymap** ({{action:ide.settings}}), or click the gear at the right of the title bar and choose **Keymap ▸ Configure Keymap…**.

The page lists every action that has a title, sorted by name, with its shortcuts beside it in macOS notation (⌘, ⌥, ⌃, ⇧). Shortcuts you've changed are shown in blue.

Type in **Search actions or shortcuts** to narrow the list. The search matches an action's name, its id, or its shortcuts: type `⇧⌘F` (or `shift+cmd+f`) to find what that key does. Modifiers go in macOS's order: ⌃ ⌥ ⇧ ⌘.

Click an action to select it, or move the selection with ↑ and ↓.

## Adding a shortcut

1. Select the action.
2. Click **Add Shortcut…**. The row says "Press a shortcut…".
3. Press the keys. Press Escape to stop without adding anything.

A shortcut needs ⌘, ⌃ or ⌥ (or a function key): a plain letter or digit can't be a shortcut, because typing it inserts text. An action can have several shortcuts; adding one keeps the ones it already has.

If other actions already have that shortcut, the page asks what to do, as IntelliJ does:

- **Remove** takes it from them, and the page says so: "Added", the shortcut, then "removed from" and their names.
- **Leave** lets them keep it too. When several actions share a shortcut, the one that applies where you are runs.
- **Cancel** adds nothing.

A shortcut macOS uses itself (⌘Space for Spotlight, ⌃↑ for Mission Control, ⌘H to hide the app, …) can still be added, but the page warns you that macOS may take it before OxIDE sees it.

### Double-modifier shortcuts

Pressing Shift twice opens Search Everywhere, and Control twice opens Run Anything. These are keymap entries like any other, shown as ⇧⇧ and ⌃⌃: remove them or reset them on this page as you would any shortcut.

### Two-stroke shortcuts

A two-stroke shortcut is two key presses in a row, such as ⌘K then ⌘C (written ⌘K, ⌘C). To add one, select the action, click **Add Two-Stroke Shortcut…**, press the first stroke, then the second. The first stroke needs ⌘, ⌃ or ⌥; the second can be a plain key.

When you press a first stroke, the status bar says so and lists what it can finish ("⌘K pressed, waiting for the second stroke: …"). The next key press completes the shortcut. A key that finishes none of them, or Escape, cancels it, and so do a click and switching to another window.

A keystroke that starts a two-stroke shortcut always waits for the second stroke, so an action that has that keystroke on its own can't be reached by it any more. The page warns you when that happens. Such a keystroke isn't shown as a menu item's shortcut either.

### Mouse shortcuts

**Add Mouse Shortcut…** gives the selected action a mouse shortcut: click in the list with modifiers held (⌥⇧-click, ⌘-double-click…), or press the middle, back or forward button. A plain click can't be one. In the editor, a mouse shortcut that's a click first puts the caret where you clicked, then does the action, so an action like Go to Declaration acts on what you clicked. Mouse shortcuts show beside the action's keys.

### Abbreviations

**Add Abbreviation…** gives the selected action a word to find it by: type the abbreviation in Find Action ({{action:ide.findAction}}) or Search Everywhere's Actions tab and the action comes first. Abbreviations show in quotes beside the action's keys.

## Removing and resetting shortcuts

- **Remove Shortcuts** takes every shortcut away from the selected action, its mouse shortcuts and abbreviations too. It stays available from menus and Find Action.
- **Reset** gives the selected action its default shortcuts back.

## Your own keymaps

Beside the **Keymap** list:

- **Duplicate** makes a keymap of your own from the one chosen, with your changes in it, named "… copy", and chooses it. Your changes from then on apply on top of it.
- For your own keymaps, **Name** and **Rename** rename it, and **Delete** deletes it (going back to the macOS keymap).
- **Export…** saves the chosen keymap, with your changes, as a file; **Import…** reads one (as Export writes it, or as a plugin's keymap is written) and adds it to the list as one of yours.

Your keymaps are files in the `keymaps` folder of OxIDE's data folder, listed with "(custom)" after their names.

## Applying keymap changes

Keymap changes are part of the Settings window's draft, like any other setting: click **Apply** or **OK** to use them, or **Cancel** to throw them away (see [Settings](doc:settings#apply-ok-cancel-and-reset)). Once applied, the new shortcuts work at once, and the menu bar shows them.

## Where shortcut changes are kept

Your changes are stored in `settings.toml`, in OxIDE's data folder, under `[keymap]` (see [Settings](doc:settings#editing-settingstoml) for where that is). Only actions you've changed are listed, each with its whole list of shortcuts; an empty list means the action has none. Action ids have dots in them, so they're written as nested tables:

```toml
[keymap.editor]
gotoLine = ["cmd+g"]

[keymap.git]
push = []
```

Shortcuts are written as modifiers then the key, joined by `+`: any of `ctrl`, `alt`, `shift` and `cmd` (OxIDE writes them in that order), then the key, for example `shift+cmd+f` or `alt+f12`. You can edit this by hand; OxIDE reloads the file when you save it.

Keymap changes apply to every project; a project can't have its own shortcuts.
