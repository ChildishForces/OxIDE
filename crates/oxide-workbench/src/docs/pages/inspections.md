---
id: inspections
title: Inspections
group: Tool windows
order: 44
summary: Inspections and inspection profiles: turning inspections on and off, their severities and your own, suppressing a problem, fixing all of a kind in a file, Inspect Code and its results, Run Inspection by Name, Code Cleanup, and sharing the project's profile.
---
Every problem OxIDE shows comes from an **inspection**: a check with a name, a group and a severity. Most come from your project's language servers (a compiler error, an unused variable, a linter's warning); others OxIDE runs itself. Inspections are set in **inspection profiles**, as in IntelliJ.

## Inspection profiles

Open **Settings ▸ Editor ▸ Inspections** ({{action:ide.settings}}). At the top, **Profile** chooses the profile the project uses:

- **Project Default (Project)** is stored with the project, in `.oxide/inspections.toml`. Commit it to share it with everyone who works on the project.
- **Default (IDE)**, and any profile you make, are stored with your own settings and can be used in any project.

Beside it:

| Button | What it does |
|---|---|
| **Duplicate** | Makes an IDE profile copied from this one, and uses it |
| **Delete** | Deletes this IDE profile (not Default or Project Default) |
| **Export…** | Saves the profile to a TOML file |
| **Import…** | Adds a profile from such a file, as an IDE profile |
| **Restore Defaults** | Puts every inspection in this profile back as it was |
| **Name** | Renames the profile (not Default or Project Default) |

## Turning inspections on and off

The list shows every inspection your languages and tools declare, by group (a language, then its compiler, its language server, its linter and their own groups). Each language's page says what it lists. Click a group to open or close it, and type in **Search inspections** to find one by its name, group or id.

Each has a checkbox: clear it and its problems no longer show anywhere (the editor, the Problems window, commit checks). A group's checkbox turns everything in it on or off; a dash means some are on.

A language's tooling may pass the profile on to its own tools, so that a linter's output agrees with it: see the language's page.

## Severities

Select an inspection to see what it finds and choose its **Severity**:

| Severity | How it shows |
|---|---|
| **Error** | A red wavy underline and a red mark on the scrollbar |
| **Warning** | A yellow wavy underline and a yellow mark |
| **Weak Warning** | A grey wavy underline, no mark |
| **Server Problem** | As a warning |
| **Grammar Error** | A blue-green wavy underline |
| **Typo** | A green wavy underline |
| **No highlighting (fix available)** | Not shown, but its fixes are still offered at the caret |

Inspections whose tool chooses the level (a compiler's lints, which the code itself can make errors) show as their tool reports them until you choose a severity.

### In scopes

An inspection can be set differently in some [scopes](doc:scopes) than everywhere else, as in IntelliJ: tests at a weaker severity, generated code not checked at all. Under the selected inspection, **Add scope…** lists the scopes (the predefined ones and your own); choosing one adds a row for it, on and at the inspection's severity to start with. Each row has a checkbox (on or off in that scope), its severity, **↑** and **↓** to order the rows, and **Remove**. The first row whose scope holds a file decides for it; the severity below them, then labelled **Everywhere else**, applies to every other file. The settings go with the profile (and into `.oxide/inspections.toml` for Project Default).

**Edit Severities…** lists your own severities: each has a name, a colour (`#RRGGBB`), an effect (underwaved, underscored, bold underscored, dotted, bold dotted, or none) and whether it marks the scrollbar. Choose one for any inspection.

## Suppressing a problem and other options

Put the caret on a problem and press {{action:editor.showIntentionActions}}. A quick fix for it has a ▸ at its end; press → (or click the ▸) for the problem's options. A problem without a fix gets a row of its own, **'Name' inspection options**:

- **Fix all 'Name' problems in file** applies a fix to every problem of that inspection in the file, as one change. It isn't offered where the fixes need a choice from you (a typo's word), as in IntelliJ.
- **Suppress for statement**, **function**, **module**, **file**… add the language's own suppression where it has one (an attribute on the statement, the function, a module in the file, or the whole file, say).
- **Suppress for statement with comment** (and function, module, file) adds a `noinspection` comment on the line above (above its attributes, if it has any): `// noinspection inactive-code`. The comment suppresses the inspection in everything the statement or item spans. A comment at the very top of a file suppresses the inspection in the whole file; `noinspection ALL` suppresses everything.
- **Disable inspection** clears its checkbox in the current profile.
- **Disable highlighting, keep fix** sets its severity to No highlighting (fix available).
- **Edit inspection profile setting** opens Settings ▸ Editor ▸ Inspections at it.

Press ← to go back to the list.

## Inspect Code

**Code ▸ Inspect Code…** ({{action:ide.inspectCode}}) runs the inspections over more than the file you're in. Its dialog, **Specify Inspection Scope**, asks:

- **Inspection scope:** **Whole project**, **Uncommitted files** (changed or new in version control), the current **File**, its **Directory**, or any [scope](doc:scopes), predefined or your own; from the [Project view](doc:project-view#the-context-menu), the files and folders selected there come first. Excluded folders and ignored files are left out, and so are files no language inspects.
- **Include test sources:** off leaves out files in `tests`, `test`, `benches` and `__tests__` folders and files named as tests are (`name_test.*`, `test_name.*`, `name.test.*`, `name.spec.*`).
- **Inspection profile:** which profile's inspections and severities to use.

Press **Analyze**. Files that aren't open are read in the background and opened out of sight for their language servers, a few at a time so that OxIDE stays responsive; once the servers have loaded, checked the files and gone quiet, the problems are collected and the files closed. A background task in the status bar shows the run; choosing Inspect Code again while it runs stops it.

## Run Inspection by Name

**Code ▸ Run Inspection by Name…** ({{action:ide.runInspection}}) lists every inspection, with its group; type to filter, and press Enter. The same scope dialog follows, and only that inspection's problems are collected.

## Inspection Results

The results open in the [Problems](doc:problems) window, in a tab of their own: **Inspection Results:** the profile (or the inspection) **on** the scope. Close the tab with its ×.

The tree lists each inspection (its groups and name, and how many problems), each file under it, and each problem under its file, by line. Enter or a double-click goes to a problem, and **Show Quick Fixes** lists its fixes, as in the other tabs. The toolbar's last three buttons work here:

| Button | What it does |
|---|---|
| **Rerun Inspection** | Runs the same inspection again, with the same scope and profile |
| **Exclude / Include** | Excludes the selected problem, or everything under the selected node, from the results; again includes them |
| **Export** | Saves the results as an HTML page (a table per inspection) or as XML (IntelliJ's shape: a `<problem>` per problem with its file, line, inspection, severity and description) |

**View Options** (the eye) has **Group by Severity** (a node per severity above the inspections), **Group by Directory** (a node per folder between an inspection and its files) and **Show Excluded** (excluded problems shown struck through rather than hidden).

### Offline results

**Code ▸ View Offline Inspection Results…** opens the results `oxide inspect` wrote (`inspections.json`) in the Problems window, as if Inspect Code had just run. See [Formatting and inspecting without a window](doc:getting-started#formatting-and-inspecting-without-a-window).

## Code Cleanup

Some inspections are **cleanup** inspections: their fixes are safe to apply without asking (removing an unused import, a needless `return`). The inspections page says so under the selected one.

- **Code ▸ Code Cleanup…** ({{action:ide.codeCleanup}}) asks for a scope and profile as Inspect Code does, then fixes every problem of the profile's cleanup inspections in those files. Files that weren't open are saved; open ones are left changed for you to look at. The status bar says how many problems were fixed.
- **Code ▸ Silent Code Cleanup** ({{action:ide.silentCodeCleanup}}) does the current file with the current profile, without asking.
- **Run code cleanup** in **Settings ▸ Tools ▸ Actions on Save** does it to each changed file when you save with {{action:file.saveAll}} (see [Actions on Save](doc:code-actions#actions-on-save)).
- **Cleanup** in the Commit window's Commit Options does it to the files being committed (see [Git](doc:git)).

A fix is chosen per problem as **Fix all** chooses it: the problem's only fix, else the one its language server prefers, else the one most of the problems share. Fixes that would overlap are left for another run. After OxIDE's own fixes change a file, its language server's problems are looked at again for the new text before their fixes are applied.
## Spelling

The **Proofreading ▸ Typo** inspection is OxIDE's spellchecker: it marks misspelled words in comments, strings, declared names, documents and commit messages. See [Spelling](doc:spelling).
