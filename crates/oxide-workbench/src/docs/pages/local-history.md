---
id: local-history
title: Local History
group: Editing
order: 24
summary: How OxIDE keeps recent versions of your files, apart from version control, and how to compare with one or go back to it.
---
Local History is OxIDE's own record of your files' recent versions, kept apart from version control. Because OxIDE saves for you, Local History is how you get back to the text as it was before a change you didn't mean to keep, even if you never committed it.

## What Local History keeps

OxIDE keeps a file's text:

- **when a file is first opened** in an editor ("Opened");
- **every time it's saved**, however it's saved: {{action:file.saveAll}}, closing its tab, switching to another app or quitting ("Saved");
- **before a coding agent changes it** ("Before an agent's edit"), so you can always go back to what you had before an agent's work.

A version that's the same as the one before it isn't kept twice. Versions older than five days are dropped when the project opens.

Local History belongs to the project and is stored with OxIDE's own data, never in the project folder, so it doesn't show up in version control.

## Showing a file's history

1. Open the file, and make its tab the current one.
2. Choose **File ▸ Local History ▸ Show History** ({{action:localHistory.show}}). It's also in the editor's and the tab's right-click menus, under **Local History**.
3. A list of the file's versions opens, newest first, each with when it was kept and why ("Saved", "Opened").
4. Choose one. It opens in a diff tab, titled with when it was kept: that version on the left, read-only, and the file as it is now on the right.

The right side of the diff is the file itself: you can edit it there, or put back individual changes from the old version with the arrows between the two sides. See [Git](doc:git) for how the diff viewer works.

If the file has no versions yet, the status bar says "No local history for this file yet".

## Reverting to a version

1. Make the file's tab the current one.
2. Choose **File ▸ Local History ▸ Revert to Revision…** ({{action:localHistory.revert}}), or **Local History ▸ Revert to Revision…** in the editor's or tab's menu.
3. Choose the version to go back to.

The editor's whole text is replaced with that version, as one undo step: {{action:undo}} brings back what you had. The current text is kept in Local History when it's next saved, so reverting loses nothing either way.

## Local History and version control

Local History doesn't replace version control: it keeps only a few days, only files you've opened in OxIDE (or that an agent changed), and only on this computer. Use it to recover from a mistake between commits; use [Git](doc:git) for everything you want to keep.

Changes made to a file while it isn't open in OxIDE (by another program, or by Replace in Files) aren't kept. A file that's open and changes on disk is kept again when it reloads.
