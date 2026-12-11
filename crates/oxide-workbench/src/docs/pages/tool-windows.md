---
id: tool-windows
title: Tool windows
group: Tool windows
order: 40
summary: What tool windows are, the stripes, showing and hiding them, moving them between the six places by dragging or Move To, their headers and controls, and how OxIDE remembers the layout.
---
Tool windows are the panels around the editor: the Project view, the terminal, Problems, Git, the Run and Debug consoles and so on. They work as IntelliJ's do in its New UI, with the same keys.

![OxIDE's window: the stripes down its left and right edges, the left tool windows (here the Project view), the editor and its tabs, the right tool windows (Notifications), the bottom tool windows (the Terminal) across beneath them, and the status bar along the foot](screenshot:tool-windows-layout)

## The tool windows

These come with OxIDE. A language's profile can add more of its own (a build tool's window, for example), which work in just the same way.

| Tool window | Where it starts | Toggle |
|---|---|---|
| [Project](doc:project-view) | Left | {{action:toolwindow.project}} |
| [Commit](doc:git#the-commit-tool-window) | Left | {{action:toolwindow.commit}} |
| [Structure](doc:navigation#the-structure-tool-window) | Left, lower half | {{action:toolwindow.structure}} |
| [Bookmarks](doc:navigation#the-bookmarks-tool-window-and-lists) | Left, lower half | {{action:toolwindow.bookmarks}} |
| [Find](doc:navigation#find-usages-and-the-find-tool-window) | Bottom | {{action:toolwindow.find}} |
| [Run](doc:run-configurations) | Bottom | {{action:toolwindow.run}} |
| [Debug](doc:debugger) | Bottom | {{action:toolwindow.debug}} |
| [Problems](doc:problems) | Bottom | {{action:toolwindow.problems}} |
| [Git](doc:git#the-git-tool-window) | Bottom | {{action:toolwindow.git}} |
| [Terminal](doc:terminal) | Bottom | {{action:toolwindow.terminal}} |
| Build | Bottom | {{action:toolwindow.build}} |
| [Services](#services) | Bottom | {{action:toolwindow.services}} |
| [Endpoints](#endpoints) | Bottom | {{action:toolwindow.endpoints}} |
| [Notifications](#notifications) | Right | {{action:toolwindow.notifications}} |
| [Preview](doc:live-preview) | Right | {{action:toolwindow.preview}} |
| [Documentation](doc:completion#the-documentation-tool-window) | Right | Its stripe button |
| [Agent Sessions](doc:coding-agents) | Right | Its stripe button |

Every tool window is listed in **View ▸ Tool Windows**, and [Find Action](doc:search-everywhere#find-action) finds each by name.

Some tool windows only appear when they have something to show: Find once you've searched, Agent Sessions while a coding agent is turned on, Preview while a profile offers live previews, Services while a tool you've installed puts something in it, Endpoints while a language finds web endpoints in the project, Hierarchy once you've asked for a call hierarchy.

## Notifications

Each notification shows at the bottom right as it arrives, above the status bar. The newest is in front, and up to two earlier ones peek out behind it. More wait their turn.

- **Hover** over them to spread them out and read them all. They stay while the mouse is there.
- **Each goes by itself** after 4 seconds, or 8 for an error. The time doesn't run while you hover or while OxIDE is in the background.
- **Dismiss one** with its **×** (shown while you hover), by clicking one of its links, or by swiping it right or down.

The Notifications tool window ({{action:toolwindow.notifications}}) keeps them all while OxIDE is open, newest first: **×** removes one and **Clear All** removes the lot. Its stripe button counts the ones you haven't seen. While it's open, notifications go straight into it rather than popping up.

## Services

The Services tool window ({{action:toolwindow.services}}) lists what your installed tools run or connect to. Each tool that OxIDE works with adds a top node with its own tree. The tool's own page in the documentation says what it shows. The window has two sides:

- **On the left:** the tree, with the selected node's actions on a toolbar above it. Right-click a node for all its actions; double-click runs its main one, if it has one. The tree follows the tools as they change, keeping what you've opened and selected.
- **On the right:** the selected node's details, as tabs. A tab can be a log that follows its output as it comes, a table (properties, variables, bindings), or text.

The window appears on its stripe only while a tool puts something in it.

## Endpoints

The **Endpoints** tool window lists the project's web endpoints, the routes a web framework's code declares, as a language finds them (see that language's page). They're grouped by framework, each its method and path, with its handler and where it's declared on the right.

- **Type** in the field at the top to filter by method, path or handler.
- **Enter** or a **double-click** goes to the endpoint's handler.
- **Right-click** for **Go to Handler**, **Copy URL** (the address the app listens on, with the path), and what languages offer: the HTTP Client's **Generate Request in HTTP Client** (adds a request for it to the `generated-requests.http` scratch file and opens it) and **Find Usages in Requests** (the requests to it in the project's `.http` files).

A handler has an endpoint mark in the gutter; click it to show its endpoint here. The list is found again a second after you change a file it was found in.

## The stripes

The narrow bars down the left and right edges of the window are the **stripes**. Each tool window has a button on a stripe with its icon; hover over it to see the window's name and shortcut.

Each stripe has three groups of buttons:

- the **top** group, for the windows in that side's upper place;
- a **second** group after a short divider, for the side's lower place (on the left, Structure is here);
- the **foot**, for the bottom windows: Bottom Left windows at the foot of the left stripe, Bottom Right windows at the foot of the right stripe.

A stripe with no buttons is hidden. While OxIDE's window is in the background, the stripes' icons are dimmed.

## Showing and hiding tool windows

- **Click a stripe button** to show its tool window; click it again to hide it.
- **Press a tool window's shortcut** (see the table above). If the window is hidden, or shown but not focused, the shortcut shows it and puts the keyboard focus in it. If it's already shown and focused, the shortcut hides it and returns focus to the editor. This is IntelliJ's behavior, so the same key takes you in and out.
- **Hide the focused tool window** with {{action:toolwindow.hideActive}}, or with the header's Hide button (—).
- **Hide every tool window** at once with {{action:toolwindow.hideAll}}, to give the editor the whole window.
- **Go back to the last tool window** you were in with {{action:ide.jumpToLastWindow}}: from the editor, it shows that tool window and puts the focus in it.

**Window ▸ Active Tool Window** works on the tool window that has the focus:

- {{action:ide.resizeToolWindowLeft}}, {{action:ide.resizeToolWindowRight}}, {{action:ide.resizeToolWindowUp}} and {{action:ide.resizeToolWindowDown}} stretch it 20 px at a time: a side window by its inner edge with ← and →, a bottom window by its top edge with ↑ and ↓. Across its column or row (↑ and ↓ for a side window, ← and → for a bottom one), they move the line it shares with the other window there.
- {{action:ide.maximizeToolWindow}} makes it as large as the window allows; again, back to its size.

Each place shows one tool window at a time: showing another window in the same place replaces the one there. Tool windows slide in and out as they open and close.

## The six places

There are six places a tool window can sit, with IntelliJ's names:

| Place | Where |
|---|---|
| Left Top | The left column (or all of it, when Left Bottom is empty) |
| Left Bottom | The lower half of the left column |
| Bottom Left | The bottom row (or its left half, when Bottom Right shows too) |
| Bottom Right | The right half of the bottom row |
| Right Top | The right column (or its upper half) |
| Right Bottom | The lower half of the right column |

The places come in pairs: a side's top and bottom, and the bottom row's left and right. When only one of a pair shows, it fills the space; when both show, they share it. Drag the divider between them to change the share; OxIDE keeps that share when the window is resized.

The bottom tool windows span the full width under the editor and the side columns. Drag the edge between a tool window and the editor to make it bigger or smaller.

Each tool window keeps its own size. Make Project wide and Commit narrow, and the left column glides between those widths as you switch from one to the other; a place that's hidden opens at the size of the window it shows. The share between the two places of a pair stays as it is. To give a place one size whichever window it shows, turn off **Remember each tool window's size** in **Settings ▸ Appearance & Behavior ▸ Appearance** (doc:appearance#other-display-options).

## Moving a tool window

You can move any tool window to any of the six places.

### By dragging its stripe button

Drag a stripe button (move it a few pixels; a plain click still shows or hides the window). While you drag, the button follows the pointer and leaves its stripe, a slot marks where it would land (the other buttons slide aside, and the slot slides along a group, or fades out of one and into the next), and the area the window would dock to is tinted. Drop it:

- on either stripe, before the divider, to put it in that side's top place;
- between the divider and the middle of the stripe, for the side's bottom place;
- lower down, for the stripe's foot (Bottom Left on the left stripe, Bottom Right on the right).

Dragging within a group reorders the buttons.

### By dragging its header

Drag a tool window by its header (its title row). Drop it on a stripe as you would a button, or over the window itself:

- in the outer quarter of the left or right side: the upper half is that side's top place, the lower half its bottom place;
- in the bottom quarter: the left half is Bottom Left, the right half Bottom Right.

Dropping over the middle (the editor) does nothing. The tool window keeps showing in its new place if it was showing before.

### With Move To

Click the header's Options button (⋮) and choose **Move To ▸** Left Top, Left Bottom, Bottom Left, Bottom Right, Right Top or Right Bottom.

## View modes: pinned, unpinned, undocked, floating or a window

How a tool window shows is its **view mode**: click its Options button (⋮) and choose **View Mode ▸**:

- **Dock Pinned** (the usual): in its place beside the editors, staying open until you hide it.
- **Dock Unpinned:** in its place, but it hides as soon as you click or move the focus somewhere outside it (into the editor, another tool window). Popups and menus it opens don't count.
- **Undock:** over the editors at its side, without taking their room, and hidden as soon as the focus leaves it, as an unpinned one is.
- **Float:** in a window of its own above OxIDE's, which you can move anywhere on the screen. It stays open when you work elsewhere, and moves and hides with OxIDE's window.
- **Window:** in a window of its own that OxIDE's window can come in front of. It stays where you put it, on another screen too, when OxIDE's window moves.

An undocked, floating or windowed tool window moves when you drag its header, and is resized by its edges and corners. Its stripe button still shows and hides it, {{action:toolwindow.hideActive}} hides it when it has the focus, and so do its Hide button and Options ▸ Hide. Typing goes to it as it does to a docked one (the keys go to OxIDE's window, which passes them to it).

Each tool window remembers its view mode, and where it was undocked and where it floated (separately), for the project; floating and windowed ones that were open open again with the project. Unpinned and undocked ones don't: they'd hide straight away as the editor took the focus.

## Tool window headers and their controls

Each tool window has a header with its title in bold. Some headers hold more: the Terminal's, Run's and Find's hold tabs, and a title can be a menu (the Project window's switches between views of the project when a profile adds any).

While the mouse is over a tool window, or it has the focus, its controls show at the header's right:

- the window's own buttons, such as the Project view's New…, Select Opened File, Expand All and Collapse All;
- **Options** (⋮): **View Mode ▸**, **Move To ▸**, **Hide**, and **Help**, which opens this documentation at the tool window's page;
- **Hide** (—).

When a tool window is too narrow for all its controls, the least important ones drop out first; Options stays longest, and its menu still has Hide.

In tool windows with tabs in the header (Run, Terminal, Build and Find), drag a tab along the bar to reorder it.

## Trees in tool windows

Trees such as the Project view, Structure and the Find window work the same way everywhere:

- Type to search the tree (speed search); the Up and Down arrows jump between matches. In the Project view, the search also finds files and folders inside closed folders, and opens the folders above the match it selects (not excluded folders that haven't been opened yet).
- Use the arrows to move, Right and Left to open and close a folder or group, and Enter to open the selected item.
- {{action:tree.expandAll}} and {{action:tree.collapseAll}} open and close everything.
- In the Project and Find windows, hovering over a row too long for the window shows it in full.

Two settings change how they look, in **Settings ▸ Appearance & Behavior ▸ Appearance**:

- **Show indent guides in trees** draws a faint vertical line down each level.
- **Blur the edges of tool windows' content (experimental)** makes content scroll under a blurred header and blur at the bottom while there's more below. Off (the default), a hairline appears under the header once you've scrolled.

## The look: islands

OxIDE's window is a darker shell with the editor and each tool window area on it as rounded **islands**, as in IntelliJ's Islands theme. The stripes and the status bar sit on the shell. To make everything smaller (toolbars, stripe buttons, icons, gaps and tree rows), turn on **View ▸ Appearance ▸ Compact Mode**, also **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Compact mode**. See [Appearance](doc:appearance).

## Remembered layout

OxIDE remembers each project's layout and restores it when you open the project again:

- which tool window each place shows, and how big it is;
- each tool window's own size;
- where you've moved tool windows, and the order of the stripe buttons;
- the share between the two places of a pair.

The layout is saved when you quit and when you switch to another app. It's stored in OxIDE's own data folder, never in your project.
