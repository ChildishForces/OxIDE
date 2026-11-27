---
id: terminal
title: Terminal
group: Tool windows
order: 42
summary: The Terminal tool window: shell sessions in tabs, keys, copying and pasting, the mouse, links to files and web pages, and what the terminal supports.
---
The Terminal tool window runs your shell inside OxIDE, at the bottom of the window. Toggle it with {{action:toolwindow.terminal}}.

## Starting a terminal

Show the Terminal tool window: if it has no session, one starts. Each session is your login shell (the shell set in your `SHELL` environment variable), started in the project's folder.

To open a terminal in a particular folder, right-click the folder (or a file in it) in the [Project view](doc:project-view) and choose **Open In ▸ Terminal**.

## Sessions and tabs

Each session is a tab in the Terminal window's header, named "Local", "Local (2)" and so on. A session started from the ⌄ menu is named after its shell ("zsh") or the host it connects to.

| To | Do this |
|---|---|
| Open a new session | Click + after the tabs, or press {{keys:terminal.newSession}} ({{action:terminal.newSession}}) from anywhere in OxIDE |
| Open a session in another shell | Click ⌄ after the +, then choose a shell. The menu lists the interactive shells installed (bash, zsh, fish and others) |
| Connect to another machine | Click ⌄ and choose **New SSH Session…**, then type `user@host` and press Enter. The session runs `ssh` to that host |
| Choose the shell new sessions start | Click ⌄ and choose **Settings** (Settings ▸ Tools ▸ Terminal), then set **Shell path**. Left empty, it's your login shell (`$SHELL`) |
| Switch sessions | Click a tab |
| Close a session | Click the tab's ×, or press {{keys:editor.closeTab}} while the terminal has the focus |
| Reorder sessions | Drag a tab along the bar |

A tab shows a spinner while a command is running in it. When a shell exits (you type `exit`, for example), its tab closes; when the last one closes, the Terminal window hides, and showing it again starts a fresh session.

## Typing and keys

What you type goes to the shell, including text from an input method. Keys behave as they do in a standalone terminal:

- Enter, Tab, Shift-Tab, Backspace, Delete, Escape and the arrow keys are sent as a terminal sends them.
- ⌥← and ⌥→ move by word; ⌘← and ⌘→ go to the start and end of the line; ⌥⌫ and ⌘⌫ delete back by word and to the start of the line.
- Control-letter combinations (⌃C, ⌃D, ⌃R…), the function keys and other keys go straight to the program. ⌥ works as Meta.

Typing scrolls back down to the prompt if you'd scrolled up.

## Copying, pasting and scrolling

| To | Do this |
|---|---|
| Select text | Drag; double-click selects a word, triple-click a line |
| Copy the selection | {{keys:copy}} |
| Paste | {{keys:paste}} (bracketed paste, for programs that ask for it) |
| Select everything | {{keys:selectAll}} |
| Scroll | The mouse wheel or trackpad |
| Jump to the top or bottom of the scrollback | {{keys:moveToBeginningOfDocument}} / {{keys:moveToEndOfDocument}} |

The terminal keeps 10,000 lines of scrollback per session.

## Full-screen programs and the mouse

Full-screen programs such as `less`, `vim` and `htop` work as they do in any terminal. On their screen, the scroll wheel sends arrow keys. Programs that use the mouse (`vim` with `mouse=a`, `htop`) get its clicks, drags, movement and scrolling; hold Shift to select text instead.

## Links

Hold ⌘ and move the mouse over output: a link is underlined and the pointer becomes a hand. ⌘-click opens it. The terminal recognises:

- hyperlinks that programs print (OSC 8 links);
- web addresses (`http://`, `https://`) and `file://` links, opened in your browser or the system;
- paths to files that exist, relative to the folder the shell started in or absolute, with `:line` or `:line:column` after them as compilers print them. These open in OxIDE's editor at that place.

## What the terminal supports

- 16 colours, 256 colours and true colour (`TERM` is `xterm-256color` and `COLORTERM` is `truecolor`).
- Bold, italic, underlined and inverse text, and the block, beam and underline cursors (hollow while the terminal isn't focused).
- Box-drawing characters that join up, and prompt icons from Nerd Fonts when one is installed (MesloLGS NF or Symbols Nerd Font Mono, for example, as used by themes such as powerlevel10k).

The terminal uses the editor's font. The cursor blinks while the terminal is focused.
