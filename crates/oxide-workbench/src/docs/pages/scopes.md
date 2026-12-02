---
id: scopes
title: Scopes and file colours
group: Tool windows
order: 42
summary: Named sets of the project's files written in the scope language, kept for you or shared with the project; where they're used (Find in Files, the Project view's views), and colouring files by scope in the Project view and the editor tabs.
---
A **scope** is a named set of your project's files, such as "the handlers" or "everything but the tests". OxIDE uses scopes as IntelliJ does: [Find in Files](doc:find-replace#scope) can search one, the [Project view](doc:project-view#views-of-the-project) can show only one's files, and **file colours** tint the files in one.

## The scopes every project has

| Scope | Files |
|---|---|
| Project Files | Every file in the project, leaving out excluded folders |
| Project Production Files | The project's files that aren't tests |
| Project Test Files | Files in test folders (Test Sources Root and Test Resources Root, see [folder kinds](doc:project-view#folder-kinds-sources-tests-and-excluded)) |
| Open Files | The files open in editors |
| Current File | The file you're editing |
| Changed Files | Files version control lists as changed (new, modified, untracked) |

## Making a scope

Open **Settings ▸ Appearance & Behavior ▸ Scopes**:

1. Click **Add**. A new scope is selected, called `Scope` (then `Scope2`, `Scope3`…).
2. Give it a **Name**. Two scopes can't share a name, and a scope can't take a predefined scope's name: the line under the pattern says so, and the scope keeps its old name until you type one that's free.
3. Type its **Pattern**, or build it from the tree below: select a file or folder and click **Include**, **Include Recursively** (a folder and everything under it), **Exclude** or **Exclude Recursively**.

As you type, the line under the pattern says how many files the scope holds, or what's wrong with the pattern, and the tree colours the files in it. **Copy** makes a copy of the selected scope (`ScopeCopy` for `Scope`); **Remove** deletes it. Renaming a scope renames the `$Name` references to it in other scopes' patterns. Your changes on the Scopes and File Colors pages are kept while you look at other pages; click **Apply** or **OK** to keep them, or **Cancel** to throw them away.

**Share through the project** keeps the scope in the project's `.oxide/scopes.toml`, which you can commit so your team has it too. Without it, the scope is yours: it's kept with your other settings for the project. The file is written only when the shared scopes or colours change. If it can't be read (say a merge left conflict markers in it), OxIDE leaves it as it is and tells you, rather than overwrite your team's scopes: fix the file, then save again.

## The scope language

A pattern names files by their path from the project's folder:

| Pattern | Files |
|---|---|
| `file:*.md` | Every Markdown file, anywhere |
| `file:src/*` | The files directly in `src` |
| `file:src//*` | Everything under `src`, however deep |
| `file:src/` | The same: a folder and everything in it |
| `file:*/` | Every file |
| `file:*` | The files at the top level |
| `file:src/main.?s` | `?` is any one character |
| `test:*/` | Every test file |
| `src:*/` | Every file that isn't a test |
| `$Handlers` | The files in the scope named Handlers |

- `*` matches any run of characters, across folders, except at the end of a pattern, where it stays in its folder.
- `//` matches any number of folders.
- A pattern without a prefix is a file pattern: `*.md` is `file:*.md`.
- `lib:` (library files) holds none of the project's files. `file[name]:` is read as `file:`.

Combine patterns with `&&` (both), `||` (either) and `!` (not), and group them with parentheses. `&&` binds tighter than `||`. For example, `file:src//*&&!file:src/generated//*` is everything under `src` but the generated code, and `file:*.md||file:*.txt` is the Markdown and text files. **Exclude** on a pattern holding `||` puts it in parentheses first, so `(file:src//*||file:tests//*)&&!file:src/generated//*` leaves the generated code out of both. Matching ignores case on macOS and Windows, as their file systems do.

### Referring to other scopes

`$Name` is the files in the scope called *Name*. As in IntelliJ, a name ends at a space or an operator, so `$` can only refer to a scope whose name has neither: the names OxIDE gives new scopes and copies can always be referred to. You can't rename a scope that others refer to into a name with a space.

A scope that refers to itself, directly or through other scopes (`$A` in A's pattern, or A naming B and B naming A), is an error: the line under the pattern names the scopes going round, and the scope holds no files until you change it.

## File colours

**Settings ▸ Appearance & Behavior ▸ File Colors** colours files by scope: each row is a scope and a colour (Blue, Green, Orange, Rose, Violet, Yellow or Gray). A file gets the colour of the first row whose scope holds it; **Move Up** and **Move Down** change the order. **Add** and **Remove** add and delete rows; **Share through the project** keeps a row in `.oxide/scopes.toml`.

The colour shows as the background of the file's row in the Project view and of its editor tab. Search results show it too: the file rows of Recent Files, Search Everywhere and the Find window. Turn colours off with **Enable file colors**, or just in one place with **Use in editor tabs**, **Use in project view** and **Use in search results**.
