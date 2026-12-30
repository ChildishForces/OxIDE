---
id: git
title: Git
group: Version control
order: 50
summary: Working with Git in OxIDE: committing from the Commit tool window, pushing, pulling and fetching, branches, the Git log, diffs, resolving merge conflicts, blame, change markers in the gutter, and creating or cloning a repository.
---
OxIDE has Git built in, laid out as IntelliJ's: a Commit tool window, a Git tool window with the log, a console and worktrees, a branch widget in the title bar, a diff viewer and a merge tool. It reads your repository directly and runs your own `git` for anything that changes it, so your Git configuration, hooks and credential helper all apply. Changes you make with `git` in a terminal show up in OxIDE straight away.

Most commands are in the **Git** menu:

| Command | What it does |
|---|---|
| {{action:git.commit}} | Shows the Commit tool window with the message field focused |
| {{action:git.showDiff}} | Compares the active file with its last committed version |
| {{action:git.annotate}} | Shows or hides who last changed each line |
| {{action:git.resolveConflicts}} | Opens the merge tool for a file with conflicts |
| {{action:git.branches}} | Opens the Branches popup |
| {{action:git.fetch}} | Fetches from every remote |
| {{action:git.updateProject}} | Updates the current branch from its upstream (fetch, then merge or rebase) |
| {{action:git.pull}} | Opens the Pull dialog: a remote branch into the current one |
| {{action:git.merge}} | Opens the Merge dialog: a branch into the current one |
| {{action:git.rebase}} | Opens the Rebase dialog: the current branch onto another |
| {{action:git.manageRemotes}} | Opens Git Remotes, to add, edit or remove remotes |
| {{action:git.push}} | Opens the Push dialog for the current branch |
| {{action:git.init}} | Makes the project folder a Git repository |

## The VCS Operations popup

{{action:ide.vcsOperations}} opens a numbered list of the Git commands that apply now: committing, pushing, updating, pulling and fetching; branches, merging and rebasing; history, annotations and comparing; stashes and patches. Press a number or choose one. Without a repository, it offers to create one.

![The VCS Operations popup: numbered Git commands that apply now](screenshot:vcs-operations)

## Without a repository

If your project isn't in a Git repository, the Commit and Git tool windows say so and offer **Create Git Repository…**, which runs `git init` in the project folder (also {{action:git.init}} in the Git menu). As soon as a repository exists, however it was made, everything switches on: file colors, change markers, the windows and the branch widget.

## Cloning a repository

Choose **File ▸ Clone Repository…** (or **Clone Repository** on the welcome screen). Enter the repository's URL; the directory follows the URL until you change it. Click Clone to start: git's progress shows in the dialog, Cancel stops it and removes the partly cloned folder, and if cloning fails, git's error shows in red. The cloned project opens in a new window. Git uses its own credential helper for passwords and tokens.

With a GitHub or GitLab account (see [Accounts](#accounts) and [GitLab](#gitlab)), **Your repositories on GitHub and GitLab** lists your GitHub repositories, those of your organizations and those you collaborate on, most recently pushed first, then the GitLab projects you're a member of: choose one to fill in its URL.

Tick **Shallow clone** to fetch only the last commit, which is quicker for a repository with a long history. {{action:git.unshallow}} (in the Git menu, for a shallow clone) fetches the rest later.

**File ▸ New Project…** has a **Create Git repository** option (on by default) that runs `git init` in the new project.

## Several repositories in one project

A project can hold more than one Git repository: a library cloned into a folder, a submodule, a side project. OxIDE finds them when the project opens (it looks through the project's folders, skipping hidden ones and build output such as `target` and `node_modules`) and version-controls each one with the project, as IntelliJ's Directory Mappings do:

- **Files** get their status colors, change markers, blame and history from their own repository, and diffs compare with it.
- **The Commit tool window** lists every repository's changes, each group's files under a node per repository. One commit commits each repository's files in that repository, with the same message; with **Commit and Push**, the other repositories are pushed too. The staging area works the same way: each file is staged in its own repository, and a commit commits each repository's staged changes.
- **The log** shows every repository's commits, newest first, with another repository's name before its commits' messages and refs. A commit's menu acts in its own repository.
- **Fetch** and **Update Project** ({{action:git.updateProject}}) run in every repository; the Update Info tab lists what changed in each.
- **Branches:** the branch widget and the Branches popup show the repository of the file you're editing (the project's when it's in none). Checking out a branch checks it out in every repository that has it, and **New Branch** makes it in each, unless you turn off **Execute branch operations on all roots**. Pull, merge, rebase and push act on the current repository.
- **Conflicts** from any repository are listed in the Conflicts dialog, each with its repository's folder.

**Settings ▸ Version Control ▸ Directory Mappings** decides which repositories take part. Turn off **Use every Git repository found inside the project** to use only the project's own, plus the folders you list under **Other repository roots**. A repository OxIDE finds that isn't used is pointed out in a notification: **Add Roots** lists it, **Ignore** stops pointing it out, and **Configure…** opens the page. **Group changes by repository** turns the Commit window's repository nodes on or off.

A repository that the project's repository ignores (a library folder listed in `.gitignore`) still shows its own changes.

### A folder in two version control systems

A folder can be in Git and in another version control system that OxIDE supports. OxIDE uses one of them at a time for that folder: the Commit window, the log, the branches and the file colors all show what that one says.

Until you choose, OxIDE uses the other system rather than Git, and a notification says so. Its links are **Use …** for the system that isn't in use, and **Keep …** for the one that is. Either one saves your choice with the project, and you aren't asked again.

To change it later, use {{action:vcs.chooseSystem}} in the version control menu, which is there only when there's a choice. The choices are listed in **Settings ▸ Version Control ▸ Directory Mappings**, one line for each folder: `. = Git` is the project's own folder, using Git.

Choosing changes no files of yours: both repositories stay as they are, and you can go back. Each system's own folder (`.git`, for Git) is left out of the other's changes. When Git is in use, OxIDE also adds the other's folder to `.git/info/exclude`, so that a stash or **Stage All** doesn't take it.

When one repository is inside another system's repository, each file belongs to the nearest one, and OxIDE doesn't ask. If the project is the inner one, {{action:vcs.chooseSystem}} offers the outer one too.

## The Commit tool window

The Commit tool window ({{action:toolwindow.commit}}) sits on the left with the Project view. It lists your changed files in two groups:

- **Changes**: modified, added and deleted files Git already tracks, ticked by default;
- **Unversioned Files**: new files Git doesn't track yet, not ticked.

![The Commit tool window: changed files to tick, unversioned files, the message field and Commit](screenshot:commit-window)

Each file has its icon, its name in its status color and its folder. Tick or untick files to choose what goes into the commit; a group's own box ticks or unticks all of it. Press Enter or double-click a file to see its diff, or, if **Double-click on a file** (Settings ▸ Version Control ▸ Commit) says so, to open its source.

The window's header has **Refresh**, **Rollback** and **Show Diff**, then **View Options** (the eye), while the mouse is over the window or it has the focus. In a narrow window, some of them hide until there's room again. **View Options** is a menu of:

- **Group By** ▸ **Directory**, **Module** and **Repository**: the files sit under their folders, the modules they belong to (the nearest folder a project file marks) or their repositories (when the project has several), as a tree you can fold; ticking a node ticks everything under it;
- **Show Ignored Files**: while it's on, a third group, **Ignored Files**, lists the files and folders Git ignores (a folder ignored whole shows once). They have no checkbox, since they're never committed or rolled back; double-click one to open it;
- **Show Commit Controls**: off hides the message, the options and the commit buttons below the list, leaving only the changes.

The window remembers each choice (they're also in Settings ▸ Version Control ▸ Commit). There, **Show local changes as a tab of the Git window** moves the list and its controls into a **Local Changes** tab at the front of the Git window, in place of the Commit tool window.

## Adding files to Git

**Git ▸ Add** ({{action:git.add}}) puts files in Git's index, so they become changes to commit: the files and folders selected in the Project view (when it has the focus), else the open file. A file Git ignores is added only after OxIDE asks (**Add Ignored Files**: **Add** forces it in, as `git add -f`).

When you make a file in the project (the Project view's **New**, a language's new items, or a copy pasted there), OxIDE asks whether to add it to Git, as IntelliJ does: **Add** or **Cancel**, with **Don't ask again** to remember the answer. **Settings ▸ Version Control ▸ Confirmation ▸ When files are created** sets it for good: **Ask**, **Add silently** or **Do not add**. Ignored files are never asked about.

## Ignoring files

Right-click an unversioned file or folder in the Project view and choose **Git**:

- **Add** puts it in Git's index (it becomes a change to commit);
- **Add to .gitignore** ignores it in a `.gitignore`: the root's (made if there isn't one yet) or one in a folder between, nearest first. The line is the path from that `.gitignore`'s folder, starting with `/` so it matches only that file, ending with `/` for a folder, with characters `.gitignore` treats specially escaped;
- **Add to .git/info/exclude** ignores it in this clone only, without changing a file you commit.

Select several to ignore them all at once.

### Changelists

Without the staging area, changes can be split into changelists: named groups such as "Changes" (the first) and any you add. New changes go to the **active** list, marked "active" when there's more than one, and its files start ticked, so a commit takes the active list by default. Right-click a file or list for:

- **Move to Another Changelist**: the file, or the selected files, to another list or a new one. Files moved to a list that isn't active are unticked.
- **New Changelist…**: a new list, made active if you tick **Set active**.
- **Set Active Changelist**, **Rename Changelist…** and **Delete Changelist**. Deleting a list moves its files to the first list.

The lists are remembered with the project.

### Committing

1. Tick the files to commit.
2. Write the message in the **Commit Message** field below the list. {{action:git.commit}} takes you straight there.
3. Click **Commit**, or **Commit and Push…** to push straight after.

OxIDE saves every open editor first, then commits exactly the ticked files, whatever else is staged. New files you've ticked are added for you. A notification says what was committed, with **Edit Commit Message** to reword it straight away.

To sign off every commit (a `Signed-off-by` line), turn on **Settings ▸ Version Control ▸ Commit ▸ Sign off commits** (a per-project setting).

### Warnings before a commit

Before committing, OxIDE warns you, as IntelliJ does, when:

- **files have CRLF line separators** and Git won't convert them (`core.autocrlf` isn't set): **Fix and Commit** sets `core.autocrlf` for the repository (`input`; `true` on Windows), so they're committed with LF; **Commit As Is**, or **Cancel**;
- **HEAD is detached**: no branch points at the commit, so it may be lost when you check out something else;
- **a rebase is under way**: the commit goes in the middle of it.

Turn them off in **Settings ▸ Version Control ▸ Git ▸ Commit**.

### Committing part of a file

Open a file's diff from the Commit tool window (double-click it, or select it and press Enter) to choose which of its changes go into the commit:

- Each change has a checkbox between the two sides. Untick it to leave that change out.
- Hover over a change to see a checkbox for each of its lines, and untick single lines. In the unified viewer the checkboxes are in the gutter.
- **Include Lines into Commit** and **Exclude Lines from Commit** (in {{action:ide.findAction}}) do the same for the lines selected on the right.

A file with some changes left out shows a partly ticked box (–) in the Changes list. Tick it to put all its changes back in. Untick every change and the file is unticked.

**Commit** then commits only what's ticked. What you left out stays in the file as an uncommitted change, and anything else you'd staged in Git stays staged.

The checkboxes show only when whitespace is compared exactly (**Do not ignore**), since the changes then match what Git commits.

### Commit options

The gear beside **Amend** opens **Commit Options**:

- **Author**: commit as someone else (`Name <email>`). The authors in the history are listed under the field; click one to use it. It applies to the next commit only.
- **Sign-off commit**: the same as the setting above.
- **Run Git hooks**: shown when the repository has commit hooks (`pre-commit`, `commit-msg`). Untick it to skip them (`git commit --no-verify`).
- The commit checks, described next.

### Commit checks

Commit checks run on the files you're committing. Turn them on and off in **Commit Options** (the gear beside **Amend**), or in **Settings ▸ Version Control ▸ Commit ▸ Commit Checks**. The settings are kept per project.

These run before the commit and may change the files:

- **Reformat code** (off to start): formats each file, as {{action:editor.reformatCode}} does.
- **Optimize imports** (off to start): optimizes each file's imports.
- **Cleanup** (off to start): runs [Code Cleanup](doc:inspections#code-cleanup) on the files, saving them.
- Checks a language adds, such as running its formatter. If one fails, OxIDE shows what it said and asks whether to commit anyway.

These look for problems and don't change anything:

- **Analyze code** (on to start): finds errors and warnings in the files, as their language servers report them. A server that checks files when they're saved checks them again first.
- **Check TODO** (on to start): finds TODO and FIXME comments that the commit adds or edits. It also finds the ones in lines the commit changed.
- **Run Tests** (off to start): runs a run configuration, chosen beside it in Commit Options (**Settings ▸ Version Control ▸ Commit ▸ Tests configuration**), in the Run window, and fails when it ends with an exit code other than 0 or is stopped. Its result is listed as "Tests failed: name (exit code 101)".

**Run advanced checks after a commit is done** is on to start, so failed checks never prevent a commit:

- **With it on**, Analyze code, Check TODO and Run Tests run after the commit is made. If they find anything, the Commit window says **Commit contains problems** and lists what was found. **Review code analysis** shows the problems in the Problems tool window's **Code Analysis** tab. **Review TODO** lists the TODO items in the Find tool window. **Ignore** dismisses the message.
- **With it off**, they run before the commit. If they find anything, the commit stops, and the Commit window says **Commit checks failed** with the same review links, plus **Commit Anyway**.

While checks run, the Commit window shows which one is running; click **Stop** to stop them. Files that aren't open are opened in the background for their language servers, then closed again.

### Writing the commit message

The message box fills the space below the list of files. Drag the line between them to give either one more room; OxIDE remembers the height for each project.

The box wraps long lines to fit, and shows a line at the body's right margin (72 characters to start).

- **Generate Commit Message with an Agent** (the sparkle beside the gear) asks your default coding agent to write a message for the ticked changes, and puts it in the box. It needs an agent turned on; see [Summaries and commit messages](doc:coding-agents#summaries-and-commit-messages).
- **Commit Message History** ({{keys:vcs.showMessageHistory}}, or the clock icon beside the gear) lists your last 25 messages, newest first. Type to search them. The selected one shows in the box as you move through the list. Press Enter to keep it, or Escape to put back what you had.
- **Completion** ({{keys:editor.completeCode}}) suggests the names and paths of the changed files that match the word before the caret.
- If the repository sets a message template (`git config commit.template`), the box starts with it, and goes back to it after each commit. Turn on **Settings ▸ Version Control ▸ Commit ▸ Clear initial commit message** to start each commit empty instead.

**Settings ▸ Version Control ▸ Commit ▸ Commit message inspections** checks the message as you type. Each check is off to start with:

- **Blank line between subject and body** marks a second line that isn't blank.
- **Limit subject line** marks the part of the subject past its right margin.
- **Limit body line** marks the part of each body line past the body's right margin.

Press {{keys:editor.showIntentionActions}} on a marked line for its fixes: **Add blank line**, **Wrap line**, or **Reformat commit message**, which applies every check's fix at once. {{keys:editor.reformatCode}} in the message box reformats it the same way. **Wrap when typing reaches right margin** moves the word you're typing onto a new line once the line passes the body's margin.

### Amending a commit

Tick **Amend** to change the last commit instead of making a new one. If the message is empty when you tick it, the last commit's message is filled in for you to edit.

Beside **Amend**, choose which commit: **Last commit**, or one of the branch's ten latest (merges aren't offered). Choosing one fills in its message. Committing then puts your changes and the message into that commit, and the commits after it are replayed on top, as a rebase does: any other changes you have are set aside and put back, and if a later commit conflicts, the rebase stops for you to resolve or abort, as any rebase does. Amending a commit you've already pushed changes history others may have; push it with **Force Push**.

### The staging area

Turn on **Settings ▸ Version Control ▸ Git ▸ Enable staging area** to work with Git's index directly. The Commit tool window then lists your changes in groups instead of with checkboxes:

- **Staged**: what the next commit takes.
- **Unstaged**: changes not staged yet.
- **Untracked**: new files Git doesn't track.
- **Unmerged**: files with conflicts.

A file with both staged and unstaged changes is in both groups.

- **Stage or unstage a file:** hover over it and click **+** (Stage) or **−** (Unstage). A group's own button stages or unstages all of it. **Stage All** and **Stage All Tracked** are in {{action:ide.findAction}}.
- **See its changes:** double-click a file, or press Enter.
  - An unstaged file's diff compares the staged version with yours. Click a change's **«** to stage that change alone.
  - A staged file's diff compares HEAD with the staged version. Click **«** to unstage a change.
- **Stage from the gutter:** staged lines' markers are hollow and unstaged ones solid. Click an unstaged marker for **Stage** (and **Rollback**, **Show Diff**), or a staged one for **Unstage**.

- **All three versions:** **Compare HEAD, Staged and Local Versions** ({{action:ide.findAction}}) opens the file selected in the Commit tool window, or the active one, in three panes: HEAD, Staged and your file (which you can edit). Click **»** on a staged change to unstage it, or **«** on an unstaged one to stage it. The panes scroll together, and {{action:diff.next}} and {{action:diff.previous}} go from change to change.
- **Edit the staged version:** type in the Staged pane of the three-way view, or in the staged side of a diff (the right of a staged file's, the left of an unstaged one's). What you type goes into the index when you save ({{action:file.saveAll}}), switch to another app, close the tab or quit. The arrows and line actions there include what you've typed.
- **Single lines:** select lines and use **Stage Lines** or **Unstage Lines** (in {{action:ide.findAction}}). This works in the editor, in the right side of a staged or unstaged diff, and in the three-way view's Local and Staged panes. When your selection covers only part of a change, a marker's popup offers **Stage Lines**, **Unstage Lines** and **Rollback Lines** for just those lines.

**Commit** commits what's staged. With nothing staged it reads **Commit All** and commits every change to tracked files. Turn that off with **Commit All when Nothing Is Staged**, also under Git; then it says "Stage files to commit".

### A current change

In some version control systems, your files are always part of a **current change**. There's nothing to commit: you describe the change, then start a new one on top of it. In a repository like that, the Commit tool window shows the current change. The line over the message box has its id and the change it's on, and the box has its description.

Its files are in two groups, **Changes** and **New Files**. All of them are in the change already. The checkboxes only say what **Split** and **Squash** take, so none is ticked to start with.

- **New Change** ({{action:vcs.newChange}}) gives the change the description in the box and starts a new, empty one on it. The description can be empty.
- **Describe** ({{action:vcs.describeChange}}) saves the description and leaves you in the same change.
- **Split** ({{action:vcs.splitChange}}) makes the ticked files a change of their own, before the current one, described by the text in the box. The rest stays in the current change. If the box still had the current change's description, that goes with the part split off, and the rest has none until you write one.
- **Squash** ({{action:vcs.squashChange}}) moves the ticked files into the change before this one. With nothing ticked, it moves everything and adds this change's description to that one's. It's refused for a merge, and when the change before can't be rewritten.

To split or squash only some of a file's lines, untick the others in its diff, as in [Committing part of a file](#committing-part-of-a-file). **New Change** and **Split** run the [commit checks](#commit-checks) first.

If the window is too narrow for all four buttons, the others are still in the version control menu. With several repositories, the window shows the change of the one the file you're editing is in.

What you type isn't lost. If the description changes elsewhere, your text stays in the box. If another change becomes current, your text goes to **Commit Message History**.

### Changes in the log

Where your files are part of a current change, the log can rewrite any change, not only the current one. The current change has a ring in the graph, and one with files in conflict has a red mark. The details give a change's own ID, which stays the same when it's rewritten, and say if it can't be rewritten because others may have it. Right-click a change:

- **Edit Change** goes back to it: your files become the change's, and what you do to them is part of it. The changes after it follow.
- **New Change on This** starts a new, empty change there. With several selected, **New Merge of These** starts one on all of them.
- **Describe…** changes its description.
- **Squash into the Change Before…** joins it with the one it's on. **Squash Into…** joins it with any other. With several selected, **Squash Changes…** joins them into the oldest. Each lets you edit the description first.
- **Rebase…** moves it: only that change, it and what's after it, or the whole line it's on. Put it on top of another change, right after it, or right before it. Type part of a branch's name, an ID or a description to find where, and choose with ↑ and ↓. **The log after this** shows where it would end up as you choose.
- **Duplicate…** puts a copy somewhere, as a cherry-pick does.
- **Revert with a New Change** adds a change, before the current one, that undoes it.
- **Abandon** takes it out of the history.
- **Move a Branch Here…** puts one of your branches on it.

Right-click a file in a change's details to move its changes to the current change (**Move Selected Changes to the Current Change**) or to another (**Move Selected Changes Into…**), to make them a change of their own (**Extract Selected Changes to a New Change…**), or to drop them.

When it's done, a notification says what happened. If your version control system records its operations, it has an **Undo** link, and nothing asks you first: see [Undoing operations](#undoing-operations).

None of these stops part way. If something conflicts, the conflict stays in the change it's in, the status bar says how many changes have one, and you can settle it when you like.

To settle it, right-click the change with the red mark and choose **Resolve Conflicts…**. The [Conflicts dialog](doc:git#resolving-merge-conflicts) lists that change's files. What you settle goes into that change, and the changes after it are put on the result, so your own files don't have to go back to it first. Start with the earliest change that has conflicts: that often settles the later ones too, and the dialog names it. If it's your files that have the conflicts, {{action:git.resolveConflicts}} works as well.

### Undoing operations

Some version control systems record everything done to a repository, by OxIDE or in a terminal. There, {{action:vcs.undoOperation}} takes back the last thing done: a rebase, a new change, a branch deleted. Choose it again to go one further back.

Undoing puts the repository and your files back as they were before the operation. Files you've edited since keep your edits. If one of them was changed by the operation too, nothing is undone, and the message names the file.

{{action:vcs.showOperations}} opens the **Operations** tab, with the newest first: what was done, the command, and when. Your edits to files aren't listed. In its toolbar:

- **Undo Last Operation** does the same as the menu.
- **Go Back to Before the Selected Operation…** also undoes everything after it. It says how much that is first.

Right-click an operation for the same, or to copy its command or ID. Undoing is an operation too, so you can undo it in the list. A push can't be undone, as the server has it. Undoing goes past it to what came before.

### Rolling back changes

Select a file and click **Rollback** to undo its changes and put it back as it was in the last commit. With no file selected, Rollback undoes the ticked files. A dialog lists the files first; **Delete local copies of added files** also deletes the files you'd added (rather than only unstaging them).

## Issue links in commit messages

Issue ids in commit messages can link to your tracker. In Settings ▸ Version Control ▸ Issue Navigation, add a rule: the **Issue ID**, a regular expression (`[A-Z]+-\d+`), and the **Issue link**, where `$0` is the whole id and `$1`, `$2`… its groups (`https://tracker.example.com/browse/$0`). **Add Jira Pattern** and **Add YouTrack Pattern** start rules for those trackers; put your own site in their links. Type a message under **Try it on a commit message** to see what it would link. The rules are the project's.

In the Git window's commit details and the annotations' commit popups, matching ids show as links: click one to open it in your browser. Web addresses are always links, and when the project has a GitHub remote, `#123` links to that issue or pull request.

## Signing commits

To sign this repository's commits with a GPG key, open Settings ▸ Version Control ▸ Git and click **Configure GPG Key…** under Commit. Tick **Sign commits with GPG key** and choose one of your GnuPG secret keys: OK sets `commit.gpgsign` and `user.signingkey` in the repository's config, so every commit Git makes there is signed (Git asks GnuPG, which may ask for the key's passphrase). Untick it to stop signing. With no keys, the dialog says how to make one.

In the Git log a signed commit has a lock beside its labels: clear if Git verified the signature, faint otherwise. Select it to see whose signature it is under its author: verified, signed by a key that isn't trusted, expired or revoked, a bad signature, or one that can't be checked here (its key missing).

## Change markers in the gutter

Lines you've changed since the last commit are marked at the right edge of the editor's gutter: green for added lines, blue for modified ones, gray for lines whose only change is whitespace, and a small gray mark where lines were deleted. They update as you type. The same colors mark them on the editor's scrollbar, so you can see where in the file the changes are.

Click a marker to see the lines as they were, with these actions:

- **Rollback** puts those lines back as they were in the last commit (one undo step). **Rollback Lines** ({{action:vcs.rollbackChangedLines}}) does it for just the changed lines you've selected, or the change the caret is in, without opening the popup.
- **Show Diff** opens the diff viewer for the file.
- **Commit this change**: click the field, type a message and press Enter (or click **Commit**). Only this change is committed; the file's other changes stay uncommitted. Tick **Amend** to add it to the last commit instead. The commit checks run as they do for the Commit tool window.

{{action:editor.nextChange}} and {{action:editor.previousChange}} move the caret to the next or previous marker in the file, going round past the end.

Turn markers off with **Settings ▸ Version Control ▸ Git ▸ Mark changed lines in the gutter**.

## File status colors

File names in the Project view and on editor tabs take their Git status color: blue for modified, green for added, red for untracked, a different red for files with conflicts, and olive for ignored files (everything in an ignored folder too). Turn this off with **Settings ▸ Version Control ▸ Git ▸ Color file names by their status**.

On the same page, **Highlight folders that contain changed files** names a folder in the modified color when a changed file is anywhere inside it, and **Highlight files committed in the last … days** names files that commits in those days changed in a color of their own (0, at first, doesn't).

## Pushing, pulling and fetching

- {{action:git.push}} opens **Push Commits**, to review what goes before it goes (see [Pushing](#pushing)).
- {{action:git.updateProject}} updates the project (see [Updating the project](#updating-the-project)).
- {{action:git.pull}} opens the **Pull** dialog (see [Pulling, merging and rebasing](#pulling-merging-and-rebasing)).
- {{action:git.fetch}} fetches from every remote and prunes branches deleted there.

While an operation runs, it shows among the background tasks at the right of the status bar; its result (or git's error) shows in the status bar when it ends. To fetch every time the project opens, turn on **Settings ▸ Version Control ▸ Git ▸ Fetch when the project opens**. On the same page:

- **Fetch tags**: Auto (Git's own choice: the tags on the branches fetched), All tags, or No tags.
- **Fetch in the background every … minutes**: fetches while the project is open, so incoming commits show in the log and the Branches popup without you asking (0, at first, doesn't).
- **Check for conflicts with the server**: after a background fetch, a notification names the files you've changed that the incoming commits change too, with **Update Project**.

If `git` isn't on your path, set **Settings ▸ Version Control ▸ Git ▸ Path to Git executable**.

## Updating the project

{{action:git.updateProject}} (also the branch widget's and the Branches popup's **Update**) brings the current branch up to date with its upstream: it fetches the upstream's remote, then merges what arrived or rebases your commits on top of it, and updates the submodules if there are any. It first asks, in **Update Project**:

- **Update type**: merge incoming changes into the current branch, or rebase the current branch on top of them;
- **Clean working tree before update**: put your local changes aside in a stash or on the [shelf](#the-shelf) while it updates; they come back after.

Your choices are remembered with the project. Tick **Don't show again** to update at once from then on; **Settings ▸ Version Control ▸ Git ▸ Show the Update Project dialog** brings the dialog back, and the update type and the way to clean the working tree are there too.

When it's done, a notification says how many files changed in how many commits; its **View Commits** opens an **Update Info** tab in the Git tool window with the commits that arrived (select one for its files). Nothing new: "All files are up to date". A branch that tracks nothing can't be updated: push it with its upstream first, or set one.

## Pulling, merging and rebasing

{{action:git.pull}}, {{action:git.merge}} and {{action:git.rebase}} open dialogs that say what goes where:

- **Pull to main**: a remote and one of its branches, the current branch's upstream at first;
- **Merge into main**: a branch, local or remote;
- **Rebase main onto**: a branch (the upstream at first).

**Modify options** at the top right lists Git's options for it, each with what it does and its flag; choose one and it shows as a chip under the fields, which its × removes. Options that can't be used together replace each other.

- **Pull**: `--rebase` (rebase on top of what arrives instead of merging), `--ff-only`, `--no-ff`, `--squash`, `--no-commit`, `--no-verify`.
- **Merge**: `--no-ff`, `--ff-only`, `--squash`, `-m` (a field for the merge commit's message), `--no-commit`, `--no-verify`, `--allow-unrelated-histories`.
- **Rebase**: `--onto` (two fields: the new base, and the old one whose later commits move), `--interactive` (opens the interactive rebase dialog (as **Interactively Rebase from Here…** in [the log](#the-log)) on the commits after the branch, to pick, reword, squash, reorder or drop them first), `--rebase-merges`, `--keep-empty`, `--root` (every commit, no upstream), `--update-refs`, `--autosquash`, and **Select another branch to rebase** (a field for it: that branch is checked out and rebased).

Local changes are stashed before and put back after, as when switching branches. A conflict stops the operation, to resolve in the merge tool and continue or abort from the branch widget.

## Remotes

{{action:git.manageRemotes}} opens **Git Remotes** (or another system's, if it has remotes): the repository's remotes, each with its URL. Above the list:

- **+** opens **Define Remote**: a name (`origin` for the first) and a URL;
- **−** removes the selected remote, with its remote branches, once you confirm;
- **Edit** (or double-click a remote) changes its name or URL. Renaming it renames its remote branches too, and the branches tracking them follow.

A new or changed URL is tried before it's saved: if Git can't reach a repository there, the dialog stays open with Git's reason under the fields. Git never asks for a password here, so a URL that needs one you haven't saved with your credential helper fails the check.

## Pushing

{{action:git.push}}, **Push…** in a branch's menu, and **Commit and Push…** open the **Push Commits** dialog:

- **The target** at the top: the branch, the remote (a list when there are several) and the branch it goes to there, which you can change. **New** means it doesn't exist there yet; pushing it sets it as the branch's upstream. Without a remote, **Define remote** adds one (a name and a URL, which is tried first, as in [Remotes](#remotes)).
- **The commits** that would be pushed, and the files the selected one changes; double-click a file to see its diff.
- A warning when the push would be rejected because the remote has commits your branch doesn't (as last fetched).
- **Push tags:** with **All** (every tag) or **Current Branch** (the tags on the commits pushed). **Run Git hooks** appears when the repository has a pre-push hook; turn it off to skip it.

**Push** pushes. Its ▾ has **Force Push**, which replaces the remote branch with yours (with `--force-with-lease`, so it refuses if the remote moved on since you fetched; **Settings ▸ Advanced Settings ▸ Version Control. Git** can make it a plain `--force`). OxIDE asks first, unless you ticked **Don't warn about this target** for that branch before. Force pushing to a protected branch isn't allowed: **Settings ▸ Version Control ▸ Git ▸ Protected branches** lists them (`master, main` to start with; each a regular expression for the whole name), and **Load branch protection rules from GitHub** adds a GitHub repository's protected branches when the GitHub CLI (`gh`) is installed and signed in.

If the remote has moved on, **Push Rejected** offers **Merge** or **Rebase** (your branch onto the remote's), then pushes again; **Force Push** too, unless the branch is protected. Tick **Update silently in the future**, beside the buttons, to have it do that without asking (**Settings ▸ Version Control ▸ Git ▸ Auto-update if push of the current branch was rejected**, with the **Update method**).

**Commit and Push…** commits, then opens the Push dialog. **Show Push dialog for Commit and Push** turned off pushes straight away; **Show Push dialog only when committing to protected branches** shows it for those only.

## Stashing changes

**Stash Changes…** (Git menu) puts your local changes aside, with an optional message. **Keep index** leaves what's staged in place as well.

**Unstash Changes…** lists the stashes, newest first, and the selected one's changed files. Double-click a file to see its change.
- **Apply Stash** brings the stash back. Tick **Pop stash** to remove it as it's applied, and **Reinstate index** to stage again what was staged.
- **As new branch:** a name here unstashes onto a new branch, made at the commit the stash was taken on.
- **Drop** removes the selected stash, and **Clear** removes them all. Both ask first.

## The shelf

**Shelve Changes…** (Git menu) puts local changes aside under a message you write. It takes the Commit window's selected or ticked files, or all changes. The changes leave your working tree, new files included. Shelves are kept by OxIDE for the project, outside the repository, so they're never committed.

**Unshelve…** lists the shelves, newest first, and the selected shelf's files. Double-click a file to compare its HEAD version with the shelved one.
- **Unshelve** applies the shelf. By default its changes leave the shelf; untick **Remove successfully applied files from the shelf** to keep it.
- **Delete** removes a shelf, after asking.

## Patches

- **Create Patch…** (Git menu): saves your local changes as a patch file, untracked files included. In a system with a [current change](#a-current-change), they're that change's. If a file is selected in the Commit window, or files are ticked, only those go in.
- **Copy as Patch to Clipboard:** the same, onto the clipboard.
- **Create Patch… in the log's menu:** a patch of the selected commits' changes.
- **Apply Patch…** applies a `.patch` or `.diff` file to your working tree, and **Apply Patch from Clipboard** one you've copied. If it doesn't apply cleanly, it's applied three-way and the conflicts are marked in the files.

## The branch widget

The title bar's left side shows the current branch with a branch icon (or a commit's icon and its short hash when `HEAD` is detached). During a rebase, merge or similar operation that stopped part way, it says so ("Rebasing main"). Arrows show when the branch is behind its upstream (incoming commits) or ahead of it (outgoing commits). Hover over it to see the branch, what it tracks and the counts.

- Click the widget to open the Branches popup.
- Click the incoming or outgoing arrows to see those commits.


## The Branches popup

{{action:git.branches}}, or a click on the branch widget, opens the Branches popup. Type to search branches and actions: the list narrows to matches, with the matched letters highlighted.

![The Branches popup from the title bar: Git actions, then the local branches](screenshot:branches-popup)

At the top are actions: **Update Project…**, **Commit…**, **Push…**, **Incoming and Outgoing Commits…**, **New Branch…** and **Checkout Tag or Revision…**. While a rebase, merge, cherry-pick or revert is stopped part way, its own actions come first: **Resolve Conflicts…**, and continue, skip or abort.

Below them, the branches in groups: **Recent**, **Local**, **Remote** and **Tags**. The current branch comes first, then your favorites. Click the star beside a branch to make it a favorite. Branch names with `/` are grouped into folders.

Next to the search field are **Fetch** and an options menu with **Group by Prefix**, **Show Recent Branches** and **Show Tags**.

### Working with the popup's keys

Keys stay in the search field: Up and Down move (wrapping round), Enter runs the selected row, Right at the end of the text opens a branch's menu or a group, Left at the start closes a group, and Escape closes the popup.

### A branch's menu

Choose a branch (or press Right on it) to open its menu. Depending on the branch, it offers:

- **Checkout**: switches to it. A remote branch is checked out as a new local branch that tracks it. **Checkout and Update**, for a local branch that tracks one, switches to it and pulls. If your changes would be overwritten, OxIDE asks whether to stash them around the checkout (Smart Checkout), discard them (Force Checkout) or not check out.
- **New Branch from '…'…**: makes a branch starting there.
- **Checkout and Rebase onto '…'**, **Rebase '…' onto '…'**, **Merge '…' into '…'**, and for remote branches **Pull into '…' Using Rebase** or **Using Merge**. Local changes are stashed around these and put back after.
- **Update**: fetches and fast-forwards a branch you're not on.
- **Compare with Current** (or **Compare with '…'**): opens a tab in the Git window, named after both branches, listing the branch's commits that the current branch doesn't have. **Swap Branches** above them shows the other way round; **Show Diff** selects them all, so their changes show combined: what the branch changed since the two went apart.
- **Show Diff with Working Tree**: the files that differ between the branch and your working copy; choose one to see its diff.
- **Show History**: the Git log, filtered to that branch.
- **Push…**, **Rename…**, **Delete**, and **Add to Favorites** or **Remove from Favorites**.
- **New Worktree…**: the New Worktree dialog, starting from that branch (see [Worktrees](#worktrees)).
- **Copy Branch Name** (or ⌘C on the branch in the popup).

Deleting a branch leaves a notification with **Restore** (makes it again at its last commit, tracking what it tracked), **View Commits** when it had commits no other branch has (they're shown in a tab of the Git window), and **Delete Tracked Branch** when it tracked a remote branch.

### Each branch's workspace

Switching branches saves the open files, the selected run configuration and the breakpoints with the branch you leave, and brings back those of the branch you switch to, if it has some (a branch you haven't been on keeps what's open). Turn this off with **Settings ▸ Version Control ▸ Git ▸ Restore workspace when switching branches**.

### Creating a branch

Choose **New Branch…** and type a name. Spaces become `-` and characters Git doesn't allow are dropped as you type; a name that's invalid or taken is explained in red, and Create is only enabled for a good name. Options let you check out the new branch straight away and overwrite a branch with the same name.

## The Git tool window

The Git tool window ({{action:toolwindow.git}}) at the bottom is laid out as RustRover's, with three tabs in its header: **Log**, **Console** and **Worktrees**. Log is always there; close Console or Worktrees and bring them back with **Show Git Console** or **Show Git Worktrees** in {{action:ide.findAction}}.

### The log

The Log tab has a toolbar down its left side, then three panes: branches, the commits, and the selected commit's details.

![The Git log: branches on the left, commits with their graph, author and date, and the selected commit's details](screenshot:git-log)

The commits are every branch's history, newest first, with the commit graph on the left. Each shows its subject with its branch and tag labels (the current branch in bold), its author and its date ("Moments ago", "12 minutes ago", "Today 14:02", or the date). The current commit's dot is a ring. **Git ▸ Go to Tag or Branch…** lists the tags and branches (type to search them); the one you choose has its commit selected in the log.

Select a commit to see its changed files and, below them, its message, author and hash. Press Enter or double-click a file, or click **Show Diff**, to see what that commit changed in it.

**View Options** (the eye in the log's toolbar) changes what the log shows, in the log and every History tab. They're also in Settings ▸ Version Control ▸ Git ▸ Log:

- **Compact References View**: each commit's first branch or tag, then "+2" for the rest;
- **Show Tag Names**: off, tags show as just their icon;
- **Show Commit Timestamp**: the date column says when each commit was made rather than authored (they differ for rebased and cherry-picked commits);
- **Show Changes to Parents**: for merge commits (below);
- **Columns** ▸ **Author**, **Date** and **Hash**;
- **Highlight** ▸ **My Commits** (bold, by your `user.email`), **Merge Commits** (muted) and **Current Branch** (its commits tinted);
- **Show Diff Preview**: selecting a file in a commit's changes shows its diff in a preview tab, replaced by the next file you select, while the focus stays in the changes.

A merge commit lists only the files it changed against every parent: what was resolved when it was made, by hand or not. Opening one shows three versions side by side: the first parent's, the merge's (in the middle) and the second parent's. Turn on **Show Changes to Parents** in the changes' **View Options** (the gear above them; also Settings ▸ Version Control ▸ Git ▸ Log) to see everything the merge changed against each parent instead, under a folder per parent.

⌘-click commits to select several, or ⇧-click to select a run of them. With several selected, their changes show combined: each file once, from before the first of them that changed it to the last, which is the diff Enter opens (move to the other files from there); the message pane lists the commits. Right-click a commit for its menu:

- **Copy Revision Number**: the selected commits' hashes, oldest first.
- **Checkout Revision**: check out that commit, leaving no branch checked out.
- **Compare with Local**: the files that differ between the commit and your working tree. Choose one to see its diff.
- **Compare Versions** (two commits selected): the files that differ between them. Choose one to see its diff, titled by both hashes.
- **New Branch…** and **New Tag…**: a branch or tag on that commit; **Delete Tag '…'** for each tag on it.
- **Go to Child Commit** and **Go to Parent Commit**.

An item that needs one commit, or two, is grayed out when a different number is selected.

The menu also changes history:

- **Cherry-Pick**: applies the selected commits to the current branch, for commits that aren't on it.
- **Reset Current Branch to Here…**: moves the branch to that commit. Choose how:
  - **Soft** keeps the changes since then, staged;
  - **Mixed** keeps them, not staged;
  - **Hard** throws them away, with your local changes;
  - **Keep** throws them away but keeps your local changes.
- **Revert Commit**: a new commit undoing each selected one.
- **Undo Commit…**: the last commit undone, its changes kept staged.
- **Edit Commit Message…**: rewrites the commit's message.
- **Fixup…** and **Squash Into…**: open the Commit window with a `fixup!` or `squash!` message for that commit. Commit what's staged with it, and an interactive rebase folds it in.
- **Drop Commits**: takes the selected commits out of the branch, after asking.
- **Squash Commits…**: makes the selected commits one, with the message you edit.
- **Interactively Rebase from Here…**: a dialog listing that commit and the ones after it, newest first. Choose what happens to each:
  - **Pick** keeps it as it is, **Edit** stops after it so you can change it, and **Reword…** gives it a new message;
  - **Squash** folds it into the commit before it, adding its message, and **Fixup** folds it in, dropping its message;
  - **Drop** leaves it out;
  - **Up** and **Down** move it, and **Reset** starts again.

  `fixup!` and `squash!` commits start under the commit they name, set to Fixup or Squash. **Start Rebasing** runs it. An Edit stop, or a conflict, waits for Continue in the Branches popup.

These work on commits of the current branch. Your local changes are set aside and put back around a rewrite. If a commit has already been pushed, you're warned that pushing again will need a force push. Rewritten or dropped commits aren't lost: `git reflog` still lists them. If a rewrite stops at a conflict, continue or abort it from the Branches popup, as any rebase.

### History

**Show History** opens a **History** tab in the Git tool window for a file or folder: the commits that changed it, newest first. It's in the **Git** menu, the editor's **Git** submenu (for the file you're editing) and the Project view's **Git** submenu. A file's history follows it through renames. Select a commit to see its change to the file, or for a folder its changes there, with the commit's message. Double-click a change to see its diff. Right-click a commit for the same menu as in the log.

**Show History for Selection** does the same for the selected lines, or the caret's line: the commits that changed them.

Close a History tab with its ×.

Right-click a file in a commit's changes (in the log or a History tab) for **Show Diff**, **Compare with Local** (that version against yours), **Get from Revision** (replace yours with that version) and **Show History**.

The same menu acts on the files you've selected there:
- **Cherry-Pick Selected Changes** applies the commit's changes to those files to your working tree, for a commit not on your branch;
- **Revert Selected Changes** takes them back out of your working tree;
- **Drop Selected Changes** rewrites the commit without them, after asking.
- **Extract Selected Changes to Separate Commit…** splits the commit: it keeps the other files' changes, and the selected ones become a commit of their own right after it, with the message you give (the original's to start from). The commits after it are kept.

### Comparing with a revision, branch or tag

- **Compare with Revision…** lists the commits that changed the file or folder.
  - For a file, choose one to see that version against yours.
  - For a folder, choose one to list the files in it that differ from yours.
- **Compare with Branch or Tag…** lists the branches and tags (type to narrow them).
  - For a file, choose one to compare that version with yours.
  - For a folder, choose one to list the files that differ.
- **Get from Revision:** in any list of files that differ from yours, it replaces your file with that version. In an open file it's one undo step.

Both commands are in the **Git** menu, the editor's **Git** submenu, and the Project view's **Git** submenu, for the file or folder you right-clicked.

### The branches pane

The branches pane lists **HEAD (Current Branch)**, **Local** and **Remote**, with names containing `/` grouped into folders. Favorites have a star; arrows show a branch behind (↙) or ahead of (↗) its upstream. Type in **Branch or tag** to narrow the list. Click a branch to filter the log to it; right-click it for the same menu as in the Branches popup.

The toolbar beside it has **Hide/Show Branches**, **New Branch…**, **Update Selected**, **Delete Branch**, **Compare with Current**, **Fetch**, **Mark/Unmark as Favorite**, **Navigate Log to Branch Head**, and **Expand All** and **Collapse All**.

### Filtering the log

Above the commits:

- **Text or hash**: commits whose message contains the text, or whose hash starts with it. `.*` makes it a regular expression and `Cc` matches case;
- **Branch**: commits reachable from any of the branches chosen; in **Select…**, `a..b` is the commits `b` reaches that `a` doesn't (an empty side is `HEAD`), as in Git. Its menu has **Favorites** (every starred branch), **HEAD** and the starred branches, and **Local** and each remote (**origin/…**) as submenus;
- **User**: commits by any of the authors chosen; **me** is the name git commits as;
- **Date**: the last 24 hours or 7 days;
- **Paths**: commits touching any of the paths chosen.

Each filter's menu starts with **Select…**: type several values separated by commas (branches, users or paths; the known ones matching what you type are listed under the field, click one to add it), or for **Date**, a period from one day to another (`YYYY-MM-DD`, either left empty). **Paths** also has **Select in Tree…**: tick folders and files in the repository's tree. Press ⌫ with a menu open to clear its filter.

Filters combine, and they search the whole history, not just the commits loaded. **Refresh** and **Show Details** are on the right. The log also reloads by itself after commits, branch switches and fetches.

### The Console

The Console tab shows every `git` command OxIDE has run this session (the last 500), with its time, folder and output. Failures are in red. It follows new output while you're scrolled to the end. You can select and copy its text, and click a file it names to open it. Its toolbar has **Soft-Wrap** (long lines wrap to the window), **Scroll to End** and **Clear All**, as the Run and Build consoles do. Reads OxIDE does without running `git` aren't listed.

### Worktrees

The Worktrees tab lists the repository's worktrees: folder, branch (or detached) and commit, with the main, locked and missing ones marked. **New Worktree…** asks:

- **Create from**: the branch, remote branch or tag to start from (the current branch at first);
- **Create new branch**, with its name; without it, the worktree is on the branch you chose (if it's a local branch not checked out elsewhere) or at its commit, detached;
- **Folder name** (the repository's name and the branch's, as `repo-feature-x`, unless you type one) and **Location** (beside the repository);
- **Copy files listed in .worktreeinclude**, when the repository has that file: untracked files matching its patterns (written as in `.gitignore`), such as `.env` or local settings, are copied into the new worktree;
- **Setup command**: run in the new worktree's folder, in a Terminal tab (remembered for the next one);
- **Open the worktree** in a window of its own. **Remove** removes one (not the main one; Git refuses one with changes). Double-click a worktree, press Enter or choose **Open in New Window** to open it as a project.

A worktree whose branch has a pull request shows its number and title beside the branch. Right-click a worktree for **Open in New Window**, **Open Review of #…** (its pull request's review), **Lock** or **Unlock** (Git's `worktree lock`: a locked worktree isn't removed or pruned), **Remove**, and **Prune Missing Worktrees** (forgets worktrees whose folders are gone).

## Comparing with the diff viewer

{{action:git.showDiff}} compares the active file with its last committed version. You also get the diff viewer from the Commit window (double-click a file), from a change marker's **Show Diff**, from a commit's files in the log, and from the Branches popup.

![The diff viewer: HEAD on the left, your version on the right, the change highlighted](screenshot:show-diff)

The diff opens in a tab, the old version on the left (read-only) and yours on the right. When the right side is your working copy, it's editable: your edits go into the file, and the diff updates as you type. Changed lines are tinted (green added, blue modified, red removed) and the words that changed within a line are brighter. Both sides scroll together so each change stays level, and the scrollbar marks where the changes are. The diff opens at the first change.

### Moving between differences

| Command | What it does |
|---|---|
| {{action:diff.next}} | Goes to the next change |
| {{action:diff.previous}} | Goes to the previous change |
| {{action:editor.nextTab}} / {{action:editor.previousTab}} | In a diff of one of several files, goes to the next or previous file |
| {{action:diff.jumpToSource}} | Opens the file at the caret's line |

A diff opened from a list of files moves through that list. The lists are a commit's changes in the log or a History tab, a comparison's files, and the Commit window's changes. The next file's diff takes the current one's place. {{action:diff.next}} past the last change goes on to the next file, and {{action:diff.previous}} before the first goes back to the previous one (turn this off with **Go to the next file after reaching the last change** in **Settings ▸ Tools ▸ Diff & Merge**). At the first or last file, those keys switch tabs as usual.

The toolbar shows where you are ("2 of 4 differences") and has these options:

- **Side-by-side viewer** or **Unified viewer** (one pane, each change's old lines then its new ones);
- whitespace: **Do not ignore**, **Trim whitespaces**, **Ignore whitespaces** or **Ignore whitespaces and empty lines**;
- highlighting: **Highlight words**, **Highlight characters**, **Highlight lines**, **Highlight split changes** (a changed block's lines compared one by one) or **Do not highlight**;
- **Collapse unchanged**: long unchanged stretches fold to one row ("⋯ 23 unchanged lines"), with four lines of context round each change (**Settings ▸ Tools ▸ Diff & Merge ▸ Context lines**). Click a row to open it.

On an editable right side, click » in the divider beside a change to put it back as it was (one undo step).

Rest the mouse on a side's title to see its commit: hash, author, date and subject. In side-by-side view, ⌃⇧Tab moves the focus to the other side ({{action:diff.focusOppositePane}}; elsewhere the same keys are the Switcher's).

The gear at the toolbar's end ({{action:diff.settingsPopup}}) holds:

- **Synchronize Scrolling**: both sides scroll together, their changes level. Off, each side scrolls on its own, with its own scrollbar.
- **Show Line Numbers**, **Show White Spaces** and **Use Soft Wraps**, for both sides. These four are also in **Settings ▸ Tools ▸ Diff & Merge**, and every diff follows them.
- **Annotate with Git Blame**: each side's lines annotated with the commit that last changed them, as of that side's version (your working copy's as of `HEAD`). Rest on an annotation for its commit; choose it again to hide them.
- **Open in Separate Window**: moves the diff's tab into a window of its own.
- **Diff & Merge Settings…** opens that page of Settings.

### Using another diff or merge tool

**Settings ▸ Tools ▸ Diff & Merge ▸ External Diff Tools** sends comparisons and conflicts to a program of your own instead:

- **Use external diff tool**, with its **Path to executable** and **Parameters**: every comparison writes both sides to temporary files and opens them in the program. In the parameters, `%1` is the left file, `%2` the right, and `%3` and `%4` their titles. For FileMerge that's `/usr/bin/opendiff` with `%1 %2`; for VS Code, `code` with `--wait --diff %1 %2`.
- **Use external merge tool**: resolving a conflicted file (Merge… in the Conflicts dialog) writes your version, theirs and the common base to temporary files and runs the program, which writes the result into the file. `%1` is yours, `%2` theirs, `%3` the base and `%4` the file. For FileMerge: `-left %1 -right %2 -ancestor %3 -merge %4`; for VS Code: `--wait --merge %1 %2 %3 %4`. When the program ends, a notification asks whether the conflict is resolved: **Mark as Resolved** marks the file and lists the conflicts again. If the program reports an error, the file stays in conflict. A file that's in conflict in a [change](doc:git#changes-in-the-log) isn't on disk, so what the program writes settles it at once.

Quote a parameter that may contain spaces (`"%3"`).

## Resolving merge conflicts

When a merge, rebase, pull, update or similar stops on conflicts, the **Conflicts** dialog opens. It says what stopped ("Merging branch feature into branch main") and lists every conflicted file with what each side did to it (modified, added or deleted). For the ticked files, or the selected one:

- **Accept Yours** keeps your version (or deletes the file, if you deleted it);
- **Accept Theirs** keeps theirs (or deletes it, if they did);
- **Merge…** (or double-click a file) opens the merge tool; when you apply it, you come back to the list.

**Resolve simple conflicts** resolves every file whose conflicts are simple: both sides changed the same lines, but different words in them, so the words of both can go in. The dialog closes when no conflicts are left, and a notification offers **Continue** or **Abort** for the merge, rebase or cherry-pick that stopped.

**Resolve with an agent** hands the conflicts to a [coding agent](doc:coding-agents): the ticked files (all of them if none is ticked) are attached to your last agent chat, or a new one, with a message asking it to resolve each conflict, keeping what both sides meant, and remove the markers without staging or committing anything. Read the message and send it. When the agent is done, open **Git ▸ Resolve Conflicts…** again to check its work and mark the files resolved.

For conflicts kept in a [change](doc:git#changes-in-the-log), nothing has stopped, so there's nothing to continue. The dialog and the merge tool name the two changes that conflict and call them **Left** and **Right**, as neither is simply yours. A conflict with more than two sides, as a merge of three changes can have, can't be shown in the merge tool: settle it in the file, between its markers.

Reopen it with {{action:git.resolveConflicts}}, or with **Resolve** on the **Merge Conflicts** node at the top of the Commit window, which lists the conflicted files; **Abort** next to it aborts the operation.

The merge tool has three panes:

- **left**: your version (read-only);
- **right**: their version (read-only);
- **middle**: the result, which starts as the common base and which you can edit freely.

Each change is tinted and joined to the result: blue for changed, green for added, gray for deleted, red for a conflict. For each change:

- click » on the left to take your side, or « on the right to take theirs;
- click × to ignore that side;
- for a conflict, take both sides (one after the other) or just one.

Right-click a change in any pane for its menu: **Resolve using Left** or **Right** (take that side of a conflict and ignore the other), **Resolve Automatically** (a simple conflict, merged word by word), and **Accept** or **Ignore** each side.

The toolbar has **Previous** and **Next** change ({{keys:diff.previous}} and {{keys:diff.next}}), then:

- **Apply Non-Conflicting Changes** from the left side, from both, or from the right side;
- **Resolve Simple Conflicts**: every conflict whose sides changed different words of the same lines;
- **Compare Contents**: a diff of the left, the result or the right with the base, or of left with right.

Then a count such as "2 changes · 1 conflict" ("All changes have been processed" when you're done), **Accept Left** and **Accept Right** (the whole file), and **Apply**. Apply saves the result into the file, marks it as resolved in Git and closes the tab. To take the changes that don't conflict as soon as the tool opens, turn on **Settings ▸ Tools ▸ Diff & Merge ▸ Automatically apply non-conflicting changes**.

A conflict with no lines to merge asks instead: for a file one side deleted and the other changed, **Keep Modified** or **Delete**; for a binary file, **Accept Yours** or **Accept Theirs**.

After resolving, finish the operation from the notification, the Branches popup (continue the rebase, for example) or commit from the Commit window.

## Annotate with Git Blame

{{action:git.annotate}} (in the Git menu and the editor's right-click menu under **Git**) slides open a column before the line numbers showing, for each line, the date and author of the commit that last changed it, in the line numbers' size. Lines you've changed since the last commit show nothing. The column follows your edits; choose the command again to hide it. A file that isn't in a commit yet (new, added or ignored) has no history to show, so the command is off for it.

![Annotate with Git Blame: each line's date and author beside the editor](screenshot:blame)

Click an annotation to select its commit in the Git log.

Recent lines have a stronger blue background, and older ones fade. Rest the mouse on an annotation to see its commit (message, author and email, date, hash), with all that commit's lines lit up. Right-click an annotation for:

- **Annotate Revision**: the file as it was in that commit, read-only and annotated, at the same line;
- **Annotate Previous Revision**: the file as it was just before that commit, annotated. It's for stepping back past a commit that only reformatted;
- **Hide Revision**: annotate as if that commit hadn't happened, its lines going to the commits before it. **Show Hidden Revisions** brings them back;
- **Copy Revision Number**, **Show Diff** (what the commit changed in the file), **Select in Git Log**, **Open on GitHub** (the file at that commit, at that line) and **Close Annotations**.
- **Options**: **Ignore Whitespaces** (a line whose only change was whitespace stays the commit's before), **Detect Movements Within File** and **Detect Movements Across Files** (lines moved or copied stay the commit's that first wrote them). Annotations are made again with the new choice;
- **View**: which of **Author**, **Date**, **Revision** and **Commit Message** each annotation shows, the author's **Names** (first or last name, full name, initials or email), and **Show Commit Timestamp** (the date the commit was made, rather than authored).

These choices are also in Settings ▸ Version Control ▸ Git ▸ Annotate, and dates follow the date format in Settings ▸ Appearance.

## Inline blame

To see who last changed the line you're on without opening the annotations, set **After the caret's line, show** to **Its Git blame** in Settings ▸ Editor ▸ General ▸ Appearance (it's off by default: the line's problem shows there instead). The caret's line then ends with its author, how long ago they changed it and the commit's message, in faded italics. A line you've changed since the last commit says **Not committed yet**; while you type, it waits until your change has been compared with the last commit. With several carets it shows nothing.

![Inline blame: the author, how long ago, and the commit's message after the caret's line](screenshot:inline-blame)

Rest the mouse on it to see its commit (message, author and email, date, hash), as with an annotation. It works with the change markers in the gutter turned off too. With **Use pretty formatting** off in Settings ▸ Appearance & Behavior ▸ System Settings ▸ Date Formats, it shows the date instead of how long ago.

## GitHub

### Accounts

{{action:git.githubAccounts}} lists your GitHub accounts; the first is the default. Click **+** to add one:

- **Log In with Token…**: the server (`github.com`, or your GitHub Enterprise server's address) and a personal access token. **Generate…** opens the server's page for a new token, with the scopes OxIDE needs ticked (`repo`, `workflow`, `read:org`, `gist`). The token is checked with GitHub before it's kept; if it's refused, the form says why.
- **Use GitHub CLI's Account**: takes the token of the GitHub CLI (`gh`) if it's installed and signed in.

Tokens are kept in your system's secret store (the Keychain on macOS, the Credential Manager on Windows, the Secret Service on Linux), never in OxIDE's files. To keep them nowhere, set **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Passwords** to **Do not save, forget passwords after restart**: tokens are then kept only while OxIDE runs, and you log in again after a restart. **−** logs an account out and forgets its token; **Set as Default** puts it first.

#### When a token lacks a scope

A token without a scope a request needs (often `read:org`, which the GitHub CLI's token may not have) makes GitHub turn the request down. Without `read:org`, a pull request's page still opens, but team reviewers show as "a team", and a notification says so. Either notification says which scope is missing and offers:

- **Grant Access with GitHub CLI…**: the GitHub CLI adds the scope to its token. The dialog shows GitHub's one-time code; **Copy Code and Open GitHub** copies it and opens GitHub's page to enter it. Once you approve it there, OxIDE keeps the CLI's new token for your account, closes the dialog and reloads what failed. **Cancel** stops the CLI, which keeps its token as it was. If the CLI can't do it (it isn't installed, it's signed in to another account, or its token comes from the `GH_TOKEN` variable), the dialog says why and offers **Open Token Settings**.
- **Token Settings**: opens GitHub's token settings, to add the scope by hand.

### Sharing a project on GitHub

{{action:git.shareOnGitHub}} (Git ▸ GitHub) puts a project that isn't on GitHub yet into a new repository there. Give the **Repository name** (the project folder's to start with), whether it's **Private**, the **Remote** to add for it (`origin`, or `github` when the project has an `origin` already), an optional **Description**, and with several accounts, which to **Share by**. OxIDE creates the repository on your account, adds the remote and pushes the current branch to it, with your own Git credentials as every push. A project not in Git yet gets a repository first; one without commits asks which files go into the first commit (**Add Files for Initial Commit**) and its message. Without an account, it opens GitHub Accounts to log in first.

### Gists

{{action:git.createGist}} (in the editor's **Git** menu, the Project view's **Git** menu, and Git ▸ GitHub) makes a gist of the editor's selection, or its whole file when nothing's selected, or of the files selected in the Project view. Give its **Filename** (for one file), a **Description**, whether it's **Secret** (on by default; off makes it public), and whether to **Open in browser** and **Copy URL** once it's made.

### Open on GitHub

When the repository has a GitHub remote (on github.com, or on a server one of your accounts is on), you can open what you're looking at on GitHub:

- {{action:git.openOnGitHub}}, or **Open In ▸ GitHub** in the editor's menu: the file, with the selected lines (or the caret's line) marked;
- **Open In ▸ GitHub** in the Project view: a file or folder;
- **Open on GitHub** in a commit's menu in the log, or an annotation's menu in Git Blame.

The link is to the newest commit of yours that's on the remote, so the page exists even when you have commits that aren't pushed.

### Sync Fork

When the repository is a fork on GitHub, **Git ▸ Sync Fork** brings in what the original has: it adds the original as the `upstream` remote (or uses the one there), fetches it, and rebases your current branch onto its default branch.

### Pull requests

The **Pull Requests** tool window ({{action:toolwindow.pullRequests}}) lists the repository's pull requests on GitHub, most recently updated first. Each is a row with its title (cut short if it doesn't fit), a dot for its state (green Open, gray Draft, purple Merged, red Closed), and the lines it adds and removes; under the title are its number, author, when it last changed and its labels.

![The Pull Requests tool window: each pull request a rounded row with its state's dot, title, lines added and removed, and number, author and age](screenshot:pull-request-list)

The window's **Filter** button (shown with its other buttons while you're over the window) chooses which to list (Open, Closed, Merged or All) and whose (anyone's, yours, or those asking for your review). Type in the search field to search by title, number, author or branch. **+** creates one; Refresh lists them again. It needs an account on the repository's server (see [Accounts](#accounts)).

Double-click a pull request (or press Enter) to open it in a tab, laid out as its page on GitHub, in a column at most 1280 px wide:

![A pull request's page: its title and state, the Conversation, Commits and Checks tabs, comment cards down the timeline and the sidebar](screenshot:pull-request-page)

- **The header bar** at the top, which stays put while the page scrolls: the repository and number, its state and when it last changed, then **Checkout** (its ▾ also offers **Checkout in Worktree**, which puts it in a new worktree beside the repository), **Open in Review** (the review, below) and **Open in Browser**.
- **The title**: its title and number, its state (Open, Draft, Merged or Closed), and who wants to merge how many commits from which branch into which (click a branch's name to copy it).
- **Conversation**, **Commits**, **Checks** and **Files changed**, the page's tabs, with how many of each. The lines it adds and removes are on the right.
- **The conversation**, oldest first, down a timeline:
  - the description and each comment in a card beside its author's picture, with who wrote it and when, their role in the repository, and the reactions it has (click one to add or take back yours; the smiley adds another). Its **⋯** offers **Copy Link**, **Quote Reply** (quotes it in the comment box), and **Edit** and **Delete** where GitHub lets you: editing turns the card into a field with its text, and **Update Comment** saves it;
  - reviews: approved, changes requested or commented, with their text and the threads they started on lines (the file, the lines around it, the replies). Under each thread, **Reply…** opens a field to answer in it, and **Resolve Conversation** resolves it (**Unresolve Conversation** opens it again); **Open in Review** shows it in the review. Resolved threads are folded: **Show resolved** opens one;
  - what happened along the way: commits pushed (click one to see it in the Git window's log, or on GitHub when it isn't here), force pushes, labels, assignees and review requests, references from other issues, and merges, closes and reopens.
- **The merge box**, at the end of the conversation, sums up what stands between it and merging: the reviews (approved, changes requested, review required), the status checks (**Show all checks** lists them with **Details** links) and whether it merges cleanly, conflicts, or is out of date with its base (**Update Branch** merges the base into it). **Merge pull request** (its ▾ chooses Squash and merge or Rebase and merge, as the repository allows, and remembers your choice while OxIDE runs) asks for the commit's title and message first, as GitHub does. It's off while the branch conflicts or the base's rules block it. A draft offers **Ready for Review**; a merged or closed one offers **Delete Branch** (on GitHub, and your local copy unless it's checked out).
- **Still in progress? Convert to draft**, under the merge box of an open pull request you can change, makes it a draft again.
- **The comment box**, at the very end (**Add a comment**): write in Markdown (**Preview** shows how it reads), then **Comment**. The toolbar beside **Write** and **Preview** formats what's selected, or the line the cursor is on, as GitHub's does: heading, bold, italic, quote, code (a fenced block over several lines), link, numbered, bulleted and task lists, and **@** and **#** to mention someone or reference an issue or pull request. Editing a comment and replying in a thread have the same toolbar. **Close Pull Request** closes it (**Close with Comment** once you've written something); a closed one offers **Reopen Pull Request**.
- **The sidebar**, beside the conversation (above it in a narrow tab): the reviewers and what each said, the assignees, the labels, the milestone and the participants. Each gear opens a menu under it. For the reviewers, assignees and labels, type to filter the menu and click names (or labels, each with its color) to tick or untick them. The menu stays open while you do, and the change is made when you close it; unticking someone asked to review withdraws the request. The milestone's menu has the repository's open milestones, soonest due first, and **No milestone**.

### Files changed

![A pull request's Files changed: the files as a tree at the left, each file's diff in a card with a thread under its line](screenshot:pull-request-files)

**Files changed** shows every change in the pull request, as GitHub's does, under the same title and tabs as the rest of the page. The page widens to the tab's width as it opens, and narrows back when you go to another tab:

- **The files** as a tree at the left, in their status's color, under **Filter files…** in the same panel. **Filter files…** narrows the tree and the diffs to the files whose path has what you type. Click a file to go to its diff; the tree follows as you scroll.
- **Each file's diff** in a card: its header has the file's path (the button beside it copies it; a renamed file shows both names), how many lines it adds and removes with five blocks for the share of each, **Viewed**, and **⋮**: **Open in Editor**, **Show Diff Side by Side**, **Copy Path** and **View File on GitHub**. Click the arrow to fold or unfold the file. The header of the file you're reading stays at the top while you scroll through it, until the end of its file pushes it away.
- **The diff** is unified: removed lines in red and added ones in green, each with its line number in the old and new versions, colored as code, with the words that changed within a line brighter. Click a hunk's `@@` row to show 20 more lines of the file above it (or all, if fewer are hidden); the arrow at the end shows more below. Scroll sideways over a long line to read the rest.
- **Viewed** marks the file viewed (on GitHub too) and folds it; files you marked before start folded. How many you've viewed is beside the tabs.
- **Comments:** point at a line and click its **+** to comment on it, or drag down the **+**s to comment on several lines. The comment box has the formatting toolbar and **Insert a suggestion**, which puts the lines in a `suggestion` block to edit. **Add Single Comment** posts it now; **Start a Review** keeps it for your review (shown under its line as pending, with **Delete**). Conversations already on a line show under it, with **Reply…** and **Resolve Conversation**.
- **Review Changes** (beside the tabs; **Finish Your Review** once you've kept comments, with how many) submits your review: **Approve**, **Request Changes** or **Comment**, with what you write, and the comments you kept.

Kept comments stay with the page until you submit them; closing its tab drops them.

While any of its checks are still running, the page is read again every 30 seconds, so the checks and the merge box keep up. What you're typing (in the comment box, a comment you're editing or a reply) isn't touched: new data waits until you've left it.

### Reviewing a pull request

**Open in Review** in a pull request's header bar (or under a conversation) opens its review, IntelliJ's: the changed files (with how many lines each adds and removes), each ticked once you've viewed it (your viewed marks are GitHub's, so they're the same on the web), **Submit Review…** and **Refresh**.

Double-click a file to see its change: the base on the left, the pull request on the right. Each conversation on a line shows over that line (resolved or not, who began it, how many replies); click it to read it all and **Reply…**, **Resolve** (or **Unresolve**), react with 👍 or ❤, or **Apply Suggestion** when a comment suggests a change (with the pull request checked out, the suggested lines replace the line in your copy).

Right-click a line for:

- **Add Comment…**: kept for your review (shown over the line as pending) and sent when you submit it;
- **Add Single Comment…**: sent at once;
- **Suggest Change…**: a comment with the line in a `suggestion` block, to edit into what it should say.

**Submit Review…** sends your review with its pending comments: **Approve**, **Request Changes** or **Comment**, with what you write (needed unless you approve).

**Create Pull Request** (+) makes one of the current branch: choose the branch to merge into (the repository's default first), and edit the title and description (from the branch's commits) and whether it's a draft. The branch is pushed first if GitHub doesn't have it yet, or has an older version.

## GitLab

OxIDE works with GitLab (gitlab.com, or your own GitLab server) as it does with GitHub. The commands are in the **Git** menu:

- {{action:git.gitlabAccounts}} lists your GitLab accounts. **+** ▸ **Log In with Token…** asks for the server (`gitlab.com` or yours) and a personal access token with the `api` scope; **Generate…** opens your server's token page with it ticked. Tokens are kept in your system's secret store, as GitHub's are. **−** logs out, and the check mark makes an account the default.
- {{action:git.shareOnGitLab}} creates a project in your namespace (its name, private or public, a description, the remote to add), then pushes the project to it, as [Share Project on GitHub](#sharing-a-project-on-github) does.
- {{action:git.openOnGitLab}} opens the active file on GitLab, with the selected lines marked, at the newest commit of yours that's on the remote. The editor's and the Project view's **Open In ▸ GitLab** do the same for what you right-clicked. This works when the repository has a GitLab remote: on gitlab.com, a server whose name has "gitlab" in it, or a server one of your accounts is on.
- {{action:git.createSnippet}} makes a snippet of the editor's selection (or its whole file), or of the files selected in the Project view, with a title, private or public, then opens or copies its address. It's also in the editor's and the Project view's **Git** menus.

Your GitLab projects are listed in the Clone dialog with your GitHub repositories.

