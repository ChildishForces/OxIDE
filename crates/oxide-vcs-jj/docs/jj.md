---
id: jj
title: Jujutsu
group: Version control
order: 52
summary: Working with Jujutsu in OxIDE: what it needs, the current change, bookmarks, fetching, updating and pushing, and what differs from Git.
---
OxIDE works with [Jujutsu](https://github.com/jj-vcs/jj) repositories in the same windows as Git's: Commit, the log, the branch widget, diffs, change markers in the gutter and annotations. The window with the log is called Jujutsu.

## What it needs

Your own `jj` program does the work, with your settings, so it has to be on your `PATH`. Open a folder with a Jujutsu repository in it, and OxIDE finds it. To clone or create one, use `jj` in the Terminal. OxIDE is tested with Jujutsu 0.48; an older one may not know every option it uses.

Most Jujutsu repositories are Git's too. OxIDE uses Jujutsu for them, or Git if `jj` isn't installed, until you choose: see [A folder in two version control systems](doc:git#a-folder-in-two-version-control-systems).

In Safe Mode nothing is run.

## The current change

In Jujutsu your files are always part of a change, so there's nothing to commit. {{action:git.commit}} shows the current change: its files, and its description. **New Change**, **Describe**, **Split** and **Squash** are explained in [A current change](doc:git#a-current-change).

New files are in the change as soon as they're on disk, unless `.gitignore` names them; they're listed under **New Files**. Rolling back leaves a new file as it is unless you also tick the box to delete it, as Jujutsu has nothing to put it back to.

The gutter's markers and diffs compare your files with the change before the current one.

## What OxIDE adds to the operation log

Reading your files adds nothing to Jujutsu's operation log. Only what you ask for does, such as New Change or a push. The one exception is after a `git commit` or `git checkout` in a repository that's also Git's: Jujutsu has to take that in before it can read your files, and that's an operation.

The **Operations** tab lists the log, without your edits to files: see [Undoing operations](doc:git#undoing-operations). It differs from `jj undo`, which takes back your last edits if Jujutsu recorded those last. OxIDE undoes the operation before them and keeps the edits. A push can't be undone, as the server has it: Undo Last Operation goes past it to what came before, and `origin/main` stays where you pushed it.

## Rewriting changes

A change's menu in the log edits, describes, squashes, rebases, duplicates, reverts and abandons it: see [Changes in the log](doc:git#changes-in-the-log). What Jujutsu calls immutable can't be rewritten: unless your settings say otherwise, the changes in the server's main bookmark, tagged ones, and those in a server's bookmark you don't follow. For those, use `jj` with `--ignore-immutable` in the Terminal.

OxIDE finds a change by its change ID, so nothing goes wrong if it was rewritten in a terminal since the log was read. A change that was rewritten in two ways at once (Jujutsu calls it divergent) has two commits with the same change ID; the details say so. Abandon the one you don't want.

The log shows changes as Jujutsu last saw them. The files of the current change are read from disk when you open it there.

## Conflicts

Jujutsu keeps a conflict in the change that has it, and goes on. That change has a red mark in the log, and **Resolve Conflicts…** in its menu settles it there: see [Resolving merge conflicts](doc:git#resolving-merge-conflicts). The changes after it are rebased on the result.

If the current change has conflicts, its files have Jujutsu's markers in them. Use {{action:git.resolveConflicts}}, or edit the files: once a file has no markers left, Jujutsu takes it as settled.

## Bookmarks

The branch widget and the log show Jujutsu's bookmarks as branches, and a server's as `origin/main`.

- **The current one:** Jujutsu has no current bookmark. OxIDE shows the one on the current change, or else on the change before it. If there's none, the widget shows the id of the change before.
- **Checking one out** starts a new change on it. Your changes stay in the change they were in, so nothing is ever overwritten.
- **Making one** puts it on the current change, or on the one before if the current one is empty.
- **Moving one:** a bookmark doesn't follow as you start new changes. Choose **Move a Branch Here…** in a change's menu in the log.
- **Tags:** make one with **New Tag…** there. A tagged change can't be rewritten any more.
- **Deleting one** deletes it here only. The server's stays.

## The server

- {{action:git.fetch}} fetches from every server. Bookmarks that follow a server's move with it.
- {{action:git.updateProject}} fetches, then puts your changes on top of the server's: those of the current bookmark, or of the main one. It always rebases, and never makes a merge. If that causes conflicts, they stay in the changes, for you to [settle](doc:jj#conflicts).
- {{action:git.push}} sends a bookmark. Every change it sends needs a description. If the server has commits yours hasn't, OxIDE offers to update first. That's also what you see after rewriting a change you've already pushed: choose **Force Push** then. A push never replaces commits you haven't fetched.

## Remotes

{{action:git.manageRemotes}} adds, renames, moves and removes [remotes](doc:git#remotes), as for Git, and so does **Define remote** in the Push dialog.

- **They can't be undone:** Jujutsu doesn't record a remote's address. The Operations tab lists what you did, but undoing goes past it and leaves the remotes as they are.
- **Renaming** fails for a remote you've given settings of its own, such as a separate push URL. Jujutsu says so; remove it and add it again.

## Patches

[Patches](doc:git#patches) of the current change, or of changes in the log, are in Git's format, binary files included. Two things differ:

- **What doesn't merge** when you apply one is marked in the files with `<<<<<<<` and `>>>>>>>`. Jujutsu sees that as your text, not as a conflict of its own, so edit the files to settle it.
- **A change with files in conflict** can't be made a patch, or have one applied to it. [Settle](doc:jj#conflicts) it first.

## GitHub and GitLab

[GitHub's](doc:git#github) and [GitLab's](doc:git#gitlab) features work as they do for Git, in any Jujutsu repository with a remote there. What differs:

- **Creating a pull request** is for the current bookmark, so put one on your changes first with **New Branch…**. Each change in it needs a description.
- **Checking one out** starts a new change on it. A fork's gets a bookmark of its own, such as `pr/12-fix-typo`. If you've added changes to that bookmark and the pull request was rewritten since, OxIDE won't check it out again: rename or delete the bookmark first.
- **Checking one out in a worktree** makes a Jujutsu workspace beside the project.
- **Looking at one's changes** adds nothing to the operation log.
- **Sync Fork** puts your changes on top of the original's. If you've made no commits on your fork's main bookmark, that moves too.
- **Sharing a project** sends the current bookmark. If there's none, it makes `main` on the newest change with a description.

## What differs from Git

- **No equivalent in Jujutsu:** the staging area, amending, stashes, sign-off and committing as another author.
- **Not shown:** new files that your settings tell Jujutsu not to track by itself (`snapshot.auto-track`), and Git's worktrees.
