---
id: lore
title: Lore
group: Version control
order: 51
summary: Working with Lore, Epic Games' version control system, in OxIDE: what it needs, committing, updating and pushing, branches, conflicts, and what differs from Git.
---
OxIDE works with [Lore](https://github.com/EpicGames/lore) repositories in the same windows as Git's: Commit, the log, the branch widget, diffs, the merge tool, change markers in the gutter and annotations. The window with the log is called Lore.

## What it needs

Your own `lore` program does the work, with your settings and sign-in, so it has to be on your `PATH`. Open a folder with a Lore repository in it, and OxIDE finds it. To clone or create one, use `lore` in the Terminal. Lore is at version 0.16 and still changing; that's the version OxIDE is tested with.

In Safe Mode nothing is run, as a repository's settings name the server it talks to.

## Committing

{{action:git.commit}} shows your changes. Tick files and commit them; new files are listed under Unversioned Files, and what `.loreignore` names is left out. A commit takes whole files. **Amend** changes the last commit's message only.

## The server

A repository has one server, and OxIDE calls its branches `server/main`, `server/lighting` and so on. They're listed once you've used {{action:git.fetch}}, or each time a project opens with **Fetch when the project opens** on in Settings ▸ Version Control ▸ Git.

- {{action:git.updateProject}} merges the server's commits into the current branch. If there are conflicts, the merge tool opens as it does for Git.
- {{action:git.push}} sends your commits. If the server has commits you don't, OxIDE offers to update first.

## Branches

The branch widget and the log check out, create, compare and delete branches. A new branch starts at the current commit. Deleting one archives it, as Lore keeps branches; you can restore it from the notification.

## What differs from Git

Some things Git does have no equivalent in Lore, and aren't shown: staging and committing chosen lines, stashes and shelving on update, rebasing, force push, tags, renaming a branch, sign-off, worktrees, the console, and GitHub's and GitLab's features.

A project can have both: each file belongs to the nearest repository.
