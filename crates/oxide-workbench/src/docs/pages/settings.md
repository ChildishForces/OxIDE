---
id: settings
title: Settings
group: Customizing
order: 80
summary: How to open the Settings window, find a setting, choose whether it applies everywhere or to one project, and edit settings.toml by hand.
---
OxIDE's settings live in one window, laid out as IntelliJ's: a searchable tree of pages on the left and the chosen page on the right. Every setting can also be written by hand in a plain `settings.toml` file. For a list of every setting with its key and default, see the [settings reference](doc:reference-settings).

## Opening the Settings window

![The Settings window on Appearance: pages on the left, the page's settings on the right](screenshot:settings)

- Choose **OxIDE ▸ Settings…** or press {{action:ide.settings}}.
- Or click the gear at the right of the title bar ("IDE and Project Settings") and choose **Settings…**. Its **Theme ▸ Appearance…** and **Keymap ▸ Configure Keymap…** rows open the window at the Appearance and Keymap pages.

The Settings window is a window of its own, not a modal dialog: the IDE stays usable behind it, and pressing {{keys:ide.settings}} again brings it to the front. It remembers its size, its position and the width of its sidebar.

## Finding a page

The sidebar holds the tree of pages, grouped as in IntelliJ: **Appearance & Behavior**, **Keymap**, **Editor**, **Plugins**, **Components**, **Version Control**, **Languages & Frameworks** and **Tools**.

- Click a page, or move through the tree with the arrow keys: ↑ and ↓ select, ← collapses a group or goes up to it, → expands a group or goes into it. Home, End, Page Up and Page Down work too.
- A group with no settings of its own shows a short description and links to the pages under it.
- A page whose settings you've changed but not applied is shown in blue in the tree.
- **Back** and **Forward** in the page's header step through the pages you've visited.

Pages for a language or a language's profile appear under **Languages & Frameworks**. A profile's pages are only there while that profile is active (see [Languages and profiles](doc:languages-and-profiles)).

## Searching settings

Type in the search field at the top of the sidebar. The tree keeps only the pages whose text contains every word you typed (their titles, settings, help text and sections), with their groups open and the matching words highlighted. On the page, the settings the search found are tinted.

![Settings with "font" searched: the pages that match, and their matching settings highlighted](screenshot:settings-search)

- The window picks a page for you: one titled exactly as your search, else one whose title starts with it, else the page you were on if it matched, else the first match.
- ↑ and ↓ in the search field move through the tree, so you can search and pick without the mouse.
- Escape clears the search; pressing it again closes the window.

## Changing a setting

Each setting is a checkbox, a number field, a text field, a pop-up menu or a list, with a line of help under it where it needs one. A number outside its allowed range is marked with the range it must be in, and isn't used until you correct it.

### Lists

A setting that holds several values (folders, for example) is a list, with a toolbar over its rows:

| To | Do this |
|---|---|
| Add a row | Click **+** or press {{keys:editor.generate}}. A list of folders asks for one in the system's folder panel and shows it as `~/…` under your home folder; a list of text adds an empty row to type in. A row that's already there is selected instead. |
| Remove rows | Select them and click **−**, or press Delete (⌫ or ⌦). |
| Change a row | Double-click it, select it and click **Edit**, or press Enter. Type, then press Enter to keep it, or Escape to leave it as it was. In a list of folders, this is how you type a path, such as `~/Development`. |
| Select | Click a row, {{keys:moveUp}} and {{keys:moveDown}}; ⌘-click adds a row to the selection or takes it away, ⇧-click and Shift with the arrow keys select a range, and {{keys:selectAll}} selects every row. |

In `settings.toml`, a list is an array: `locations = ["~/Development", "~/work"]`.

Some choices are found on your computer when the page opens (installed toolchains, for example). A value that's no longer found is kept and shown as "⚠ Not found: …" so you can see what it was.

Some settings take effect as soon as you apply them everywhere at once: themes, compact mode, fonts, the minimap. Changes to a language server's settings restart that server.

## Help for a page

**? Help** at the bottom of the Settings window opens this documentation at the section about the page you're on.

## Apply, OK, Cancel and Reset

Your edits in the window are a draft until you apply them:

| Button | What it does |
|---|---|
| **Apply** | Saves and applies your edits, and keeps the window open. Only enabled while there's something to apply. |
| **OK** | Saves and applies your edits, and closes the window. |
| **Cancel** | Closes the window and throws your edits away. Escape (with no search), closing the window, or {{keys:editor.closeTab}} do the same. |
| **Reset** | Shown in the page's header while the page has edits: puts that page back to what was last applied. |

On macOS the buttons are in the order Cancel, Apply, OK.

## Global and project settings

Settings normally apply to every project. Some can be set differently for one project: the indent, whether Git fetches when the project opens, a language's build checks, the active profile, and other settings that depend on the project.

On a page with such settings, while a project is open, the header has a **Global | This project** switch:

- **Global** edits the values every project uses unless it has its own.
- **This project** shows only the settings a project can override, and edits this project's values. A value you set here wins over the global one for this project.

A note under the header says where your edits will be saved. The switch starts on **This project** if the project already has its own values on that page.

Beside the switch, **Copy to This project** (on Global) or **Copy to Global** (on This project) copies the page's values to the other side and shows it, as IntelliJ's code style schemes' Copy to Project and Copy to IDE do. Copying to Global takes the values the project uses, its own and those it inherits. Nothing is saved until you click **Apply** or **OK**.

Project values are kept with OxIDE's remembered state for the project, in its data folder, not in the project's own files, so they aren't committed with your code.

## Restoring the defaults

**File ▸ Manage IDE Settings ▸ Restore Default Settings…** puts every setting back to its default (the theme, the keymap and your changes to it, live templates: everything in `settings.toml`) and restarts. Your settings are kept first in a backup beside the file, `settings.<number>.bak.toml`; rename it back to `settings.toml` to return to them. Your own themes, plugins and projects aren't touched.

## Invalidating caches

If search results or downloaded information seem stale, **File ▸ Invalidate Caches…** clears what you choose and restarts: the project's Find in Files index, downloaded caches (JSON schemas, documentation, packages, compiled plugins), and, if you tick it, the project's Local History. They're built again as you work.

## Editing settings.toml

Every global setting is stored in `settings.toml` in OxIDE's data folder:

| System | Folder |
|---|---|
| macOS | `~/Library/Application Support/OxIDE` |
| Linux | `$XDG_DATA_HOME/oxide`, or `~/.local/share/oxide` |
| Windows | `%APPDATA%\OxIDE` |

Click **Edit settings.toml** at the bottom left of the Settings window to apply your edits, close the window and open the file in an editor.

The file holds only the settings you've changed from their defaults, as TOML tables named by the first parts of each setting's key. For example, `editor.font.size` and `editor.minimap` are written as:

```toml
[editor]
minimap = false

[editor.font]
size = 14
```

- OxIDE watches the file: save it and the change applies straight away, as if you had changed it in the window.
- If the file can't be read (a TOML syntax error, say), OxIDE keeps the values it had and says what's wrong in the status bar.
- Keys OxIDE doesn't recognize are kept, so a setting from a plugin or language that isn't installed right now isn't lost.
- Keyboard shortcuts you've changed are kept here too, under `[keymap]` (see [Keymap](doc:keymap)), and your live templates under `live_templates` (see [Live templates](doc:live-templates)).

The keys and defaults of every setting are in the [settings reference](doc:reference-settings).

## Settings that are also commands

A few settings have a menu command or action as well, which changes the same setting:

| Setting | Also changed by |
|---|---|
| **Editor ▸ General ▸ Show the minimap** | **View ▸ Minimap** ({{action:editor.toggleMinimap}}) |
| **Appearance & Behavior ▸ Appearance ▸ Compact mode** | **View ▸ Appearance ▸ Compact Mode** ({{action:ide.toggleCompactMode}}) |
| **Appearance & Behavior ▸ Appearance ▸ Theme** | the gear's **Theme ▸** menu |
| **Languages & Frameworks ▸ Profile** (per project) | the profile picker in the title bar |

## Other pages in Settings

- **Appearance & Behavior ▸ System Settings ▸ Reopen projects on startup** (on by default): opened with no folder, OxIDE reopens the projects that were open when it last quit, each window where it was, else the last project. Turn it off to see the welcome screen with your recent projects instead.
- **Appearance & Behavior ▸ System Settings ▸ Open project in** (Ask by default): where a project you open from a project's window goes. **New window** keeps both open; **This window** closes the open project (saved) and opens the new one in its place. See [Opening projects](doc:getting-started).
- **Build, Execution, Deployment ▸ Trusted Locations**: folders whose projects open trusted. See [Project security and Safe Mode](doc:project-security#trusted-locations).
- **Build, Execution, Deployment ▸ Environment Variables** (per project): variables for everything OxIDE runs for the project. See [Run configurations](doc:run-configurations#the-projects-environment-variables).
- **Keymap**: your keyboard shortcuts. See [Keymap](doc:keymap).
- **Editor ▸ Live Templates**: the abbreviations that expand with Tab, and your own. See [Live templates](doc:live-templates#making-and-changing-templates).
- **Plugins**: the installed plugins. See [Plugins](doc:plugins).
- **Components**: each language's bundle of tools (language servers, debuggers, and the runtimes they need), which OxIDE can install for you. See [Installing servers and tools](doc:languages-and-profiles#installing-servers-and-tools).
- **Appearance & Behavior ▸ Appearance** and **Sounds**: see [Appearance](doc:appearance).
- **Appearance & Behavior ▸ Scopes** and **File Colors**: the project's scopes and the colors of files in them. See [Scopes and file colors](doc:scopes).
- **Editor ▸ File Types ▸ Ignored files and folders**: names left out everywhere. See [Ignored files and folders](doc:project-view#ignored-files-and-folders).
- **Advanced Settings ▸ Run/Debug ▸ Confirm rerun with process termination** (on by default): running a configuration again while it runs asks first, unless it allows multiple instances. See [Run configurations](doc:run-configurations).
- **Tools ▸ External Tools**: programs you run on your files from the Tools menu. See [External tools](doc:external-tools).
- **Tools ▸ Diff & Merge ▸ External Diff Tools**: a diff or merge program of your own. See [Using another diff or merge tool](doc:git#using-another-diff-or-merge-tool).

## The HTTP proxy

**Appearance & Behavior ▸ System Settings ▸ HTTP Proxy** chooses the proxy OxIDE's own requests go through: downloads of servers and tools, schemas, the HTTP Client, GitHub, plugins and pages it fetches.

- **Auto-detect proxy settings (from the environment)**, the default: the `https_proxy`, `http_proxy`, `all_proxy` and `no_proxy` variables, as curl reads them. Proxy auto-configuration (PAC) files aren't read.
- **No proxy**: always connect directly.
- **Manual proxy configuration**: an **HTTP** or **SOCKS** proxy's **Host name** and **Port number**, and **No proxy for**, the hosts reached directly (`example.com` covers its subdomains too). If the proxy needs a login, fill in **Login**, click Apply, then **Set Password…**: the password is kept in the system's keychain (or only until OxIDE quits, if **Passwords** says not to save them).

**Check Connection…** asks for an address and fetches it through the proxy, saying whether it worked.

Programs OxIDE starts (git, language servers, builds) keep their own proxy settings: the environment and their configuration files.
- **Advanced Settings ▸ IDE ▸ Duration of storing changes in Local History** (5 days by default; 0 turns it off). See [Local History](doc:local-history#keeping-and-limits).
