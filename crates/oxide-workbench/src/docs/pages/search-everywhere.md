---
id: search-everywhere
title: Search Everywhere
group: Navigation
order: 30
summary: Finding files, classes, symbols, actions and text with Search Everywhere, including libraries' symbols, Go to Class, File and Symbol, Find Action, Recent Files and Go to Line/Column.
---
Search Everywhere is one popup for finding anything in your project by name: a file, a class, a function or other symbol, or a command. It works as IntelliJ's New UI Search Everywhere does, with the same keys.

## Opening Search Everywhere

Press Shift twice quickly (Shift pressed and released on its own, then again) to open Search Everywhere on its **All** tab. You can also choose **Navigate ▸ Search Everywhere**.

Each tab has its own command, which opens the popup straight on that tab:

| To find | Command |
|---|---|
| Classes and other types | {{action:ide.gotoClass}} |
| Files | {{action:ide.gotoFile}} |
| Symbols (functions, constants, fields, types…) | {{action:ide.gotoSymbol}} |
| Actions (commands) | {{action:ide.findAction}} |

The Go to commands are in the **Navigate** menu; Find Action is also in the **Help** menu.

## Using the popup

![Search Everywhere with "todo" typed: classes, files, symbols and actions that match](screenshot:search-everywhere)

- Type to search. Results update as you type; the previous results stay on screen until new ones arrive, so the list doesn't flicker.
- Press Tab or Shift-Tab to move to the next or previous tab, or click a tab.
- Press the Up and Down arrows (or Page Up and Page Down) to move through the results; the selection wraps around at the ends.
- Press Enter, or click a result, to choose it.
- Press Escape, or click outside the popup, to close it without choosing.

The letters matched in each result are highlighted. When nothing matches, the list says "Nothing found".

## The tabs

- **All** shows a few results of each kind, in sections: Classes, Files, Symbols and Actions.
- **Classes** shows types only: classes, structs, enums and interfaces.
- **Files** shows files in the project.
- **Symbols** shows every kind of symbol: functions and methods, constants, variables, fields and types.
- **Actions** shows commands, with each one's shortcut at the right. Commands that can't run where you are now are left out unless **Include disabled actions** is ticked. Under them, **Options** lists settings whose names match what you typed, with each one's page: an on/off setting shows **ON** or **OFF**, and choosing it turns it the other way there and then (the status bar says so); choosing any other opens its page in Settings. The All tab shows them too.
- **Git** finds branches and tags whose names have what you typed, then commits whose message has it or whose hash starts with it (the 50 newest), each with its short hash, author and date. Choosing one shows it in the Git window's log.
- **Text** finds text in the project's files, case ignored: each line that holds it, the matches highlighted, with its file and line number at the right. Choosing one opens the file at the match. It's the quick version of [Find in Files](doc:find-replace), which has the options (case, words, regular expressions, scopes).

### Filtering and the Find window

Two buttons sit at the right of the search field, as in IntelliJ:

- **Filter** (on the Classes, Symbols, Files and Text tabs) lists what can be left out: kinds of symbol (functions, fields, structs…) or the project's file types, each ticked while it's shown. Untick one to leave it out; the button stays highlighted while something is. What you leave out on a tab is remembered for the next search.
- **Open in Find Tool Window** shows the tab's results in a tab of the [Find window](doc:navigation#find-usages-and-the-find-tool-window) of their own, where they stay after the popup closes.

### Prefixes

Start the search with a tab's name after a slash to search that tab, as in IntelliJ: `/files main`, `/symbols todo`, `/actions line numbers`, `/classes`, `/text`, `/all`. Typing just `/` lists them.

### The calculator

Type an arithmetic expression on the All tab, such as `2 + 3 * 4` or `sqrt(2) / 3`, and a **Calculator** section shows its value first; choose it to copy the value. It knows `+ - * / %`, `^` (or `**`) for powers, brackets, hex numbers (`0x1f`), `pi` and `e`, and `sqrt`, `abs`, `sin`, `cos`, `tan`, `ln`, `log`, `exp`, `floor`, `ceil`, `round`, `min` and `max`.

## Include non-project items

The check box at the popup's top right widens the search. On the Classes, Symbols and All tabs, **Include non-project items** adds symbols defined in libraries your project uses, as far as the language's server can find them (their paths are shown under `~` where they sit). On the Actions tab the box is **Include disabled actions**.

Pressing a tab's command again while the popup is open on that tab ticks or unticks the box, as in IntelliJ: {{action:ide.gotoClass}} twice finds classes in libraries too.

## How matching works

You don't need to type a whole name. The letters you type must appear in the name in order, and matches at the start of words score highest, so `gcs` finds `get_current_state` and `TodoList` is found by `tdl`. Case doesn't have to match.

For files:

- A query matches the **file name**. When two files match equally well, the one less deep in the project and the shorter name come first.
- Put a `/` in the query to match the **path** instead, for example `routes/index` to find `src/routes/index.html` among many `index` files.
- Files in excluded folders (build output and folders you've marked as excluded) aren't listed. See [Folder kinds](doc:project-view#folder-kinds-sources-tests-and-excluded).

Classes and symbols come from your project's language servers, so they need a language server running for the file types you're searching. Only symbols defined in the project are shown, unless [Include non-project items](doc:search-everywhere#include-non-project-items) is ticked.

## Choosing a result

- A **file** opens in the editor (or its tab is selected if it's already open).
- A **class or symbol** opens its file with the caret on it, scrolled so it sits in the top third of the editor.
- An **action** runs, just as if you'd chosen it from a menu or pressed its shortcut.

Every jump from Search Everywhere is remembered, so {{action:ide.back}} takes you back to where you were. See [Back and Forward](doc:navigation#going-back-and-forward).

## Recent files in Search Everywhere

With nothing typed, the Files and All tabs list your open editors as **Recent Files**, so Search Everywhere followed by Enter is a quick way to switch tabs.

## Find Action

{{action:ide.findAction}} opens the Actions tab. Type part of a command's title to find any command OxIDE has, including ones with no shortcut and ones not in any menu, such as tool windows and profile actions. Choosing one runs it. This is also the easiest way to discover a command's shortcut: it's shown at the right of each result.

To give a command a shortcut, select it and press **⌥⏎** instead of Enter: Settings opens on the [Keymap](doc:keymap) page with the command found and waiting for the keys you press.

## Recent Files

{{action:ide.recentFiles}} (also **View ▸ Recent Files**) opens a list of the files you've looked at lately, most recent first, followed by any other open tabs. The file you were in before the current one is selected, so pressing the shortcut and then Enter flips back to the previous file.

![Recent Files: the files opened most recently, newest first](screenshot:recent-files)

- Each row shows the file's icon, its name and its folder.
- Type to search the list, then press Enter or double-click to open a file.
- The list is remembered per project and follows files you move or rename.
- Press the shortcut again while the list is open to show only the files you've edited (**Recently Edited Files**); again, all of them.

## The Switcher

Hold ⌃ and press ⇥ ({{action:ide.switcher}}) for the **Switcher**, as in IntelliJ: the tool windows in one column (with their shortcuts) and your files in the other, the current one first and then the rest by when you last looked at them. It opens on the file you were in before this one, so a quick ⌃⇥ goes back and forth between two files.

- **Keep ⌃ held** and press ⇥ again to move down the files ({{action:ide.switcherBackward}} to move up), or use the arrow keys: ← and → between the columns.
- **Let go of ⌃** to open what's selected: a file in the editor, or a tool window. Enter or a click does the same.
- **Backspace** closes the selected file's tab, leaving the Switcher open; Escape closes it without switching.

## Go to a line and column

{{action:editor.gotoLine}} (**Navigate ▸ Line/Column…**) opens a small field over the editor. Type a line number, or `line:column` (both counted from 1), and press Enter. The field's hint shows where the caret is now. {{action:ide.back}} returns you to where you were.

You can also click the caret position (such as `13:19`) in the status bar to open the same field.
