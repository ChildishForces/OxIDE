---
id: local-history
title: Local History
group: Editing
order: 24
summary: How OxIDE keeps recent versions of your files, apart from version control; a file's, a folder's or the project's history; labels; going back to a version or a change, and getting deleted files back.
---
Local History is OxIDE's own record of your files' recent versions, kept apart from version control. Because OxIDE saves for you, Local History is how you get back to the text as it was before a change you didn't mean to keep, even if you never committed it.

## What Local History keeps

OxIDE keeps a file's text:

- **when a file is first opened** in an editor ("Opened");
- **every time it's saved**, however it's saved: {{action:file.saveAll}}, closing its tab, switching to another app or quitting ("Saved");
- **before a coding agent changes it** ("Before an agent's edit"), so you can always go back to what you had before an agent's work;
- **when it's deleted**, from the Project view or by an agent ("Deleting", "Agent's deletion"): its text, and that it was deleted, so you can get it back;
- **when another program changes or deletes it**, if Local History already has a version of it ("External change", "External deletion");
- **when a revert puts it back** ("Revert to …"), so a revert can be undone too.

A version that's the same as the one before it isn't kept twice. Versions are kept for five days (see [Keeping and limits](doc:local-history#keeping-and-limits)).

Local History belongs to the project and is stored with OxIDE's own data, never in the project folder, so it doesn't show up in version control.

## Showing a file's history

1. Open the file, and make its tab the current one.
2. Choose **File ▸ Local History ▸ Show History** ({{action:localHistory.show}}). It's also in the editor's and the tab's right-click menus, under **Local History**.
3. A list of the file's versions opens, newest first, each with when it was kept and why ("Saved", "Opened").
4. Choose one. It opens in a diff tab, titled with when it was kept: that version on the left, read-only, and the file as it is now on the right.

![A file's Local History opened as a diff: the version from Local History beside the current one, the added line highlighted](screenshot:local-history)

The right side of the diff is the file itself: you can edit it there, or put back individual changes from the old version with the arrows between the two sides. See [Git](doc:git) for how the diff viewer works.

If the file has no versions yet, the status bar says "No local history for this file yet".

## Labels

A label marks the project as it is now, so you can find this moment again in its history, before a big refactoring, say.

1. Choose **File ▸ Local History ▸ Put Label…** ({{action:localHistory.putLabel}}). It's also in the editor's **Local History** menu and the Project view's.
2. Type a name, and click **OK**.

Labels show in every history: a file's list shows "Label: name" with the file as it was then, and a folder's list shows the label among the changes.

OxIDE puts some labels itself, as IntelliJ does: **Commit: ** and the commit message's first line after each commit, and **Tests passed: ** or **Tests failed: ** and the configuration's name after a test run.

## A folder's, the project's or several files' history

1. In the Project view, right-click a folder, the project's own folder at the top, or several selected files and folders.
2. Choose **Local History ▸ Show History** (or {{action:localHistory.show}} while the Project view has the focus).

The **Local History** window lists the changes made to the files in it, newest first: each save, deletion, change from another program and revert, with when it was made and why, and the labels among them. Select a change to see the files it touched on the right: **M** changed, **D** deleted, **A** added (back after being deleted). A file's first version isn't a change: it's where its history starts.

- **Show Difference** (or double-click a file): what the change did to the file, in a diff tab: before on the left, after on the right.
- **Revert**: goes back to before the selected change. It, and every later change to the files in the folder, is undone. On a label, it puts the files back as they were when the label was put.
- **Revert Selection**: does the same for the selected file only.
- **Create Patch…**: saves what the selected change did as a patch file (a unified diff, as `git diff` writes it), to apply with Git or **Git ▸ Patch ▸ Apply Patch…**.

The field beside the buttons searches the files' text: type a word and the list keeps the changes where a file contained it, before or after (case doesn't matter). Clear it to see every change again.

Your open files are saved first, so unsaved edits are reverted too. Files that weren't open are written; open ones change in their editors, as one undo step, and are saved. A file that didn't exist then goes to the Trash. If a file that isn't open was changed by another program since Local History last kept it (or a new file is where a deleted one was), its text is kept first, as an "External change", so a revert never loses it. The revert is itself a change in the history ("Revert to …"), the files it deletes included, so you can revert it in turn.

### Recent Changes

{{action:localHistory.recentChanges}} (**Recent Changes**, in **File ▸ Local History**) lists the project's latest changes in a popup, newest first: when, what made it (Saved, an agent's edit, a change on disk, a label) and the file or how many files. Type to narrow the list. Choosing one opens the project's Local History window with that change selected, to see its files' differences or revert it.

### Getting a deleted file back

1. Show the history of the folder the file was in (or the project's).
2. Select the change that deleted it ("Deleting", or "External deletion" if another program deleted it). The file shows with **D**.
3. Select the file, and click **Revert Selection**. It's back, as it was when it was deleted.

## Reverting to a version

1. Make the file's tab the current one.
2. Choose **File ▸ Local History ▸ Revert to Revision…** ({{action:localHistory.revert}}), or **Local History ▸ Revert to Revision…** in the editor's or tab's menu.
3. Choose the version to go back to.

The editor's whole text is replaced with that version, as one undo step: {{action:undo}} brings back what you had. The current text is kept in Local History when it's next saved, so reverting loses nothing either way.

## Local History and version control

Local History doesn't replace version control: it keeps only a few days, only files you've opened in OxIDE (or that an agent changed, or you deleted), and only on this computer. Use it to recover from a mistake between commits; use [Git](doc:git) for everything you want to keep.

A file Local History has never seen isn't kept when another program changes it; once it has a version (you opened it, say), changes to it from outside are kept too. A file that's open and changes on disk is kept again when it reloads.

## Keeping and limits

- **How long:** five days by default. Change it in **Settings ▸ Advanced Settings ▸ IDE ▸ Duration of storing changes in Local History**; `0` turns Local History off. Older versions are dropped when the project next opens.
- **How much:** a file over 4 MB isn't kept. Deleting a folder keeps the text of at most 2,000 of its files and 64 MB in all, files Local History already has and source-sized ones first; files in excluded folders (such as `node_modules` or `target`) aren't kept. The folder goes to the Trash once its texts are kept, and the status bar says if some weren't. All the versions of a project take at most 512 MB: past that, the oldest are dropped when the project opens.
- **Deleted files stay restorable:** a deleted file's last version is kept for as long as its deletion is, however old the version itself is.
