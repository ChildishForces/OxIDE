# ADR 0027: Version control systems other than Git, starting with Lore

- **Status:** accepted (maintainer, 2026-12-28, D-1798453037). Each choice was the recommended option: an interface inside OxIDE with Git as its first provider (1A), a small core with optional parts (2A), Lore through its CLI (3A), and a crate before a plugin (4A). Proposed in D-1798452038.
- **Builds on:**
  - ADR 0007 (Git: gitoxide reads, the user's `git` writes);
  - ADR 0018 and ADR 0025 (the plugin API, and how it grows: published types never change shape);
  - D-891 (several repositories in one project);
  - D-750 (Safe Mode);
  - D-1797524143 (the plugin roadmap, which lists this as a maintainers' decision and recommends "not for now").

## Context

[Lore](https://github.com/EpicGames/lore) is Epic Games' open-source version control system (MIT, written in Rust, 0.16, before 1.0). It's centralized, made for repositories with large binary files, and used by game teams. The question was what a Lore plugin for OxIDE would look like.

There's nothing for one to plug into. OxIDE's version control is Git throughout: 62 files outside `oxide-git` use that crate, and the workbench names `oxide_git::cli::git` 116 times. IntelliJ has an interface for this (`AbstractVcs`, with a provider for each of changes, content, history, annotations, commits and updates), and its Git, Mercurial, Perforce and Subversion support are plugins to it.

## What the spike found

`spikes/lore-spike` runs Lore 0.16.0 against a server on the same machine, and checks each of these except those marked otherwise.

**The CLI is enough to build on.** Every command takes `--json` and prints one event a line, ending in `complete` with an error code and message; the exit code is the same number.

| OxIDE needs | Lore | Fits Git's shape? |
|---|---|---|
| Changed files | `dirty <paths>`, then `status` | **No.** Status doesn't look at the disk, so it has to be told what changed, or asked to `--scan` |
| A file at a revision | `file write --path --revision --output` | Nearly: only to a new file, never standard output |
| Commit chosen files | `stage`, then `commit` | **No.** Staging marks a file and keeps no copy: the commit takes the disk's text at that moment |
| Commit chosen lines | nothing | **No**, for the same reason |
| Log, file history | `history`, `file history` | Yes. Revisions have numbers as well as ids |
| Blame | `file audit` | Yes, as line ranges |
| Update, push | `sync`, `push` | Yes. A push behind the server fails with 41 |
| Conflicts | `branch merge conflicts list`, `resolve` | Yes. The three sides are files beside the conflicted one (`x.txt~base`, `~mine`, `~theirs`), which a scan leaves out |
| Locks | `lock acquire`, `query`, `release` | **New.** Git has none in OxIDE |
| Hearing of others' work | `notification subscribe` | **New.** Pushes, locks and unlocks arrive as events, with no polling |

**It's fast enough.** Median milliseconds for a whole `lore` process, 20 runs each, on an M4 Max with the server on the same machine:

| | 1,000 files | 20,000 | 100,000 |
|---|---|---|---|
| Starting the process (`--version`) | 3.7 | 3.8 | 3.8 |
| `status` | 13.0 | 12.8 | 12.9 |
| `dirty`, one file | 13.5 | 14.1 | 16.0 |
| `status --check-dirty` | 14.7 | 20.0 | 38.5 |
| `status --scan` | 18.1 | 61.2 | 228.7 |
| A file's text at a revision | 15.7 | 15.6 | 17.5 |
| `file audit`, 21 revisions | 27.7 | 27.5 | 30.5 |

So a save costs about 30 ms off the UI thread (`dirty`, then `status`), whatever the repository's size.

**Things to design around:**

- **A sync that ends in conflicts exits 0.** The conflicts are only in the events.
- **With the server down** (checked by hand), status, staging, committing, history and a file's text go on working; blame, locks and push fail within 15 ms with code 28. Merging two local branches failed too, until given `--offline`.
- **One writer at a time.** Eight `dirty` commands at once with `--no-block`: seven gave up with code 55 (checked by hand). Writes need a queue, as Git's do.
- **Locks inform, they don't enforce.** The design document says the server refuses a push to a file someone else locked; the FAQ and roadmap say that's still to come, and I found no such check in 0.16.0's push handler. The UI must not promise protection.

**Not known:** how locks name people (a server without sign-in calls everyone `<unknown>`), signing in, a server far away, large files fetched on demand, Windows and Linux.

## Decision 1. How OxIDE supports another version control system

- **1A. A provider interface inside OxIDE, with Git as its first provider (recommended).** A platform crate, `oxide-vcs`, holds the shared types and traits. The Commit window, Log, gutter, diffs, blame and branches use it, and no longer name Git.
- 1B. A separate set of windows for Lore. Git's code stays as it is, but every feature is built twice and they drift apart.
- 1C. A WIT interface for plugins first. It would be designed with only Git to go on, and a published type can't change (ADR 0025, B1). The table above has four rows that a Git-shaped interface gets wrong.
- 1D. Not now, as the plugin roadmap recommends. It costs nothing, and OxIDE stays closed to teams that don't use Git.

**Why 1A:** it's the only one that ends with one set of windows and a plugin interface tested by two real systems. It's also the most work, all of it in code that works today, for no visible gain until the second provider lands.

## Decision 2. What the interface covers

- **2A. A small core that every provider has, and optional parts (recommended).** An optional part is a method that returns another trait or nothing, so a missing feature can't be called, and the UI hides what isn't there:

  ```rust
  /// Called on worker threads only.
  pub trait Repository: Send + Sync {
      fn root(&self) -> &Path;
      /// `Paths` from the file watcher, or `Everything` on opening and
      /// after an operation. The current revision comes with it.
      fn status(&self, changed: &Changed) -> Result<Status, VcsError>;
      /// Too large for `limit` is an answer, not an error.
      fn content(&self, path: &Path, at: &Revision, limit: u64) -> Result<Content, VcsError>;
      fn log(&self, query: &LogQuery) -> Result<Vec<Commit>, VcsError>;
      fn revision_files(&self, id: &str) -> Result<Vec<FileChange>, VcsError>;
      fn commit(&self, files: &[PathBuf], message: &str) -> Result<String, VcsError>;
      fn revert(&self, files: &[PathBuf]) -> Result<(), VcsError>;

      fn blame(&self) -> Option<&dyn Blame> { None }
      fn branches(&self) -> Option<&dyn BranchOps> { None }
      fn remote(&self) -> Option<&dyn Remote> { None }         // update, push
      fn merging(&self) -> Option<&dyn Merging> { None }       // conflicts, their sides
      fn partial(&self) -> Option<&dyn PartialCommits> { None } // chosen lines
      fn index(&self) -> Option<&dyn Index> { None }           // the staging area
      fn locks(&self) -> Option<&dyn Locks> { None }
      fn events(&self) -> Option<&dyn RemoteEvents> { None }
  }
  ```

  **Git only, outside the interface:** rebase and history rewriting, stash, worktrees, signing, tags, the Git Console, GitHub and GitLab. Their actions and windows show when the project has a Git repository. Each project root has its own provider, so Git and Lore can share a project.
- 2B. Everything Git does, with "unsupported" errors from the others. Nothing is Git-only, but the interface is about `oxide-git`'s size and every caller has to handle refusals.
- 2C. Only status and diffs. Quick, but Lore's users would commit, sync and lock in a terminal.

**Why 2A:** the differences the spike found (no line commits, no staging area, locks) are each one missing or extra part.

## Decision 3. How OxIDE talks to Lore

- **3A. The user's `lore` program and its JSON events (recommended),** as ADR 0007 does for Git's writes. It uses the user's version, settings and sign-in, and adds no dependency.
- 3B. Lore's Rust crates. They'd save the 4 ms of starting a process, and perhaps more. They aren't on crates.io, bring in tokio, QUIC and `zstd-sys` (C, which needs a decision of its own), and tie OxIDE to one version of formats that may still change.
- 3C. Its C library (`liblore`). As 3B, plus native code to ship and sign on each platform.

**Why 3A:** 13 to 30 ms on a worker thread is quick enough. Revisit if it isn't on a real project.

## Decision 4. Where the Lore provider lives

- **4A. A crate in OxIDE first (`oxide-vcs-lore`), a plugin once the interface has settled (recommended).** The WIT world then mirrors a trait that two providers have used. The plugin needs the `run` capability (plugin roadmap, stages 0 and 4), which other items there need too.
- 4B. A plugin from the start. Keeps Lore out of OxIDE, but is 1C's problem again.
- 4C. A crate in OxIDE for good. Simplest, but nobody else could add a system.

## The order of work

Each is a pull request of its own. The first five change nothing a user can see, and each is checked against Git's tests and timings before and after.

1. `oxide-vcs`: the types and traits, with Git behind `status` and `content` (the Project view's colors, the gutter, diffs).
2. Commit and revert, with partial commits and the staging area as optional parts.
3. The log, a commit's files, file history and blame.
4. Branches, update, push, merging and conflicts.
5. Git-only actions shown only for Git; the shared windows' names no longer say Git where another provider is active. `profile_boundary.rs` refuses Lore's name in platform crates.
6. `oxide-vcs-lore`: status, diffs, commit, log, blame, branches, sync, push and conflicts.
7. Locks: a badge in the Project view, "Locked by …" over the editor, Lock and Unlock, kept current by notifications.
8. The plugin API's `vcs-provider` world, with Lore moved to a plugin.

**Rules for the Lore provider:**

- Nothing runs in Safe Mode: `.lore/config.toml` names a server, so opening an unknown folder must not contact it.
- Before a commit, OxIDE saves the files and unstages what the user didn't tick, since `commit` takes everything staged. It puts those marks back afterwards.
- `.lore` is left out of file watching, apart from what says the revision changed: `dirty` writes there, and would set off another status.
- The gutter and diffs ask for text up to a size limit, so that drawing a change marker never downloads a large file.

## Revisit when

- Lore reaches 1.0, or changes its JSON events before then.
- Its locks become enforced.
- A real project shows the CLI is too slow (3B).
