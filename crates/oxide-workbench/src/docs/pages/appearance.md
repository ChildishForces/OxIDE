---
id: appearance
title: Appearance
group: Customizing
order: 81
summary: Themes (built-in and your own, edited in Settings, and following the system), Zoom IDE and the UI font, compact mode, the editor's font, the minimap and other display options, and alert sounds.
---
This page covers how OxIDE looks and sounds: its theme, its density, the editor's font, and the small display options that go with them. Everything here applies at once, in every window, without a restart.

## Switching theme

OxIDE has these built-in themes:

- **Dark** (the default): IntelliJ's Islands Dark, a little darker, with Material Theme Ocean's code colors.
- **Light**: IntelliJ's Islands Light, with IntelliJ Light's editor colors.
- **Darcula**: IntelliJ's classic dark theme, grayer than Dark.
- **IntelliJ Light**: the classic light theme, with gray panels and a white editor.
- **High Contrast**: black and white with strong borders and bright colors, for low vision.

Plugins can add themes too (see [Plugins](doc:plugins)), and your own themes are listed after these.

To switch, either:

- click the gear at the right of the title bar and choose a theme under **Theme ▸** (the one in use is checked), or press {{action:ide.quickSwitchScheme}} (**View ▸ Quick Switch Scheme**) for the same menu from the keyboard, which also switches the [keymap](doc:keymap) and the view mode, or
- open **Settings ▸ Appearance & Behavior ▸ Appearance** and choose a **Theme** ({{action:ide.settings}}).

The whole IDE changes live: every window, syntax colors, the terminal and the run console.

### Following the system's appearance

Turn on **Sync with OS** in the same settings, and OxIDE uses **Preferred light theme** (Light) while macOS is light and **Preferred dark theme** (Dark) while it's dark, switching as the system does (including macOS's automatic day and night). The **Theme** setting applies again once you turn syncing off.

## Zoom IDE and the UI font

**View ▸ Zoom IDE** has **Zoom In IDE**, **Zoom Out IDE** and **Reset IDE Zoom**. They make everything bigger or smaller at once (menus, tool windows, the editor, popups), as a browser zooms a page, in steps from 80% to 250%. The step is the **Zoom IDE** setting in **Settings ▸ Appearance & Behavior ▸ Appearance**, kept until you change it.

**UI font** in the same settings sets the font of menus, tool windows and the rest of the UI (the editor has its own; see [The editor font](doc:appearance#the-editor-font)). Its default is Inter, which comes with OxIDE. Its list shows each font in itself, as do the editor's and the console's font lists. To make the UI's text bigger, zoom the IDE.

## Editing colors in Settings

**Settings ▸ Editor ▸ Color Scheme** edits the theme in use without writing a file by hand:

- **The list** has every code color (**Syntax ▸ keyword**, **Syntax ▸ comment**, …) and then every color of the editor and UI (**Editor ▸ selection**, **UI ▸ background**, …), each with a swatch. Type in **Search colors** to narrow it.
- **The selected color:** click its swatch to choose a color (with its alpha). For code colors, turn on **Bold**, **Italic**, **Underline** or **Strikethrough**. **Use the Base Scheme's** takes back the color of the theme yours started from.
- **The preview** at the bottom shows code in the theme as it is now. Every change shows at once, in the whole IDE.
- **Built-in themes** aren't changed: your first change to Dark or Light makes a copy, **Dark copy**, which becomes the theme in use and gets the change.
- **The scheme's buttons:** **Duplicate…** copies the theme in use as one of yours. For your own themes, **Rename** gives it the name in **Name**, **Restore Defaults** takes back every change (it's the theme it started from again), and **Delete** removes it and goes back to Dark or Light.
- **Import Scheme…** reads an IntelliJ color scheme (`.icls`, as IntelliJ's own Export writes it) or an OxIDE theme file (`.toml`) and makes it one of your themes, then uses it. An IntelliJ scheme's editor colors (caret, selection, line numbers, change markers, errors and warnings, search results) and its code colors (keywords, strings, comments, functions, types and so on, with bold and italic) come over; the rest is the built-in theme nearest the scheme's own parent (Darcula, IntelliJ Light, High Contrast, else Dark or Light).
- **Export Scheme…** saves the theme in use as an `.icls` file, which IntelliJ's **Import Scheme** reads.

Each of your themes is a file in the `themes` folder (see below), with only what you changed in it. Comments you wrote in a theme file by hand don't survive editing it here.

### Semantic highlighting

**Settings ▸ Editor ▸ General ▸ Semantic highlighting: a color for each local variable and parameter** (off by default) gives each local variable and parameter a color of its own, from its name: the same name always the same color, so you can follow one through a function at a glance. It works where the file's language server tells locals and parameters apart. The eight colors are the scheme's `variable.rainbow.1` to `variable.rainbow.8`, which you can change on the Color Scheme page.

## Making your own theme

Your own themes are TOML files in a `themes` folder beside `settings.toml`, in OxIDE's data folder (on macOS, `~/Library/Application Support/OxIDE/themes`; see [Settings](doc:settings#editing-settingstoml) for the other systems). Each file's `name` is what the theme is listed as; your themes are listed after the built-in ones, in the gear's **Theme ▸** menu and in Settings (there with "(custom)" after their name).

The easiest start is a theme that extends a built-in one and changes only what you want:

```toml
name = "My Dark"
extends = "Dark"

[ui]
background = "#1e1f22"

[syntax]
keyword = "#cf8e6d"
"comment.documentation" = { color = "#5f826b", italic = true }
```

- **`extends`** names the theme to start from (a built-in one or another of yours). Without it, start from a full copy of a built-in theme, which lists every key a theme can set.
- **`dark`** (`true` or `false`) says whether it's a dark theme; a theme that extends another takes its value.
- **Colors** can be `"#rrggbb"`, `"#rrggbbaa"`, `"rgba(r, g, b, a)"`, the name of a color in the file's `[palette]` table, another key's color (`"ui.background"`), or `{ color = "…", alpha = 0.5 }`.
- **`[syntax]`** sets the code's colors by highlight name (`keyword`, `string`, `comment`, `function`, `type`, …), each a color or a style such as `{ color = "#9876aa", italic = true }` or `{ bold = true }`.
- **`[icons]`** swaps colors in the bundled icons (`"#ced0d6" = "#6c707e"`).
- A theme with the same name as a built-in one (for example `name = "Dark"`) replaces it.

OxIDE watches the folder: save a theme file and, if it's the theme in use, the change shows at once. Problems in a file (an unknown key, a color it can't read) are reported in a notification, and the rest of the theme still loads.

## Compact mode

Compact mode is IntelliJ's compact density: a lower title bar, smaller tool window buttons and icons, smaller toolbar buttons and run widget, narrower gaps and corners between panels, and shorter tree rows.

Turn it on or off with **View ▸ Appearance ▸ Compact Mode** ({{action:ide.toggleCompactMode}}) or **Settings ▸ Appearance & Behavior ▸ Appearance ▸ Compact mode**. It's off by default and switches live.

## Dates and times

Dates in the Git log, History, Local History and elsewhere show as `Today 14:02`, `Yesterday 09:30`, then `22/11/2026`; recent commits as `5 minutes ago`. **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Date Formats** sets your own **Date format** and **Time format** (Java's letters: `yyyy-MM-dd`, `MMM d, yyyy`, `HH:mm:ss`, `h:mm a`), and **Use pretty formatting** off shows the date and time always. Formats you leave empty come from your region (below).

## Language and region

In **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Language and Region**:

| Setting | Default | What it does |
|---|---|---|
| **Language** | The system's | The language OxIDE's menus, actions, dialogs, settings and documentation are shown in. OxIDE comes in **English (US)** and **English (UK)**, which spells words as British English (`colour`, `organise`, `centre`, `cancelled`); a language pack adds another. **The system's** is your computer's preferred language when there's a pack for it, English (UK) when it's British, Irish, Australian, New Zealand or another English spelled as British, and English (US) otherwise. **Pseudo-localized (for testing)** shows English accented, a third longer and in brackets, to check that text fits and to spot text that isn't translated. A change takes effect the next time OxIDE starts. |
| **Region** | The system's | Where you are, for the dates' and times' formats: United States (`MM/dd/yyyy`, `h:mm a`), United Kingdom and Ireland (`dd/MM/yyyy`, `HH:mm`), Europe, Canada, Japan, ISO 8601 (`yyyy-MM-dd`) and others. Date Formats' own patterns win. |

### Language packs

A language pack is a TOML file in the `languages` folder beside `settings.toml` (or a plugin's). It gives the language's code and name, then each English text, whole, with its translation:

```toml
language = "de"
name = "Deutsch"

[messages]
"Find in Files" = "In Dateien suchen"
"Delete {name}?" = "{name} löschen?"
"{n} file" = { one = "{n} Datei", other = "{n} Dateien" }
```

`{name}` in a text is a value filled in when it's shown; keep it in the translation. A text with a count gives each plural form the language has (`zero`, `one`, `two`, `few`, `many`, `other`; `other` is needed). Text a pack doesn't have stays in English, and a pack with the same code as a plugin's replaces it.

A pack for another English needn't list whole texts: a `[words]` table respells words wherever they appear, keeping their capitals, in any text its `[messages]` don't have. Words in code (in backticks, file names, settings' keys) are left alone. English (UK) is such a pack, built in; one with the code `en-GB` replaces it.

```toml
language = "en-AU"
name = "English (Australia)"

[words]
color = "colour"
organize = "organise"
```

To find the text still to translate, start OxIDE from a terminal with `OXIDE_I18N_MISSING=missing.txt`: each text shown that the chosen language has no translation for is written to that file, a line each.

## The editor font

In **Settings ▸ Editor ▸ Font**:

| Setting | Default | What it does |
|---|---|---|
| **Font** | Default (JetBrains Mono) | The editor's font, from the fixed-pitch fonts installed on your computer. |
| **Fallback font** | none | Where characters the font lacks come from, before JetBrains Mono and Menlo. |
| **Enable ligatures** | on | Joins pairs such as `->` and `!=` into one symbol, where the font has them. |
| **Font size** | 13 | 8 to 32. |
| **Line height (px)** | 20 | 12 to 48. Keep it at least a little more than the font size. |

They apply to every editor, diff views included, and to the Run, Debug, Build and Services consoles unless **Use a console font instead of the editor's** (Console, on the same page) gives those their own font, size and line height. The Terminal has its own (see [Terminal](doc:terminal)).

### Zooming the editor font

{{action:editor.increaseFontSize}} and {{action:editor.decreaseFontSize}} make every editor's font a point bigger or smaller, and **View ▸ Reset Font Size** puts it back to the size in Settings. With **Settings ▸ Editor ▸ General ▸ Change font size with ⌘ + mouse wheel and pinch** (on), holding ⌘ while you scroll, or pinching on a trackpad, does the same. The status bar shows the new size. Zooming stays within 6 to 72 points and lasts until you reset it or quit.

## The minimap

Editors show a minimap between the text and the scrollbar: each line drawn small, in its syntax colors, with a lighter slider over the lines in view. Drag the slider to scroll, or click elsewhere in the minimap to jump there.

Hide or show it in every editor with **View ▸ Minimap** ({{action:editor.toggleMinimap}}) or **Settings ▸ Editor ▸ General ▸ Show the minimap** (on by default).

## Other display options

In **Settings ▸ Appearance & Behavior ▸ Appearance**:

| Setting | Default | What it does |
|---|---|---|
| **Show breadcrumbs in the status bar** | on | The path to the code at the caret, at the left of the status bar. |
| **Show scrollbars** | on | Scrollbars where content is taller or wider than its view. Off hides them; the editor's error stripe stays. |
| **Remember each tool window's size** | on | Each tool window keeps the width or height you last gave it: when another tool window opens in the same place, the place glides to that window's size. Off: a place keeps one size, whichever tool window it shows. See doc:tool-windows#the-six-places. |
| **Show indent guides in trees** | off | A faint vertical line down each level of the Project, Structure and other tool windows' trees. |
| **Blur the edges of tool windows' content (experimental)** | off | Content scrolls under a blurred title and blurs at the bottom while there's more below. Off: a hairline under the title once you've scrolled. |

In **Settings ▸ Editor ▸ General**:

| Setting | Default | What it does |
|---|---|---|
| **Caret blinks** | on | Whether the editor's caret blinks. |
| **Show line numbers** | on | The numbers in the editor's gutter. |
| **Show whitespaces** | off | A faint dot for each space and a line for each tab. |
| **Show special characters** | on | Characters that show nothing or look like a space are drawn as small chips with their names: `ZWSP` (zero-width space), `ZWJ` and `ZWNJ` (joiners), `NBSP` (non-breaking space), `SHY` (soft hyphen), `LRM`, `RLM`, `LRO`, `RLO`, `LRI`, `RLI`, `FSI`, `PDI` and the like (text direction marks, which could otherwise reorder what you see), `ZWNBSP` (a byte order mark), `WJ` and others. The caret steps over a chip as over one character. |
| **After the caret's line, show** | Its problem | What's written after the line the caret is on. **Its problem**: the message of the error or warning on it (see [Problems in the editor](doc:code-actions#problems-in-the-editor)); rest the mouse on the underline for all of it. **Its Git blame**: who last changed the line, when, and the commit's message (see [Inline blame](doc:git#inline-blame)). **Nothing**. |
| **Show method separators** | off | A line over each function and type, where the file's language has a grammar. |
| **Show the right margin** | on | A vertical guide at **Right margin (columns)** (120). |
| **Show sticky lines** | on | The first lines of the blocks you're inside stay at the top of the editor as you scroll. |
| **Sticky lines at most** | 5 | How many sticky lines can stack up (1 to 10). |
| **Soft-wrap these files** | `*.md; *.txt; *.rst; *.adoc` | Files that open with long lines wrapped, as name patterns separated by `;`. **View ▸ Soft-Wrap** turns wrapping on or off in one editor. |

**Settings ▸ Editor ▸ Inlay Hints ▸ Show inlay hints** (on) shows types and parameter names from the language server in the code.

## Alert sounds

OxIDE can play a sound when something you may be waiting for happens. In **Settings ▸ Appearance & Behavior ▸ Sounds**, under **Play a sound when**, choose a sound (or **None**, the default) for each of these:

- **AI agent finished its queue**: a coding agent finished its turn with nothing left to do.
- **AI agent asks for permission**: a coding agent wants to use a tool that needs your approval.
- **AI agent's plan is ready for review**: a coding agent in plan mode has finished its plan and waits for you to accept it or ask for changes.
- **AI agent asks a question**: a coding agent asks you to choose or answer something.

The plan and question events start as **Same as permission requests**, so they play whatever you chose for permission requests; choose another sound, or **None**, to tell them apart.
- **Run finished** and **Run failed**: a run ended with exit code 0, or with another code.
- **Tests passed** and **Tests failed**: a test run ended with every test passing, or with failures.
- **Debugger stopped at a breakpoint or exception** (not after a step).
- **An error notification**, **A warning notification** and **Another notification**: a notification shows, by its kind.

Under **Line status: play a sound when**, sounds for the line the caret moves to, which help when you can't see the editor's marks (IntelliJ's line status sounds): **The caret's line has an error**, **…has a warning**, **…has a breakpoint**, **…has a change** (since the last commit) and **…is a folded region**. These play while you work in the window, even with **Only while OxIDE is in the background** on. Turning on screen reader support gives them sounds.

The choices are your system's sounds; choosing one plays it so you can hear it. On macOS, sounds you put in `~/Library/Sounds` are offered too.

Under **Options**:

- **Volume (%)**: 70 by default.
- **Only while OxIDE is in the background**: no sounds while you're working in OxIDE's window (off by default).
