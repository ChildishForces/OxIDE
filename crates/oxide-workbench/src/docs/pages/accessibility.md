---
id: accessibility
title: Accessibility
group: Customizing
order: 83
summary: Screen reader support (VoiceOver), reaching the title bar's and status bar's widgets from the keyboard, sounds for events, and zoom.
---
OxIDE describes every control to the system's accessibility services, so a screen reader such as VoiceOver can read the window: buttons and fields by name, lists and trees row by row, the editor as a text area with its lines. This page covers the settings and keys that help when you work with a screen reader or from the keyboard alone.

## Screen reader support

Turn on **Support screen readers** in Settings ▸ Appearance & Behavior ▸ Accessibility when you use VoiceOver or another screen reader. While it's on:

- **Hover tooltips don't show** for buttons and other widgets: the screen reader reads each one's name instead, and a tooltip popping up under the mouse would only interrupt it.
- **Events play sounds.** Turning it on gives every event that has no sound yet one of the system's: a run or tests finishing (Glass) or failing (Basso), the debugger stopping (Ping), an agent finishing (Hero) or asking for something (Tink). Change or silence any of them on the Sounds page (see [Alert sounds](doc:appearance#alert-sounds)).

When OxIDE starts while VoiceOver is running and screen reader support is off, a notification offers to turn it on: **Enable**, or **Don't Ask Again** (which clears **Offer screen reader support when a screen reader is running** on the same settings page).

## The title bar and status bar from the keyboard

The widgets in the title bar and the status bar aren't in the usual Tab order, as in IntelliJ. To reach them:

- {{action:ide.focusMainToolbar}} ({{keys:ide.focusMainToolbar}}) puts the keyboard focus on the title bar's first widget: the project, then the Git branch, the profile, the run configuration, Run, Debug and Stop, and the settings gear.
- {{action:ide.focusStatusBar}} ({{keys:ide.focusStatusBar}}) does the same for the status bar: the breadcrumbs, background tasks, language services, and the file's line ending, encoding, indent and other buttons.

A blue frame shows which widget has the focus, and a screen reader reads its name. Then:

- **Tab** or **→** moves to the next widget and **Shift+Tab** or **←** to the one before, wrapping around at the ends;
- **Enter** or **Space** activates it, as a click does (its popup opens, or Run runs);
- **Esc** returns the focus to where it was: the editor or the tool window you were in.

Clicking anywhere else ends it too. On a Mac keyboard without Page Up and Page Down keys, press Fn with ↑ or ↓ for them. To use other keys, change these actions on the [Keymap](doc:keymap) page.

## Seeing more

- **Zoom IDE** and the UI font make everything larger (see [Zoom IDE and the UI font](doc:appearance#zoom-ide-and-the-ui-font)).
- {{action:editor.increaseFontSize}} and {{action:editor.decreaseFontSize}} change the editor's font size, as the mouse wheel and a pinch can (see [Zooming the editor font](doc:appearance#zooming-the-editor-font)).
- The [colour scheme](doc:appearance#editing-colours-in-settings) can be edited to raise contrast.
