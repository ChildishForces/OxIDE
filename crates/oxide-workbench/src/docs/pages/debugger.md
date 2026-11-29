---
id: debugger
title: Debugger
group: Run and debug
order: 62
summary: Debugging your programs and tests: breakpoints and their conditions, the Debug tool window's frames, variables and watches, stepping, Run to Cursor, Evaluate Expression and inline values.
---
OxIDE debugs programs through the debug adapter your language provides. You set breakpoints in the editor, start a debug session from a ▶ or a run configuration, and step through the code in the **Debug** tool window. The keys and layout follow IntelliJ's.

A configuration can be debugged when its type supports debugging. The debugger first builds your program the way the configuration says (the build's messages go to the Debug window's Console), then starts it under the adapter. Which adapter is used can be chosen per configuration in Edit Configurations (**Debug adapter**; see [Run configurations](doc:run-configurations#edit-configurations)).

## Start debugging

- **From the gutter:** click the ▶ beside a program or a test and choose **Debug '…'**.
- **From the caret:** {{action:debug.debugContext}} debugs the ▶ at or above the caret. The editor's context menu has **Debug '…'** too.
- **The selected configuration:** {{action:debug.debug}} debugs the configuration selected in the title bar (else the ▶ at the caret). The title bar's **Debug** button does the same.
- **Any configuration:** {{action:run.chooseDebug}} lists the configurations that can be debugged.

The **Debug** tool window opens at the bottom ({{action:toolwindow.debug}}). With no session, it lists these ways to start one.

## Breakpoints

To add or remove a line breakpoint, click the line's number in the editor's gutter, or put the caret on the line and press {{action:debug.toggleBreakpoint}}. Breakpoints work in any file a language's debug adapter can debug. With the mouse over a line number, a faint dot shows where a breakpoint would go.

Breakpoints are drawn in place of their line numbers:

- **red**: a breakpoint;
- **hollow**: the debug adapter couldn't place it there;
- **amber**: a log point, which logs a message instead of stopping.

Breakpoints move with the code as you edit, are sent to a running session straight away, and are remembered with the project.

### Conditions, hit counts and log messages

Right-click a line number to edit its breakpoint (a breakpoint is added if the line has none). The popup has:

| Option | What it does |
|---|---|
| **Enabled** | Turns the breakpoint off without removing it. |
| **Condition** | Stops only when an expression is true, for example `count > 3`. |
| **Hit count** | Stops only on certain hits, for example `3` or `>= 5`. |
| **Log a message instead of stopping** | Logs a **Message** and goes on; `{expressions}` in the message are evaluated. |

Changes apply as you make them. **Done** closes the popup; **More** opens View Breakpoints.

### View Breakpoints

{{action:debug.viewBreakpoints}} lists every breakpoint by file and line, each with a checkbox to turn it on or off, beside the same options as the popup. **Remove** (or Delete) removes the selected breakpoint, and **Go to Source** (or a double-click) shows it in the editor.

### Exception breakpoints

A language's debugger may offer to stop wherever an exception is thrown, such as uncaught exceptions only, or caught ones too. They're listed in View Breakpoints after the line breakpoints, each with a checkbox. Each starts as its debugger suggests (most off; Python's uncaught exceptions on), is remembered with the project, and apply at once to a session that's running. When one stops the program, the exception is shown first in the Variables tree.

## The Debug tool window

The Debug tool window has two tabs in its title row: **Debugger** and **Console**.

**The toolbar**, in IntelliJ's groups:

| Button | Action |
|---|---|
| **Resume Program** | {{action:debug.resume}} |
| **Pause Program** | {{action:debug.pause}} |
| **Stop** | {{action:run.stop}} |
| **Step Over** | {{action:debug.stepOver}} |
| **Step Into** | {{action:debug.stepInto}} |
| **Step Out** | {{action:debug.stepOut}} |
| **Run to Cursor** | {{action:debug.runToCursor}} |
| **Evaluate Expression…** | {{action:debug.evaluate}} |
| **View Breakpoints…** | {{action:debug.viewBreakpoints}} |

Each button is enabled only when it applies (stepping, for example, only while the program is stopped).

**Frames** lists the call stack of the stopped thread as `function:line, file`; hover over a frame for its full name. Click a frame, or use the arrow keys, to select it: the editor shows its line and the variables show its values. The picker above the list chooses another thread and shows its stack.

**Variables** shows the selected frame's values as a tree of `name = value  type` rows: your watches first, then the local variables, then other scopes (such as globals or registers) as rows you can open. Click a row's chevron, double-click it, or press the right and left arrow keys to open and close it; its children are fetched when you open it.

**Console** shows the build's messages and your program's output, following the newest output.

## When the program stops

When the program stops at a breakpoint, the Debug window shows the stack with the first frame that has source selected, and the editor shows that line highlighted as the **execution line**. While the program is stopped:

- **Inline values:** each local variable's value appears at the end of the first line in the function that mentions it, as in IntelliJ.
- **Values on hover:** rest the mouse on an expression in the editor to see its value as a small tree, instead of its documentation.
- **Stepping:** {{action:debug.stepOver}} runs the current line, {{action:debug.stepInto}} goes into the call on it, and {{action:debug.stepOut}} finishes the current function.
- **Resume:** {{action:debug.resume}} goes on to the next breakpoint; {{action:debug.pause}} stops a running program wherever it is.

To hear when the debugger stops at a breakpoint or exception, choose a sound for **Debugger stopped at a breakpoint or exception** in **Settings ▸ Appearance & Behavior ▸ Sounds**.

## Run to Cursor

{{action:debug.runToCursor}} lets the program run on until it reaches the line with the caret, then stops there, without adding a breakpoint you'd have to remove.

## Evaluate Expression

{{action:debug.evaluate}} opens a field filled with the selection or the expression at the caret. The result is evaluated in the selected frame as you type and shown as a tree you can open. **Add to Watches** keeps the expression as a watch.

## Set a value

While the program is stopped, select a variable in the Variables tree and press {{action:debug.setValue}} to change its value (in the editor, the same key goes to the next problem): type the new one (an expression) over it in place and press Enter, or Escape to leave it. The program goes on with the new value. Not every debugger can set values; one that can't says so.

## Reload changed code

While a session runs, edit your code and choose **Reload Changed Classes** ({{action:debug.reloadClasses}}, in the Run menu): OxIDE builds the project again, and the running program takes the changed methods without restarting, where its language's debugger can (hot swap). A method running now goes on with its old code until it's called again. Changes a running program can't take (a new method or field, a changed signature) are reported in the Console. Only debuggers whose run configurations say how to rebuild offer it.

## Watches

Type an expression in the field above the Variables tree ("Add a watch: an expression, then Enter") and press Enter to add a watch. Watches are listed first in their own colour and evaluated again at every stop and every change of frame; if one can't be evaluated, the error is shown as its value. Select a watch and press Delete to remove it. Watches are remembered with the project.

## Stop a debug session

{{action:run.stop}} (or **Stop** in the Debug window or the title bar) ends the debug session. If there's no debug session, it stops the run shown in the Run tool window instead. The session also ends when the program exits.
