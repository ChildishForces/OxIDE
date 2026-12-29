---
id: jj
title: Jujutsu (jj)
group: Version control
order: 52
summary: Working with Jujutsu (jj) in OxIDE: what it needs, the current change, bookmarks, fetching, updating and pushing, and what differs from Git.
---
OxIDE works with [Jujutsu](https://github.com/jj-vcs/jj) repositories in the same windows as Git's: Commit, the log, the branch widget, diffs, change markers in the gutter and annotations. The window with the log is called jj.

## What it needs

Your own `jj` program does the work, with your settings, so it has to be on your `PATH`. Open a folder with a jj repository in it, and OxIDE finds it. To clone or create one, use `jj` in the Terminal. OxIDE is tested with jj 0.48; an older one may not know every option it uses.

Most jj repositories are Git's too. OxIDE uses jj for them, or Git if `jj` isn't installed, until you choose: see [A folder in two version control systems](doc:git#a-folder-in-two-version-control-systems).

In Safe Mode nothing is run.

## The current change

In jj your files are always part of a change, so there's nothing to commit. {{action:git.commit}} shows the current change: its files, and its description. **New Change**, **Describe**, **Split** and **Squash** are explained in [A current change](doc:git#a-current-change).

New files are in the change as soon as they're on disk, unless `.gitignore` names them; they're listed under **New Files**. Rolling back leaves a new file as it is unless you also tick the box to delete it, as jj has nothing to put it back to.

The gutter's markers and diffs compare your files with the change before the current one.

## What OxIDE adds to the operation log

Reading your files adds nothing to jj's operation log. Only what you ask for does, such as New Change or a push. The one exception is after a `git commit` or `git checkout` in a repository that's also Git's: jj has to take that in before it can read your files, and that's an operation.

The **Operations** tab lists the log, without your edits to files: see [Undoing operations](doc:git#undoing-operations). It differs from `jj undo`, which takes back your last edits if jj recorded those last. OxIDE undoes the operation before them and keeps the edits. A push can't be undone, as the server has it: Undo Last Operation goes past it to what came before, and `origin/main` stays where you pushed it.

## Rewriting changes

A change's menu in the log edits, describes, squashes, rebases, duplicates, reverts and abandons it: see [Changes in the log](doc:git#changes-in-the-log). What jj calls immutable can't be rewritten: unless your settings say otherwise, the changes in the server's main bookmark, tagged ones, and those in a server's bookmark you don't follow. For those, use `jj` with `--ignore-immutable` in the Terminal.

OxIDE finds a change by its change ID, so nothing goes wrong if it was rewritten in a terminal since the log was read. A change that was rewritten in two ways at once (jj calls it divergent) has two commits with the same change ID; the details say so. Abandon the one you don't want.

The log shows changes as jj last saw them. The files of the current change are read from disk when you open it there.

## Conflicts

jj keeps a conflict in the change that has it, and goes on. That change has a red mark in the log, and **Resolve Conflicts…** in its menu settles it there: see [Resolving merge conflicts](doc:git#resolving-merge-conflicts). The changes after it are rebased on the result.

If the current change has conflicts, its files have jj's markers in them. Use {{action:git.resolveConflicts}}, or edit the files: once a file has no markers left, jj takes it as settled.

## Bookmarks

The branch widget and the log show jj's bookmarks as branches, and a server's as `origin/main`.

- **The current one:** jj has no current bookmark. OxIDE shows the one on the current change, or else on the change before it. If there's none, the widget shows the id of the change before.
- **Checking one out** starts a new change on it. Your changes stay in the change they were in, so nothing is ever overwritten.
- **Making one** puts it on the current change, or on the one before if the current one is empty.
- **Moving one:** a bookmark doesn't follow as you start new changes. Choose **Move a Branch Here…** in a change's menu in the log.
- **Tags:** make one with **New Tag…** there. A tagged change can't be rewritten any more.
- **Deleting one** deletes it here only. The server's stays.

## The server

- {{action:git.fetch}} fetches from every server. Bookmarks that follow a server's move with it.
- {{action:git.updateProject}} fetches, then puts your changes on top of the server's: those of the current bookmark, or of the main one. It always rebases, and never makes a merge. If that causes conflicts, they stay in the changes, for you to [settle](doc:jj#conflicts).
- {{action:git.push}} sends a bookmark. Every change it sends needs a description. If the server has commits yours hasn't, OxIDE offers to update first. That's also what you see after rewriting a change you've already pushed: choose **Force Push** then. A push never replaces commits you haven't fetched.

## What differs from Git

- **Not there yet:** GitHub's and GitLab's features. For those, use `jj` in the Terminal, or choose Git for the folder.
- **No equivalent in jj:** the staging area, amending, stashes, sign-off and committing as another author.
- **Not shown:** new files that your settings tell jj not to track by itself (`snapshot.auto-track`), and Git's worktrees.
