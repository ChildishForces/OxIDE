---
id: project-view
title: The Project view
group: Tool windows
order: 41
summary: The Project tool window's file tree: opening files (with a single click if you like), following the editor, file icons, Git colors and problem files, folder kinds such as sources, tests and excluded, ignored files, creating, renaming, moving, copying and deleting files, scratch files, views of a scope, and its context menu.
---
The Project tool window shows your project's files and folders as a tree. It opens on the left when you open a project; toggle it with {{action:toolwindow.project}}.

## Opening files from the tree

![The Project view: the project's folders and files, expanded, with changed files colored](screenshot:project-view)

- Press Enter or double-click a file to open it in the editor. If it's already open, its tab is selected.
- Press Space to preview the selected file in the editor's preview tab without leaving the tree. With **Settings ▸ Editor ▸ General ▸ Enable preview tab** on, clicking a file once previews it too (see [Editor tabs](doc:editor#editor-tabs)).
- With **Open Files with Single Click** on (see [Options](#options)), clicking a file once opens it, and the focus stays in the tree.
- Press Enter or double-click a folder to open or close it; the Right and Left arrows do the same. With **Open Directories with Single Click** on, one click does it.
- Start typing to search the tree (speed search): the matching rows are highlighted and the Up and Down arrows jump between matches. Escape closes the search.
- {{action:tree.expandAll}} and {{action:tree.collapseAll}} open and close every folder (Expand All leaves excluded folders closed).

Hidden folders such as `.git`, `.hg`, `.svn` and `.idea` aren't shown, nor are [ignored files and folders](#ignored-files-and-folders). The tree updates by itself when files change on disk, whether you change them in OxIDE, in the terminal or in another app.

## The header's buttons

Hover over the Project window to show its header's buttons:

| Button | What it does |
|---|---|
| New… (+) | Opens the New menu: a file, a folder or a language's kind of file, in the selected folder (or beside the selected file) |
| Select Opened File | Selects the file you're editing in the tree, opening its folders |
| Expand All | Opens every folder |
| Collapse All | Closes every folder |
| Options (⋮) | Appearance ▸, Sort By ▸ and Behavior ▸ (see [Options](#options)), Move To ▸ another place, or Hide |
| Hide (—) | Hides the Project window |

When the window is narrow, Select Opened File, Expand All and Collapse All drop out of the header first, then New….

## Options

The header's **Options** (⋮) ▸ **Behavior** has the Project view's behavior toggles, as IntelliJ's; each is ticked when on and is kept as a setting (**Settings ▸ Appearance & Behavior ▸ Appearance ▸ Project View**):

| Option | What it does |
|---|---|
| Always Select Opened File | The tree selects the file of the editor you switch to, opening its folders (IntelliJ's autoscroll from source) |
| Open Files with Single Click | Clicking a file once opens it (in the preview tab, if that's on), the focus staying in the tree |
| Open Directories with Single Click | Clicking a folder once opens or closes it |
| Enable Preview Tab | A file clicked once shows in the preview tab (**Settings ▸ Editor ▸ General ▸ Enable preview tab**) |

**Options ▸ Appearance** changes what the tree shows:

| Option | What it does |
|---|---|
| Show Members | A source file opens, by its arrow, to show its types, functions and the rest, as the [Structure](doc:navigation#the-structure-tool-window) window does. Open one (double-click or Enter) to go to it. Files over 512 KB don't show theirs |
| Show Excluded Files | Excluded folders (build output such as `target`) show, in orange; off, they're left out of the tree (on by default) |
| Folders Always on Top | Folders come before files; off, they're sorted among them (on by default) |
| File Details | Each file shows its size and when it last changed, after its name |
| File Nesting | Files made from another file, or belonging to it, show under it: `a.js` and `a.js.map` under `a.ts`, a project's lock file under its manifest (on by default) |

**Options ▸ Sort By** orders each folder's files by **Name**, by **Type** (their extension) or by **Modification Time** (the most recently changed first).

File nesting follows the rules in **Settings ▸ Appearance & Behavior ▸ Appearance ▸ File nesting rules**, one a row: the holder's suffix, a colon, then the suffixes of the files under it, separated by semicolons (`.ts: .js; .js.map`). A whole name works as a suffix too. The project's tools add rules of their own for their files, such as a lock file under its manifest; see the language's page. A file is nested one level only, as in IntelliJ: when `a.js` is under `a.ts`, `a.js.map` goes under `a.ts` as well.

## Views of the project

The window's title is a menu (**Project ▾**): choose what the tree shows from it.

- **Project**: all the project's files.
- **A scope**: only the files in it, and the folders that hold them: **Project Files**, **Project Production Files**, **Project Test Files**, **Open Files**, **Changed Files**, then your own scopes (see [Scopes and file colors](doc:scopes)). The view follows as files open, change or appear.
- A language's profile can add other views of your project (such as a build tool's own), listed after Project.

## File icons and colors

Each file has its type's icon: languages and profiles supply icons for their own files (source files, a build tool's project files), and other files get a generic icon for their kind. Some files are known by their name whatever their extension: a license (`LICENSE`, `LICENSE-MIT`, `COPYING`), a readme without a markup extension, and lock files have icons of their own.

In a Git repository, file names are colored by their status, as in IntelliJ: modified files blue, new files green, untracked files red, and files with merge conflicts in their own red. Turn this off with **Settings ▸ Version Control ▸ Git ▸ Color file names by their status**.

**Problem files:** a file with errors gets a red wave under its name, as in IntelliJ, and so do the folders that hold it, up to the project's: you can see where the errors are without opening anything. The errors are those the language servers report for the whole project (their checks) and for the files you have open. Turn this off with **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Highlight problematic files**.

**File colors:** files in a scope you've given a color have that color as their row's background (see [File colors](doc:scopes#file-colors)).

**Bookmarks:** a file or folder you've bookmarked has a bookmark after its name (see [the context menu](#the-context-menu)).

## Folder kinds: sources, tests and excluded

Folders can have a kind, shown by their icon as in IntelliJ:

| Kind | Meaning |
|---|---|
| Sources Root | Your program's source code (blue) |
| Test Sources Root | Test code (green) |
| Resources Root | Resource files the program uses |
| Test Resources Root | Resource files the tests use |
| Generated Sources Root | Source code generated by a tool |
| Excluded | Left out of the project (orange) |

The active language profiles mark folders for you, from your project's layout: the usual sources and tests folders, and the build tool's output folders as excluded.

**Excluded** folders are still shown in the tree, but their contents are only read when you open them. They're left out everywhere else: [Search Everywhere](doc:search-everywhere), Go to File, [Find in Files](doc:find-replace), breadcrumbs and watching for changes. Exclude a folder full of build output or downloaded dependencies to keep searches fast and relevant.

### Marking a folder

Right-click a folder and choose **Mark Directory as ▸**, then a kind. To undo, choose **Unmark as …** (or **Cancel Exclusion** for an excluded folder) from the same menu. Marking a folder back to what its profile says drops your mark. Your marks are saved per project and applied when you open it again.

## Ignored files and folders

Files and folders whose names match **Settings ▸ Editor ▸ File Types ▸ Ignored files and folders** are left out everywhere: the Project view, [Search Everywhere](doc:search-everywhere), Go to File, [Find in Files](doc:find-replace) and watching for changes. Unlike excluded folders, they don't show in the tree at all.

The setting is a list of names separated by semicolons, where `*` matches any run of characters and `?` any one. It starts as IntelliJ's: `*.pyc;*.pyo;*.rbc;*.yarb;*~;.DS_Store;.git;.hg;.svn;CVS;__pycache__;_svn;vssver.scc;vssver2.scc;`. Change it and the tree is read again.

## Creating files and folders

- Click **New…** (+) in the header, or right-click a folder or file and choose **New ▸ File** or **New ▸ Directory**.
- Type the name in the prompt and press Enter.

The header's **New…** (+) opens a menu: **File** and **Directory**, then the kinds of file your languages offer (such as a Stylesheet or a Shell Script), each with its icon. Type to narrow the menu ("scri" finds Shell Script). A kind adds its extension to the name if you leave it off.

Some kinds ask for a name and a choice, shown under the name: a language's file attached to its module or not, say, or a module as a file or as a folder. Press ↑ and ↓ (or click) to choose, then Enter. Your languages' pages say what theirs make.

A new file can include folders on the way: typing `src/handlers/new_file.txt` creates `handlers` if it doesn't exist. The new file opens in the editor. A name that's already taken is refused.

## Renaming, moving and copying

- **Rename:** select a file or folder and press {{keys:refactoring.rename}}, or choose **Rename…** from its menu. The prompt has the name selected without its extension.
- **Move:** select files or folders and press {{keys:refactoring.move}}, or choose **Move…** from the menu: the **Move** dialog asks for the folder (see [Moving files and folders](doc:code-actions#moving-files-and-folders)).
- **Move by dragging:** drag files or folders onto a folder in the tree (dropping on a file puts them in that file's folder). What you're dragging shows beside the pointer.
- **Drag to and from other apps:** see [Dragging files between apps](#dragging-files-between-apps).
- **Cut and paste:** select, press {{keys:cut}}, select the destination folder and press {{keys:paste}}.

Where a language moves its files as modules, dragging and cutting and pasting them into another folder open the **Move** dialog with that folder filled in, and the code that names them follows.
- **Copy and paste:** select, press {{keys:copy}}, select the destination and press {{keys:paste}}. Folders are copied whole. Where a name is taken, OxIDE asks for a new one and suggests a free one (such as `main_copy.txt`).
- **Paste from another app:** copy files or folders in the Finder (or your system's file manager), select the destination in the tree and press {{keys:paste}}. They're copied in just as [dropped files](#dragging-files-between-apps) are.

When you rename or move files:

- open tabs follow their files and keep their text, caret and undo history;
- if the language server supports it, it updates references to the moved files first (such as import paths), then the files move;
- bookmarks, breakpoints, folds and Local History follow the files.

You can't move a folder into itself or over an existing file. A cut or copied file's path also goes on the system clipboard.

## Dragging files between apps

**Into the project:** drag files or folders from another app, such as the Finder, onto the tree. The folder they'd go into is outlined: the one under the pointer, a file's own folder, or the project's when you're below the last row. Hold them near the top or bottom to scroll, or over a closed folder to open it. They're copied, so the originals stay where they are.

- A folder that's already there is merged with the one you drop.
- For a file that's already there, OxIDE asks whether to overwrite it or skip it. An overwritten file goes to the Trash.

**Out of the project:** drag files or folders from the tree to another app: a Finder window, an email, a browser's upload box. The other app gets a copy, with your latest edits saved first; the files stay in the project.

On Windows and Linux, dragging out of the window and dropping onto a folder in the tree aren't supported yet. Dropped files open instead.

## Deleting files

Select files or folders and press ⌫ (Delete), or choose **Delete…** from the menu. OxIDE asks first, closes their tabs and moves them to the Trash, so you can get them back. (On Windows and Linux, deleting isn't supported yet and nothing is removed.) The project folder itself can't be deleted.

## Selecting several files

- ⌘-click adds a row to the selection or removes it.
- Shift-click, or Shift with the Up and Down arrows, selects a range.

Cut, Copy, Paste, Move, Delete and dragging then act on every selected item. Rename works on one item at a time.

## The context menu

Right-click a file or folder to select it and open its menu:

| Item | What it does |
|---|---|
| New ▸ File / Directory, and your languages' kinds | Creates a file or folder there, or one of the kinds the header's New offers |
| Cut, Copy, Paste | Moves or copies files (see above) |
| Copy Path/Reference… ▸ | Copies the **Absolute Path** ({{keys:ide.copyPaths}} for the file you're editing), the **File Name**, the **Path From Project Root**, the **Path From Source Root** (from the source or test source folder it's in) or the **Path From Repository Root**; with a GitHub remote, the **GitHub Repository URL** (the file at the newest commit that's on GitHub, as Open on GitHub has it). Rows that don't apply are grayed out |
| Find Usages | Finds what refers to the file or folder, in the Find window: the places the language servers would change if it were renamed (a module's declaration and paths, an import) and the languages' own references to files. See [Finding usages](#finding-usages-of-a-file) |
| Find in Files…, Replace in Files… | [Find in Files](doc:find-replace) or Replace in Files in that folder (folders only) |
| Inspect Code… | [Inspect Code](doc:inspections#inspect-code)'s dialog, its scope the file, the folder or everything selected (the folders' files leaving out excluded and ignored ones, and tests unless **Include test sources** is on) |
| Refactor ▸ Rename…, Move…, Copy… | Renames it, moves it, or copies it beside itself under a name you give |
| Bookmarks ▸ Add Bookmark, Remove Bookmark | Bookmarks the file or folder itself, shown with a bookmark in the tree and listed by **Show All Bookmarks** ({{keys:ide.showBookmarks}}), where choosing it opens the file or selects the folder |
| Reformat Code, Optimize Imports | On a file, at once, as in the editor. On a folder (or several items), a dialog first: **Include subdirectories**, **Optimize imports** too, and **File mask(s)** such as `*.rs, !*_test.rs`. Each file whose language has a server is reformatted and saved, a batch at a time |
| Rename… | Renames the file or folder |
| Move… | Moves them to another folder, asking which |
| Delete… | Moves it to the Trash, after asking |
| Override File Type | Treats the file as another type (Plain text or a language's), for highlighting, its language server and the rest; **Revert File Type Override** puts it back. Remembered with the project |
| Run '…', Debug '…' | Runs or debugs the file's program, for a file with one (a ▶ that isn't a test, such as a program's entry point), as its ▶ would: a temporary configuration, selected in the title bar. See [Run configurations](doc:run-configurations) |
| Run '…', Debug '…' (tests) | Runs or debugs the tests in the file, for a file with tests, or in the folder, where the project's tooling knows how (for example a Rust package's `tests` folder or the project's own folder), or in all the selected files with tests when several are selected. {{action:run.runContext}} with them selected does the same. See [Tests](doc:tests) |
| Open In ▸ Finder | Shows it in the Finder (the file manager on other systems) |
| Open In ▸ Terminal | Opens a new [terminal](doc:terminal) session in that folder |
| Open In ▸ File Path ▸ | Lists it and each folder above it; choosing one shows it in the Finder |
| Local History ▸ Show History | The file's [Local History](doc:local-history); a folder's, the project's or the selected files' changes, where deleted files can be got back. See [Local History](doc:local-history#a-folders-the-projects-or-several-files-history) |
| Local History ▸ Put Label… | Marks the project as it is now in its [Local History](doc:local-history#labels) |
| Reload from Disk | Reads the open files there again from the disk, asking first if you've unsaved changes; a folder's tree is read again too |
| Compare With… | Compares the file with another you choose, in a diff (**Compare Files** when two files are selected) |
| Compare File with Editor | Compares the file with the one you're editing |
| Mark Directory as ▸ | Sets a folder's kind (folders only) |
| Your external tools | Runs an [external tool](doc:external-tools) on that file or folder, under its group |
| A profile's rows | What the active profiles do with that file, such as attaching a build tool's project file as a project of its own. Your profiles' pages say what theirs are |

The project's own folder has no Cut, Copy, Rename, Move, Delete or Mark Directory as.

### Finding usages of a file

**Find Usages** on a file or folder lists what names it, as IntelliJ's: where a language's code refers to a file as a module or an import, the places its language server would change if the file were renamed, and paths to it in the language's own file references. The results open in the Find window. Files whose languages have no server only find their language's file references.

## Scratch files

A scratch file is a file of any language kept outside your projects, for notes, trying out code or requests: {{action:ide.newScratchFile}} (**File ▸ New Scratch File**, or **New ▸ Scratch File** in the tree's menu) asks for its language, the ones you used lately first, and opens a new `scratch.<ext>` (then `scratch_1.<ext>`, `scratch_2.<ext>`…). It's highlighted as its language's files are, and its language's server serves it where one is running for the project.

**File ▸ Open Source Code from URL…** asks for a web address, downloads the page and opens its source as a scratch file named after the address, its language from what the server says it is (HTML, CSS, JavaScript, JSON, XML…) or the address's extension. Nothing on the page runs.

Scratches are kept in OxIDE's data folder (`~/Library/Application Support/OxIDE/scratches` on macOS), shared by every project, and the Project view shows them after the project under **Scratches and Consoles ▸ Scratches**. Open, rename, move, copy and delete them as any file; New ▸ Directory there groups them. The Scratches folder itself can't be renamed or deleted.

## External Libraries

A language whose project uses libraries from outside its folders lists them after the project under **External Libraries**, a folder each with its name and version: open, search and read their files as any other, and they load only when you expand them. The language's settings page says which it lists and lets you add folders of your own.

## Finding the file you're editing

Click **Select Opened File** in the header to reveal the active editor's file in the tree, or turn on **Options ▸ Behavior ▸ Always Select Opened File** to have the tree follow the editor. See also [breadcrumbs](doc:navigation#breadcrumbs), which show the file's path in the status bar.
