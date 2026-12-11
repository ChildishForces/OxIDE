---
id: navigation
title: Navigating code
group: Navigation
order: 31
summary: Going to declarations, implementations and usages, usages highlighted at the caret, moving between methods, brackets and changes, Recent Locations, the Find tool window, the next problem, Back and Forward, File Structure and the Structure tool window, Call Hierarchy, breadcrumbs, bookmarks and the Bookmarks tool window, and moving between tabs.
---
OxIDE's code navigation follows IntelliJ's: the same commands, keys and popups. Most of it is in the **Navigate** menu. Going to declarations and usages asks the file's language server, so it works in any language whose server is running; File Structure, the Structure tool window and breadcrumbs come from the file's syntax and work as soon as the file opens.

For finding things by name, see [Search Everywhere](doc:search-everywhere).

## Go to declaration

Put the caret on a name and press {{action:editor.gotoDeclaration}}, or hold ⌘ and click the name.

- With **one** target, OxIDE jumps straight to it.
- With **several**, a list opens under the caret, one row per target with its line of code and its `file:line`. Use the arrow keys and Enter, or click one.
- With **none**, the status bar says "Cannot find declaration to go to".

When the caret is already on a declaration (the name being defined), the same command shows its **usages** instead, as IntelliJ's "Declaration or Usages" does.

### ⌘-click and links

Hold ⌘ and move the mouse over code: a name the language server can resolve is underlined like a link, and a small popup under it shows its declaration (its signature, as IntelliJ's ⌘-hover info does); clicking it goes to the declaration. Words in comments and strings are never underlined.

### Implementations and type declarations

| Command | What it does |
|---|---|
| {{action:editor.gotoImplementation}} | Goes to the implementations of the interface, trait, abstract method or type at the caret |
| {{action:editor.gotoTypeDeclaration}} | Goes to the declaration of the type of the variable or expression at the caret |

Both behave as Go to Declaration does: one target jumps, several open a list.

### Super method

{{action:editor.gotoSuperMethod}} goes from a member of an implementation (a method, type or constant) to the interface member it implements or overrides. The caret can be anywhere inside the member. If the member at the caret doesn't implement anything, the status bar says "No super method found".

### Implementation markers in the gutter

Where the file's language supports it, icons beside the line numbers show what implements what, as in IntelliJ:

| Icon | Where | Meaning |
|---|---|---|
| I↑ (green, arrow up) | A member of an implementation or subclass | Implements an interface's member, or an abstract one |
| O↑ (blue, arrow up) | A member of an implementation or subclass | Overrides a member that has a body |
| I↓ (green, arrow down) | An interface, a member it declares, an abstract member, or a type (a struct, an enum, a class) | Has implementations or subclasses |
| O↓ (blue, arrow down) | A member with a body (an interface's default, a class's method) | Is overridden somewhere |

Rest the mouse on an icon to see what it means, for example "Implements method in 'Display'". Click it to go to the other end: the interface's member for an up arrow, or the implementations for a down arrow. With several implementations, a list opens beside the icon.

The language server finds the implementations once it has loaded the project and you've paused typing. So down arrows appear a moment after a file opens, and update after you save. An interface that nothing implements has no icon. A type's implementations are what {{action:editor.gotoImplementation}} lists for it, derived ones included.

Where the language marks overrides itself (an `override` keyword, or every member of an implementation block), the up arrow shows straight away. Where it doesn't, a method gets an up arrow only once OxIDE finds the member it overrides, by following its class's supertypes. Only what's on screen (and a little either side) is looked up, a few questions at a time, so markers fill in as you scroll.

A line can show several icons side by side: a run icon (▶) first, then an up arrow, then a down arrow. A method that overrides another and is itself overridden shows both arrows, and each goes to its own end. When a line needs more than one icon, the gutter widens to make room.

These commands are also in the editor's right-click menu under **Go To**.

### Library files

A declaration outside your project (in a library's sources, for example) opens **read-only**: the status bar says so, and nothing can change or save it. The project's language server serves it, so you can keep navigating from there.

## Usages highlighted at the caret

With the caret on a symbol, its other uses in the file are highlighted as you move: reads in one color, writes (assignments) in another. They stay while the caret moves within one of them, and go when it moves off or you type. The file's language server finds them, so this works where one is running. Turn it off with **Settings ▸ Editor ▸ General ▸ Highlight usages of element at caret**.

### A variable's lifetime

When the symbol at the caret is a local variable (or a parameter) in a language that says where its variables live, a bar in the gutter, left of the change markers, shows its **estimated lifetime**: solid from the line it's declared on to the line of its last use, then faint to the end of the block (or function, loop or arm) it's declared in, where it goes out of scope and is dropped. Hover over the bar for the lines. It's an estimate, from its highlighted uses and the code's structure: moves, borrows and copies aren't analyzed, so a value moved away earlier, or one that's never dropped (a number), shows the same way. Turn it off with **Settings ▸ Editor ▸ General ▸ Show the estimated lifetime of the variable at the caret**.

## Show Usages

{{action:editor.showUsages}} (**Edit ▸ Show Usages**) lists the places where the symbol at the caret is used, in a popup under the caret: usages in the current file first, then the others by path and line. Choose one to go there. If there's only one usage, OxIDE goes straight to it.

## Find Usages and the Find tool window

{{action:editor.findUsages}} (**Edit ▸ Find Usages**, or **Find Usages** in the editor's right-click menu) finds every usage of the symbol at the caret and shows them in the **Find** tool window at the bottom ({{action:toolwindow.find}}).

![The Find tool window: usages of AppState grouped by folder and file, with a preview](screenshot:find-usages)

The results are a tree:

- **Targets**: what was searched for, such as "Usages of 'router' in Project".
- **Usages in Project**, with the count, grouped by module, then folder, then (where a folder has usages in several files) file.
- Each usage shows its line number and its line of code, colored, with the usage itself in bold.

All groups start open with the first usage selected. Press Enter or double-click a usage to go there; the jump is remembered for Back.

### The Find window's toolbar

Down the left side of the window:

| Button | What it does |
|---|---|
| Rerun | Searches again from the same place and replaces the results |
| Previous Occurrence / Next Occurrence | Selects and opens the previous or next usage |
| Expand All / Collapse All | Opens or closes every group |
| Preview Source | Shows the selected usage's file on the right, read-only, with the usage selected (on by default) |

### Tabs in the Find window

Each search's results are a tab in the window's header. A new Find Usages replaces the current tab; close a tab with its ×. [Find in Files](doc:find-replace) can also send its results here, in the current tab or a new one.

Without any results, the Find window isn't available: its stripe button is hidden and its shortcut does nothing until you search.

## The next problem in the file

{{action:editor.gotoNextError}} moves the caret to the next problem (an error or warning underlined in the file) and shows its message under it; {{action:editor.gotoPreviousError}} goes to the one before. Past the last problem they go round to the first. The message stays until the caret moves or the text changes. Both are in the **Navigate** menu as **Next Highlighted Error** and **Previous Highlighted Error**.

In the debugger's Variables tree, {{keys:debug.setValue}} sets a value instead (see [the debugger](doc:debugger)).

## Moving within the file

| Command | What it does |
|---|---|
| {{action:editor.methodDown}} / {{action:editor.methodUp}} | moves the caret to the next or previous function, method or type in the file (from its syntax) |
| {{action:editor.matchBrace}} | moves the caret to the bracket matching the one at the caret |
| {{action:editor.codeBlockStart}} / {{action:editor.codeBlockEnd}} | moves the caret to the `{` of the block around it, or just past its `}`; again, to the block around that |
| {{action:editor.nextChange}} / {{action:editor.previousChange}} | moves the caret to the next or previous [change marker](doc:git#change-markers-in-the-gutter) |

## Recent Locations

{{action:ide.recentLocations}} lists the places you've recently edited and gone to, each with its line of code and `file:line`, the edited ones first. Type to filter, and press Enter to go to one. Press {{keys:ide.recentLocations}} again while it's open to see only the places you changed.

## Going back and forward

| Command | What it does |
|---|---|
| {{action:ide.back}} | Returns to where you were before the last jump |
| {{action:ide.forward}} | Goes forward again after going back |

Every jump is remembered: Go to Declaration, a usage, a Search Everywhere result, a bookmark, a line from Go to Line. A file open in a viewer (an image, a font, an archive, a binary file) is a place too, so Back returns to it. OxIDE keeps up to 100 places. Making a new jump after going back clears the Forward history, as in IntelliJ. Both commands are in the **Navigate** menu.

### Where you last edited

{{action:ide.lastEditLocation}} takes you to where you last changed a file, in any file you've edited since the project opened. Press it again for the place before that. **Next Edit Location** ({{action:ide.nextEditLocation}}) goes the other way. Edits a couple of lines apart count as one place. Like any jump, Back returns you to where you were.

## File Structure popup

{{action:ide.fileStructure}} (**Navigate ▸ File Structure**) opens a popup near the top of the window with the current file's structure as a tree: its types with their fields, functions, methods, constants, modules and so on, nested as they are in the file. The symbol around the caret is selected.

![The File Structure popup: the file's functions, to filter and jump to](screenshot:file-structure)

- Type to narrow the tree to the symbols that match and those around them (turn **Settings ▸ Editor ▸ General ▸ File Structure ▸ Narrow down the File Structure popup as you type** off to highlight matches in the whole tree instead).
- Press Enter or double-click to go to a symbol.
- Press Escape or click outside to close it.

Each symbol has its kind's icon and, where the language has visibility, a padlock after it: green and open for public, amber for restricted, red for private.

## The Structure tool window

The Structure tool window ({{action:toolwindow.structure}}) shows the same tree as the File Structure popup, docked in the lower half of the left side. It follows the active editor: it rebuilds as you type and selects the symbol around the caret as you move. Symbols changed since the last commit are named in version control's colors: added ones green, ones with changes in them blue. Press Enter or double-click a symbol to go to it.

![The Structure tool window: the current file's items, with sorting and filters in its header](screenshot:structure-window)

Its header's buttons, as IntelliJ's, change how both show the structure (they're remembered):

- **Sort Alphabetically** lists each level by name rather than as written in the file.
- **Sort by Visibility** puts public symbols first, then those without a visibility, restricted ones and private ones (by name within each, with Sort Alphabetically).
- **Show Fields** and **Show Non-Public**, on by default: off, fields, or private and restricted symbols, are left out.

A tab without structure (a diff, an agent chat, or no tab at all) shows "Nothing to show".

## Call Hierarchy

{{action:editor.callHierarchy}} (**Navigate** menu) shows the function at the caret in the Hierarchy tool window on the right, with the functions that call it. Each level is asked of the language server when you expand it. A function that calls itself further up isn't expanded again.

- **Each row** shows the function's name, then its file and line, and how many calls it makes if more than one.
- **Enter or a double-click** goes to the row: for a caller, to its first call; for a callee, to the function itself.
- **The toolbar** down the left switches between **Caller Hierarchy** (who calls it) and **Callee Hierarchy** (what it calls), asks again (**Refresh**), and collapses the tree.

The Hierarchy tool window's button appears once it has something to show. If the caret isn't on a function, or the file's language server doesn't support call hierarchies, the status bar says "No function at the caret".

## Breadcrumbs

The left side of the status bar shows where you are: the project, the folders and the file, then the symbols around the caret, separated by chevrons, for example `my-service › src › routes › todos.c › router()`.

- **Click a crumb** to see what's inside it in a popup: a folder's folders and files, a file's top-level symbols, or a symbol's members. Choose a folder to list it in turn, a file to open it, or a symbol to go to it. A symbol with nothing inside goes straight to its line.
- When the path is wider than the bar, crumbs collapse from the left behind `…`; the last one always shows. Hover over `…` to see the crumbs it stands for, and over a crumb for its whole text.
- A status message (after a save, for example) shows in their place for a moment.

To hide breadcrumbs, turn off **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Show breadcrumbs in the status bar**.

### Breadcrumbs in the editor

As in IntelliJ, each editor can have breadcrumbs of its own: a strip just above or below it with the code around its caret (`impl Display for Todo › fmt()`), which works as the status bar's does. Choose **Top** or **Bottom** in **Settings ▸ Editor ▸ General ▸ Breadcrumbs ▸ Show breadcrumbs in the editor** (None by default, the status bar showing them already). With several editor groups, each shows its own. **Not for these languages** lists languages (by id, such as `markdown`) whose editors go without.

## Select In

{{action:ide.selectIn}} (**Navigate ▸ Select In…**) shows the file you're editing in another place: **Project View** (selected in the tree), **Structure**, **Finder** (the file manager on other systems) or **Terminal** (a new session in its folder). Press the number or click one.

## Context Info

When the declarations around the caret have scrolled out of view, {{action:editor.contextInfo}} (**View ▸ Context Info**) shows their first lines (the function, the `impl`, the class), with their line numbers, in a small popup at the top of the editor. Any key or click closes it.

## Select the opened file in the Project view

To find the file you're editing in the project tree, click **Select Opened File** (the target icon) in the Project tool window's header, or run {{action:project.selectOpenedFile}} from [Find Action](doc:search-everywhere#find-action). The tree opens the file's folders and selects it. See [The Project view](doc:project-view).

## Bookmarks

Bookmarks mark lines you want to come back to.

| Command | What it does |
|---|---|
| {{action:editor.toggleBookmark}} | Adds a bookmark on the caret's line, or removes the one there |
| {{action:editor.toggleBookmarkWithMnemonic}} | Adds a bookmark with a mnemonic (a digit or letter) on the caret's line |
| {{action:editor.editBookmark}} | Gives the caret line's bookmark a description (adding the bookmark first if there's none) |
| {{action:ide.bookmarkOpenTabs}} | Bookmarks every file open in a tab |
| {{action:ide.gotoNextBookmark}} and {{action:ide.gotoPreviousBookmark}} | Go to the next (or previous) line bookmark: by file, then line, round from the last to the first |
| {{action:ide.showBookmarks}} | Lists every bookmark in a popup |

These are in **Navigate ▸ Bookmarks**. A tab's menu has **Bookmark** (the tab's file; **Remove Bookmark** when it has one) and **Bookmark Open Tabs**. A bookmark's description shows in the list before its line of code, and moves with it. With **Restore workspace on branch switch** on, each Git branch keeps its own bookmarks, as it keeps its tabs and breakpoints. A bookmark shows as a ribbon in the gutter and moves with its line as you edit, including when you move lines up or down. The list shows each bookmark's file and line and its line of code; type to search it, and press Enter or double-click to go there. Bookmarks are remembered per project and follow files you move or rename.

### Mnemonic bookmarks

A bookmark can have a mnemonic, a digit or a letter, to find it by. {{action:editor.toggleBookmarkWithMnemonic}} shows the digits and letters, with those already in use filled in and the caret line's own outlined; type one (or click it) to give the caret line's bookmark that mnemonic, or press Escape to leave it. A mnemonic belongs to one bookmark at a time: giving it to another line moves it there, and the old line keeps a plain bookmark. Choosing the line's own mnemonic again takes the bookmark away.

The gutter shows a bookmark's mnemonic in a small tag instead of the ribbon, and the list of bookmarks shows it before the file.

Numbered bookmarks have keys of their own:

| Command | What it does |
|---|---|
| {{action:editor.toggleBookmark1}} (and the other digits) | Gives the caret line bookmark 1, or takes it away if it has it |
| {{action:ide.gotoBookmark1}} (and the other digits) | Goes to bookmark 1 |

### The Bookmarks tool window and lists

{{action:toolwindow.bookmarks}} opens the **Bookmarks** tool window, docked on the left. It shows the project's bookmarks in **lists**: each list a branch, each bookmark under it as its file and line, with its mnemonic and description. Double-click a bookmark (or select it and press Enter) to go there.

A new bookmark goes into the **default** list, marked *(default)*; there's one, named Bookmarks, to begin with. Right-click to work with lists:

| On | Menu |
|---|---|
| The project or a list | **New List…** adds a list by the name you give |
| A list | **Rename…**, **Make Default** (new bookmarks go into it from now on), **Delete List** (its bookmarks go with it) |
| A bookmark | **Move to** another list, **Edit Description…**, **Remove Bookmark** |

Lists, and which list each bookmark is in, are remembered with the project's bookmarks.


## Moving between editor tabs

| Command | What it does |
|---|---|
| {{action:editor.nextTab}} | Selects the tab to the right |
| {{action:editor.previousTab}} | Selects the tab to the left |
| {{action:ide.recentFiles}} | Lists recently viewed files, so you can flip back to the previous one |
| {{action:editor.nextSplitter}} | Moves to the next editor group when the editor area is split |
| {{action:editor.closeTab}} | Closes the current tab (saving it first) |

Opening a file that's already open selects its tab. See [Recent Files](doc:search-everywhere#recent-files).
