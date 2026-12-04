---
id: copyright
title: Copyright notices
group: Editing
order: 26
summary: Copyright profiles, the project's default notice, Update Copyright for a file or folders, and the notice in new files.
---
OxIDE can keep a copyright notice at the top of your files, as IntelliJ's Copyright plugin does: in a comment, in each file's own comment syntax.

## Profiles

**Settings ▸ Editor ▸ Copyright** lists your **copyright profiles**, each a name and a notice. They're yours, for every project. **Default project copyright** (or **No copyright**) and **Add the copyright notice to new files** follow the page's **Global | This project** switch, as other settings do: set globally for every project, or for this one alone. **Add** makes a profile (the first becomes the project's default), **Remove** takes the selected one away.

A notice can use these variables, filled in when it's written:

| Variable | Is |
|---|---|
| `$today.year`, `$today.month`, `$today.day` | Today's year, month and day |
| `$today` | Today's date, as `2026-03-09` |
| `$file.fileName` | The file's name |
| `$project.name` | The project folder's name |
| `$username` | Your account's user name |

**Use block comments where the language has them** writes the notice as a block comment (`/* … */`, each line starting ` * `); off, or in a language without block comments, a line comment a line (`// …`, `# …`).

## Updating notices

**Code ▸ Update Copyright…** writes the project's notice into the open file; on the Project view (its right-click menu, or with the tree focused) into the selected files and every file in the selected folders, apart from excluded and hidden folders and files whose language has no comments. A comment at the top of a file that mentions "copyright" is replaced by the notice; otherwise the notice goes at the top (after a `#!` line), with a blank line after it. An open file changes in its editor, so you can undo it there; others change on disk. The status bar says how many files changed.

## New files

With **Add the copyright notice to new files** on (it is at first), files you make from the Project view's **New** menu start with the project's notice.
