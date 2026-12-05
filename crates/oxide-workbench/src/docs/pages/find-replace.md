---
id: find-replace
title: Find and replace
group: Editing
order: 23
summary: Finding and replacing in the current file with the find bar, and across the project with Find in Files and Replace in Files, including masks, scopes, search contexts and the Find window.
---
OxIDE has IntelliJ's two ways to search text: the find bar, for the file you're in, and the Find in Files popup, for the whole project or part of it. To search for symbols, files or commands by name rather than text, use [Search Everywhere](doc:search-everywhere); to find where something is used, use [Find Usages](doc:navigation).

## Finding in the current file

Press {{action:editor.find}} (**Edit ▸ Find…**). The find bar opens at the top of the editor, filled in with the selected text if you've selected part of a line.

![The find bar over the editor, its matches highlighted in the file](screenshot:find-bar)

- **Search as you type:** every match in the file is highlighted, and the first one from the caret is selected. The bar shows which match you're on and how many there are, such as `3/12`.
- **Next and previous:** Enter or {{action:editor.findNext}} goes to the next match; ⇧Enter or {{action:editor.findPrevious}} to the previous. Both wrap round the ends of the file.
- **Select every match:** {{action:editor.selectAllOccurrences}} in the bar selects all the matches in the editor, with a caret at each, and moves the focus there to edit them at once.
- **Without the bar:** {{action:editor.findWordAtCaret}} (**Edit ▸ Next Occurrence of the Word at Caret**) selects the next place the selected text, or the word at the caret, appears, whole words only and wrapping round. It has no key until you give it one.
- **Close:** Escape or the bar's ×. The highlights go with it.

The bar searches again whenever the text changes, so the matches stay right while you edit.

## Find options

The buttons in the find field turn on:

| Button | Option |
|---|---|
| `Cc` | **Match case.** Without it, searches ignore case, as in IntelliJ. |
| `W` | **Words:** match whole words only. |
| `.*` | **Regex:** the query is a regular expression. |

The find bar shows at most 10,000 matches.

## Replacing in the current file

Press {{action:editor.replace}} (**Edit ▸ Replace…**) to open the find bar with a replace row, or press it while the bar is open to add the row.

- **Replace** replaces the selected match and moves on to the next.
- **Replace All** replaces every match in the file, as one undo step.

With **Regex** on, `$1`, `$2` and so on in the replacement insert the matching groups.

## Finding in files

Press {{action:ide.findInPath}} (**Edit ▸ Find in Files…**). The popup opens filled in with the selected text, if you've selected part of a line. Type, and matches from across the project stream in as they're found.

![Find in Files: the query, In Project, Directory and Scope, the matching lines and a preview of the selected one](screenshot:find-in-files)

- **The matches** are listed one a row: the line, with the match highlighted, and the file and line number at the right.
- **The preview** shows the selected match's file, coloured as in the editor, with every match highlighted.
- **Moving through matches:** ↑, ↓, Page Up and Page Down in the search field, or click a row.
- **Opening one:** double-click it, or press Enter. The popup closes, unless it's pinned.
- **Closing:** Escape, or click back in the IDE's window (unless it's pinned).

The header shows how many matches there are and in how many files, such as "13 matches in 4 files".

## The Find in Files window

The Find in Files popup is a window of its own: drag it by its header to move it anywhere, even onto another screen, and drag its edges to resize it. It stays above the IDE, and opens where you last left it in this project.

**The pin** in the header keeps it open: with it on, opening a match or clicking in the IDE leaves the popup where it is, so you can go through matches one by one.

## Search options in Find in Files

- **The search field** has your recent searches (click the icon at its start; the last 20 this session), Clear, and **Match Case**, **Words** and **Regex**, as in the find bar. An invalid pattern turns the field's border red.
- **File mask:** limit the search to files whose names match comma-separated patterns, with `*` and `?`, and `!` to leave files out: `*.txt, !*_test.*`. Typing a mask turns it on.
- **Search context** (the funnel in the header): **Anywhere**, **In Comments**, **In String Literals**, **Except Comments**, **Except String Literals**, or **Except Comments and String Literals**. The funnel is highlighted while a context is on. Contexts use each file's language to tell code, comments and strings apart; files whose language OxIDE doesn't know count as code.

## Scope

Choose where to search with the tabs under the search field:

- **In Project:** every file in the project, leaving out excluded folders (such as build output and `.git`).
- **Directory:** a folder and everything in it. Type its path; it can be inside the project or anywhere else.
- **Scope:** **Open Files**, **Current File**, or a scope: **Project Files**, **Project Production Files**, **Project Test Files**, **Changed Files**, or one of your own (see [Scopes and file colours](doc:scopes)).

Right-click a folder in the [Project view](doc:project-view#the-context-menu) and choose **Find in Files…** or **Replace in Files…** to search in it: the popup opens on its Directory tab.

Files you have open are searched as they are in the editor, unsaved changes included. Files over 2 MB, and files that aren't text in UTF-8 or UTF-16, are skipped. A search lists at most 5,000 matches.

Just after a project opens, the count may say "Indexing…" until OxIDE has listed the project's files; then the search runs. OxIDE also builds a search index in the background (shown among the background tasks) that makes searches faster; it's kept up to date as files change and remembered between sessions.

## Replacing in files

Press {{action:ide.replaceInPath}} (**Edit ▸ Replace in Files…**). The popup adds a replacement field under the search field, with **Preserve Case**, which keeps each match's capitalisation (replacing `Get` with `fetch` gives `Fetch`).

- **Replace** replaces the selected match.
- **Replace All** replaces every match, after asking first.

Open files change in their editors, as one undo step each. **Files that aren't open change on disk, and that can't be undone with Undo**; [Local History](doc:local-history) and version control are your way back. With **Regex** on, `$1` and the like insert the matching groups. After replacing, the popup searches again.

## Results in the Find window

To keep a search's results, click **Open in Find Window** ({{action:find.openInFindWindow}}) at the bottom of the popup. The matches go into the Find tool window ({{action:toolwindow.find}}), grouped by folder and file.

- **Open results in new tab**, beside it, keeps each search in a tab of its own; otherwise the current tab is replaced. Close a tab with its ×.
- **Go to a match:** double-click it or press Enter. {{action:ide.back}} takes you back.
- **The toolbar:** **Rerun** (search again), **Previous** and **Next Occurrence**, **Expand All**, **Collapse All**, and **Preview Source**, which shows the selected match's file beside the list.

Find Usages puts its results in the same window; see [Navigation](doc:navigation).

## Tips for finding

- Select a word before pressing {{keys:editor.find}} or {{keys:ide.findInPath}} to search for it straight away.
- To find a name as code rather than text in comments, set the search context to **Except Comments and String Literals**.
- Pin the Find in Files popup and move it beside the editor to work through a list of matches without reopening it.
- To find where a symbol is used, rather than every place its name appears, use {{action:editor.findUsages}}: it asks the language server, so it doesn't match unrelated names.
- With several carets, {{action:editor.selectNextOccurrence}} selects each next match of the word at the caret, so you can change them all at once. See [Multiple carets](doc:editor#multiple-carets).
