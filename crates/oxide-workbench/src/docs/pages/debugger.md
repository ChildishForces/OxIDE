---
id: debugger
title: Debugger
group: Run and debug
order: 62
summary: Debugging your programs and tests: breakpoints and their conditions, muting them, several sessions as tabs, the Debug tool window's frames, variables (and their menu: Inspect, copy, compare, jump to source) and watches, the debugger's console, Memory View and disassembly, stepping, Show Execution Point, Run to Cursor, Set Execution Point, Evaluate Expression, Rerun and inline values.
---
OxIDE debugs programs through the debug adapter your language provides. You set breakpoints in the editor, start a debug session from a ▶ or a run configuration, and step through the code in the **Debug** tool window. The keys and layout follow IntelliJ's.

A configuration can be debugged when its type supports debugging. The debugger first builds your program the way the configuration says (the build's messages go to the Debug window's Console), then starts it under the adapter. Which adapter is used can be chosen per configuration in Edit Configurations (**Debug adapter**; see [Run configurations](doc:run-configurations#edit-configurations)).

## Start debugging

- **From the gutter:** click the ▶ beside a program or a test and choose **Debug '…'**.
- **From the caret:** {{action:debug.debugContext}} debugs the ▶ at or above the caret. The editor's context menu has **Debug '…'** too.
- **The selected configuration:** {{action:debug.debug}} debugs the configuration selected in the title bar (else the ▶ at the caret). The title bar's **Debug** button does the same.
- **Any configuration:** {{action:run.chooseDebug}} lists the configurations that can be debugged.
- **A program that's already running:** {{action:debug.attachToProcess}} (**Run ▸ Attach to Process…**) lists your running processes under each debugger that can attach to them (a native debugger takes any program; a language's runtime, its own processes), the ones you attached to lately first. Type to filter by id, name or command line, and press Enter: a debug session starts, attached, in a tab named after the process. Stopping it detaches the debugger and leaves the program running.
- **A program that hasn't started yet:** {{action:debug.attachUnstarted}} (**Run ▸ Attach to an Unstarted Process…**) asks for its name or path, then the debugger of the active file's language waits for a process of that name to start and attaches to it as soon as it does, in a tab named "Waiting for name". Start the program however it's started (a script, another app). Native debuggers can wait; debuggers that can't aren't offered.

The **Debug** tool window opens at the bottom ({{action:toolwindow.debug}}). With no session, it lists these ways to start one.

## Breakpoints

To add or remove a line breakpoint, click the line's number in the editor's gutter, or put the caret on the line and press {{action:debug.toggleBreakpoint}}. Breakpoints work in any file a language's debug adapter can debug. With the mouse over a line number, a faint dot shows where a breakpoint would go.

![A line breakpoint: a red dot in the gutter](screenshot:breakpoint)

Breakpoints are drawn in place of their line numbers:

- **red**: a breakpoint;
- **hollow**: the debug adapter couldn't place it there;
- **amber**: a log point, which logs a message instead of stopping.

Breakpoints move with the code as you edit, are sent to a running session straight away, and are remembered with the project.

With the mouse, as in IntelliJ:

- **Shift-click** a line number for a logging breakpoint that doesn't stop: each time the program passes, the Console says "Breakpoint reached at" and the file and line.
- **⌥-click** a breakpoint to turn it off or on without removing it.
- **Middle-click** a breakpoint to remove it. With **Remove breakpoint: Click with middle mouse button** on the Debugger settings page, a plain click turns a breakpoint off and on instead, so only the middle button removes one.
- With **Click line number to perform run to cursor** on, a click on a line number while the program is stopped runs to that line (see [Run to Cursor](#run-to-cursor)) instead of adding a breakpoint.
- **Drag** a breakpoint to another line to move it there, with its condition and other options; hold **⌥** while you let go to copy it instead. It doesn't go onto a line that has one already.

With the caret on a breakpoint's line, {{keys:editor.showIntentionActions}} offers **Disable Breakpoint** (or **Enable Breakpoint**), **Remove Breakpoint** and **Edit Breakpoint…**, as IntelliJ's intentions do. The Bookmarks list ({{action:ide.showBookmarks}}) shows your breakpoints after your bookmarks.

### Mute Breakpoints

**Mute Breakpoints** (the Debug window's toolbar, or the Run menu, {{action:debug.muteBreakpoints}}) lets the program run past every breakpoint, exception breakpoints included, without removing or disabling them; they turn grey in the gutter while muted. Click it again to unmute them. Muting belongs to the run configuration, as in IntelliJ: a rerun, or the next session of the same configuration, starts muted. To unmute when a session ends, turn on **Unmute Breakpoints on Session Finish** in the toolbar's **More** (⋮) menu.

### Conditions, hit counts and log messages

Right-click a line number to edit its breakpoint (a breakpoint is added if the line has none). The popup has:

| Option | What it does |
|---|---|
| **Enabled** | Turns the breakpoint off without removing it. |
| **Condition** | Stops only when an expression is true, for example `count > 3`. |
| **Hit count** | Stops only on certain hits, for example `3` or `>= 5`. |
| **Log a message instead of stopping** | Logs a **Message** and goes on; `{expressions}` in the message are evaluated. |

Changes apply as you make them. **Done** closes the popup; **More** opens View Breakpoints, which has every option:

| Option | What it does |
|---|---|
| **Suspend** | Stops the program. Off, the program only logs what's ticked below and goes on. |
| **"Breakpoint hit" message** | Logs "Breakpoint reached at" and the file and line. |
| **Stack trace** | Logs the thread's stack. |
| **Evaluate and log** | Logs the **Message**, its `{expressions}` evaluated. |
| **Remove once hit** | Removes the breakpoint the first time it's hit. |
| **Disable until hitting** | The breakpoint does nothing until the one chosen has been hit, in each debug session; until then the program runs past it. |
| **Use file name only** | Places the breakpoint by its file's name rather than its path, so code built from the same file somewhere else (another checkout, a container) stops there too. |

What a breakpoint logs goes to the Console tab, with the program's output. A breakpoint that logs a stack, is removed once hit or depends on another stops briefly while OxIDE does it, then goes on if it doesn't suspend.

### View Breakpoints

{{action:debug.viewBreakpoints}} lists every breakpoint by file and line, each with a checkbox to turn it on or off, beside the same options as the popup. **Remove** (or Delete) removes the selected breakpoint, and **Go to Source** (or a double-click) shows it in the editor.

Give a breakpoint a **Description** to say what it's for: it's shown beside it in the list and in Bookmarks. Put breakpoints in a **Group** by typing the group's name: the list shows each group first, under a header whose checkbox turns all of its breakpoints off, or on again.

### Exception breakpoints

A language's debugger may offer to stop wherever an exception is thrown, such as uncaught exceptions only, or caught ones too. They're listed in View Breakpoints after the line breakpoints, each with a checkbox. Each starts as its debugger suggests (most off; Python's uncaught exceptions on), is remembered with the project, and apply at once to a session that's running. When one stops the program, the exception is shown first in the Variables tree.

## The Debug tool window

Each debug session is a tab in the Debug window's title row, named after its configuration; click one to show it, or its × to close it (which ends the session if it's still going). Several sessions can run at once: debugging another configuration opens another tab. Debugging a configuration that's already being debugged reuses its tab, after asking whether to stop the running one, unless the configuration allows multiple instances (**Allow multiple instances** in Edit Configurations). When a session that isn't shown stops at a breakpoint, its tab is shown.

Within a session, **Threads & Variables**, **Console**, the debugger's own console where the language's debugger has one (named as in the language's JetBrains IDE, such as **LLDB**), and **Memory View** where the debugger can read memory, are tabs at the start of the toolbar's row.

**The toolbar**, in IntelliJ's groups:

| Button | Action |
|---|---|
| **Rerun** | ⌘R in the Debug window: the session's configuration again, in the same tab |
| **Stop** | {{action:run.stop}} |
| **Resume Program** | {{action:debug.resume}} |
| **Pause Program** | {{action:debug.pause}} |
| **Step Over** | {{action:debug.stepOver}} |
| **Step Into** | {{action:debug.stepInto}} |
| **Step Out** | {{action:debug.stepOut}} |
| **View Breakpoints…** | {{action:debug.viewBreakpoints}} |
| **Mute Breakpoints** | on or off (see [Mute Breakpoints](#mute-breakpoints)) |
| **More** (⋮) | Run to Cursor ({{action:debug.runToCursor}}), Show Execution Point ({{action:debug.showExecutionPoint}}), Evaluate Expression… ({{action:debug.evaluate}}), and Unmute Breakpoints on Session Finish |

Each button is enabled only when it applies (stepping, for example, only while the program is stopped). The toolbar, the keys and the Run menu act on the session whose tab is shown.

**Frames** lists the call stack of the stopped thread as `function:line, file`; hover over a frame for its full name. Click a frame, or use the arrow keys, to select it: the editor shows its line and the variables show its values. The picker above the list chooses another thread and shows its stack. Each thread in it shows its state: why the stopped one stopped (Breakpoint, Step, Exception, Pause), **Suspended** for the others while the program is stopped, **Running** while it runs, or **Frozen**.

To keep a thread stopped while the others run, as IntelliJ's Freeze does, show it in the picker, right-click the frames and choose **Freeze Thread**: Resume then runs the other threads and leaves it where it is. **Unfreeze Thread** lets it run again with the rest. A debugger that can resume threads one at a time does it itself; with LLDB, OxIDE uses its `thread continue` with the other threads. One that can't resumes them all and says so. Steps move the shown thread as before.

**Variables** shows the selected frame's values as a tree of `name = value  type` rows: your watches first, then the local variables, then other scopes (such as globals or registers) as rows you can open. Click a row's chevron, double-click it, or press the right and left arrow keys to open and close it; its children are fetched when you open it.

**Console** shows the build's messages and your program's output, following the newest output.

### The debugger's console

The debugger's console tab (**LLDB**, for a debugger that's LLDB) is where you type to the debugger itself, as in IntelliJ: a debugger command (`frame variable`, `bt`, `memory read …`) or an expression, then Enter. What you typed appears after the debugger's prompt (`(lldb)`), and its answer under it; while the program is stopped, it's evaluated in the selected frame. The debugger's own messages (what it ran at start, warnings) appear here too, while your program's output stays in **Console**.

Messages a program logs to the debugger (JavaScript's `console.log` and its kin) appear here as the debugger sends them: in their colours (`%c` styles), errors in red, groups (`console.group`) indented under their header, and an object's fields listed under it. Where the debugger says which line logged a message, its file and line follow it as a link; click it to open the file there. **Settings ▸ Build, Execution, Deployment ▸ Debugger ▸ Debugger console shows** filters what's shown: all messages, warnings and errors, or errors only (what you type, and its answers, always show).

- **History:** ↑ and ↓ in the field go back through what you've entered.
- **Completion:** press Tab for the debugger's completions of what you've typed, in a list under the field; ↑↓ and Enter (or a click) put one in, and typing on closes it. (They aren't offered as you type: the list would take the Enter that runs your line.)
- **From elsewhere:** **Evaluate in Console** (the Variables menu, and the editor's context menu while stopped, {{action:debug.evaluateInConsole}}) evaluates the variable or the selection there and shows the tab.

### Memory View

For a debugger that can read your program's memory, the **Memory View** tab shows it as CLion's does: rows of 16 bytes, each with its address, the bytes in hex, and the same bytes as text (`.` for what isn't printable, `??` for what can't be read). Type an address (`0x16fdfd4c8`) or an expression that has one (`&todo`, a pointer) in its field and press Enter; the arrows beside it move a page earlier or later. At each stop it's read again, and the bytes that changed since the last read are shown in their own colour, so you can watch a value being written as you step. **Show in Memory View** in the Variables menu opens it at a variable's memory.

### Parallel Stacks

The **Parallel Stacks** tab shows every thread's call stack at once, as CLion's does: a graph of boxes that grows upward. Threads that were started the same way share a box for the frames they have in common, at the bottom; where their stacks part, a box for each branch sits above it, joined by a line. A box's header names its thread, or says how many threads share it, and its frames read as a stack does, the innermost at the top (a long one ends with "… and n more"). The boxes of the thread you're looking at are outlined in the accent colour.

Click a frame to go to it: its thread becomes the one shown, with its stack under **Threads & Variables**, and the editor opens at the frame's line. In a box several threads share, the frame is taken from the shown thread if it's one of them, else from the first. The graph is read again at each stop, and it's empty while the program runs.

### The Variables menu

Right-click a row of the Variables tree (or ⌃-click it) for what you can do with its value, as in IntelliJ:

| Item | What it does |
|---|---|
| **New Watch…** | Puts the cursor in the watch field. On a watch, **Remove Watch** (Delete), **Remove All Watches**, **Edit Watch** (change its expression in place) and **Duplicate Watch** (the same expression again, below it, to change) follow it. |
| **Inspect…** | Opens the value in a window of its own, as a tree you can open, which stays while you step: it's evaluated again at each stop. Close it with its close button, ⌘W or Escape. Several can be open at once. |
| **Set Value…** | Changes the value ({{action:debug.setValue}}; see [Set a value](#set-a-value)). |
| **Copy Value** | Copies the value (⌘C in the tree). |
| **Compare Value with Clipboard** | Opens a diff of the clipboard's text and the value. |
| **Copy Name** | Copies the variable's name. |
| **Evaluate Expression…** | Opens Evaluate Expression with the variable's expression (for a field, its whole path, such as `todo.id`). |
| **Evaluate in Console** | Evaluates it in the debugger's console (see [The debugger's console](#the-debuggers-console)). |
| **Add to Watches** | Adds the variable's expression as a watch. |
| **Show in Memory View** | Opens the Memory View at the variable's memory (see [Memory View](#memory-view)). |
| **Jump to Source** | Goes to where the variable is declared ({{action:debug.jumpToSource}}, or ⌘↓ in the tree): where the debugger says, else, for a local, its first mention in the function. |
| **Jump to Type Source** | Goes to the declaration of the value's type ({{action:debug.jumpToTypeSource}}), found among the project's symbols by its language server. |

Items that don't apply are greyed out: most need the program stopped.

**View as Hex**, the menu's last item, shows integers in hexadecimal everywhere values are shown (the Variables tree, watches, hover values, Evaluate Expression), where the debugger can format values; choose it again to go back. It's the **Show integers as hex** setting on the Debugger settings page.

Right-click the frames list (or press ⌘C in it) for **Copy Stack**: the thread's name and its frames, a line each, on the clipboard.

## When the program stops

When the program stops at a breakpoint, the Debug window shows the stack with the first frame that has source selected, and the editor shows that line highlighted as the **execution line**. While the program is stopped:

- **Inline values:** each local variable's value appears at the end of the first line in the function that mentions it, as in IntelliJ. A value that changed since the program last stopped in the same function is shown bold, in its own colour. Click a value to open it as Quick Evaluate does: a tree of its fields.
- **Inline watches:** right-click in the editor while stopped and choose **Add Inline Watch** ({{action:debug.addInlineWatch}}) to show the selection, or the expression at the caret, at the end of the caret's line, as `expr = value`, evaluated in the selected frame at every stop, as IntelliJ's. **Remove Inline Watch** ({{action:debug.removeInlineWatch}}) removes those on the caret's line. They're kept with the project.
- **Values on hover:** rest the mouse on an expression in the editor to see its value as a small tree, instead of its documentation (unless **Show value tooltip on mouse hover** is off on the Debugger settings page).
- **Quick Evaluate:** {{action:debug.quickEvaluate}}, or ⌥-click an expression, shows the value of the selection or the expression there in the same small tree, which stays until you click elsewhere or press Escape.
- **Stepping:** {{action:debug.stepOver}} runs the current line, {{action:debug.stepInto}} goes into the call on it, and {{action:debug.stepOut}} finishes the current function.
- **Forced steps:** {{action:debug.forceStepOver}} runs the current line without stopping at breakpoints in the code it calls. {{action:debug.forceStepInto}} goes into the call even where stepping would skip it: code without debug information, or what the language's debugger is set to step over (such as Rust's **Do not step into stdlib**).
- **Resume:** {{action:debug.resume}} goes on to the next breakpoint; {{action:debug.pause}} stops a running program wherever it is.
- **From the editor:** right-click while stopped for **Evaluate Expression…**, **Add to Watches** ({{action:debug.addToWatches}}) and **Evaluate in Console**, each on the selection, else the expression at the caret.
- **Show Execution Point:** after looking at other threads or frames, {{action:debug.showExecutionPoint}} goes back to where the program stopped: the thread that stopped, its top frame, and that line in the editor.

To hear when the debugger stops at a breakpoint or exception, choose a sound for **Debugger stopped at a breakpoint or exception** in **Settings ▸ Appearance & Behavior ▸ Sounds**.

## Disassembly

**Show Disassembly** (the toolbar's **More** menu, or the Run menu, {{action:debug.showDisassembly}}) opens a **Disassembly** tab beside your files with the machine instructions around where the selected frame is, each with its address, the one it's at highlighted as the execution line, under the name of its function; the debugger's notes (what a call goes to, which source line an instruction came from) follow them. Choosing a frame that has no source (a library's) opens it by itself. While it's open, it follows the program: each stop and each frame you choose shows its instructions.

- **Stepping by instruction:** with the Disassembly tab focused, {{action:debug.stepOver}} and {{action:debug.stepInto}} go one instruction at a time instead of one line.
- **Breakpoints at an instruction:** click in the Disassembly tab's gutter to stop at that instruction; click again to remove it. They apply to every session, aren't remembered when OxIDE quits (addresses change from one build to the next), and are muted with the others.

Close the tab to stop following.

## Run to Cursor

{{action:debug.runToCursor}} lets the program run on until it reaches the line with the caret, then stops there, without adding a breakpoint you'd have to remove. If a breakpoint comes first, it stops there; {{action:debug.forceRunToCursor}} runs past every breakpoint on the way.

## Set Execution Point

While the program is stopped, **Run ▸ Set Execution Point to Cursor** ({{action:debug.setExecutionPoint}}) moves the stopped thread to the caret's line without running the code in between, as CLion's does: it goes on from there when you step or resume. You can also drag the highlighted line's number in the gutter to another line; a lighter highlight follows the mouse, and the execution point moves where you let go. (A click on the number without dragging still adds a breakpoint.) Debuggers that support DAP's jump requests do it themselves; for LLDB, OxIDE uses its `thread jump` command. Skipping code can leave the program in a state it couldn't otherwise reach, such as variables never set.

## Debugger settings

**Settings ▸ Build, Execution, Deployment ▸ Debugger**:

| Setting | What it does |
|---|---|
| **Show debug window on breakpoint** | Opens the Debug window, if it's hidden, when the program stops at a breakpoint (on by default). |
| **Focus application on breakpoint** | Brings OxIDE in front of other apps when the program stops at a breakpoint. |
| **Hide debug window on process termination** | Hides the Debug window when the last session ends. |
| **Scroll execution point to center** | Scrolls the line the program is on to the middle of the editor at each stop and step. |
| **Click line number to perform run to cursor** | See [Breakpoints](#breakpoints). |
| **Remove breakpoint** | By a click, or by the middle button only. |
| **Show value tooltip on mouse hover** | Values on hover while stopped (on by default). |
| **Show integers as hex** | Values in hexadecimal (the Variables menu's View as Hex). |

## Evaluate Expression

{{action:debug.evaluate}} opens a field filled with the selection or the expression at the caret. Press Enter to evaluate it in the selected frame; the result shows as a tree you can open. **Add to Watches** keeps the expression as a watch.

- **Code Fragment Mode** turns the field into a small editor for several lines (statements, a block), as IntelliJ's: Enter makes a new line, and {{keys:debug.evaluateFragment}} or **Evaluate** evaluates all of it. **Expression Mode** goes back, keeping the text.
- **Open in Window** evaluates it in a window of its own, with its own field: change the expression and press Enter to evaluate it again. Open as many as you like, each evaluated again at every stop, as IntelliJ's Evaluate dialogs; they stay open while you go on debugging.

## Set a value

While the program is stopped, select a variable in the Variables tree and press {{action:debug.setValue}} to change its value (in the editor, the same key goes to the next problem): type the new one (an expression) over it in place and press Enter, or Escape to leave it. The program goes on with the new value. Not every debugger can set values; one that can't says so.

## Reload changed code

While a session runs, edit your code and choose **Reload Changed Classes** ({{action:debug.reloadClasses}}, in the Run menu): OxIDE builds the project again, and the running program takes the changed methods without restarting, where its language's debugger can (hot swap). A method running now goes on with its old code until it's called again. Changes a running program can't take (a new method or field, a changed signature) are reported in the Console. Only debuggers whose run configurations say how to rebuild offer it.

## Watches

Type an expression in the field above the Variables tree ("Add a watch: an expression, then Enter") and press Enter to add a watch. Watches are listed first in their own colour and evaluated again at every stop and every change of frame; if one can't be evaluated, the error is shown as its value. Select a watch and press Delete to remove it. Watches are remembered with the project.

You can also select an expression in the editor and drag it onto the Variables tree, the Watches tab or the watch field: it's added as a watch, as IntelliJ's drag and drop does. (Dragging a selection within the editor moves the text; hold ⌥ to copy it instead.)

**More ▸ Layout Settings ▸ Separate Watches** puts the watches in a tab of their own, **Watches**, with its own field, beside Threads & Variables, whose Variables tree then shows the frame's variables alone.

## The Debug window's layout

The toolbar's **More** (⋮) has IntelliJ's **Layout Settings**: tick or untick each view (Threads & Variables, Watches, Console, the debugger's console, Memory View) to show or hide its tab, **Frames** to show or hide the thread picker and frames beside the variables, **Separate Watches** (see [Watches](#watches)), and **Restore Default Layout**. Drag a view's tab along the row to put it elsewhere; the order is kept. **More ▸ Toolbar** ticks and unticks the toolbar's buttons (Rerun, Stop, Resume, Pause, the steps, View Breakpoints, Mute Breakpoints); More itself always stays. The layout is kept in **Settings ▸ Build, Execution, Deployment ▸ Debugger** (Debug Window) and applies to every session.

## Stop a debug session

{{action:run.stop}} (or **Stop** in the Debug window or the title bar) ends the debug session that's shown (one attached to a running process detaches from it instead, leaving it running). If there's no debug session, it stops the run shown in the Run tool window instead. The session also ends when the program exits; its tab stays, with its console, until you close it or debug its configuration again.
