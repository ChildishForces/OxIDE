---
id: external-tools
title: External tools
group: Run and debug
order: 64
summary: Programs you set up once and run from the Tools menu, the editor's and the Project view's menus, Find Action or keys of their own, with macros for the current file, caret and selection, output in the Run window with links, and files reloaded afterwards.
---
An external tool is a program you set up once, such as a formatter, a linter or a script, and then run from inside OxIDE on whatever you're working on. Its arguments can name the current file, the caret's line, the selected text and more, through macros such as `$FilePath$`.

External tools belong to OxIDE, not to a project: the same tools are there in every project you open.

## Adding a tool

1. Open **Settings ▸ Tools ▸ External Tools** ({{action:ide.settings}}).
2. Click **Add**. The **Create Tool** dialog opens.
3. Fill it in:
   - **Name**: what the tool is called in menus, in Find Action and in the Keymap.
   - **Group**: the submenu it goes in. New tools go in **External Tools**; type another name to make a group of your own, or leave it empty to put the tool straight in the Tools menu.
   - **Description**: shown beside its name in the list.
   - **Program**: the program to run. An absolute path, or a program's name to find it on your `PATH`. **…** lets you choose a file.
   - **Arguments**: what's passed to the program, as you'd type it on a command line. Spaces separate the arguments; put an argument that has spaces in it (a path, say) in double quotes, as in `"$FilePath$"`, and write a quote itself as `\"`.
   - **Working directory**: the folder the program runs in. It's the project's folder (`$ProjectFileDir$`) unless you change it; **…** lets you choose a folder.
4. Click **OK**, then **Apply** or **OK** in Settings.

The **+** beside **Program**, **Arguments** and **Working directory** opens **Macros**: every macro with what it stands for. Select one to see, under the list, what it would be if the tool ran now (from the editor you were in). **Insert** puts it at the field's caret.

### Advanced options

- **Synchronize files after execution** (on by default): when the tool ends, files it changed are read again. Open files without unsaved changes reload; one with unsaved changes asks which to keep, as any change from outside OxIDE does. Turn it off for a tool that doesn't change your files.
- **Open console for tool output** (on by default): the tool's output shows in the [Run](doc:run-configurations) window, in a tab named after it (a tab of its own even when a run configuration has the same name). Off, the tool runs without a window, and OxIDE says so only if it fails.
- **Make console active on message in stdout** and **in stderr**: the Run window comes up when the tool prints, to its standard output or its standard error. Otherwise it comes up when the tool starts.
- **Output filters**: regular expressions that make places in the tool's output into links. In a filter, `$FILE_PATH$` stands for an absolute path, `$LINE$` for a line number and `$COLUMN$` for a column, as in `$FILE_PATH$:$LINE$:$COLUMN$.*`. Click a link to open the file there. Paths printed as `file:line` are links anyway, as in any run.

## Running a tool

A tool runs on what you're working on: the file in the editor (its caret and selection), or the file or folder you right-clicked in the Project view.

- **Tools** menu: the tool, under its group's submenu.
- The editor's right-click menu, and the Project view's, under the tool's group.
- {{action:ide.findAction}}: type the tool's name.
- Keys of its own: each tool is an action, so you can give it keys in **Settings ▸ Keymap** (search for its name). See [Keymap](doc:keymap).

Before a tool runs, OxIDE saves your files, so the tool sees what you see. A tool with `$Prompt$`, `$Password$` or `$FilePrompt$` in it asks for them first (a password is typed as `*`s); cancel to not run it. A password is never shown or kept: the command line at the top of the Run tab, and what agents read of the run, show `******` in its place.

Running the tool again from its Run tab's **Rerun** button runs the same command again, with its macros as they were, except that a password is asked for again.

## The list of tools

In **Settings ▸ Tools ▸ External Tools**, tools are listed by group:

- **Clear a tool's checkbox** to keep the tool but take it out of menus, Find Action and the Keymap. A group's checkbox does it for all its tools.
- **Edit** (or double-click) changes a tool; **Copy** makes a copy to change; **Remove** removes a tool, or a whole group; **Move Up** and **Move Down** order the tools in a group.

Nothing changes until you click **Apply** or **OK**; **Cancel** drops your changes.

## Macros

| Macro | Stands for |
|---|---|
| `$FilePath$` | The current file's absolute path |
| `$FileDir$` | The folder the current file is in |
| `$FileName$` | The current file's name, extensions included |
| `$FileNameWithoutExtension$` | Its name without the last extension |
| `$FileNameWithoutAllExtensions$` | Its name without any extensions |
| `$FileExt$` | Its extension |
| `$FileDirName$` | The name of the folder it's in |
| `$FileParentDir$` | The name of that folder's parent |
| `$FileRelativePath$`, `$FilePathRelativeToProjectRoot$` | Its path from the project's folder |
| `$FileRelativeDir$`, `$FileDirRelativeToProjectRoot$` | Its folder's path from the project's folder |
| `$FileDirPathFromParent(dir)$` | Its folder's path from the nearest folder above it named `dir` |
| `$FileEncoding$` | Its encoding, such as `UTF-8` |
| `$LineNumber$`, `$ColumnNumber$` | The caret's line and column, from 1 (a tab counts to the next tab stop, as the status bar's column) |
| `$SelectedText$` | The text selected in the editor |
| `$SelectionStartLine$`, `$SelectionStartColumn$`, `$SelectionEndLine$`, `$SelectionEndColumn$` | Where the selection starts and ends |
| `$ProjectFileDir$`, `$PROJECT_DIR$`, `$ContentRoot$` | The project's folder |
| `$ProjectName$` | The project folder's name |
| `$ClipboardContent$` | What's on the clipboard |
| `$Prompt$` | Text you type when the tool runs |
| `$Password$` | A password you type when the tool runs |
| `$FilePrompt$` | A file you choose when the tool runs |
| `$USER_HOME$` | Your home folder |
| `$TempDir$` | The folder for temporary files |
| `$OSName$` | The operating system's name, in lower case |
| `$UnixSeparators(path)$` | The path given, with `/` between its parts |

A macro with nothing to stand for (the file's macros when no file is open) is empty. Text between `$` signs that isn't a macro, such as `$HOME`, is passed on as written.

## In a project you haven't trusted

A project you haven't trusted opens in Safe Mode (see [Project security](doc:project-security)). An external tool runs in the project's folder, on its files, so in Safe Mode it doesn't run straight away: OxIDE asks whether to trust the project first, and runs the tool once you do (asking its `$Prompt$` or `$Password$` then).

## Where tools are kept

Each group is a file in OxIDE's data folder, `tools/<group>.xml`, in the same format as IntelliJ IDEA's and RustRover's. To bring tools over from one of them, copy its group files from its `tools` folder into OxIDE's.
