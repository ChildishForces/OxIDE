---
id: terminal
title: Terminal
group: Tool windows
order: 42
summary: The Terminal tool window: shell sessions in tabs and splits, in editor tabs, kept across restarts with their own command history; search, clearing, command completion, dropped files, keys, copying and pasting, the mouse, links, and what the terminal supports.
---
The Terminal tool window runs your shell inside OxIDE, at the bottom of the window. Toggle it with {{action:toolwindow.terminal}}.

## Starting a terminal

Show the Terminal tool window: if it has no session, one starts (or the sessions you had open last time, see [Sessions kept across restarts](#sessions-kept-across-restarts)). Each session is your login shell (the shell set in your `SHELL` environment variable), started in the project's folder.

![The Terminal tool window below the editor, showing a project's Git history with its colors](screenshot:terminal)

To open a terminal in a particular folder, right-click the folder (or a file in it) in the [Project view](doc:project-view) and choose **Open In ▸ Terminal**.

## REPLs

Where a language's tooling has a REPL, **Tools ▸ Open REPL** ({{action:ide.openRepl}}) starts it in a Terminal tab of its own, and {{action:ide.sendToRepl}} sends the editor's selection (or the caret's line) to it and runs it. Which REPL, and what it needs, is on the language's page.

## Sessions and tabs

Each session is a tab in the Terminal window's header, named "Local", "Local (2)" and so on. A session started from the ⌄ menu is named after its shell ("zsh") or the host it connects to.

| To | Do this |
|---|---|
| Open a new session | Click + after the tabs, or press {{keys:terminal.newSessionHere}} in a session ({{action:terminal.newSession}} from anywhere else; there the key is Update Project's) |
| Open a session in another shell | Click ⌄ after the +, then choose a shell. The menu lists the interactive shells installed (bash, zsh, fish and others) |
| Connect to another machine | Click ⌄ and choose **New SSH Session…**, then type `user@host` and press Enter. The session runs `ssh` to that host |
| Choose the shell new sessions start | Click ⌄ and choose **Settings** (Settings ▸ Tools ▸ Terminal), then set **Shell path**. Left empty, it's your login shell (`$SHELL`) |
| Switch sessions | Click a tab, or press {{keys:editor.nextTab}} ({{action:editor.nextTab}}) and {{keys:editor.previousTab}} ({{action:editor.previousTab}}) while the terminal has the focus |
| See all the sessions in a list | Press {{keys:terminal.showTabs}} ({{action:terminal.showTabs}}) while the terminal has the focus, then choose one |
| Rename a session | Right-click its tab (or the terminal) and choose **Rename Session…**, type the name and press Enter. An empty name gives it back its own |
| Close a session | Click the tab's ×, or press {{keys:editor.closeTab}} while the terminal has the focus. A tab's menu also has **Close Other Tabs** and **Close All Tabs** |
| Reorder sessions | Drag a tab along the bar |

A tab shows a spinner while a command is running in it. When a shell exits (you type `exit`, for example), its tab closes; when the last one closes, the Terminal window hides, and showing it again starts a fresh session.

Right-click in a session for its menu: Copy, Paste and Select All, Find…, Clear Terminal, New Session, Rename Session…, Move to Editor, the splits, and Close Session.

## Splitting the terminal

Sessions can sit side by side in the Terminal window, each split with its own row of tabs.

| To | Do this |
|---|---|
| Start a session beside this one | Right-click its tab (or in it) and choose **Split Right** or **Split Down**. The new session starts in the same folder |
| Move a session beside the others | Right-click its tab and choose **Split and Move Right** or **Split and Move Down**, or drag the tab to an edge of a session: a tint shows where it will go |
| Move a session to another split | Drag its tab onto the other split's tabs, or into the other split |
| Go to the next or previous split | {{keys:editor.nextSplitter}} ({{action:editor.nextSplitter}}) and {{keys:editor.previousSplitter}} ({{action:editor.previousSplitter}}) |
| Join a split to the one beside it | Choose **Unsplit** in a session's menu. Its sessions join the other split's |

A split whose last session closes goes, and the others take its room.

## Sessions in the editor

A session can move to a tab in the editor area, where it has more room, and keeps running as it moves.

- To move it, press {{keys:terminal.moveToEditor}} ({{action:terminal.moveToEditor}}) in the session, choose **Move to Editor** in its menu, or drag its tab to the editor area.
- To bring it back, right-click its editor tab and choose **Move to Terminal Tool Window**, or use {{action:terminal.moveToToolWindow}} from Find Action.
- Closing its editor tab ends the session.

## Searching

Press {{keys:editor.find}} while the terminal has the focus: a find bar opens over the session. What you type is searched for in everything the session holds, its scrollback too, and the newest match is shown and selected; every match is highlighted. As new output scrolls the text up, the highlights move with it, and the search runs again a moment later.

| To | Do this |
|---|---|
| Go to the match above | Enter, {{keys:editor.findNext}}, or the bar's up arrow |
| Go to the match below | Shift-Enter, {{keys:editor.findPrevious}}, or the bar's down arrow |
| Match case, whole words, or a regular expression | Turn on **Cc**, **W** or **.\*** in the search field |
| Copy the match | {{keys:copy}}: the current match is the selection |
| Close the bar | Escape, or × |

The bar shows which match you're on and how many there are; the arrows are dimmed while there are none, and an invalid regular expression turns the field's border red. As new output arrives, the search runs again and stays on the match you were on. If text is selected when you open the bar, it's what's searched for.

## Moving between commands

In zsh, bash and fish, a thin line separates each command from the next, above its prompt; the line is red when the command before it failed (a non-zero exit status). Press {{keys:terminal.previousCommand}} ({{action:terminal.previousCommand}}) and {{keys:terminal.nextCommand}} ({{action:terminal.nextCommand}}) to scroll to the previous or next command's prompt. Turn the lines off with **Show separators between commands** in the [settings](#terminal-settings). The shell tells OxIDE where each prompt starts through the same small script that keeps each session's history, so other shells (and SSH sessions) have no separators.

## Running commands with the IDE

A command OxIDE can run itself (one a language's tool knows, as in **Run Anything**) is underlined as you type it at the prompt. Press {{keys:terminal.runWithIde}} ({{action:terminal.runWithIde}}) instead of Enter to run it as a temporary [run configuration](doc:run-configurations), with its output in the Run window and its errors and tests as the IDE shows them; the line is taken off the prompt. For any other line, the same keys run it in the shell, as Enter does. Turn this off with **Run Commands using IDE**.

## Clearing the terminal

Press {{keys:terminal.clear}} ({{action:terminal.clear}}) while the terminal has the focus, or choose **Clear Terminal** in its menu: the output and the scrollback are cleared, and the line you're typing on moves to the top. Elsewhere in OxIDE the same keys open the commit. Full-screen programs (`vim`, `less`) aren't cleared.

## Command completion

As you type a command at the shell's prompt, a popup offers ways to finish the word:

- the first word: the commands on your `PATH`, the shell's builtins, and commands OxIDE knows;
- after a command OxIDE knows: its subcommands (`git switch`) and, after `-`, its options with what they do;
- where a command takes a branch (`git switch`, `git merge`, `git rebase`…): the repository's branches;
- otherwise files and folders, from the folder the shell is in now (only folders after `cd`).

Use ↑ and ↓ to choose, Tab or Enter to insert, and Escape to close it; keep typing to narrow it. When the chosen suggestion is what you've typed already (`ls`, or `src` for the folder `src/`), it shows a ▶ and Enter runs the line instead of only inserting it, so the popup never keeps you from running a command; Tab only inserts. Press {{keys:terminal.complete}} ({{action:terminal.complete}}) to show it at any point, after a space too. Turn the popup off as you type with **Settings ▸ Tools ▸ Terminal ▸ Show the command completion popup as you type**; {{keys:terminal.complete}} still shows it. Languages add their own tools' commands; see [Languages](doc:languages-and-profiles).

Completion reads the line from the terminal, from where you started typing at the prompt, so it works in any shell without changes to its setup. It's offered in sessions of local shells (bash, zsh, fish and other Unix shells), not in SSH sessions, whose commands and files are another machine's, nor in sessions an agent runs a command in.

## Dropping files

Drop files on a session, from the Finder or the [Project view](doc:project-view), and their paths are typed there (with a backslash before spaces and other characters the shell treats specially), ready for a command. A control character in a name (a new line, say) is written so the shell reads it as part of the name (`$'\012'`) and never acts on it, as are such characters in suggestions; pasted text loses its control characters other than tabs and new lines. Drop a folder (or a file) on the tabs to open a new session in that folder.

## Sessions kept across restarts

When you close the project or quit, the Terminal remembers its sessions: their names, the shells they ran (from the ⌄ menu), and the folder each was in. The next time the Terminal shows, or the first time you open a session (a new tab, Open in Terminal, a folder dropped on the tabs), they start again there, ahead of the new one, and the one you were in (or the new one) is selected. SSH sessions and sessions an agent started aren't kept. The output isn't kept.

### Each session's command history

A bash, zsh or fish session keeps its own command history, as IntelliJ's terminal does: when it starts again after a restart, pressing ↑ brings back the commands you ran in that session, not those of your other sessions.

- **A new session** starts with your shell's usual history (your history file), so ↑ works from the first command.
- **Every command still goes to your shell's own history file** as well, as it would in any other terminal, so other terminals and new sessions see it.
- **Closing a session's tab** deletes its history. The history files are kept in OxIDE's data folder with the project's other state, never beside your own history files, and OxIDE never changes your shell's startup files: it starts the shell through a small script of its own that reads your startup files first, then points the history at the session's file.
- **Your settings win.** If your startup files turn history saving off (an empty `HISTFILE`, `SAVEHIST=0` in zsh, fish's private mode), the session keeps no history of its own either. In zsh, `SHARE_HISTORY` still shares new commands between running shells as you asked, so they appear in a restored session's history too.
- **Other shells** (`sh`, PowerShell, the Windows command prompt) keep their usual history only, as in IntelliJ. fish older than 4.0 can't load a session's history, so its sessions start with the usual one.

## Typing and keys

What you type goes to the shell, including text from an input method. Keys behave as they do in a standalone terminal:

- Enter, Tab, Shift-Tab, Backspace, Delete, Escape and the arrow keys are sent as a terminal sends them.
- ⌥← and ⌥→ move by word; ⌘← and ⌘→ go to the start and end of the line; ⌥⌫ and ⌘⌫ delete back by word and to the start of the line.
- Control-letter combinations (⌃C, ⌃D, ⌃R…), the function keys and other keys go straight to the program. ⌥ works as Meta.
- **Override IDE shortcuts** (on by default) sends keys without ⌘ to the program even when they're an IDE shortcut, as in a standalone terminal. Some keep working in the terminal: the Terminal's own, switching tabs and splits, and showing or hiding tool windows. Add other actions under **Actions that keep their shortcuts**, by id ({{action:ide.findAction}} shows them; `vcs.*` keeps every action starting `vcs.`). Off, every IDE shortcut is the IDE's.

Typing scrolls back down to the prompt if you'd scrolled up.

## Copying, pasting and scrolling

| To | Do this |
|---|---|
| Select text | Drag; double-click selects a word, triple-click a line |
| Copy the selection | {{keys:copy}} |
| Paste | {{keys:paste}} (bracketed paste, for programs that ask for it) |
| Select everything | {{keys:selectAll}} |
| Scroll | The mouse wheel or trackpad (smoothly, pixel by pixel, as in the editor), or drag the scrollbar |
| Jump to the top or bottom of the scrollback | {{keys:moveToBeginningOfDocument}} / {{keys:moveToEndOfDocument}} |

The terminal keeps 10,000 lines of scrollback per session.

While the Terminal is at the bottom of the window, its text stays where it is as you drag the panel's top edge: a taller panel uncovers more of the scrollback above.

## Full-screen programs and the mouse

Full-screen programs such as `less`, `vim` and `htop` work as they do in any terminal. On their screen, the scroll wheel sends arrow keys. Programs that use the mouse (`vim` with `mouse=a`, `htop`) get its clicks, drags, movement and scrolling; hold Shift to select text instead.

## Links

Hold ⌘ and move the mouse over output: a link is underlined and the pointer becomes a hand. ⌘-click opens it. The terminal recognizes:

- hyperlinks that programs print (OSC 8 links);
- web addresses (`http://`, `https://`) and `file://` links, opened in your browser or the system;
- paths to files that exist, relative to the folder the shell started in or absolute, with `:line` or `:line:column` after them as compilers print them. These open in OxIDE's editor at that place;
- paths to folders that exist: a folder in the project is selected in the [Project view](doc:project-view); one outside it opens in Finder.

Holding ⌘ over a link also shows where it goes in a tooltip: the web address, or what ⌘-click does with the file or folder.

## Terminal settings

**Settings ▸ Tools ▸ Terminal** (or **Settings** in the ⌄ menu after the tabs) has three groups. Changes apply to open sessions at once, except where a setting is about starting one.

| Setting | What it does |
|---|---|
| **Start directory** | Where new sessions start: a folder, relative to the project or absolute. Empty: the project's folder. Can be set for this project only. |
| **Environment variables** | Added to new sessions, as `NAME=value`, separated by semicolons. Can be set for this project only. |
| **Font**, **Fallback font**, **Size**, **Line height**, **Column width** | The terminal's font: yours first, then the fallback font, then JetBrains Mono, Nerd Fonts and Menlo for anything they lack. Line height spaces the lines out; column width spaces the characters out (1.2 is a fifth wider). |
| **Shell path** | The shell new sessions start, as a login shell. Empty: your own (`$SHELL`). |
| **Default tab name** | What new sessions' tabs are called ("Local", then "Local (2)" and so on). |
| **Use the program's title as the tab's name** | Programs can set a title (a running command, the folder). Show it in place of the tab's name never, while a command is running, or always. |
| **Enforce minimum contrast ratio** | Text too close in color to its background is lightened or darkened to this ratio (4.5 is the usual standard for text). Box drawing, blocks and Powerline's separators keep their colors, so a prompt's segments still meet. |
| **Audible bell** | A program's bell plays your Mac's alert sound. |
| **Show separators between commands** | A line above each prompt after a command, red after a failed one (zsh, bash and fish). |
| **Run Commands using IDE** | Commands OxIDE can run are underlined, and {{keys:terminal.runWithIde}} runs them as run configurations. |
| **Override IDE shortcuts** | Keys without ⌘ go to the program, but for the Terminal's own and those listed in **Actions that keep their shortcuts**. |
| **Show the command completion popup as you type** | Completion's popup at the prompt as you type a word. Off: only {{keys:terminal.complete}} shows it. |
| **Close session when it ends** | Off: when the shell exits, its tab stays open and says so ("Process completed with exit code 1"); close it with its × or {{keys:editor.closeTab}}. |
| **Mouse reporting** | Full-screen programs can use the mouse. Hold Shift to select text anyway. |
| **Move focus to the editor with Escape** | Escape goes back to the editor instead of reaching the program. |
| **Copy to clipboard on selection** | Selecting text with the mouse copies it. |
| **Paste on middle mouse button click** | A middle click pastes. |
| **Highlight hyperlinks** | Off: web addresses and file paths aren't links (no underline under ⌘, no ⌘-click). |
| **Use Option as Meta key** | ⌥ with a key sends Esc and the key, which shells use for word motions (⌥B, ⌥F). Off (the default), ⌥ types what it types on your keyboard, such as # on a UK layout. |
| **Cursor shape** | Block, underline or a vertical bar, unless the program asks for one. |

## What the terminal supports

- 16 colors, 256 colors and true color (`TERM` is `xterm-256color` and `COLORTERM` is `truecolor`).
- Bold, italic, underlined and inverse text, and the block, beam and underline cursors (hollow while the terminal isn't focused).
- Box-drawing characters that join up, and prompt icons from Nerd Fonts when one is installed (MesloLGS NF or Symbols Nerd Font Mono, for example, as used by themes such as powerlevel10k).

The terminal uses the editor's font. The cursor blinks while the terminal is focused.
