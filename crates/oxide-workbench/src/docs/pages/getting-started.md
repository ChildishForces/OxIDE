---
id: getting-started
title: Getting started
group: Start
order: 2
summary: Opening, creating and cloning projects, the parts of the window, how saving works, and how to find any command.
---
This page takes you from opening a project to finding your way around the window. In OxIDE a project is a folder: open the folder and everything in it is the project.

## Opening a project

Choose **File ▸ Open…** ({{action:ide.openProject}}) and pick a folder. The project opens in a window of its own, so you can have several projects open at once, each in its own window.

When you start OxIDE from the Dock or the Finder without naming a folder, it reopens the projects that were open when you last quit it, each in its window (or the most recent project, if none were). If there isn't one, or you've turned that off, you see the [welcome screen](doc:getting-started#the-welcome-screen) instead.

To start on the welcome screen every time, turn off **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Reopen projects on startup**.

OxIDE runs once: starting it again while it's running (`oxide <folder>` in a terminal, say) opens that folder as a window of the OxIDE that's running, or brings its window forward if it's already open.

The first time you open a project OxIDE doesn't know, it asks whether to trust it, or to open it in Safe Mode, where none of its code runs: see [Project security and Safe Mode](doc:project-security).

When a project opens again, OxIDE puts back what you had: the open tabs with each caret and scroll position, the selected tab, and which tool windows were showing and how big they were. Its window opens where it was when you last closed it, at the same size, and in full screen if it was; if the screen it was on isn't connected, it moves to one that is. Files that no longer exist are skipped.

## Opening a project from the command line

From a terminal, run `oxide` with a folder. To have the `oxide` command, choose **Tools ▸ Create Command-line Launcher…**: it writes a small script that runs this OxIDE, in `/usr/local/bin` if you may write there, else `~/.local/bin` (or wherever you choose). The folder must be on your `PATH`.

```sh
oxide ~/code/my-service
```

- **A folder** opens as the project.
- **A file** opens in its project: the project its language's profile says it belongs to, otherwise the nearest folder above it that holds a Git repository, otherwise the file's own folder.
- **More files** after the first open in tabs, on top of the tabs the project remembers.
- **Nothing:** `oxide` on its own opens the current folder.

### At a line

To open a file with the caret on a line (and column), name them before it, or after it as compilers print them:

```sh
oxide --line 42 --column 5 src/main.rs
oxide src/main.rs:42:5
```

Lines and columns count from 1. `--line` and `--column` apply to the file that follows them. If the project is already open, the file opens in its window.

### Waiting for the files to close

`--wait` makes `oxide` return only once the files it named are closed, so OxIDE can be the editor other programs start:

```sh
export EDITOR="oxide --wait"
git config --global core.editor "oxide --wait"
```

Closing every tab of those files lets the command finish (saving them first, as closing a tab always does). With a folder and no files, it waits until that project's window closes. If OxIDE isn't running, `--wait` starts it and waits on it; OxIDE stays open afterwards.

### Comparing and merging from the command line

```sh
oxide diff old.txt new.txt
oxide merge local.rs remote.rs base.rs merged.rs
```

- **`oxide diff A B`** opens OxIDE's diff viewer with the two files, in the newest project's window. With three files, it opens two diffs: the first with the second, and the second with the third.
- **`oxide merge LOCAL REMOTE BASE OUTPUT`** opens the merge view with your version, theirs and the common base, and waits until you apply the result (written to OUTPUT, or to LOCAL when there's no fourth file) or close the tab. Nothing is marked resolved in Git: that's the calling program's part.

To use them as Git's tools:

```sh
git config --global diff.tool oxide
git config --global difftool.oxide.cmd 'oxide diff "$LOCAL" "$REMOTE"'
git config --global merge.tool oxide
git config --global mergetool.oxide.cmd 'oxide merge "$LOCAL" "$REMOTE" "$BASE" "$MERGED"'
git config --global mergetool.oxide.trustExitCode false
```

### Formatting and inspecting without a window

These run OxIDE without opening a window, do their work and exit:

```sh
oxide format -r -m '*.rs,*.toml' src
oxide inspect ~/code/my-service /tmp/results -d src
```

- **`oxide format [-r] [-m MASKS] PATH…`** reformats each file as Code ▸ Reformat Code does (its language server or formatter, the project's settings and `.editorconfig`) and saves it. A folder needs `-r`; `-m` takes the file name patterns to include, separated by commas. Each file's outcome is printed, and the exit status is 1 if any couldn't be formatted.
- **`oxide inspect PROJECT OUTPUT [-d FOLDER]`** runs Inspect Code with the project's default inspection profile, over the project or a folder in it, waiting for its language servers, and writes the problems to `OUTPUT/inspections.json` (each with its file, line, column, level, inspection and message). If it couldn't inspect everything (a plugin's check failed, files weren't inspected: too many, unreadable, too big, or not in time, or a language server hadn't answered in time), the file says so (`"complete": false` and why, in `incomplete`), the reason is printed, and the command exits with status 1; status 2 means the file couldn't be written. **Code ▸ View Offline Inspection Results…** opens such a file in the Problems window.
- **`oxide docs export FILE [IMAGES]`** writes this documentation to `FILE` as JSON: every page, as a fresh install shows it (the default shortcuts, no plugins). Each page has its id, title, group, order, summary, Markdown, its code blocks colored as this window colors them (in the light and the dark theme), and the screenshots it shows, whose pictures go in `IMAGES` (`screenshots` beside `FILE` if not given), each as `NAME.light.png` and `NAME.dark.png`.

## The welcome screen

The welcome screen is the window OxIDE shows when no project is open. It lists your recent projects, newest first, each with an icon made of its initials, its name and its folder.

![The welcome screen: search for a project, New Project, Open and Clone Repository, and the recent projects](screenshot:welcome-screen)

- **Open a recent project:** double-click it, or select it and press Enter.
- **Find one:** type in **Search projects** to filter the list by name or folder.
- **More options:** right-click a project for **Open**, **Show in Finder**, **Copy Path** and **Remove from Recent Projects**.
- **Version control:** a project in a Git repository shows its current branch after its folder. Its right-click menu also has **Update Project** (`git pull`, as your Git configuration does it), **Branches ▸** (check one out), **New Branch…** (made and checked out) and **New Worktree…** (a new branch in a worktree beside the project, `<project>-<branch>`, which then opens). What happened shows at the bottom of the window.
- A project whose folder has gone is marked **Not found** and can't be opened; remove it from the list.

The buttons at the top are **New Project**, **Open** and **Clone Repository**. Opening or creating a project closes the welcome screen and opens the project's window.

**Customize**, beside **Projects** on the welcome screen's left, has the settings a new install wants first, without opening a project: the **Color theme** (and **Sync with OS**), **Accessibility** (**Zoom IDE**, red-green colors, contrast scrollbars, screen reader support), the **Keymap**, then **Import Settings…** and **All settings…**, which opens the Settings window. Changes are saved at once and apply to every window. The Settings window's Keymap, Plugins and Color Scheme pages need a project's window.

To bring your settings over from another editor (its theme, font, editor options and shortcuts), click **Import Settings…** at the bottom of the welcome screen, or choose **File ▸ Manage IDE Settings ▸ Import Settings…** ({{action:ide.importSettings}}) in a project's window. It lists the editors whose settings it finds on this computer; which editors it knows, and what it brings over, is on a page of its own in this documentation (search for "import").

OxIDE is one app with a window per open project. When you open another project from a project's window (the title bar's project popup, **File ▸ Open…**, **New Project** or **Clone Repository**), OxIDE asks where:

- **This Window** closes the project that's open there (saving it) and opens the new one in its place.
- **New Window** keeps both open.
- **Remember, don't ask again** keeps your answer in **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Open project in** (Ask, New window or This window).

A project that's already open comes to the front instead. Opening a project from the welcome screen opens its window and closes the welcome screen. The **Window** menu lists the open windows; choose one to bring it to the front.

To see the welcome screen while a project is open, choose **File ▸ Welcome Screen** ({{action:ide.showWelcome}}): it opens in a window of its own, and the project stays open. To close a project, choose **File ▸ Close Project** ({{action:ide.closeProject}}) or close its window; OxIDE saves your files and the project's state first. When the last project closes, the welcome screen shows; closing the welcome screen quits OxIDE.

The title bar's project popup offers the same recent projects, search and buttons without leaving the project.

Your recent projects are also in two menus:

- **File ▸ Recent Projects**, after **Open…**, lists them newest first, each with the folder it's in (the window's own project is left out). Choose one to open it, asked where as above. **Clear Recent Projects**, at the bottom, empties the list; the projects themselves aren't touched.
- The **Dock icon's menu** (right-click or Control-click OxIDE in the Dock) lists them by name above the open windows, with the folder when two share a name, and the full path as each one's tooltip. Choose one to open it; one that's already open comes to the front.

## Creating a new project

Choose **File ▸ New Project…** ({{action:ide.newProject}}), or **New Project** on the welcome screen. The dialog asks for:

- **Template:** **Empty project** (an empty folder) or one of the templates your languages offer, with a description of what it makes.
- **Name:** the project's folder name.
- **Location:** the folder it goes in. **Choose…** picks one. It starts in **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Default project directory** if you set one, else beside your most recent project, or in your home folder.
- **Create Git repository:** on by default.

Under the fields the dialog says which folder it will create, or what's wrong (a folder that already exists must be empty). Click **Create**. From a project window, the new project opens in a new window.

## Cloning a repository

Choose **File ▸ Clone Repository…** ({{action:ide.cloneRepository}}), or **Clone Repository** on the welcome screen.

1. Paste the repository's address into **URL**.
2. Check **Directory**: OxIDE suggests a folder named after the repository, and **Choose…** picks another.
3. Click **Clone**. The dialog shows the clone's progress, or why it failed, and the project opens when it's done.

Cloning uses your own `git`, so your usual credentials and SSH keys work.

## The window at a glance

A project window has these parts:

| Part | Where | What it's for |
|---|---|---|
| **Title bar** | top | the project, the Git branch, the profile picker, the run widget and the gear menu |
| **Tool window stripes** | left and right edges | a button for each tool window: Project, Commit, Structure, Terminal and the rest |
| **Editor area** | center | your open files as tabs; split it to see several at once |
| **Tool windows** | left, right and bottom, around the editor | panels such as the Project tree, Problems, Terminal and Run |
| **Status bar** | bottom | breadcrumbs on the left; background work, problems, the caret's position and the file's format on the right |

![OxIDE's window: the title bar, the tool window stripes on both sides, the Project view, the editor and the status bar](screenshot:main-window)

### The title bar

- **The project**, at the left: its initials and name. Click it for the projects popup: **Search projects**, **New Project…**, **Open…**, **Clone Repository…**, and your [recent projects](doc:getting-started#the-welcome-screen) (this one left out). Click a project, or select it with ↑ and ↓ and press Enter, to open it in a window of its own. Right-click one for **Open**, **Show in Finder**, **Copy Path** and **Remove from Recent Projects**.
- **The Git branch**, after the project: click it for the Branches popup. See [Git](doc:git).
- **The profile picker**, after the branch: **Automatic** uses every [profile](doc:languages-and-profiles) that fits the project; choose one profile to use only that one. The choice is remembered with the project and applies at once.
- **The phone button**, left of the run widget while phones may connect: whether one is connected. See [Mobile devices](doc:mobile-devices#see-whether-a-phone-is-connected).
- **The run widget**, at the right: the selected run configuration, with Run, Debug and Stop. See [Run configurations](doc:run-configurations).
- **The gear**, at the far right: **Settings…**, **Theme ▸**, **Keymap ▸** and **View Mode ▸ Full Screen**.

Double-click an empty part of the title bar to zoom the window (or whatever macOS's settings say a double-click does).

### Tool window stripes

Click a stripe button to show its tool window, and click it again to hide it. Each tool window also has a shortcut: {{action:toolwindow.project}} shows the Project tree, for example. Press the shortcut once to show and focus the tool window, and again to hide it and go back to the editor. {{action:toolwindow.hideAll}} hides every tool window at once. Drag a stripe button to move its tool window somewhere else. See [Tool windows](doc:tool-windows).

### The editor area

Each open file is a tab. Opening a file that's already open selects its tab. A banner over the editors tells you about the project or the file you're in, with links to act on it: that the project is in [Safe Mode](doc:project-security), say, or that a file isn't part of the project's build. See [The editor](doc:editor) for tabs, splits and everything you can do in a file.

### The status bar

- **Breadcrumbs**, on the left: the path to the file and the code around the caret. Click one to see what's inside it. See [Navigation](doc:navigation).
- **Background work**: a progress bar while OxIDE indexes files or a language server starts up. Click it for the list of tasks.
- **Language services**: the `{}` button, with a dot that's green when the language servers are ready, amber while they're working and red when one failed. Click it to see each server's state and restart it.
- **Problems**: how many problems the current file has. See [Problems](doc:problems).
- **The file's position and format**: the caret's line and column, then its line separator, encoding and indent. Click any of them to change it. See [File format in the status bar](doc:editor#file-format-in-the-status-bar).
- **Read-only**, when the file is: click it to make the file writable again.

Right-click the status bar to choose its widgets: each one that shows is checked; choose one to hide it or show it again.

## Saving

You don't need to save. As in IntelliJ, OxIDE saves modified files for you:

- when you close a file's tab;
- when you switch to another app (the window loses focus);
- when you quit;
- when the focus moves to the [Terminal](doc:terminal), so commands you run there see your changes;
- before running or debugging anything;
- after the IDE is idle for a while, if you turn on **Save files if the IDE is idle**.

The switches for these are in **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Autosave**.

**Use safe write** (on by default, in the same place) saves a file by writing a temporary file beside it and putting that in the file's place, so a full disk or a crash part way never leaves a file half written. A symbolic link's target is written and the link left as it is, and the file keeps its permissions. Turn it off if a tool watching your folders is confused by the file being replaced. Quitting asks first (**Confirm before exiting the IDE**, in the same place).

To save everything now, choose **File ▸ Save All** ({{action:file.saveAll}}). Nothing asks to be saved and nothing is lost when you quit. Files outside the project that open read-only (library sources, for example) are never saved.

If you want to go back to an earlier version of a file, see [Local History](doc:local-history).

## Finding any command

You don't have to remember where a command lives:

- **Find Action** ({{action:ide.findAction}}, also **Help ▸ Find Action…**) finds any command by name. Type part of its title and press Enter to run it. The list shows each command's shortcut, so it's also a good way to learn them.
- **Search Everywhere**: press Shift twice to open {{action:ide.searchEverywhere}}. It searches classes, files, symbols and actions together, with a tab for each. See [Search Everywhere](doc:search-everywhere).

![Find Action with "reformat" typed: actions and settings that match, with their shortcuts](screenshot:find-action)

## Your settings on another computer

**File ▸ Manage IDE Settings ▸ Export Settings…** saves OxIDE's settings in a zip: choose **Settings** (every page's options, your shortcut changes and live templates), **Your themes** and **Your keymaps**. **Import Settings from ZIP…** reads one back: it lists what the zip has, and the parts you choose replace OxIDE's (themes and keymaps of the same names are replaced, others kept). They apply at once.

## Sharing a project's settings

A project's own settings (those that can differ per project, such as its indents, or what's formatted) are kept on this computer. **File ▸ Manage IDE Settings ▸ Share Project Settings through Version Control** writes them to `.oxide/settings.toml` in the project instead: commit it and everyone who opens the project gets them, and changes you make are written there. Choose it again to keep them on this computer only (the file is removed).

## Power Save Mode

**File ▸ Power Save Mode** pauses background work to save battery: on-the-fly inspections, code vision, the completion popup while you type ({{action:editor.completeCode}} still completes), language servers' error checks after edits, and background fetches. The status bar says **Power Save Mode** while it's on, and a notification offers **Turn Off**; choose the menu item again to turn it off. It's also **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Power Save Mode**.

## Reporting a problem

OxIDE keeps a log, `oxide.log` in the `logs` folder of its data folder: everything it and the programs inside it report, each line with the time. The last two runs' logs are kept as `oxide.1.log` and `oxide.2.log`. **Help ▸ Show Log in Finder** shows it.

When something inside OxIDE fails (an internal error), it's recorded with where it happened, and the status bar shows **⚠ 1 IDE error** at its right end. Click it for **IDE Internal Errors**. The errors are on the left, the latest first; one that happened several times is listed (and counted) once, with how many times. On the right are the selected one's message, its place, its thread, when it happened, and its whole backtrace, which you can scroll, select and copy from; OxIDE's own functions stand out in it. **Report…** opens a new issue for the error on OxIDE's GitHub repository, filled in with the error and your system; **Copy** copies it; **Clear All** clears them and the status bar's count. An error that ends OxIDE is shown when it starts again.

**Help ▸ Special Files and Folders…** lists where OxIDE keeps things: its settings file, its data folder, plugins, themes, scratches, logs and caches, and the project's shared settings (`.oxide`) and its own data. **Open** (or a double-click) shows one in Finder; **Copy Path** copies its path.

**Help ▸ Capture CPU Usage Data** records what OxIDE's threads do for ten seconds and saves the report in the `logs` folder, shown in Finder when it's done. Use it while OxIDE is slow, and attach the report to an issue. It's available on macOS only for now.

**Help ▸ Collect Logs and Diagnostic Data** saves what a bug report needs in a zip and shows it in Finder: OxIDE's version, your system, the project's profiles, the language servers and how each is doing, the settings you've changed (anything that might be secret, such as tokens, passwords, headers and environment variables, is left out), the notifications, the end of this run's and the last run's logs, the latest CPU reports and the internal errors. None of your code goes in. Look through it before you send it to anyone.

**Help ▸ Submit a Bug Report…** opens a new issue on OxIDE's GitHub repository in your browser, with headings for what happened, how to make it happen and what you expected, and OxIDE's version and your system filled in (not your project's folder). **Help ▸ Submit Feedback…** does the same for an idea or a suggestion. Attach the diagnostic zip to the issue if it helps.

## Where to go next

- [The editor](doc:editor): typing, selections, multiple carets, folding, tabs and splits.
- [Navigation](doc:navigation): going to declarations, usages, files and symbols.
- [Find and replace](doc:find-replace): in a file and across the project.
- [Tool windows](doc:tool-windows) and the [Project view](doc:project-view).
- [Run configurations](doc:run-configurations) and the [debugger](doc:debugger).
- [Git](doc:git): committing, branches, diffs and history.
- [Coding agents](doc:coding-agents): working with an agent inside the IDE.
- [Languages and profiles](doc:languages-and-profiles): what each language brings.
- [Settings](doc:settings), [Appearance](doc:appearance) and the [keymap](doc:keymap).
- [All actions and shortcuts](doc:reference-actions).
