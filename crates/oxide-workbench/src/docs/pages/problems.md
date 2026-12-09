---
id: problems
title: Problems
group: Tool windows
order: 43
summary: The Problems tool window: errors and warnings from language servers for the current file, errors for the whole project, filtering, grouping, previewing and fixing them, and going to a problem.
---
The Problems tool window lists the errors and warnings in your code, as IntelliJ's does. It's at the bottom of the window; toggle it with {{action:toolwindow.problems}}.

## Where problems come from

Problems are the diagnostics your project's language servers report: compiler errors, type errors, warnings and lints. They appear as you type, for the text on screen. Some language servers also run a fuller check (often when you save) that reports on files you don't have open; their errors show in the Project Errors tab.

The same problems are underlined with a wavy line in the editor and marked on the editor's scrollbar. Hover over an underline to read the message.

The Problems window lists errors, warnings and weak warnings (typos among them), not hints. Which problems show, and at what severity, is up to the project's inspection profile; see [Inspections](doc:inspections).

## File and Project Errors

Two tabs in the window's header choose what's listed:

- **File** lists the active editor's errors and warnings. It follows you as you switch tabs.
- **Project Errors** lists the errors in every file the language servers have reported on, open or not. For open files, the errors shown are their current ones, as you've edited them. Warnings aren't listed here.

A language's tooling can add tabs of its own, listing what its own check finds (the language's page says what); such a tab is checked when you show it, and again after you save files while it shows.

Press {{action:editor.nextTab}} or {{action:editor.previousTab}} anywhere in the window to move to the next or previous tab.

Two more come and go: **Code Analysis**, with what a commit's Analyze code found (see [Git](doc:git)), and **Inspection Results**, with what Inspect Code found (see [Inspections](doc:inspections#inspection-results)). Each closes with its ×.

## Reading the list

Problems are grouped by file. Each file shows its icon, its path and a count such as "2 errors, 1 warning"; under it, each problem has an error or warning icon, the first line of its message, and its `:line:column` at the right. Errors come first, then warnings, each in line order; files are sorted by path.

![The Problems tool window: two errors in the current file, each with its line, beside the editor](screenshot:problems-window)

When nothing is listed, a note in the middle of the window says why: "No file open", "No problems in notes.md", "No errors found in the project" or "Nothing matches".

## Going to a problem

Press Enter or double-click a problem to open its file with the caret at the problem. Doing the same on a file's row opens the file at its start. {{action:problems.jumpToSource}} (**Jump to Source**) does the same and puts the focus in the editor.

## A problem's menu

Right-click a problem (or a file's row) for:

- **Jump to Source** ({{action:problems.jumpToSource}}): its place in the editor.
- **Show Quick Fixes** ({{action:editor.showIntentionActions}}): the fixes offered there.
- **Copy Problem Description** ({{action:copy}}): the problem's whole message; on a file's row, each of its problems' messages, a line each.
- **Show Problem Description**: the whole message, and where it is, in a dialog.

{{action:copy}} copies the selected row's descriptions too, whenever the list has the focus.

## The toolbar

The buttons down the window's left side:

| Button | What it does |
|---|---|
| **View Options** (the eye) | A menu: **Show Errors** and **Show Warnings** choose which severities the File tab lists (one always stays on), and **Group by Severity** puts an **Errors** group and a **Warnings** group above the files. Project Errors lists errors only, so its severities can't be changed |
| **Show Quick Fixes** (the light bulb) | With a problem selected, goes to it in the editor and lists the fixes the language server offers there, as {{action:editor.showIntentionActions}} does |
| **Preview Source** | Opens a pane at the right showing the selected problem's file at the problem. Click again to close it. A file open in the editor is shown as it is there, and you can edit it in the preview: it's the same text. A file that isn't open is shown read-only, as it is on disk |
| **Rerun Inspection**, **Exclude / Include**, **Export** | In the Inspection Results tab only: see [Inspection Results](doc:inspections#inspection-results) |

## Filtering problems

Type in the **Filter problems** field above the list to keep only the problems whose message or file path contains the text (any case). Matches are highlighted. A file whose path matches keeps all its problems.

## A problem's related places

Some problems involve more than one place: the language server names the others, each with what it says of it. While the caret is on such a problem (or on one of its places), the editor marks them all in the file: the problem's own place outlined, each other place highlighted with its note at the end of its line (`← immutable borrow occurs here`), and a bracket in the left margin joins them from the first line to the last. Move the caret off the problem and they go.

## Tips

- If problems stop updating, the language server may have stopped or be busy. Click the language services button in the status bar (or choose **Window ▸ Show Language Services**) to see each server's state, and use **Restart** there, or {{action:ide.restartLanguageServers}}, if one is stuck. Its log, in the Language Services tool window, says what went wrong (see [Language Services](doc:languages-and-profiles#language-services)).
- To fix a problem, select it and click the light bulb, or put the caret on it in the editor and press {{action:editor.showIntentionActions}}, to see the fixes the language server offers. See [Code actions](doc:code-actions).
