# GAPS: OxIDE against RustRover's documentation

**What this is:** a review of every page of RustRover's help (<https://www.jetbrains.com/help/rust/getting-started.html>), against what OxIDE has on `phase-4` as of 2026-11-29.

**How it was made:**
- **The source:** all 423 entries of the help's table of contents were fetched (409 distinct pages; the rest are links outside the help or repeats) and turned into text.
- **The comparison:** eight reviewers each took a group of sections and checked every feature against OxIDE's user docs, `docs/decisions.md` and the code before calling it missing.
- **Each gap gives:** what RustRover does, OxIDE's state (`Missing`, or `Partial` with what exists and a reference), an importance for a daily Rust IDE (High / Medium / Low), and the help page it comes from (relative to `https://www.jetbrains.com/help/rust/`).
- **Each section ends** with what was checked and is already covered.
- **Caveat:** importance is the reviewers' judgement, for you to re-rank.

| Section | High | Medium | Low | Total |
|---|---|---|---|---|
| 1. Getting started, Configure the IDE, Plugins, CLI, Reference | 4 | 33 | 71 | 108 |
| 2. Manage Rust projects, Build/run/debug, Testing | 2 | 38 | 49 | 89 |
| 3. Work with source code | 12 | 44 | 77 | 133 |
| 4. Version control | 14 | 41 | 47 | 102 |
| 5. Supported languages (JSON, HTML, Markdown, XML, JS/TS, CSS) | 3 | 17 | 48 | 68 |
| 6. Integrated tools (terminal, REPL, Axum, HTTP client) and Deployment | 1 | 17 | 21 | 39 |
| 7. AI, Remote development, Dev Containers | 3 | 16 | 26 | 45 |
| 8. Database tools and SQL | 1 | 16 + 6 low–medium | 27 | 50 |
| **All** | **40** | **~234** | **~366** | **634** |

Some gaps appear in more than one section, because the help repeats them: format on save, F2, macro expansion, Build, font family. The High list below counts each once.

## The High gaps, deduplicated

**Editing**
- **Brackets and quotes don't auto-close.** No `}` on Enter, and no raw-string `#` pairs (§3).
- **No symbol highlighting.** Other uses of the symbol at the caret aren't highlighted (`textDocument/documentHighlight`) (§3).
- **No Next / Previous Highlighted Error.** There's no F2 / ⇧F2; F2 is the debugger's Set Value (§1, §3).
- **No Last Edit Location.** ⇧⌘⌫ was kept free for it in D-507 (§3).
- **No live templates.** No `p`, `fmt`, `tfn`, `for`… and no Insert Live Template (⌘J) (§3).
- **No editor font family choice** (§1, §3).

**Rust and code intelligence**
- **No Expand Macro.** rust-analyzer's `expandMacro` is unused (§1, §3).
- **No Call Hierarchy** (§3).
- **No Refactor This popup or dedicated refactorings.** Extract, Inline, Change Signature and Move are reachable only through ⌥⏎ (§3).
- **No format on save, no Actions on Save, no rustfmt settings page.** ⌥⌘L only (D-124) (§1, §3).
- **Agents lack code-intelligence tools.** OxIDE's MCP server offers no problems, symbols, rename, format, build or call-hierarchy tools (§7).
- **No SQL injected into Rust strings.** sqlx's `query!` and Diesel's queries get no SQL editing (§8).

**Build, run, debug**
- **No Build Project action** (⌘F9) (§1, §2).
- **No break on panic in the Rust debugger** (§2).

**Version control**
- **No partial commits** (hunks and lines), and no staging-area mode.
- **No commit checks** (rustfmt, analysis, TODO) before committing.
- **No Push dialog** to review commits first, and no force push with lease.
- **No interactive rebase.**
- **The log has no commit context menu:** no cherry-pick from it, no Undo Commit, no Revert Commit, no Reset Current Branch to Here.
- **No file history** (Show History).
- **No Compare with Revision / Branch / Tag** for a file or folder.
- **No stash UI.**

**Markdown**
- **No headings** in Structure, File Structure or breadcrumbs, and no section folding.
- **No help with links to files and headings:** no completion, navigation, Find Usages or Rename.
- **The preview leaves out** images, block quotes, task lists and raw HTML.

**AI and remote**
- **No inline AI code completion.**
- **No remote development over SSH.**

**Sections the help doesn't cover:**
- The reviewers found no pages on TOML, YAML, shell, Dockerfiles, regular expressions, Docker, Kubernetes, a profiler, TODO, bookmarks, Perforce, SVN, Mercurial or Local History in this help. These areas weren't assessed beyond passing mentions.
- In passing they noted these missing: CSS colour swatches and picker, Emmet, running `.http` requests, and scratch files.

**Open questions from the review:**
- Postfix completion is marked Partial on inference: rust-analyzer's `.if` and `.match` probably work through completion edits, but weren't run.
- Inlay hints for JS/TS may not show, because their servers start with empty settings. Not checked live.
- Whether the editor saves your files atomically wasn't found recorded either way.

---


## 1. Getting started, Configure the IDE, Plugins, CLI, Get help, Reference

Sources: `00-Getting_started.txt`, `01-Configure_the_IDE.txt`, `14-Plugins.txt`, `15-Command_line_interface.txt`, `16-Get_help.txt`, `17-Reference.txt`. I checked each against OxIDE's user docs (`crates/oxide-workbench/src/docs/pages/*.md`, `crates/oxide-lang-rust/docs/profile-rust.md`, `docs/plugins.md`), `docs/decisions.md`, `PLAN.md`, the action ids registered in `crates/` (`Action::new(..)`), the setting keys in `oxide-workbench`, and `oxide-app`'s argument parser.

#### Install, first run and updates

- **Import settings from another IDE or VS Code**: on first launch (or later from a ZIP), RustRover imports the keymap, theme, plugins and recent projects from JetBrains IDEs or VS Code. OxIDE: `Missing`. Importance: Medium. `run-for-the-first-time.html`, `how-to-move-to-rustrover-from-vs-code.html`, `how-to-move-to-rustrover-from-another-jetbrains-ide.html`
- **Welcome screen "Customize" pane**: pick the colour theme, Sync with OS, accessibility options and keymap from the welcome screen; "All settings" sets the defaults for new projects. OxIDE: `Partial`: the welcome screen has recent projects, New Project, Open and Clone (getting-started.md, "The welcome screen"), but no Customize pane. Importance: Low. `run-for-the-first-time.html`
- **IDE update checks and What's New**: RustRover checks for new versions, applies patch updates and restarts, and shows a What's New tab after an update (Help ▸ Check for Updates). OxIDE: `Missing`. D-375's test-build notes say "There's no auto-update yet", and PLAN.md §2 lists auto-update as later work. Importance: Medium. `update.html`
- **Project trust / Safe Mode**: the first time a project opens, RustRover asks whether to trust it. "Preview in Safe Mode" opens it without running build scripts, tooling or run configurations. OxIDE: `Partial`: only plugins' language servers are behind a consent prompt (docs/plugins.md; D-379, `consent.json`). A project's own `build.rs`, proc macros (through rust-analyzer) and Cargo sync run without asking. Importance: Medium. `quick-start-guide-rustrover.html`
- **Remote development / WSL**: run the IDE backend on a remote host, in a container or in WSL, with a thin client. OxIDE: `Missing`. Importance: Low (macOS first). `installation-guide.html`, `run-for-the-first-time.html`
- **Learn tab (JetBrains Academy Rust courses)**: in-IDE Rustlings-style courses. OxIDE: `Missing`. Importance: Low. `run-for-the-first-time.html`

#### Quick start guide (the Rust workflow)

- **More project templates and toolchain setup in New Project**: New Project picks the toolchain and stdlib location (and offers to download rustup), with binary, library, proc-macro (cargo-generate) and WebAssembly (wasm-pack template) templates. OxIDE: `Partial`: Binary and Library templates written as `cargo new` would write them (profile-rust.md "New Rust projects"). There's no toolchain picker, rustup download, proc-macro or wasm template, and no cargo-generate. Importance: Medium. `quick-start-guide-rustrover.html`
- **Expand macro**: shows the recursive expansion of the macro at the caret (Alt+Enter / action). OxIDE: `Missing` as a feature. D-065 notes that rust-analyzer's `expandMacro` extension is reachable through the LSP client, but no action or UI uses it. Importance: High. `quick-start-guide-rustrover.html`
- **Type Info and Quick Definition**: Ctrl+Shift+P shows the type of the expression at the caret; Ctrl+Shift+I shows the definition in a popup. OxIDE: `Partial`: hover and Quick Documentation (`editor.quickDocumentation`) show types. There's no Expression Type action and no Quick Definition popup (no such action ids). Importance: Medium. `quick-start-guide-rustrover.html`
- **Inspections widget and per-file highlighting level**: an editor-corner widget summarises a file's problems and sets its highlighting level (none / syntax / all problems). OxIDE: `Partial`: the status bar shows the problem count (getting-started.md "The status bar") and Problems lists them. There's no per-file highlighting level. Importance: Low. `quick-start-guide-rustrover.html`, `performance-tuning-tips.html`
- **Borrow-checker lifetime visualisation**: when the on-the-fly linter reports a borrow error, clicking the variable draws its lifetime. OxIDE: `Missing`. Clippy/check on save exists (profile-rust.md "Clippy on save"). Importance: Low. `quick-start-guide-rustrover.html`
- **Rustfmt settings and Reformat File options**: a Rustfmt settings page (use rustfmt or the built-in formatter, run rustfmt on save, extra arguments), and a Reformat File dialog (⌥⇧⌘L) with scope options. OxIDE: `Partial`: Reformat Code goes through the language server, whole file or selection (code-actions.md "Reformatting code"). There's no rustfmt settings page, and "Saving never reformats a file", so no format on save. Importance: High. `quick-start-guide-rustrover.html`
- **Cargo tool window actions**: double-click a target to run it, toolbar buttons for Rustfmt and the external linter, and "Execute Cargo command" for any `cargo …` command. OxIDE: `Partial`: a package/target/dependency tree with filter and Sync (profile-rust.md "The Cargo tool window"). Double-click opens the target's source; there are no run, rustfmt, lint or Execute Cargo Command buttons. Importance: Medium. `quick-start-guide-rustrover.html`, `how-to-move-to-rustrover-from-vs-code.html`
- **Share in Playground**: posts the selection or file as a GitHub Gist and opens it in the Rust Playground. OxIDE: `Missing`. Importance: Low. `quick-start-guide-rustrover.html`
- **Build action**: Build (Ctrl+F9) compiles the project or the selected configuration without running it. OxIDE: `Missing`: no build action id exists. Builds happen only through run configurations; the Build tool window shows sync output (run-configurations.md). Importance: Medium. `quick-start-guide-rustrover.html`
- **Run a file or module from the Project view**: right-click a file or module in the Project view to Run, Debug or Run with Coverage. OxIDE: `Missing`: the Project view's menu has no Run items (project-view.md "The context menu"). Gutter ▶ and Run Context exist. Importance: Low. `quick-start-guide-rustrover.html`
- **Debugger memory and disassembly views**: listed as core debugger features in the quick start. OxIDE: `Missing`: debugger.md covers breakpoints, watches, evaluate, set value and run to cursor, but has no memory or disassembly view. Importance: Medium. `quick-start-guide-rustrover.html`
- **Run with Coverage and the Coverage tool window**: coverage from the gutter, the Project view or a configuration, with per-line gutter marks and a Coverage tool window. OxIDE: `Missing`. D-372 lists coverage as "Not done", and no docs page mentions it. Importance: Medium. `quick-start-guide-rustrover.html`

#### Get started with Air (coding agents)

- **Review changes with line notes sent back to the agent**: Review Code opens a review of the agent's changes; gutter notes on lines are collected ("Finish & Attach Comments") and sent with the next prompt, and the loop repeats. OxIDE: `Partial`: Review Code, the Changes sidebar, per-file diffs, Rollback and Undo exist (coding-agents.md "Reviewing and undoing changes"), but you can't leave line notes for the agent. Importance: Medium. `air-quickstart-guide.html`
- **Richer context attachments**: attach commits, skills (`$`) and folders (`@folder:`) as well as files. OxIDE: `Partial`: `@` files, selections, images and dropped files (coding-agents.md "Adding files and selections to the chat"). No commits, folders or skills. Importance: Low. `air-quickstart-guide.html`
- **Agent authorisation and provider chooser**: pick an auth source per agent (existing login, an API key with Test Connection) from the session. OxIDE: `Missing`: agents use their own login. Importance: Low. `air-quickstart-guide.html`
- **Voice input and quick-start gesture**: dictate prompts; start a request by pressing Ctrl twice. OxIDE: `Missing`. Importance: Low. `air-quickstart-guide.html`

#### Migrating from VS Code / another JetBrains IDE

- **Other predefined keymaps (VS Code, IntelliJ Classic, macOS System Shortcuts and so on) and keymaps from plugins**: OxIDE: `Missing`: "The keymap is called macOS; it's the only one so far" (keymap.md). Importance: Medium. `how-to-move-to-rustrover-from-vs-code.html`, `mastering-keyboard-shortcuts.html`, `configuring-keyboard-and-mouse-shortcuts.html`
- **Project view behaviour options**: Enable Preview Tab, Open Files with Single Click, and Always Select Opened File (autoscroll from source). OxIDE: `Partial`: there's a one-shot Select Opened File button (project-view.md "Finding the file you're editing"). No preview tab, no single-click open, no automatic follow. Importance: Medium. `how-to-move-to-rustrover-from-vs-code.html`
- **Restore Default Settings**: backs up the configuration and restarts with the defaults; settings can be re-imported from the backup later. OxIDE: `Missing`: you can only delete or edit `settings.toml` by hand. Importance: Low. `how-to-move-to-rustrover-from-another-jetbrains-ide.html`, `configuring-project-and-ide-settings.html`

#### Accessibility

- **Screen reader support**: a "Support screen readers" mode that adapts keyboard navigation, turns on sounds and disables hover tooltips; tested with NVDA, JAWS, VoiceOver and Orca. OxIDE: `Partial`: every widget exposes AccessKit accessibility (D-024), but live VoiceOver testing is still open (D-024; decisions.md's open items), and there's no screen-reader mode. Importance: Medium. `accessibility.html`
- **Sound signals for editor line marks and notifications**: sounds when the caret line has an error, warning, breakpoint, VCS change or fold, plus per-notification-group sounds. OxIDE: `Partial`: Settings ▸ Sounds covers agent, run, test and debugger events (appearance.md "Alert sounds"). Line marks and notifications have no sounds. Importance: Low. `accessibility.html`
- **Keyboard focus for the main toolbar and status bar**: ⌥PgUp and ⌥PgDn focus the title-bar widgets and status-bar widgets, Tab moves between them, and Esc returns. OxIDE: `Missing`. D-145 also records keyboard access to the breadcrumb bar as "Not yet". Importance: Medium. `accessibility.html`
- **Keyboard focus for the gutter**: ⌥⇧6 F focuses the gutter so a screen reader can read line numbers and icons (with their tooltips). OxIDE: `Missing`. Importance: Low. `accessibility.html`
- **Colour vision deficiency and contrast options**: adjust colours for red-green deficiency, contrast scrollbars, and a High Contrast theme and editor scheme. OxIDE: `Missing`: there are only Dark and Light (appearance.md), though custom TOML themes are possible. Importance: Low. `accessibility.html`, `user-interface-themes.html`, `configuring-colors-and-fonts.html`
- **Custom UI font and size**: choose the font and size for menus, tool windows and sidebars on their own. OxIDE: `Missing`: Inter is bundled and fixed (D-135); there's no UI font setting. Importance: Medium. `accessibility.html`, `configuring-colors-and-fonts.html`
- **Resize tool windows from the keyboard**: ⌃⌥⇧ arrows grow or shrink the active tool window. OxIDE: `Missing`: tool-windows.md describes only resizing with the mouse. Importance: Low. `accessibility.html`
- **Editor font zoom with ⌘/Ctrl+wheel or pinch**: change the editor's font size live. OxIDE: `Missing`: font size is a setting only. Wheel and pinch zoom exist only for image previews (D-542). Importance: Medium. `accessibility.html`
- **Smart keys and completion toggles**: settings to turn off paired brackets and quotes, automatic completion popups and type-matching completion. OxIDE: `Missing`: no setting keys for these exist. Importance: Medium. `accessibility.html`
- **Code folding defaults**: choose what is collapsed by default when a file opens. OxIDE: `Missing`: folding exists (editor.md "Code folding") but has no defaults settings. Importance: Low. `accessibility.html`
- **Code style per language (tabs and indents, spaces)**: OxIDE: `Partial`: indent kind, size and detection settings (`editor.indent.*`), per project. No per-language code style pages. Importance: Low. `accessibility.html`

#### Keyboard shortcuts (the most useful ones)

- **Next/Previous Highlighted Error (F2 / ⇧F2)**: jump between problems in the file. OxIDE: `Missing`: no action id exists, and F2 is bound to the debugger's Set Value. Importance: High. `mastering-keyboard-shortcuts.html`
- **Run Anything (double Ctrl)**: run any command (cargo commands, configurations, open a project) from one popup. OxIDE: `Missing`: no action exists. Run… and Debug… lists exist (run-configurations.md). Importance: Medium. `mastering-keyboard-shortcuts.html`
- **Complete Current Statement (⇧⌘⏎)**: inserts the trailing `;` or braces and places the caret on the next statement. OxIDE: `Missing`. Importance: Medium. `mastering-keyboard-shortcuts.html`
- **Refactor This popup (⌃T)**: lists the refactorings available at the caret. OxIDE: `Partial`: the Refactor menu has Rename only (`refactoring.rename`); other rust-analyzer assists come through Show Context Actions. Importance: Medium. `mastering-keyboard-shortcuts.html`, `guided-tour-around-the-user-interface.html`
- **Assign a shortcut from Find Action (⌥⏎ on a result)**: OxIDE: `Missing`: Find Action shows shortcuts, but changing them happens only on the Keymap page. Importance: Low. `mastering-keyboard-shortcuts.html`

#### Performance tuning

- **Power Save Mode**: one switch that turns off inspections and background analysis across the IDE. OxIDE: `Missing`. Importance: Low. `performance-tuning-tips.html`
- **Disabling inspections and choosing a profile**: turn individual inspections off, or run them on demand with a profile. OxIDE: `Missing` (diagnostics come from the language servers; only Clippy-or-check and check-on-save are configurable). Importance: Low. `performance-tuning-tips.html`
- **Ignored files and folders by pattern**: a global list of name patterns (Settings ▸ File Types ▸ Ignored Files and Folders) that are hidden everywhere. OxIDE: `Partial`: Mark Directory as Excluded per folder, and profile-excluded output folders (project-view.md "Folder kinds"); `.git`, `.idea` and similar are hidden by a fixed rule. There's no user pattern list. Importance: Medium. `performance-tuning-tips.html`
- **Collect Logs and Diagnostic Data, and CPU profiling snapshots**: Help actions that zip the logs, and Start/Stop CPU Usage Profiling to capture a snapshot for a bug report. OxIDE: `Missing` for users. Developer environment variables exist (`OXIDE_TRACE_STALLS`, `OXIDE_TRACE_STEPS`; CLAUDE.md "Verification"), but no log files or menu actions. Importance: Low. `performance-tuning-tips.html`

#### Configure the IDE (settings levels, backup, language)

- **Export and import settings (ZIP), including from a previous version's folder**: File ▸ Manage IDE Settings ▸ Export/Import Settings, choosing which components. OxIDE: `Missing`: `settings.toml` and `themes/` can be copied by hand (settings.md "Editing settings.toml"). Importance: Low. `configuring-project-and-ide-settings.html`, `sharing-your-ide-settings.html`
- **Settings sync across machines (Backup and Sync), with history and "Reset to this State"**: OxIDE: `Missing`. PLAN.md §2 lists "Settings persistence and sync" as later work. Importance: Low. `sharing-your-ide-settings.html`
- **Project settings shared through VCS**: project-level settings (code style, inspections, scopes, run configurations) live in `.idea/` so the team shares them. OxIDE: `Partial`: run configurations can be shared in `.oxide/run.toml` (run-configurations.md). Other project values are deliberately kept in OxIDE's data folder, not the project (settings.md "Global and project settings"). Importance: Low. `configuring-project-and-ide-settings.html`
- **UI language (localisation) and region**: Chinese, Japanese and Korean packs, more from plugins, and a region setting. OxIDE: `Missing` (English only; PLAN.md lists i18n as later). Importance: Low. `language-and-region.html`

#### User interface

- **Floating / undocked / windowed tool windows**: tool windows can be undocked, floated or shown as separate windows. OxIDE: `Missing`: "OxIDE can't float a tool window in a window of its own yet" (tool-windows.md). Docked moves between six places work. Importance: Medium. `guided-tour-around-the-user-interface.html`
- **Navigation bar at the top, with keyboard focus (⌥Home)**: the navigation bar can sit in the status bar or at the top, and can be focused from the keyboard. OxIDE: `Partial`: status-bar breadcrumbs with IntelliJ-style popups (D-145), but they can't move to the top and have no keyboard access. Importance: Low. `guided-tour-around-the-user-interface.html`
- **Configurable status bar widgets**: right-click to show or hide widgets, drag to reorder. Widgets include a read-only lock toggle, a column-selection-mode indicator, a target-architecture switcher and an internal-error indicator. OxIDE: `Partial`: fixed widgets for breadcrumbs, background tasks, language services, problems, caret position, line separator, encoding and indent (getting-started.md "The status bar"). No customisation, no read-only toggle for project files, no error indicator. Importance: Low. `guided-tour-around-the-user-interface.html`
- **Jump to the last tool window (F12)**: OxIDE: `Missing`: no action id exists. Per-window toggles and Hide All exist. Importance: Low. `guided-tour-around-the-user-interface.html`
- **Generate popup (⌘N / Alt+Insert in the editor)**: context-dependent code generation (impls, derives, constructors and so on). OxIDE: `Missing` as a popup (no action). Some generation comes through rust-analyzer's assists in Show Context Actions. Importance: Medium. `guided-tour-around-the-user-interface.html`
- **VCS Operations popup (⌃V)**: a quick list of the VCS actions that apply. OxIDE: `Missing`: Git actions are in menus and the Branches popup (git.md). Importance: Low. `guided-tour-around-the-user-interface.html`

#### UI themes, colours and fonts

- **Sync theme with OS**: switch between light and dark with the system's appearance, including automatic day and night. OxIDE: `Missing`. Importance: Medium. `user-interface-themes.html`, `run-for-the-first-time.html`
- **Quick Switch Scheme (⌃`)**: a popup to switch the theme, editor scheme, keymap or view mode. OxIDE: `Missing`: the gear menu's Theme ▸ and Keymap ▸ do part of this (getting-started.md "The title bar"). Importance: Low. `user-interface-themes.html`
- **More bundled themes, and themes from plugins**: High Contrast, Darcula, Classic Light and so on, plus "Get More Themes" from the Marketplace. OxIDE: `Partial`: Dark and Light, plus your own TOML themes that can extend them, reloaded live (appearance.md "Making your own theme"). Importance: Low. `user-interface-themes.html`, `configuring-colors-and-fonts.html`
- **Colour scheme editor**: per-element colour and font-style editing with a colour picker, Language Defaults inheritance, Duplicate, Rename and Restore Defaults. OxIDE: `Partial`: colours are edited in TOML theme files by hand (with `extends` and live reload); there's no UI editor. Importance: Medium. `configuring-colors-and-fonts.html`
- **Import and export colour schemes (.icls, or a plugin jar)**: OxIDE: `Missing`: IntelliJ `.icls` schemes can't be imported. Importance: Low. `configuring-colors-and-fonts.html`
- **Semantic highlighting (a distinct colour per local and parameter)**: OxIDE: `Missing` (rust-analyzer's semantic token types are coloured, but not per-variable rainbow colours). Importance: Low. `configuring-colors-and-fonts.html`
- **Editor font family (with fallback and ligatures)**: choose the editor font, optionally per colour scheme, and see the fonts in use. OxIDE: `Missing`: "OxIDE doesn't offer a choice of font family" (appearance.md "Editor font size and line height"). Only size and line height can be set. The terminal does have its own font choice. Importance: High. `configuring-colors-and-fonts.html`
- **A separate console font**: a font for the Run/Debug consoles. OxIDE: `Partial`: the terminal has its own font, size and line height (terminal.md). The Run console follows the editor. Importance: Low. `configuring-colors-and-fonts.html`

#### IDE zoom level

- **Zoom IDE**: scale the whole UI (View ▸ Appearance ▸ Zoom IDE, or a setting), with a live preview and Reset. OxIDE: `Missing`: only compact mode changes density (appearance.md). Importance: Medium. `ide-zoom-level.html`, `accessibility.html`

#### Configure keyboard shortcuts

- **Two-stroke (chord) shortcuts**: "Second stroke" lets one shortcut be two key combinations in sequence. OxIDE: `Missing`: a shortcut is a single combination (keymap.md "Adding a shortcut"). Importance: Medium. `configuring-keyboard-and-mouse-shortcuts.html`
- **Mouse shortcuts and abbreviations**: bind actions to clicks or wheel moves with modifiers; abbreviations to type in Find Action. OxIDE: `Missing`. Importance: Low. `configuring-keyboard-and-mouse-shortcuts.html`
- **Named custom keymaps**: duplicate, rename, remove or share a keymap as a file that holds only its differences from its parent. OxIDE: `Partial`: your changes are stored as overrides under `[keymap]` in `settings.toml` (keymap.md "Where shortcut changes are kept"). There's one keymap and no named copies. Importance: Low. `configuring-keyboard-and-mouse-shortcuts.html`
- **Double-modifier shortcuts that can be changed or turned off**: double Shift and double Ctrl can be rebound, or disabled in Advanced Settings. OxIDE: `Partial`: double Shift opens Search Everywhere (fixed in the kit's window), and it can't be changed or turned off. Importance: Low. `configuring-keyboard-and-mouse-shortcuts.html`
- **Conflict warnings, including with system shortcuts**: the shortcut dialog warns about clashes and allows sharing a shortcut. RustRover also detects clashes with OS shortcuts and offers Modify Shortcuts. OxIDE: `Partial`: adding a shortcut takes it away from the other action and says so (keymap.md). There's no system-shortcut detection. Importance: Low. `configuring-keyboard-and-mouse-shortcuts.html`

#### Scopes and file colours

- **Named scopes (local or shared) with the scope pattern language**: user-defined file sets (`file:src//*&&!file:*.min.*`, `$Scope`) for Find in Files, inspections and refactorings, plus predefined scopes (Project Files, Tests, Changed Files, Git-tracked). OxIDE: `Partial`: Find in Files offers In Project, Directory, Open Files and Current File, plus a file mask (find-replace.md "Scope"). There are no named or custom scopes and no pattern language. Importance: Medium. `configuring-scopes-and-file-colors.html`, `scope-language-syntax-reference.html`
- **File colours by scope**: tint files in editor tabs, the Project view and search results by scope. OxIDE: `Missing`: only Git status colours exist (git.md, `git.status_colors`). Importance: Low. `configuring-scopes-and-file-colors.html`

#### Directories used by the IDE

- **Special Files and Folders, Show Log in Finder, and Edit Custom Properties to move directories**: a dialog lists every config, cache, plugin and log path; logs can be revealed from Help; and the config, system, plugins and log folders can be moved. OxIDE: `Partial`: the data folder is documented (settings.md), and `OXIDE_STATE_DIR` and `OXIDE_PLUGIN_PATH` exist for testing and development. There's no UI, no log folder and no user-facing relocation. Importance: Low. `directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html`
- **Cleaning caches (Invalidate Caches, Delete Leftover IDE Directories)**: OxIDE: `Missing`: there's no user action to clear the search index or plugin cache. Importance: Low. `directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html`

#### Plugins

- **Plugin marketplace (browse, search, install, suggested plugins)**: OxIDE: `Missing`: docs/plugins.md "Not yet" lists a marketplace, and PLAN.md places it in Phase 5. Importance: Medium. `managing-plugins.html`
- **Plugin updates (check, notify, auto-update) and update sources**: OxIDE: `Missing`: install from disk replaces a plugin of the same id. Importance: Low. `managing-plugins.html`, `update.html`
- **Install, enable or disable without a restart**: OxIDE: `Partial`: changes apply after Restart OxIDE (docs/plugins.md "Settings ▸ Plugins"; D-381). Importance: Low. `managing-plugins.html`
- **Required plugins per project**: a project lists the plugins it needs (with versions, including the IDE's own), and the IDE notifies when one is missing or disabled. OxIDE: `Missing`. Importance: Low. `managing-plugins.html`
- **Custom plugin repositories**: OxIDE: `Missing`. Importance: Low. `managing-plugins.html`
- **Bulk disable, and starting without third-party plugins (`disableNonBundledPlugins`)**: OxIDE: `Missing`. Importance: Low. `managing-plugins.html`, `working-with-the-ide-features-from-command-line.html`

#### Command-line interface

- **Open at a line and column (`--line N --column M <file>`)**: OxIDE: `Missing`: `oxide <path>` opens files and folders (getting-started.md "Opening a project from the command line"), but `Start::parse` in `crates/oxide-app/src/main.rs` takes no line or column, nor `file:line`. Importance: Medium. `opening-files-from-command-line.html`
- **`--wait` (use the IDE as `$EDITOR` / `git commit` editor)**: blocks until the opened files are closed. OxIDE: `Missing`: a launch hands its paths to the running app and exits at once (D-579). Importance: Medium. `working-with-the-ide-features-from-command-line.html`
- **`diff` from the command line**: open the diff viewer on two or three files. OxIDE: `Missing` (the diff viewer exists inside the IDE). Importance: Low. `command-line-differences-viewer.html`
- **`merge` from the command line (as git's mergetool)**: two- or three-way merge into an output file. OxIDE: `Missing` (the merge tool exists for Git conflicts; git.md). Importance: Low. `command-line-merge-tool.html`
- **Headless `format`**: format files or folders with masks, recursion, a dry-run check mode and a charset. OxIDE: `Missing`. Importance: Low. `command-line-formatter.html`
- **Headless `inspect`, and viewing offline results**: run inspections over a project or its uncommitted changes, write XML/JSON/plain output, and open the results in the Problems tool window later. OxIDE: `Missing`. Importance: Low. `command-line-code-inspector.html`
- **Command-line launcher setup**: the installer adds `bin` to PATH, or the Toolbox App makes scripts. OxIDE: `Partial`: the `oxide` binary takes paths and `mcp`; there's no in-app "install shell command" (agents-and-docs.md shows the app's own path). Importance: Low. `working-with-the-ide-features-from-command-line.html`

#### Get help

- **Contextual help (F1 or ? in a dialog or tool window opens its help page)**: OxIDE: `Partial`: Help ▸ OxIDE Documentation, with search, and agent access (welcome.md, agents-and-docs.md). Dialogs and tool windows have no context link, and F1 is Quick Documentation. Importance: Low. `getting-help.html`, `how-to-move-to-rustrover-from-vs-code.html`
- **Submit a Bug Report, Submit Feedback and Contact Support from the Help menu, with logs attached**: OxIDE: `Missing`. Importance: Low. `getting-help.html`
- **Internal error indicator and error reports**: a status-bar icon for internal IDE errors, with descriptions and a way to report them (also "Send error reports automatically" under Data Sharing). OxIDE: `Missing` (no user-facing panic or crash report; PLAN.md lists crash reporting as later). Importance: Low. `guided-tour-around-the-user-interface.html`, `settings-usage-statistics.html`

#### Reference: Cargo settings

- **Show the first error in the editor when a build fails**: OxIDE: `Missing` (errors are linked from the console and listed in Problems). Importance: Medium. `cargo-settings.html`
- **Cargo offline mode (`--offline` everywhere)**: OxIDE: `Missing`: no setting exists. Importance: Low. `cargo-settings.html`

#### Reference: System Settings

- **Confirm before exiting the IDE**: OxIDE: `Missing`. Importance: Low. `system-settings.html`
- **Closing a tool window with a running process: Terminate, Disconnect or Ask**: OxIDE: `Missing` as a setting (rerunning stops the old program; quitting stops everything; run-configurations.md "When a program ends"). Importance: Low. `system-settings.html`
- **Default project directory**: OxIDE: `Partial`: New Project's location starts beside the most recent project, or in your home folder (getting-started.md "Creating a new project"). There's no setting. Importance: Low. `system-settings.html`
- **Autosave options: save after N seconds idle, save when switching to the built-in terminal, and "Back up files before saving" (safe write)**: OxIDE: `Partial`: saves on tab close, app switch and quit (getting-started.md "Saving"). There are no idle or terminal-switch saves and no settings for them. I couldn't verify safe write for user files: D-105 writes state atomically, but I found no record for editor saves. Importance: Low. `system-settings.html`

#### Reference: Passwords, HTTP proxy, date formats

- **HTTP/SOCKS proxy settings (including PAC and authentication) for the IDE's downloads**: OxIDE downloads servers and components (languages-and-profiles.md) with no proxy settings. `Missing`. Importance: Low. `settings-http-proxy.html`
- **Password storage (Keychain / KeePass) for the IDE's credentials**: OxIDE: `Missing` (Git uses the user's own `git` credentials, so this matters little now). Importance: Low. `reference-ide-settings-password-safe.html`
- **Date format override and "pretty" relative dates**: OxIDE: `Missing` as a setting. Importance: Low. `date-formats-settings.html`

#### Reference: Tools

- **External Tools**: user-defined commands (program, arguments with macros such as `$FilePath$`, working directory) shown as actions and menu items, with console output, link filters (`$FILE_PATH$:$LINE$`) and file sync afterwards. OxIDE: `Missing`. Importance: Medium. `settings-tools-external-tools.html`
- **Terminal extras**: command completion popups (Bash, Zsh, PowerShell), shell integration (command history, separators between commands), a fallback font, column width, "Override IDE shortcuts", and Run Commands using IDE. OxIDE: `Partial`: terminal.md "Terminal settings" covers start directory, environment, font, shell, tab names, minimum contrast, bell, close on exit, mouse reporting, Escape to editor, copy on select, middle-click paste, links, Option as Meta and cursor shape. The extras listed here are missing. Importance: Low. `settings-tools-terminal.html`
- **Web browsers and preview**: Open in Browser for HTML, a default browser, reload on save or change, and a built-in web server. OxIDE: `Missing` for HTML. Live Preview serves UI frameworks' previews (live-preview.md). Importance: Low. `settings-tools-web-browsers.html`
- **Database tools**: data sources, query consoles, the data editor, user parameters and the Database tool window. OxIDE: `Missing`: PLAN.md places "the database tool" in Phase 5. SQL highlighting and a CSV table view exist. Importance: Low. `settings-tools-database.html` (and its sub-pages)
- **SSH configurations and SSH terminal**: saved SSH configs (keys, agent, `~/.ssh/config`, keep-alive, host-key checking) used by the terminal and deployment. OxIDE: `Partial`: the terminal's New SSH Session… runs `ssh user@host` (terminal.md). There are no saved configurations. Importance: Low. `settings-tools-ssh-configurations.html`, `settings-tools-ssh-terminal.html`
- **Diagrams settings**: UML, DB and explain-plan diagram layout. OxIDE: `Missing` (Mermaid previews exist for documents). Importance: Low. `diagrams.html`
- **Diff & Merge settings**: configurable context lines, "go to next file after the last change", auto-apply non-conflicting changes, and highlighting modified lines in the merge gutter. OxIDE: `Partial`: Collapse Unchanged with a fixed four lines of context, and an Apply Non-Conflicting Changes button (git.md). There are no settings. Importance: Low. `settings-tools-diff-and-merge.html`
- **External diff and merge tools**: use Beyond Compare or similar, per file type. OxIDE: `Missing`. Importance: Low. `settings-tools-external-diff-tools.html`
- **Rsync and deployment**: OxIDE: `Missing`. Importance: Low. `settings-tools-rsync.html`
- **Startup Tasks**: run configurations launched automatically when the project opens. OxIDE: `Missing`. Importance: Low. `settings-tools-startup-tasks.html`

#### Already covered

I checked these and OxIDE has them, so they aren't listed above:
- **Projects:** Open, New Project and Clone Repository from the welcome screen and File menu; a window per project, with Open project in: New window / This window / Ask; Reopen projects on startup; the welcome screen's recent-projects list with search and remove; a running instance receiving launches (getting-started.md, D-577 to D-580); `oxide <path>` and `--welcome` (like `dontReopenProjects`).
- **Settings and keymap:** a non-modal, searchable Settings window with Global / This project values and a hand-editable `settings.toml` that's watched live; the IntelliJ macOS keymap, with add, remove and reset shortcuts and search by shortcut; generated actions and settings references.
- **Look and feel:** custom themes in TOML with live reload; compact mode; editor font size and line height; the minimap, sticky lines, soft wrap and inlay hints; alert sounds (appearance.md).
- **Search and editing:** Search Everywhere (double Shift), Find Action and Recent Files; extend and shrink selection, comment line or block, Go to Declaration, Find Usages and Show Context Actions (⌥⏎).
- **Project view and files:** Mark Directory as Excluded; delete to Trash; reloading files changed on disk with a conflict dialog; autosave on focus loss.
- **Rust:** the Cargo tool window and Cargo sync; Clippy or check on save; gutter run and debug for main, tests and test modules; Cargo run configurations, shared through `.oxide/run.toml`; lldb-dap debugging with breakpoints, watches and evaluate; the Problems tool window with quick fixes.
- **Coding agents:** sessions, models and modes, @-file context, a Review Code and Changes sidebar with undo and rollback (coding-agents.md), and the docs MCP server (`oxide mcp`).
- **Plugins:** Settings ▸ Plugins with Install from Disk, enable/disable switches, Remove and Restart (D-381).
- **Terminal and Git:** a terminal with most of RustRover's Terminal settings; a Git diff and merge tool with Apply Non-Conflicting Changes.
- **Documentation:** in-IDE help that agents can read too.


## 2. Manage Rust projects, Build/run/debug, Testing (sections 02, 04, 05)

Checked against `crates/oxide-workbench/src/docs/pages/{run-configurations,debugger,tests,project-view}.md`, `crates/oxide-lang-rust/docs/profile-rust.md`, `docs/decisions.md` and the code (`oxide-workbench/src/{debug,run_configs,test_runner,lib}.rs`, `oxide-lang-rust/src/{run,runnables,templates}.rs`).

### Manage Rust projects

#### Rust toolchain and standard library
- **Toolchain settings and setup** — Settings ▸ Rust shows the detected toolchain version and stdlib path, lets you set them, and offers "Install Rustup" / "Download via Rustup"; a banner offers "Set up toolchain" when none is found. — OxIDE: Partial: only the rust-analyzer and lldb-dap paths are settable (profile-rust.md "Rust and Cargo settings"); `cargo` is found on the login shell's PATH (D-375, `oxide-app/src/shell_path.rs`); no toolchain/stdlib display, no install, no banner beyond the sync failing with "can't run cargo". — Medium — rust-toolchain.html
- **Toolchain update notification** — Tells you when a newer stable/beta Rust is available and offers `rustup update`. — OxIDE: Missing — Low — rust-toolchain.html
- **WSL toolchain** — Use a Rust toolchain inside WSL (`\\wsl$` paths). — OxIDE: Missing (macOS first, D-003) — Low — rust-toolchain.html
- **Ferrocene toolchain** — Supports CriticalUp/Ferrocene, including adding `rust-src` to `criticalup.toml` from the Build window. — OxIDE: Missing (no specific support; a rustup-linked toolchain would probably just work) — Low — ferrocene-compiler.html

#### Environment variables
- **Project-level environment variables** — Settings ▸ Rust holds environment variables (e.g. `CARGO_TARGET_DIR`) applied to all Cargo invocations, sync and analysis. — OxIDE: Partial: per run configuration only (run-configurations.md "Edit Configurations"); the agents' `CARGO_TARGET_DIR` is set by the profile (D-267, profile-rust.md "Coding agents and the target folder"), but nothing user-defined project-wide. — Medium — rust-environment-variables.html

#### New project and project templates
- **More project templates and cargo-generate** — Templates for Binary, Library, Procedural Macro and WebAssembly Lib (via cargo-generate), plus custom templates from any Git repository; cargo-generate can be installed from the dialog. — OxIDE: Partial: Binary and Library only, written directly without Cargo (profile-rust.md "New Rust projects", `templates.rs`). — Low — rust-project-templates.html
- **Toolchain fields in the New Project wizard** — The wizard shows/locates the toolchain and stdlib and offers to install Rustup. — OxIDE: Missing — Low — create-new-rust-project.html
- **Initial run configuration for a new project** — A new binary gets a `run --package P --bin P` config; a library a `test --package P --lib` config. — OxIDE: Partial: detected configurations (`cargo run bin`, `cargo test package`) appear on open (D-175), which covers most of this. — Low — rust-project-templates.html

#### Project tool window
- **Preview tab and Space quick-preview** — Open files in a single reusable preview tab, or press Space for a preview popup. — OxIDE: Missing — Medium — project-tool-window.html
- **View options: Open Files with Single Click, Always Select Opened File (autoscroll from source), Open Directories with Single Click** — Behaviour toggles in the header's Options menu. — OxIDE: Partial: only a manual **Select Opened File** button (project-view.md); Options holds only Move To / Hide. — Medium — project-tool-window.html
- **Appearance options: File Details, Members, Show Excluded Files, Sort By (name/type/modified), Folders Always on Top, File Nesting, indent guides** — Configure what the tree shows and its order. — OxIDE: Missing — Low — project-tool-window.html
- **Scope views (Project Files, Open Files, user scopes) and file colours by scope** — Alternative views of the tree, and scope-based colours in tree, tabs and search. — OxIDE: Partial: profiles can add other views (project-view.md "Views of the project"), but no scopes or scope colours. — Low — project-tool-window.html
- **Scratch files and Scratches and Consoles** — File ▸ New ▸ Scratch File in any language, numbered, kept outside the project under a Scratches node. — OxIDE: Missing — Medium — rust-add-files-and-crates.html, project-tool-window.html
- **Errors highlighted in the project tree** — Files with errors (and their parent folders) turn red in the tree. — OxIDE: Missing (Git status colours only, project-view.md) — Medium — project-tool-window.html
- **Context menu: Find Usages, Find in Files / Replace in Files on a folder, Inspect Code, Refactor, Bookmarks, Reformat Code and Optimize Imports on a file or directory, Compare With / Compare File with Editor, Local History, Reload from Disk, External Tools, Override File Type, Diagrams** — Many file/folder actions from the tree. — OxIDE: Partial: the tree's menu is New, Cut/Copy/Paste, Copy Path/Reference (absolute, project-relative, file name), Rename, Delete, Open In ▸ Finder/Terminal, Mark Directory as (project-view.md, `lib.rs` ~3964); Local History and Compare exist from editor tabs but not the tree. — Medium — project-tool-window.html
- **Copy Path variants: from source root, from repository root, GitHub URL, Copy Reference (with line)** — More Copy Path/Reference options. — OxIDE: Partial: absolute, project-root-relative, file name only. — Low — project-tool-window.html
- **Run / Debug / Run with Coverage from the tree** — Right-click a file, folder or package to run it or run its tests (Ctrl+Shift+F10). — OxIDE: Missing (run from gutter ▶, caret or configurations only) — Medium — project-tool-window.html, performing-tests.html
- **Rust submenu: Reformat File/Cargo Project with Rustfmt, Rust REPL, Share in Playground; Create Gist** — Rust-specific tree actions. — OxIDE: Missing (Reformat Code exists per editor file via rust-analyzer, code-actions.md "Reformatting code") — Low (Reformat project: Medium) — project-tool-window.html

#### Add items to your project
- **New Rust File attached to its module** — Creating a Rust file can add `mod x;` (private or `pub`) to the parent module, create nested `dir/subdir/mod.rs`, and a banner offers to attach an unattached file. — OxIDE: Partial: New ▸ Rust File creates the file only (`oxide-lang-rust/src/lib.rs` `new_files`, D-426); rust-analyzer's unlinked-file diagnostic/fix may cover the banner. — Medium — rust-add-files-and-crates.html
- **New Rust Module** — Creates a public/private file or directory module and declares it in the parent. — OxIDE: Missing — Medium — rust-add-files-and-crates.html
- **New Cargo Crate** — Creates a binary or library crate under the selected folder (a new workspace member). — OxIDE: Missing (New Project only) — Medium — rust-add-files-and-crates.html

#### Code style
- **Code style schemes and Rust code style settings** — Project/IDE schemes with per-language formatting options, preview, Duplicate/Copy to IDE/Project, Set from another language; choose RustRover's formatter or Rustfmt. — OxIDE: Partial: formatting is rust-analyzer's (rustfmt, honouring `rustfmt.toml`); no code style UI or schemes (code-actions.md "Reformatting code"). — Low — configuring-code-style.html

#### Cargo tool window
- **Run a target by double-click** — Double-clicking a target runs the matching Cargo command (run a bin, test a test target, etc.) as a temporary configuration. — OxIDE: Missing: double-click opens the target's source file (profile-rust.md "Opening files from the Cargo tree"); no run/debug from the Cargo tree. — Medium — rust-cargo-tool-window.html, rust-building-and-running.html
- **Execute Cargo Command button** — A toolbar button opening a pre-filtered Run Anything for Cargo commands with completion. — OxIDE: Missing (header has Sync, Expand All, Collapse All) — Medium — rust-cargo-tool-window.html
- **Rustfmt / external linter toggles in the window** — Quick access to Rustfmt and the external linter (Clippy) settings. — OxIDE: Partial: Clippy/check on save is a Settings ▸ Rust ▸ Cargo setting (profile-rust.md "Clippy on save"), not in the window. — Low — rust-cargo-tool-window.html

#### Attach Cargo projects
- **Attach / Detach Cargo projects** — Manually attach a `Cargo.toml` outside the detected workspace (from the tree's menu or the Cargo window), detach one, an "Attach Cargo Projects" dialog for unusual layouts, and a banner for files not in any Cargo project. — OxIDE: Missing: one workspace per project, found by walking up for `[workspace]` (profile-rust.md "When the Rust profile is active"); each file gets the rust-analyzer of its own workspace, but nothing shows in the Cargo window. — Medium — rust-attach-cargo-projects.html

#### Load Cargo projects
- **Reload policy and Load Cargo Changes button** — Choose reload on Any changes / External changes only / never; with auto-reload off, a floating "Load Cargo Changes" button (Ctrl+Shift+O) appears when manifests change. — OxIDE: Partial: syncs on any `Cargo.toml` change or can be turned off (profile-rust.md "Cargo sync"); no external-only option and no prompt button when off. — Low — loading-cargo-projects.html

#### Project analysis
- **Override File Type (exclude a file as Plain Text)** — Exclude a single file from analysis by marking it plain text. — OxIDE: Missing (folders can be excluded, D-382) — Low — project-analysis.html

#### Invalidate caches
- **File ▸ Invalidate Caches / Restart IDE** — Clears caches (optionally local history, VCS log indexes) and restarts. — OxIDE: Partial: Restart exists (D-579), language servers can be restarted (run-configurations.md "Background tasks"); no cache invalidation command (e.g. for the Find in Files index or rust-analyzer's cache). — Low — invalidate-caches.html

#### Project security
- **Trust dialog, Safe Mode and Trusted Locations** — Opening an unknown project asks whether to trust it; untrusted projects open in Safe Mode (no Cargo import, build scripts, proc macros, rustc, Clippy, rustfmt, VCS); trusted folders skip the prompt; startup tasks are reviewable. — OxIDE: Missing: opening a project runs `cargo metadata` and rust-analyzer (build scripts, proc macros) and Clippy on save at once; only plugins have a consent store (`consent.rs`). — Medium — project-security.html

### Build, run, debug

#### Run/debug configurations
- **Before launch tasks** — An ordered list of steps before a configuration runs: Build, run another configuration, an external tool, etc. — OxIDE: Missing (debugging builds first implicitly, profile-rust.md "Debugging Rust with lldb-dap") — Medium — run-debug-configuration.html
- **Show this page / Activate tool window / Focus tool window** — Per-configuration options to show the settings before launch and whether the Run/Debug window opens or takes focus. — OxIDE: Missing — Low — run-debug-configuration.html, cargo-run-debug-configuration.html
- **Configuration templates (edit defaults per type)** — Edit default values for each type's new configurations, shareable. — OxIDE: Missing — Low — run-debug-configuration.html
- **Configuration folders** — Group configurations of a type into folders in Edit Configurations. — OxIDE: Missing (grouped by type only) — Low — run-debug-configuration.html
- **Run several configurations at once / compound configurations** — Ctrl-select several configurations in the run widget to run them together; compound configurations run in parallel. — OxIDE: Missing — Medium — run-debug-configuration.html, starting-the-debugger-session.html
- **Configurable temporary configurations limit; error mark on broken configurations** — Advanced setting for how many temporary configurations are kept; a red cross on an invalid configuration's icon. — OxIDE: Partial: fixed at five (`run_configs.rs` `TEMPORARY_LIMIT`); Edit Configurations' Command line explains why one can't run (run-configurations.md), but no icon mark. — Low — run-debug-configuration.html

#### Cargo run/debug configuration
- **Cargo configuration options** — Allow multiple instances; Channel; Automatically add required features; Use all features in tests; Emulate terminal in output console; Run with root privileges; Redirect input from a file; Backtrace (`RUST_BACKTRACE` short/full/off). — OxIDE: Partial: Command, Arguments, Working directory, environment variables, Store as project file and Debug adapter only (profile-rust.md "The Cargo run configuration"); runs use pipes, so no terminal emulation (D-176, a "revisit"); rerunning always stops the previous instance. — Medium (Backtrace, Emulate terminal, Channel/features: Medium; root, redirect input: Low) — cargo-run-debug-configuration.html

#### Wasm-pack configuration
- **Wasm-pack configuration type** — Runs `wasm-pack` commands as a configuration. — OxIDE: Missing (a Program configuration can run it) — Low — wasm-pack-run-debug-configuration.html

#### Remote debug
- **Remote Debug configuration (gdbserver / lldb-server / debugserver)** — Connect GDB/LLDB to a remote stub with symbol file, sysroot and path mappings (embedded, containers, QEMU/OpenOCD). — OxIDE: Missing — Low — remote-debug.html

#### Switch Cargo profiles
- **Profile switcher (dev / release / custom)** — A toolbar switcher sets the Cargo profile for all Cargo commands, overridable by `--profile` in a configuration. — OxIDE: Missing (only by typing `--release`/`--profile` into each configuration's arguments) — Medium — cargo-profiles.html

#### Build and run
- **Build Project / Build configuration (Ctrl+F9)** — Build ▸ Build Project runs `cargo build`; building a selected configuration. — OxIDE: Missing (no build action; builds only happen through run/debug or the terminal) — High — rust-building-and-running.html
- **Build Output tab with Apply fix** — The Build tool window shows compiler errors from a build, each with an Apply fix button for rustc's suggestions. — OxIDE: Partial: the Build window has only the Sync tab (D-252); compiler errors reach the editor and Problems through Clippy on save, with rust-analyzer's quick fixes (profile-rust.md "Clippy on save"). — Medium — rust-building-and-running.html

#### Run Anything
- **Run Anything popup (double Ctrl)** — Type a Cargo command with completion (or any command, run in the terminal), launch or (Shift) debug a configuration, open a recent project, send an HTTP request. — OxIDE: Missing (Find Action, Run…/Debug… lists and the terminal cover parts) — Medium — running-anything.html

#### Breakpoints
- **Mute Breakpoints** — Toggle in the Debug toolbar that skips every breakpoint for the session without removing them. — OxIDE: Missing (each can be disabled individually in View Breakpoints, debugger.md) — Medium — using-breakpoints.html, debug-tool-window.html
- **Non-suspending breakpoints with "Breakpoint hit" message and stack trace logging** — Suspend off, log a hit message, log the stack trace, and/or evaluate and log an expression; Shift-click for a quick logging breakpoint (with the selection as expression). — OxIDE: Partial: log points with `{expression}` messages (debugger.md "Conditions, hit counts and log messages"); no stack-trace logging, no Shift-click shortcut. — Low — using-breakpoints.html
- **Remove once hit (temporary breakpoints)** — A breakpoint that removes itself after its first hit. — OxIDE: Missing (Run to Cursor uses a hidden temporary breakpoint internally, D-180) — Low — using-breakpoints.html
- **Dependent breakpoints ("Disable until hitting the following breakpoint")** — A breakpoint stays disabled until another is hit. — OxIDE: Missing — Low — using-breakpoints.html
- **Move/copy by dragging, groups, descriptions, Alt+Enter breakpoint intentions, breakpoints in the Bookmarks window, middle-click/Alt-click to disable** — Breakpoint management conveniences. — OxIDE: Missing (breakpoints follow edits and file moves, and View Breakpoints lists them) — Low — using-breakpoints.html
- **Use file name only** — Set the breakpoint by base file name for binaries with remapped paths. — OxIDE: Missing — Low — using-breakpoints.html
- **Break on panic** — Rust debugger setting that suspends the program when a panic occurs. — OxIDE: Missing: the Rust adapter declares no exception filters (`oxide-lang-rust/src/lib.rs`, `exception_filters: Vec::new()`), so Exception breakpoints (debugger.md) offer nothing for Rust. — High — settings-debugger.html

#### Start the debugger session
- **Rerun in the Debug window (Ctrl+F5)** — Restart the debug session from its toolbar. — OxIDE: Missing from the Debug toolbar (debugger.md toolbar table); the Run window's Debug button or the title bar can start again. — Medium — starting-the-debugger-session.html, debug-tool-window.html
- **Several debug sessions at once, as tabs** — Parallel sessions, each a tab; editor shows the selected session's state. — OxIDE: Missing: one `session: Option<Session>` (`debug.rs`), child sessions only within one run (D-479, D-526). — Medium — starting-the-debugger-session.html, debug-tool-window.html

#### Examine suspended program
- **Thread states and freezing threads** — Thread icons (current, active, hit breakpoint, suspended, frozen). — OxIDE: Partial: a thread picker above Frames (debugger.md), no status icons or freeze. — Low — examining-suspended-program.html
- **Copy Stack** — Copies the current thread's call stack. — OxIDE: Missing — Low — examining-suspended-program.html
- **Variables context menu: Compare Value with Clipboard, Inspect (separate window), Jump to Source (F4), Jump to Type Source, Add to Watches, Copy Value** — Actions on a variable. — OxIDE: Missing (Set Value exists, debugger.md "Set a value"; no context menu) — Medium — examining-suspended-program.html
- **Quick Evaluate (Ctrl+Alt+F8, Alt-click), value tooltip on selection, value tooltip settings** — Evaluate a selected subexpression in place. — OxIDE: Partial: hover values and Evaluate Expression on the selection (debugger.md); no Alt-click quick evaluate or tooltip settings. — Low — examining-suspended-program.html
- **Evaluate dialog: multiline code fragments, several non-modal dialogs** — Evaluate blocks of code. — OxIDE: Partial: one field, evaluated as you type (debugger.md "Evaluate Expression"). — Low — examining-suspended-program.html
- **Inline values that change colour; field popup from inline hints; inline watches** — Changed values highlighted; click a hint to expand fields, set values, add a persistent inline watch on a line. — OxIDE: Partial: inline values on the first mentioning line (debugger.md); no change colouring, popup or inline watches. — Low — examining-suspended-program.html
- **Watch management: edit, duplicate, pause/resume, drag from editor, Remove All, separate Watches tab** — Fuller watch handling. — OxIDE: Partial: add from the field or Evaluate, remove with Delete, remembered with the project (debugger.md "Watches"). — Low — examining-suspended-program.html
- **Show Execution Point (Alt+F10)** — Jumps back to where the program is suspended. — OxIDE: Missing as an action (selecting the top frame does it) — Medium — examining-suspended-program.html
- **Set Execution Point to Cursor / drag the execution arrow** — Move the program counter to another line, skipping code. — OxIDE: Missing (DAP `goto` not requested) — Low — set-execution-point.html

#### Step through
- **Force Step Over / Force Step Into / Force Run to Cursor** — Stepping that ignores breakpoints, or steps into code without source (into disassembly). — OxIDE: Missing (Step Over/Into/Out and Run to Cursor exist, debugger.md) — Low — stepping-through-the-program.html
- **Do not step into stdlib** — Setting to skip std/core/alloc on Step Into. — OxIDE: Missing — Medium — stepping-through-the-program.html
- **Run to Cursor by clicking a line number / hover icon** — Optional click-to-run-to-line. — OxIDE: Missing (clicking a number toggles a breakpoint) — Low — stepping-through-the-program.html, settings-debugger.html

#### Attach to process
- **Attach to Process (Ctrl+Alt+F5)** — Pick a running local process (list/tree, search, filters) and debug it with LLDB/GDB; detach leaves it running. — OxIDE: Missing for Rust and in general (C#'s and Java's configurations attach to their own waiting programs, D-458, D-466) — Medium — attach-to-process.html
- **Attach to an Unstarted Process** — Wait for a process matching a pattern and attach when it starts. — OxIDE: Missing — Low — attach-to-process.html

#### Debug tool window
- **LLDB console tab** — A console for typing LLDB commands in the session. — OxIDE: Missing: Debug window has Debugger and Console (program/build output) tabs only (debugger.md). — Medium — debug-tool-window.html
- **Layout: show/hide/move tabs, restore default layout; customise debugger toolbar** — Rearrange the Debug window. — OxIDE: Missing — Low — debug-tool-window.html
- **Debugger behaviour settings** — Show debug window on breakpoint, focus application on breakpoint, hide on termination, scroll execution point to centre, remove-breakpoint mode with confirmation. — OxIDE: Missing (only a sound on stop, debugger.md) — Low — settings-debugger.html

#### Memory, Disassembly, Hex views
- **Memory View** — Raw memory around a variable's address with changes highlighted between steps, and a Go to field for addresses/expressions. — OxIDE: Missing — Medium — rust-memory-disassembly-hex-views.html
- **Disassembly view** — Disassembly beside source for a frame, synchronised with the selected frame, steppable, opening automatically without sources. — OxIDE: Missing — Medium — rust-memory-disassembly-hex-views.html
- **Show integers as hex** — Hex shown beside integer values in Variables. — OxIDE: Missing — Low — rust-memory-disassembly-hex-views.html

#### Parallel stacks
- **Parallel Stacks view** — A graph of all threads' call stacks with the current one highlighted. — OxIDE: Missing — Low — parallel-stacks-view.html

#### Switching debuggers and renderers
- **Choice of debugger (bundled LLDB/GDB, auto-download/update)** — Pick LLDB or GDB per OS, bundled and kept up to date. — OxIDE: Partial: lldb-dap only, user-installed (Xcode's first), path settable (profile-rust.md "Debugging Rust with lldb-dap"). — Low — rust-switch-debuggers-and-renderers.html, settings-debugger.html
- **Type renderers choice (none / rustc's / bundled)** — Bundled renderers give tree views for String, structs, enums, Vec, HashMap, HashSet, Rc, Arc, Cell, Ref, etc. — OxIDE: Partial: always loads the toolchain's rustc pretty-printers (profile-rust.md); no bundled renderers or choice. — Low — rust-switch-debuggers-and-renderers.html

### Testing

#### Run tests
- **Run all tests configuration created on open** — A `Test [project]` configuration running `cargo test --workspace`. — OxIDE: Partial: detected `cargo test package` per member (profile-rust.md "Detected Cargo configurations"), no whole-workspace one. — Low — performing-tests.html
- **Run tests in a folder / file from the Project view** — Ctrl+Shift+F10 on a folder or file in the tree, or on a test target in the Cargo window. — OxIDE: Missing (gutter ▶ for functions and inline `mod`s only, profile-rust.md "Running from the gutter"; no file-level ▶ for `tests/*.rs`). — Medium — performing-tests.html
- **Run tests from the Commit tool window** — Run changed test files before committing. — OxIDE: Missing — Low — performing-tests.html
- **Stop gracefully vs terminate** — Two stop buttons: kill immediately or allow shutdown hooks. — OxIDE: Partial: one Stop (run-configurations.md). — Low — performing-tests.html
- **Rerun Automatically (auto-test)** — Reruns the configuration's tests after related source changes, with a configurable delay and an editor indicator. — OxIDE: Missing — Medium — performing-tests.html, viewing-and-exploring-test-results.html

#### Explore test results
- **Failed line in test inspection** — After a run, marks the failing assertion/panic line in the editor. — OxIDE: Partial: gutter ▶ shows pass/fail per test (tests.md "Results in the gutter"); the failure line itself isn't marked in the editor. — Medium — viewing-and-exploring-test-results.html
- **Sorting test results** — Suites on top, alphabetical, declaration order, by duration. — OxIDE: Missing (Show Passed/Ignored, Expand/Collapse All only, tests.md) — Low — viewing-and-exploring-test-results.html
- **Test Runner settings** — Track running test, show inline statistics toggle, scroll to stack trace/top/bottom, open source at exception, navigate with single click, select first failed test when finished. — OxIDE: Partial: times are shown and a failure's way is opened (tests.md); none of the options. — Low — viewing-and-exploring-test-results.html
- **View difference for `assert_eq!` failures** — Opens left/right values of a failed equality assertion in the diff viewer. — OxIDE: Missing (diff viewer exists, git.md, but not wired to test failures) — Medium — viewing-and-exploring-test-results.html
- **Test history (last 10 sessions)** — Reopen results of recent test runs. — OxIDE: Missing (a rerun replaces the tab's tree, D-185) — Low — viewing-and-exploring-test-results.html
- **Option to disable structured test output** — Advanced setting to turn off `RUSTC_BOOTSTRAP=1` JSON output. — OxIDE: Partial: passing your own `--format` uses plain output instead (profile-rust.md "Tests and the test runner"); no setting. — Low — viewing-and-exploring-test-results.html

#### Code coverage
- **Run with Coverage, coverage suites and Coverage tool window** — Run a configuration with coverage; line coverage in editor gutter, Project view and a Coverage window; manage/merge/import suites; HTML report; configurable apply behaviour and colours. — OxIDE: Missing (listed as "Not done" for JS in D-372; nothing for Rust) — Medium — code-coverage.html

#### Doctests
- **Doctest ▶ markers and doctest runs** — Gutter ▶ on each doc-comment example; `cargo test --doc` configurations; results in the test tree. — OxIDE: Partial: doctests run as part of `cargo test` and land in the test runner, but there's no ▶ on doc examples (`runnables.rs` finds `main`, tests and test modules only) and no doc-only configuration. — Medium — rust-doctest-support.html

#### Nextest
- **cargo-nextest as test runner** — Settings ▸ Cargo test runner dropdown switches test runs (and the tree) to nextest. — OxIDE: Missing (libtest JSON only, D-185) — Medium — nextest.html

### Already covered

OxIDE already has (checked in docs and code): Cargo workspace detection and sync on open/manifest change with a Build ▸ Sync tab (D-252); the Cargo tool window with packages, targets, dependencies and filter (D-290, D-291); excluded `target` and Mark Directory as (D-382); New ▸ File/Directory with nested paths and a Rust File kind; Project view with rename/move/copy/delete, Git colours, Open In Finder/Terminal; run configurations with temporary (five kept) and permanent ones, save temporary, copy, reorder, store as project file (`.oxide/run.toml`), environment variables, detected configurations (D-170 to D-175); the run widget with run/debug/stop/rerun; gutter ▶ for `main`, tests and test modules; the Run tool window with stdin, links, find, clear (D-176); debugging via lldb-dap with build-then-launch, Rust pretty-printers, line breakpoints with conditions, hit counts, log messages, enable/disable, View Breakpoints, exception breakpoints (for other languages), frames and thread picker, variables tree, watches remembered per project, Evaluate Expression, Set Value, inline values, hover values, Step Over/Into/Out, Run to Cursor, Pause/Resume (D-165 to D-180, D-476); the test runner with tree, per-test output, Show Passed/Ignored, Rerun Failed Tests, debug from tree, Go to Source, gutter results, summary and progress (D-185); Restart and restart language servers.


## 3. Work with source code

Checked against OxIDE's user docs (`crates/oxide-workbench/src/docs/pages/*.md`, `crates/oxide-lang-rust/docs/profile-rust.md`), the generated action reference (`reference-actions`), `docs/decisions.md`, the settings registry (`crates/oxide-workbench/src/settings.rs`), the editor (`crates/oxide-editor/src/lib.rs`, `crates/oxide-text/src/lib.rs`) and the LSP methods OxIDE actually sends (`crates/oxide-lsp/src/lib.rs`: no `documentHighlight`, `callHierarchy`, `typeHierarchy`, `codeLens`, `onTypeFormatting`, `linkedEditing`, or rust-analyzer extensions such as `expandMacro`, `externalDocs`, `ssr`, `parentModule`, `moveItem`, `joinLines`).

#### Editing basics (working-with-source-code.html, using-code-editor.html)
- **Auto-closing brackets and quotes** — typing `(`, `[`, `{`, `<`, `"` or `'` inserts the closing one, typing over the closer steps past it, and Enter between braces puts `}` on its own line. — OxIDE: `Missing`: typed text goes straight to `Buffer::insert` with no pairing (`oxide-editor` `key()`); Enter only indents after `{` (editor.md) — **High** — completing-punctuation.html
- **Start New Line / Start New Line Before Current** (Shift+Enter, Ctrl+Alt+Enter) — opens a new line below or above the caret's line wherever the caret is. — OxIDE: `Missing` (no action in the reference) — **Medium** — working-with-source-code.html
- **Complete Current Statement** (Ctrl+Shift+Enter) — adds the missing `;`, `)`, `{}` or trailing comma and moves the caret on. — OxIDE: `Missing` — **Medium** — working-with-source-code.html
- **Paste from History** (Ctrl+Shift+V) — choose from the last 100 clipboard entries. — OxIDE: `Missing` — **Medium** — working-with-source-code.html
- **Smart paste / Paste as Plain Text** — pasting into comments adds the comment markers and pasted code is re-indented; Ctrl+Alt+Shift+V pastes the text exactly. Copying a line with nothing selected pastes it above the caret's line. — OxIDE: `Partial`: copying with nothing selected takes the line (D-211), but there's no smart paste, no line-wise paste above the line, no plain-text paste — **Medium** — working-with-source-code.html
- **Copy Reference** (Ctrl+Alt+Shift+C) — copies a symbol's path or `file:line` from the editor. — OxIDE: `Partial`: the tab and Project menus copy paths and file names only (editor.md, D-231); no symbol path or line — **Low** — working-with-source-code.html
- **Move element left/right** (Ctrl+Alt+Shift+Left/Right) — swaps an argument, parameter, array element or attribute with its neighbour. — OxIDE: `Missing` (rust-analyzer's `moveItem` isn't used) — **Medium** — working-with-source-code.html
- **Sort Lines / Reverse Lines** — sorts the selection or file. — OxIDE: `Partial`: Sort Lines and Remove Duplicate Lines exist only in the example `text-tools` plugin (D-380), not built in; no Reverse — **Low** — working-with-source-code.html
- **Transpose** — swaps the characters around the caret. — OxIDE: `Missing` — **Low** — working-with-source-code.html
- **Split a string literal on Enter** — Enter inside a string closes it and continues on the next line (`"..." + \n "..."`, or a `\` continuation in Rust). — OxIDE: `Missing` (Enter only breaks the line) — **Low** — working-with-source-code.html
- **CamelHumps caret movement and double-click selection** — word moves and double-click stop at the humps in `camelCase` and `snake_case`. — OxIDE: `Missing` (camel humps are only used in fuzzy matching) — **Low** — working-with-source-code.html
- **Drag and drop text** — drag a selection to move it, or with a modifier to copy it. — OxIDE: `Missing` — **Low** — working-with-source-code.html
- **Toggle a file read-only / writable** — the lock in the status bar or File ▸ File Properties. — OxIDE: `Partial`: library files open read-only and the status bar says so (editor.md), but you can't toggle it — **Low** — working-with-source-code.html
- **Show hidden (special) characters** — zero-width and other invisible Unicode characters show as their abbreviated names. — OxIDE: `Missing` — **Low** — working-with-source-code.html

#### Code folding (working-with-source-code.html)
- **Fold selection and custom folding regions** — Ctrl+. folds any selection; `// region … // endregion` (or `<editor-fold>`) comments make foldable regions, created with Surround With; Ctrl+Alt+. goes to a region. — OxIDE: `Missing` (folds come only from the grammar and server, editor.md "Code folding") — **Medium** — working-with-source-code.html
- **Recursive and level folding** — Expand/Collapse Recursively, Expand All to level 1–5, and Expand/Collapse Doc Comments. — OxIDE: `Partial`: Collapse, Expand, Collapse All and Expand All only (editor.md) — **Low** — working-with-source-code.html
- **Folding settings** — show fold arrows always or on hover, and choose what folds by default (one-line methods, imports and so on); a fold with an error is drawn in red. — OxIDE: `Missing`: arrows show on hover only, with no settings — **Low** — working-with-source-code.html

#### Editor window, tabs and splits (using-code-editor.html)
- **Pin tabs** — pinned tabs survive Close Other Tabs and the tab limit; Close All but Pinned; pinned tabs can stay on the left. — OxIDE: `Missing` (D-142 lists pinned tabs as "Not yet") — **Medium** — using-code-editor.html
- **Reopen Closed Tab** — reopens the last closed tab. — OxIDE: `Missing` (not in the tab menu or the action reference) — **Medium** — using-code-editor.html
- **Preview tab** — a single-click opens a file in an italic, reused tab until you edit it. — OxIDE: `Missing` — **Medium** — using-code-editor.html
- **Tab limit and closing policy** — tabs close automatically past a limit (10 by default). — OxIDE: `Missing` — **Low** — using-code-editor.html
- **Detach a tab into its own window** (Shift+F4, or drag it out) — OxIDE: `Missing` (ADR 0022 gives a window per project, but editor tabs can't be floated) — **Low** — using-code-editor.html
- **Tab layout options** — tabs at the top, bottom, left or right or hidden; multiple rows, scrolling or squeezed; sorted alphabetically; new tabs at the end; close-button position; Alt-click closes the others. — OxIDE: `Missing` (one fixed tab bar) — **Low** — using-code-editor.html
- **More split commands** — Open in Right Split from the Project view, Move To / Open In Opposite Group, Unsplit All, splitting by dragging a tab to an edge, Stretch Editor to Top/Left/…, Go to Previous Splitter. — OxIDE: `Partial`: Split Right/Down, Split and Move, Unsplit, Next Splitter, and dragging tabs onto another group (editor.md "Splitting the editor"); split arrangements aren't remembered — **Low** — using-code-editor.html
- **Switcher** (Ctrl+Tab) — a held popup listing open files and tool windows; Backspace closes a file from it. — OxIDE: `Partial`: Recent Files (⌘E) covers the files only (search-everywhere.md) — **Low** — using-code-editor.html
- **Jump to the last active tool window** (F12) and **Escape back to the editor** — OxIDE: `Partial`: tool window shortcuts and Hide Active/Hide All exist (tool-windows.md), but there's no "last tool window" action — **Low** — using-code-editor.html
- **Quick Switch Scheme** (Ctrl+`) — a popup to switch theme, keymap or view mode. — OxIDE: `Partial`: the theme switches from the gear or Settings (appearance.md), with no quick popup and no keymap schemes — **Low** — using-code-editor.html
- **Breadcrumbs placement** — breadcrumbs at the top or bottom of the editor, per language, with tooltips. — OxIDE: `Partial`: status bar only, on or off (navigation.md) — **Low** — using-code-editor.html
- **Lens mode on the scrollbar** — hovering over the scrollbar previews the code there. — OxIDE: `Missing` — **Low** — using-code-editor.html
- **Error stripe interaction and the inspections widget** — hover a stripe mark for the problem and click it to jump there; a widget at the top right counts problems by severity, steps through them and sets the highlighting level. — OxIDE: `Partial`: scrollbar marks and a problem count in the status bar (code-actions.md "Problems in the editor"); no top-right widget and no highlighting level — **Medium** — using-code-editor.html, file-and-project-wide-analysis.html

#### Fonts and editor settings (using-code-editor.html)
- **Editor font family** — choose the editor font. — OxIDE: `Missing`: appearance.md says "OxIDE doesn't offer a choice of font family" — **High** — using-code-editor.html
- **Font ligatures toggle** — OxIDE: `Missing` (ligatures are always on, D-018 left "make ligatures a setting" open) — **Low** — using-code-editor.html
- **Change the font size from the editor** — Ctrl+mouse wheel, Alt+Shift+. and Alt+Shift+, with a zoom indicator, per tab or for all tabs. — OxIDE: `Missing`: font size is a Settings field only (`editor.font.size`) — **Medium** — using-code-editor.html
- **Show line numbers, whitespace, method separators and a right margin (hard wrap guide)** — appearance toggles for the gutter and text. — OxIDE: `Missing`: no such settings in `settings.rs` — **Medium** — using-code-editor.html, navigating-through-the-source-code.html
- **Strip trailing spaces on save** (and keep them on the caret line) — OxIDE: `Missing` — **Medium** — using-code-editor.html
- **Virtual space** — let the caret sit past the end of a line. — OxIDE: `Partial`: only in column selection (editor.md) — **Low** — using-code-editor.html, multicursor.html
- **Code style settings per language** (tabs, spaces, wrapping, braces, margins) for the built-in formatter. — OxIDE: `Partial`: indent kind and size only (editor.md "File format"); formatting is delegated to the language server — **Low** — using-code-editor.html
- **Colour scheme editor** — per-language and general colour settings in a UI. — OxIDE: `Partial`: Dark/Light plus your own TOML themes (appearance.md), with no editor in Settings — **Low** — using-code-editor.html
- **Smart Keys and completion-popup settings** — case-sensitive completion, auto-popup, pair insertion and so on. — OxIDE: `Missing`: no Smart Keys or Code Completion settings — **Low** — using-code-editor.html

#### Search Everywhere (searching-everywhere.html)
- **Include non-project items** — press Shift twice again (or All Places) to find library and standard-library types and symbols. — OxIDE: `Missing`: "Only symbols defined in the project are shown" (search-everywhere.md) — **Medium** — searching-everywhere.html
- **Text tab** — full-text results in Search Everywhere, also shown on All when little else matches. — OxIDE: `Missing` (text search is Find in Files only) — **Medium** — searching-everywhere.html
- **Search for settings** (`/` prefixes, `/plugins` with on/off switches) and options as results — OxIDE: `Missing`: the Actions tab finds commands only — **Low** — searching-everywhere.html
- **Filter results by type and Open in Find Tool Window** from Search Everywhere — OxIDE: `Missing` — **Low** — searching-everywhere.html
- **Assign a shortcut from the results** (Alt+Enter on an action), **abbreviations**, **maths expressions**, a **Git tab** (branches and commits) — OxIDE: `Missing` — **Low** — searching-everywhere.html

#### Sticky lines (sticky-lines.html)
- **Per-language disable and a right-click menu** (Configure, Disable, Disable for <language>), with their own colour keys. — OxIDE: `Partial`: on/off and how many stack, for all languages (editor.md "Sticky lines") — **Low** — sticky-lines.html

#### Multiple carets (multicursor.html)
- **Skip an occurrence** (F3 after Alt+J) and **Select All Occurrences from the find bar** — OxIDE: `Partial`: Add Next, Unselect and Select All Occurrences exist (editor.md), with no skip and no find-bar button — **Low** — multicursor.html
- **Multiple rectangular selections and Alt-double-click/drag to add selections** — OxIDE: `Partial`: ⌥⇧-click adds a caret and ⌥-drag selects one column block (editor.md) — **Low** — multicursor.html

#### LightEdit mode (lightedit-mode.html)
- **LightEdit and `-e --wait` from the command line** — edit a single file without loading a project (for example a commit message from a terminal), blocking until it's closed. — OxIDE: `Missing`: opening a single `.rs` file opens its whole Cargo workspace (profile-rust.md) — **Low** — lightedit-mode.html

#### Navigation (navigating-through-the-source-code.html, file-navigation.html, recent-files-and-changes.html)
- **Next / Previous Highlighted Error** (F2 / Shift+F2) — jump between problems in the file, either errors first or all problems. — OxIDE: `Missing`: no action; F2 is the debugger's Set Value (reference-actions) — **High** — navigating-through-the-source-code.html
- **Last Edit Location** (Ctrl+Shift+Backspace) — OxIDE: `Missing`: D-507 kept ⇧⌘⌫ free for it, but there's no action — **High** — recent-files-and-changes.html
- **Recent Locations** (Ctrl+Shift+E) — a popup of recently visited or edited code snippets, searchable, with "show edited only". — OxIDE: `Missing` — **Medium** — recent-files-and-changes.html
- **Recent Files: show edited only** (press Ctrl+E again) — OxIDE: `Partial`: Recent Files exists (search-everywhere.md) with no edited-only filter — **Low** — recent-files-and-changes.html
- **Next / Previous Change** (Ctrl+Alt+Shift+Down/Up) — jump between VCS change markers. — OxIDE: `Partial`: change markers with rollback (git.md "Change markers"), but no navigation actions — **Medium** — recent-files-and-changes.html
- **Highlight usages of the element at the caret** — every read and write of the symbol is highlighted as the caret moves. — OxIDE: `Missing` (no `textDocument/documentHighlight`) — **High** — using-code-editor.html
- **Move caret to the matching brace** (Ctrl+Shift+M) and **to code block start/end** (Ctrl+[ / Ctrl+]) — OxIDE: `Missing` — **Medium** — navigating-through-the-source-code.html
- **Next / Previous Method** (Alt+Down/Up) — OxIDE: `Missing` — **Medium** — navigating-through-the-source-code.html
- **Context Info** (Alt+Q) — shows the enclosing declaration when it's off screen. — OxIDE: `Partial`: sticky lines and breadcrumbs cover it (editor.md), with no popup — **Low** — navigating-through-the-source-code.html
- **Scroll caret to centre, caret to page top/bottom, move by paragraph** (Ctrl+M, Ctrl+Page Up/Down, Move Caret Forward/Backward a Paragraph) — OxIDE: `Missing` — **Low** — navigating-through-the-source-code.html
- **Next Occurrence of the Word at Caret** (Ctrl+F3) — OxIDE: `Missing` (Find Next needs the find bar's query) — **Low** — navigating-through-the-source-code.html
- **Select In popup** (Alt+F1) — reveal the file in the Project view, Finder, Structure and so on. — OxIDE: `Partial`: Select Opened File and Open In ▸ Finder exist separately (navigation.md, editor.md) — **Low** — file-navigation.html
- **Navigation bar with keyboard focus** (Alt+Home) and **Open In ▸ File Path** popup — OxIDE: `Partial`: clickable status-bar breadcrumbs; keyboard access is "Not yet" (D-145) — **Low** — file-navigation.html

#### Call hierarchy (viewing-structure-and-hierarchy-of-the-source-code.html)
- **Call Hierarchy** (Ctrl+Alt+H) — a Hierarchy tool window with caller and callee trees, pinnable tabs, sorting, autoscroll to source and export. — OxIDE: `Missing` (no `callHierarchy/*` requests; rust-analyzer supports them) — **High** — viewing-structure-and-hierarchy-of-the-source-code.html

#### File structure (viewing-structure-of-a-source-file.html)
- **Sorting and filters** in the File Structure popup and Structure window — alphabetical, by visibility, "narrow down on typing" vs highlight. — OxIDE: `Partial`: file order with speed search only (navigation.md) — **Low** — viewing-structure-of-a-source-file.html
- **VCS status colours in Structure** — changed items in blue and new ones in green, with icon tooltips. — OxIDE: `Missing` — **Low** — viewing-structure-of-a-source-file.html

#### Bookmarks (bookmarks.html)
- **Mnemonic bookmarks** (0–9, A–Z; Ctrl+F11, then Ctrl+digit to jump) — OxIDE: `Missing`: anonymous line bookmarks only (navigation.md "Bookmarks") — **Medium** — bookmarks.html
- **Bookmarks tool window and lists** — named lists, a default list, moving and sorting bookmarks, grouping by file, and breakpoints shown as a list. — OxIDE: `Missing`: one popup list (⌘F3) — **Low** — bookmarks.html
- **Bookmark files, folders and tabs** (also Bookmark Open Tabs) — OxIDE: `Missing`: lines only — **Low** — bookmarks.html
- **Bookmark descriptions** (rename, shown in a gutter tooltip) and **Next/Previous Bookmark** actions — OxIDE: `Missing` — **Low** — bookmarks.html
- **Bookmarks per VCS branch** — each branch restores its own bookmark context. — OxIDE: `Missing` — **Low** — bookmarks.html

#### Code reference information (viewing-reference-information.html)
- **Macro expansion** — view a macro call's one-step or recursive expansion (from Alt+Enter, the gutter or Quick Documentation). — OxIDE: `Missing` (no `rust-analyzer/expandMacro`; D-065 noted it as reachable) — **High** — viewing-reference-information.html
- **External documentation** (Shift+F1) — open the symbol's docs.rs or std page in a browser; a gutter icon in Cargo.toml opens a crate's page. — OxIDE: `Missing` (no `experimental/externalDocs`) — **Medium** — viewing-reference-information.html
- **Documentation tool window** — Ctrl+Q twice docks docs in a tool window that follows the caret, can be pinned per tab, and has find. — OxIDE: `Missing`: popup only (completion.md "Hover and Quick Documentation") — **Low** — viewing-reference-information.html
- **Hover documentation settings** — turn hover docs off, set the tooltip delay, change the popup's font size. — OxIDE: `Missing`: a fixed half-second hover — **Low** — viewing-reference-information.html
- **Type Info** (Ctrl+Shift+P) — shows the type of the selected expression. — OxIDE: `Partial`: hover and type inlay hints show types (completion.md, D-101), with no action for a selected expression — **Medium** — viewing-reference-information.html
- **Quick Definition** (Ctrl+Shift+I) — a popup of the symbol's definition source; Ctrl-hover shows it too. — OxIDE: `Missing`: ⌘-hover only underlines the link (navigation.md) — **Low** — viewing-reference-information.html
- **Inline error messages and explanations** — the message of the error or warning at the caret is drawn in the editor after the line, with hints for fixing it. — OxIDE: `Missing`: messages show on hover only (code-actions.md) — **Medium** — viewing-reference-information.html
- **More Rust inlay hints** — implicit mutable borrows and reborrows (to help with borrow-checker errors) and other hint kinds, set in Settings ▸ Editor ▸ Inlay Hints. — OxIDE: `Partial`: type, parameter and chain hints only (profile-rust.md "Inlay hints") — **Low** — viewing-reference-information.html
- **Code vision: implementations count** — "N implementations" above traits and types, clickable. — OxIDE: `Partial`: usages and authors over declarations (editor.md, D-481); implementations show only as gutter arrows — **Low** — viewing-reference-information.html
- **Parameter Info delay setting** — OxIDE: `Missing` (opens on `(`/`,`, with no setting) — **Low** — viewing-reference-information.html
- **Copy tooltip text** (Alt-click a tooltip) — OxIDE: `Missing` — **Low** — viewing-reference-information.html

#### Code completion (rust-autocomplete-code.html, full-line-code-completion.html, postfix-code-completion.html)
- **Auto-import settings** — add unambiguous imports on the fly as you type, auto-import on paste, and an exclusion list for completion and auto-import (`Borrow`, `BorrowMut` by default; `::*` prefixes; trait methods only). — OxIDE: `Partial`: imports are added when a completion is accepted (completion.md "What completion inserts"); no on-the-fly or on-paste imports and no exclusion list (rust-analyzer's `completion.autoimport.exclude` isn't exposed) — **Medium** — rust-autocomplete-code.html
- **Add crate dependencies on paste** — pasting code that uses a popular crate offers to add it to Cargo.toml (Always, Never or Ask). — OxIDE: `Missing` — **Low** — rust-autocomplete-code.html
- **Completion for crates not yet in dependencies** — popular crates are suggested and added. — OxIDE: `Missing` — **Low** — rust-autocomplete-code.html
- **ML-ranked completion** — OxIDE: `Missing`: the server's order with prefix ranking (completion.md) — **Low** — rust-autocomplete-code.html
- **Full Line code completion** — a local model suggests whole lines as grey inline text; Tab accepts it, Ctrl+Right accepts a word, and there's a multi-line option. — OxIDE: `Missing`: no inline completion (coding agents are separate, coding-agents.md) — **Medium** — full-line-code-completion.html
- **Postfix completion** — `.if`, `.match`, `.let`, `.ok` and so on, with Ctrl+J listing what applies, editable and custom templates (`$EXPR$`), and the expand key (Tab, Space or Enter). — OxIDE: `Partial`: rust-analyzer's own postfix items may appear in the completion list (their text edits are applied, `oxide-lsp` completion `textEdit`), but there are no OxIDE templates, no settings and no Ctrl+J list — **Medium** — postfix-code-completion.html

#### Inspections and problems (file-and-project-wide-analysis.html through variable-lifetime-visualization.html)
- **Inspect Code / Run Inspection by Name** — a batch run over a scope (whole project, file, uncommitted files, directory, custom scope, tests included or not) into an Inspection Results tab: grouped by inspection, directory or severity, with exclude/include, a quick-fix pane, and export to HTML or XML. — OxIDE: `Partial`: the Project Errors tab shows check-on-save results for the workspace (problems.md, profile-rust.md "Clippy on save"); no scoped runs, no single-inspection runs, no export — **Medium** — running-inspections.html, resolving-problems.html
- **Code Cleanup and Fix All in file** — batch-apply quick fixes over a scope (also Silent Cleanup, on save and on commit); "Fix all '<problem>' in file". — OxIDE: `Missing` (no `cargo clippy --fix` or fix-all) — **Medium** — resolving-problems.html
- **Inspection profiles and severities** — enable or disable inspections, change severity per scope, custom severities and highlight styles, IDE and project profiles shared via VCS, import and export. — OxIDE: `Missing`: no configuration of rust-analyzer diagnostics (`diagnostics.disabled` isn't exposed) or of Clippy lints; weak warnings and hints aren't shown (problems.md, D-380) — **Medium** — customizing-profiles.html, configuring-inspection-severities.html
- **Suppress or disable from Alt+Enter** — add `#[allow(lint)]` or `//noinspection` for a statement, function or module; Disable inspection; Disable highlighting but keep the fix. — OxIDE: `Missing` beyond whatever fixes the server itself offers (code-actions.md) — **Medium** — disabling-and-enabling-inspections.html
- **Per-file highlighting level** (None, Syntax, All Problems; Ctrl+Alt+Shift+H) — OxIDE: `Missing` — **Low** — disabling-and-enabling-inspections.html
- **Analyze code on commit** — run inspections on the changed files before committing, with a review notification. — OxIDE: `Missing`: no commit checks in git.md besides sign-off — **Low** — running-inspections.html
- **External linter settings** — Clippy or `cargo check` with extra arguments, on the fly or not, a status-bar widget, and Run External Linter from the Cargo window. — OxIDE: `Partial`: Check on save and the choice of clippy or check (profile-rust.md "Clippy on save"); no extra arguments, no widget, no manual run — **Medium** — rust-external-linters.html
- **Problems window extras** — copy problem descriptions (Ctrl+C), an error details dialog, F4 Jump to Source, cycling tabs with Alt+Left/Right, an editable preview pane where fixes can be applied, and a Rustfmt errors tab. — OxIDE: `Partial`: a read-only preview, quick fixes, filter and grouping exist (problems.md) — **Low** — problems-tool-window.html
- **Variable lifetime visualization** — on a borrow-checker error, the borrowed variable's lifetime is marked with a vertical line and comments at its ends. — OxIDE: `Missing` — **Low** — variable-lifetime-visualization.html

#### Intention actions (intention-actions.html)
- **Intention settings** — Settings ▸ Editor ▸ Intentions lists every intention with a description and example, which you can disable, also from the Alt+Enter submenu. — OxIDE: `Missing` — **Low** — intention-actions.html
- **Assign a shortcut to an intention** from its Alt+Enter submenu — OxIDE: `Missing` — **Low** — intention-actions.html
- **Toggle the intention preview and hide the bulb** (Ctrl+Q in the list; Show intention bulb setting) — OxIDE: `Partial`: the preview and bulb always show (code-actions.md) — **Low** — intention-actions.html

#### Formatting (reformat-and-rearrange-code.html, rustfmt.html)
- **Reformat on save (Actions on Save)** — reformat (whole file or changed lines only), optimize imports, rearrange code, cleanup and update copyright on save, with a scope. — OxIDE: `Missing`: "Saving never reformats a file" (code-actions.md; Chris chose ⌥⌘L only, D-124) — **High** — saving-and-reverting-changes.html, rustfmt.html
- **Optimize Imports** (Ctrl+Alt+O, also in the Reformat File dialog) — OxIDE: `Partial`: only as a rust-analyzer assist in context actions (code-actions.md); no action, shortcut or on-save option — **Medium** — reformat-and-rearrange-code.html
- **Reformat File dialog and reformatting folders or the whole Cargo project** (Code ▸ Reformat Cargo Project with Rustfmt, from the Project view or the Cargo window) — OxIDE: `Missing`: ⌥⌘L on the current file or selection only — **Medium** — reformat-and-rearrange-code.html, rustfmt.html
- **Auto-Indent Lines** (Ctrl+Alt+I) — OxIDE: `Missing` — **Low** — reformat-and-rearrange-code.html
- **Rustfmt settings** — use rustfmt or the built-in formatter, extra arguments, channel (stable, beta, nightly, dev), environment variables, and a one-click rustfmt install. — OxIDE: `Missing`: formatting is rust-analyzer's `textDocument/formatting` with no settings — **Medium** — rustfmt.html
- **Exclude from formatting** — "Do not format" globs and `@formatter:off`/`@formatter:on` markers. — OxIDE: `Missing` — **Low** — reformat-and-rearrange-code.html
- **Reformat or run rustfmt on commit** — OxIDE: `Missing` — **Low** — rustfmt.html

#### Refactoring and code generation (refactoring-source-code.html, rust-generate-code.html)
- **Refactor This** (Ctrl+Alt+Shift+T) and dedicated refactoring actions — a popup of the refactorings that apply, plus Extract Variable/Function/Constant, Inline, Change Signature and Move with their own keys. — OxIDE: `Partial`: Rename (⇧F6) is the only refactoring action; extract, inline and the rest are reachable only through ⌥Enter as rust-analyzer assists (code-actions.md) — **High** — refactoring-source-code.html
- **Refactoring preview in the Find window and conflict dialog** — see every usage to change, exclude some, then Do Refactor; Refactor Anyway on conflicts. — OxIDE: `Partial`: a preview beside the context actions list, and Rename edits in place (code-actions.md) — **Low** — refactoring-source-code.html
- **Generate popup** (Alt+Insert) — getters, setters, constructors, trait impls and so on. — OxIDE: `Partial`: rust-analyzer's generate assists are in ⌥Enter, with no Generate menu or action — **Medium** — rust-generate-code.html
- **New ▸ Cargo Crate** in the Project view — makes a crate folder with Cargo.toml and `src/main.rs`. — OxIDE: `Partial`: New Project's Rust templates (profile-rust.md "New Rust projects"); the Project view's New offers File and Directory only — **Low** — rust-generate-code.html

#### Paired characters (completing-punctuation.html)
- **Pair insertion settings and Rust's raw-string `#` pairing** — insert paired brackets, quotes and `}` on Enter, and `#` pairs for raw strings. — OxIDE: `Missing` (see Auto-closing brackets above) — **High** — completing-punctuation.html

#### Live templates (using-live-templates.html, creating-and-editing-live-templates.html, template-variables.html, sharing-live-templates.html)
- **Live templates** — abbreviations expanded with Tab (`p`, `fmt`, `tfn`, `tmod`, `for`, `ifl`, `impl` …) and Insert Live Template (Ctrl+J). — OxIDE: `Missing`: only the server's snippets in completion (completion.md "Snippets") — **High** — using-live-templates.html
- **Surround with live template** (Ctrl+Alt+J, `$SELECTION$`) — OxIDE: `Partial`: Surround With has fixed statement templates per language (code-actions.md) — **Low** — using-live-templates.html
- **Create and edit templates** — Settings page, Save as Live Template, contexts, variables with functions (`date()`, `snakeCase()`, `clipboard()`, `rustSuggestIndexName()`, `complete()` …), `$END$` — OxIDE: `Missing` — **Medium** — creating-and-editing-live-templates.html, template-variables.html
- **Share templates** — copy and paste them as XML, export and import settings, Backup and Sync. — OxIDE: `Missing` — **Low** — sharing-live-templates.html

#### Emmet (using-zen-coding-support.html)
- **Emmet** — expand HTML, CSS and JSX abbreviations (`table>tr*3>td*2`), surround with Emmet, and Next/Previous Edit Point. — OxIDE: `Missing` (relevant to `oxide-lang-html`/`-css`/`-typescript`, not to Rust) — **Low** — using-zen-coding-support.html

#### Cargo.toml (toml-files.html)
- **Crate name and version completion from crates.io**, completion for features and local dependency paths, and navigating from a path dependency or feature to its source. — OxIDE: `Partial`: taplo completes and validates keys against SchemaStore's Cargo schema (`oxide-lang-toml`, D-330); no crates.io names or versions, and no feature or path navigation — **Medium** — toml-files.html
- **Crate version hints** — the version locked in Cargo.lock and the latest available, shown beside each dependency. — OxIDE: `Partial`: the Cargo tool window shows resolved versions (profile-rust.md); there are no hints in the editor and no latest version — **Medium** — toml-files.html
- **Cargo.toml inspections** — unknown crates, outdated versions, unused dependencies, cyclic features, each with a quick fix. — OxIDE: `Missing` (schema validation only) — **Medium** — toml-files.html
- **docs.rs gutter icon** on dependencies and `extern crate` — OxIDE: `Missing` — **Low** — toml-files.html

#### Conditional compilation (rust-cfg-support.html)
- **Cargo feature toggles** — gutter checkboxes in Cargo.toml and in `cfg` attributes enable or disable workspace features for analysis, with a quick fix to enable a missing feature. — OxIDE: `Missing` (no `cargo.features` setting sent to rust-analyzer) — **Medium** — rust-cfg-support.html
- **Target triple switcher** — in the status bar and the gutter beside `cfg(target_os/arch …)`, it re-analyses as that target. — OxIDE: `Missing` — **Medium** — rust-cfg-support.html
- **Greyed-out inactive code** — `cfg`-disabled blocks are dimmed. — OxIDE: `Missing`: rust-analyzer's `inactive-code` hint (an Unnecessary-tagged diagnostic) is dropped, because hints aren't shown and diagnostic tags aren't read (problems.md; no `DiagnosticTag` handling in `oxide-lsp`) — **Medium** — rust-cfg-support.html

#### Save and revert (saving-and-reverting-changes.html)
- **Autosave settings** — save when switching apps (on or off) and after N seconds idle. — OxIDE: `Partial`: saves on tab close, app switch and quit, always (local-history.md, D-076); no settings and no idle save — **Low** — saving-and-reverting-changes.html
- **Actions on Save** — reformat, optimize imports, rearrange, cleanup, update copyright, `eslint --fix`, upload, configured per project. — OxIDE: `Missing` (see Formatting) — **High** — saving-and-reverting-changes.html

#### Local History (local-history.html)
- **History of folders, the project and several files; restore deleted files** — OxIDE: `Missing`: the current file's history only (local-history.md) — **Medium** — local-history.html
- **Labels** (Put Label) and automatic labels for tests, runs and commits — OxIDE: `Partial`: automatic reasons Opened, Saved and Before an agent's edit only (local-history.md) — **Low** — local-history.html
- **Recent Changes** (Alt+Shift+C) — the project's recent changes as a list, revertible. — OxIDE: `Missing` — **Low** — recent-files-and-changes.html
- **Revert Selected and Later Changes, search revisions by content, Create Patch** — OxIDE: `Partial`: a whole-file revert and per-change arrows in the diff (local-history.md) — **Low** — local-history.html
- **Retention setting** (5 working days by default, configurable; 0 disables) — OxIDE: `Partial`: a fixed 5 days, and changes made while a file isn't open aren't kept — **Low** — local-history.html

#### Copyright (copyright.html)
- **Copyright profiles** — Velocity templates (`$today.year`, `$originalComment.match`), scopes, per-file-type comment format, Generate ▸ Copyright, Update Copyright over a folder, on save and on commit. — OxIDE: `Missing` — **Low** — copyright.html

#### Natural languages (proofreading.html, spellchecking.html, grammar.html)
- **Spellchecking** — typos in identifiers, strings, comments, Markdown and commit messages; fixes (with Rename for identifiers); Save to dictionary (global or project); custom `.dic` and Hunspell dictionaries; an accepted-words list. — OxIDE: `Missing` (`@spell` captures are only skipped as colours, D-378) — **Medium** — spellchecking.html
- **Grammar and style checks** — rules per language with exceptions, scope (strings, comments, docs, commits), and auto-fixing simple issues. — OxIDE: `Missing` — **Low** — grammar.html
- **More natural languages and AI agent spec analysis** (AGENTS.md, SKILL.md) — OxIDE: `Missing` — **Low** — proofreading.html

### Already covered
Checked and present in OxIDE: Find Action and Search Everywhere tabs (classes, files, symbols, actions) with fuzzy matching; duplicate, delete, join, move line and move statement; line and block comments; toggle case; extend and shrink selection; Unwrap/Remove and Surround With (Rust: if, loops, `unsafe`); multiple carets (⌥⇧-click, clone caret, next/all occurrences, add carets to line ends, column selection mode, per-caret paste); folding basics with the gutter and remembered folds; soft wrap; sticky lines (max 5, configurable); the minimap; Hide All Tool Windows (⇧⌘F12); the editor tab menu (close others/all/unmodified/left/right, copy path), middle-click close, tab reordering and dragging between groups; Split Right/Down and Split and Move; status-bar breadcrumbs with popups; Go to Line/Column; Declaration or Usages, Implementation(s), Type Declaration, Super Method; implementation gutter markers; Back/Forward; Show Usages and Find Usages in the Find window; File Structure popup and Structure tool window; line bookmarks (toggle and list); Recent Files; Parameter Info; hover and Quick Documentation (with ⌘-click inside); rendered doc comments; semantic highlighting; inlay hints (types, parameters, chains); code vision (usages and authors); completion with auto-import, snippets with placeholders and documentation beside the list; context actions with quick fixes, a preview and a bulb; Rename in place; Reformat Code (selection or file via rust-analyzer and rustfmt); scrollbar error marks; the Problems window (File and Project Errors, filter, severity grouping, preview, quick fixes); Clippy or check on save; the file encoding, line separator and indent widgets; external changes and the File Cache Conflict dialog; autosave; Local History per file (show, diff, revert, before agent edits).


## 4. Version control

Source: the help extract `07-Version_control`, all 47 pages. The extract has no Perforce, SVN, Mercurial or Local History pages, only passing mentions, so those aren't assessed here. What OxIDE has comes from `crates/oxide-workbench/src/docs/pages/git.md`, `docs/decisions.md` (D-151 to D-157, D-308 to D-320, D-428 to D-436, D-548) and the code (`crates/oxide-git/src`, `crates/oxide-workbench/src/{commit,log,diff,merge,git,branches/*}.rs`).

#### Repository setup and cloning
- **Clone from a hosting service, shallow clone, unshallow**: the Clone dialog lists the signed-in GitHub/GitLab account's repositories, and can clone with history cut to N commits; Git ▸ Unshallow Repository fetches the rest later. OxIDE: Partial: Clone takes a URL only, with progress, cancel and errors (git.md "Cloning a repository"). There's no hosting list, no shallow option and no Unshallow. Medium. (set-up-a-git-repository.html)
- **Add to VCS / ask when files are created**: Ctrl+Alt+A or Git ▸ Add, and a prompt to add each new file (setting under Version Control ▸ Confirmation: Ask, Add silently or Do not add). Force-adds ignored files. OxIDE: Partial: ticked unversioned files are added at commit time (git.md "Committing"). There's no Add action, no prompt and no setting. Low. (adding-files-to-version-control.html)
- **Add to .gitignore / .git/info/exclude**: context-menu actions on unversioned files, and Show Ignored Files in the Commit window. OxIDE: Missing (the Project view's menu has no Git submenu; the editor's has only Annotate). Medium. (set-up-a-git-repository.html)
- **Manage Remotes / Define remote**: a Git Remotes dialog to add, edit and remove remotes, and a "Define remote" link in Push when there's none. Edit Remote and Remove Remote are in the branches pane. OxIDE: Missing (the first push assumes `origin`). Medium. (set-up-a-git-repository.html)
- **Several Git roots in one project / Directory Mappings**: create repositories in subfolders, detect unregistered roots and offer to add them, map folders to a VCS. Log, branches and push work per root, with root colour stripes. OxIDE: Missing (one `Repo::discover` for the project root). Medium. (enabling-version-control.html, settings-version-control-directory-mappings.html)
- **Password storage policy**: Keychain, KeePass or don't save, for remote credentials. OxIDE: Missing by design: OxIDE leaves credentials to git's own credential helper (git.md). Low. (set-up-a-git-repository.html)
- **Git from WSL**: finds and uses Git in WSL on Windows. OxIDE: Missing (only a Path to Git executable setting). Low. (set-up-a-git-repository.html)

#### Change tracking in the editor and file status
- **Whitespace-only change colour, markers on the scrollbar**: a separate gutter colour for lines whose only change is whitespace, plus change marks on the error stripe. OxIDE: Partial: gutter markers in added, modified and deleted colours (git.md "Change markers"). There's no whitespace-only colour, and I found no evidence that change markers appear on the editor's scrollbar. Low. (adding-files-to-version-control.html, settings-version-control-confirmation.html)
- **Highlight folders containing changes**: Project-tree folders take "changed descendants" or "immediate changed children" colours. OxIDE: Missing (only files are coloured). Low. (adding-files-to-version-control.html)
- **Highlight recently changed files; check for conflicts with the server**: Confirmation settings. OxIDE: Missing. Low. (settings-version-control-confirmation.html)
- **Next/Previous Change in the editor** (Ctrl+Alt+Shift+Down/Up): jump between change markers. OxIDE: Missing (`diff.next` and `diff.previous` exist only in the diff viewer). Medium. (main-version-control-shortcuts.html)
- **VCS Operations popup** (Alt+`): one quick list of the Git commands. OxIDE: Missing (there's the Git menu, the Branches popup and Find Action). Low. (main-version-control-shortcuts.html)

#### Fetch, pull and Update Project
- **Pull dialog with options**: choose the remote and branch, and add `--rebase`, `--ff-only`, `--no-ff`, `--squash`, `--no-commit` or `--no-verify`. OxIDE: Partial: Git ▸ Pull is a plain `git pull` from the upstream, and a remote branch's menu has Pull Using Rebase/Merge (D-319). There's no dialog and no options. Medium. (sync-with-a-remote-repository.html)
- **Update Project dialog**: choose Merge, Rebase or Reset to the remote branch (remembered). Fetches every root, and updates submodules. OxIDE: Partial: Update Project… just runs Pull (`Act::UpdateProject` → `GIT_PULL`). There's no strategy choice, no Reset option and no submodule handling. Medium. (sync-with-a-remote-repository.html)
- **Update Info tab**: after an update, a Git-window tab lists the commits and files that arrived. OxIDE: Missing (the result is only in the status bar). Medium. (sync-with-a-remote-repository.html)
- **Periodic background fetch, check remote for incoming changes**: fetches every 20 minutes, and marks branches with unfetched incoming commits. OxIDE: Partial: "Fetch when the project opens" only (git.md). Low. (settings-version-control-git.html)
- **Update a recent project from the Home screen**: Version Control popup on a recent-project row (update, branches, worktree). OxIDE: Missing. Low. (manage-branches.html)
- **Fetch tags policy**: Auto, Sync (`--prune-tags`), Always or Never. OxIDE: Missing (fetch is `--all --prune`). Low. (use-tags-to-mark-specific-commits.html)

#### Commit
- **Partial commits: chunks and lines**: tick individual hunks, or single lines, in the commit diff; the rest stays uncommitted. OxIDE: Missing (D-154 "Not yet: partial commits (chunks)"; commits are per file). High. (commit-and-push-changes.html)
- **Git staging area mode**: optional Staged/Unstaged view; stage a file or a hunk from the gutter (hollow markers for staged lines); a three-way HEAD / Staged / Local diff to stage at line level; Unstage. OxIDE: Missing (commits exactly the ticked files, ignoring the index). High. (commit-and-push-changes.html, undo-changes.html)
- **Commit from the gutter**: a change marker's popup has a message field and "Commit this change", and can move the chunk to a changelist. OxIDE: Partial: the marker popup has Rollback and Show Diff only (git.md). Medium. (commit-and-push-changes.html)
- **Commit checks**: Reformat code, Optimize imports, Cleanup, Run rustfmt, Analyze code, Check TODO, Run tool, optionally after the commit. OxIDE: Missing (D-154 "Not yet: commit checks"). High for Rust (rustfmt, then clippy or analysis before commit). (commit-and-push-changes.html, commit-dialog.html)
- **Commit options**: Author override, a Run Git hooks toggle (`--no-verify`). OxIDE: Partial: Sign-off is a per-project setting (git.md). There's no Author field and no hooks toggle. Low. (commit-and-push-changes.html)
- **Amend an older commit (choose which)**: Amend can target any unpushed commit. OxIDE: Partial: Amend changes the last commit only (git.md). Low. (commit-and-push-changes.html)
- **Commit message history, completion and inspections**: pick from recent messages; complete file names in the message; inspections (subject length, blank line) with a Reformat quick-fix; `commit.template` used; "Clear initial commit message" setting. OxIDE: Missing (plain message editor). Medium. (commit-and-push-changes.html, commit-dialog.html)
- **Post-commit notification with Edit Commit Message**. OxIDE: Missing. Low. (working-with-git-tutorial.html)
- **Warnings: CRLF about to be committed, committing in detached HEAD or during a rebase**: a Line Separators Warning (Fix and Commit sets `core.autocrlf`) and a detached-HEAD warning. OxIDE: Missing. Low. (resolve-conflicts.html, settings-version-control-git.html)
- **Rollback dialog**: confirms, lists the files, and has "Delete local copies of added files". OxIDE: Partial: Rollback runs straight away, with no confirmation (D-154 "Not yet: a confirmation before Rollback"). Low. (undo-changes.html)
- **Commit window options**: Window or Float view mode, toggle commit controls, Local Changes as a Git-window tab, double-click opens Diff or Source, Group By directory or module. OxIDE: Missing (one fixed layout; the change list is flat, grouped only Changes and Unversioned). Low. (commit-and-push-changes.html)

#### Push
- **Push Commits dialog**: review the outgoing commits and their files and diffs before pushing; edit the target branch; Push All up to Here from the log; Define remote. OxIDE: Missing (Git ▸ Push pushes at once; D-319 notes "Push of another branch pushes to the first remote rather than opening a Push dialog"; the outgoing commits can be viewed in Sync Commits, D-320). High. (commit-and-push-changes.html)
- **Force push (`--force-with-lease`) and protected branches**: the Push button's menu has Force Push, which protected branches (a pattern list, or loaded from GitHub) forbid; protection also blocks history rewrites. OxIDE: Missing (no force push, so after a rebase or amend you need the terminal). High. (commit-and-push-changes.html, settings-version-control-git.html)
- **Push tags**: All (`--tags`) or Current Branch (`--follow-tags`) in the Push dialog. OxIDE: Partial: a single tag can be pushed from its menu (`branch_ops::push_tag`), but tags can't be pushed with commits. Low. (commit-and-push-changes.html)
- **Push Rejected handling**: offers Merge or Rebase and retries, with an "auto-update if rejected" setting. OxIDE: Missing (git's error is shown). Medium. (commit-and-push-changes.html)
- **Commit and Push settings**: whether to show the Push dialog, or only for protected branches. OxIDE: Missing (Commit and Push… pushes directly). Low. (settings-version-control-git.html)

#### Merge, rebase and cherry-pick
- **Merge dialog with options**: Git ▸ Merge with `--no-ff`, `--ff-only`, `--squash`, `-m`, `--no-commit`, `--no-verify`, `--allow-unrelated-histories`. OxIDE: Partial: Merge 'x' into 'y' from a branch's menu, with local changes stashed around it (D-319). There's no dialog and no options. Medium. (apply-changes-from-one-branch-to-another.html)
- **Rebase dialog with options**: `--onto` (new and old base), another branch to rebase, `--rebase-merges`, `--keep-empty`, `--root`, `--update-refs`, `--autosquash`, `--interactive`. OxIDE: Partial: Rebase onto, Checkout and Rebase onto, and Pull Using Rebase from the branch menus, plus continue, skip and abort (D-319). There's no dialog and no options. Medium. (apply-changes-from-one-branch-to-another.html)
- **Interactive rebase**: Interactively Rebase from Here in the log opens an editor to reorder, pick, edit (stop), reword, squash, fixup or drop commits, with a graph preview. OxIDE: Missing. High. (apply-changes-from-one-branch-to-another.html)
- **Cherry-pick from the log**: a toolbar or context action on commits, with conflicts landing in the Commit window; Highlight ▸ Non-Picked Commits. OxIDE: Partial: only Continue and Abort for a cherry-pick started elsewhere (`branches/model.rs`). No way to start one (D-428 "Not done: cherry-pick"). High. (apply-changes-from-one-branch-to-another.html)
- **Cherry-Pick Selected Changes**: apply only some files of a commit, as local changes. OxIDE: Missing. Medium. (apply-changes-from-one-branch-to-another.html)
- **Get from Branch / Get from Revision**: copy a whole file from another branch (Show Diff with Working Tree, or Compare with Branch) or from a commit into the working tree. OxIDE: Partial: Show Diff with Working Tree lists files and opens read-only diffs (D-320). There's no Get action and no Swap Branches. Medium. (apply-changes-from-one-branch-to-another.html, investigate-changes.html)

#### Branches
- **New Branch from a commit** in the log, and prefix suggestions while typing. OxIDE: Partial: new branch from HEAD or any branch/tag, with folder (prefix) suggestions listed (D-319). There's no "from commit" (the log has no context menu). Medium. (manage-branches.html)
- **Checkout and Update**: switch to a branch and pull it in one step. OxIDE: Missing (Checkout, and Update for a branch you're not on, are separate). Low. (manage-branches.html)
- **Restore workspace on branch switch**: remembers open files, the run configuration and breakpoints per branch and restores them. OxIDE: Missing. Medium. (manage-branches.html, settings-version-control-confirmation.html)
- **Deleted-branch notification with Restore, View Commits and Delete Tracked Branch**. OxIDE: Partial: deletes, and the status bar says whether unmerged commits were discarded. The tip is kept, but there's no Restore action (D-320 "Still not OpenIDEA's"). Medium. (manage-branches.html)
- **Compare with Current, whole-tree diff**: Compare with Current opens a Git-window tab where Ctrl+A lists every changed file; Swap Branches. OxIDE: Partial: a Sync Commits-style popup of the commits (D-320). There's no tab, no combined file list, no swap. Low. (manage-branches.html)
- **Two-dot range in the Branch filter** (`branch1..branch2`). OxIDE: Missing (the filter takes branch names; I couldn't confirm ranges are parsed). Low. (manage-branches.html)
- **Synchronous branch control across roots**. OxIDE: Missing (single root). Low. (manage-branches.html)
- **Copy branch name** (Ctrl+C on a branch). OxIDE: Missing (not found). Low. (manage-branches.html)

#### Worktrees
- **New Worktree dialog**: from any local or remote branch or tag, an optional new branch, project name, location; Copy local project setup (`.worktreeinclude`, generated with suggested patterns) and a Run setup script. OxIDE: Partial: New Worktree… asks only for a branch name and creates `../<repo>-<branch>` (D-428). Medium. (use-git-worktrees.html)
- **New Worktree from a branch's menu or the Home screen**. OxIDE: Missing (only from the Worktrees tab). Low. (use-git-worktrees.html)
- **Lock/Unlock and Prune**. OxIDE: Partial: locked and missing (prunable) worktrees are marked (D-428). No Lock, Unlock or Prune actions. Low. (use-git-worktrees.html)
- **The PR/MR title on a worktree row, Open Review, PR in a worktree**. OxIDE: Missing (no PR integration). Low. (use-git-worktrees.html)

#### GPG signing
- **Configure GPG Key and signature status**: settings to sign commits with a chosen key; the GPG signature state in the commit details and as a log column. OxIDE: Partial: git's own `commit.gpgsign` config applies, since OxIDE runs the user's `git`. There's no key picker and no signature display. Low. (set-up-GPG-commit-signing.html)

#### Diff viewer
- **Compare with Revision / Branch or Tag, for a file or folder**: from the Project view or editor, choose a commit, branch or tag to diff against. OxIDE: Missing (only against HEAD, a log commit, a local-history version, or a branch via Show Diff with Working Tree). High. (comparing-file-versions.html)
- **Moving across files**: Compare Previous/Next File (Alt+Left/Right), F7 past the last change continuing into the next file, Jump to Source (F4). OxIDE: Missing (one file per diff tab; D-320 "there's no multi-file diff view"). Medium. (comparing-file-versions.html)
- **More whitespace and highlighting modes**: Ignore whitespaces and empty lines; Split changes; None highlighting. OxIDE: Partial: Do not ignore, Trim and Ignore whitespaces; Words, Characters and Lines (git.md). Low. (comparing-file-versions.html)
- **Diff viewer extras**: a commit-hash tooltip on the left pane linking to the log; Annotate in the diff gutter; Ctrl+Shift+Tab to switch panes; the Ctrl+Shift+D command popup; show in a separate window; Align changes and Synchronize scrolling toggles; Editor settings (line numbers, whitespace, soft wrap). OxIDE: Partial: tabs only, always aligned and synced. Low. (comparing-file-versions.html)
- **External diff and merge tools**. OxIDE: Missing. Low. (comparing-file-versions.html)

#### Log and history investigation
- **A commit context menu in the log**: Checkout Revision, New Branch, New Tag, Cherry-pick, Revert, Undo Commit, Reset Current Branch to Here, Edit Commit Message, Fixup/Squash Into, Squash Commits, Drop, Interactively Rebase from Here, Create Patch, Copy Revision Number, Show Repository at Revision, Compare Versions. OxIDE: Missing (the log selects commits and shows their files; there are no commit actions; D-155, D-428). High. (investigate-changes.html, undo-changes.html, edit-project-history.html)
- **File history (Show History)**: a History tab with every commit that touched a file, an inline diff for each, Show All Affected Files, rename tracking, Get or Annotate a revision, Create Patch. OxIDE: Partial: the log's Paths filter shows the commits that touch chosen paths (D-312), but there's no file History tab or action. High. (investigate-changes.html)
- **Show History for Selection**: the history of a selected block of lines (or the caret line). OxIDE: Missing. Medium. (investigate-changes.html)
- **Directory history** from the Project view: Git ▸ Show History on folders. OxIDE: Partial: Paths filter ▸ Select in Tree… (git.md). There's no Project view action. Low. (investigate-changes.html)
- **Compare two commits**: select two commits ▸ Compare Versions lists the files changed between them. OxIDE: Missing. Medium. (investigate-changes.html)
- **Compare a commit's file with the local version, and Get from Revision**. OxIDE: Missing (a commit's file diff is against its parent). Medium. (investigate-changes.html)
- **Merge commit review**: changes from each parent, and a three-way view of how conflicts were resolved. OxIDE: Partial: a merge's files are listed against the first parent (D-155). Low. (investigate-changes.html)
- **Go to Hash/Branch/Tag** (Ctrl+F in the log), parent/child navigation with Left and Right, jump arrows along long branches, filters opened in a new tab, Open External Git Repository Log, Show Repository at Revision. OxIDE: Partial: the text filter matches a hash prefix, and Navigate Log to Branch Head exists (D-428). The rest is missing. Low to Medium. (investigate-changes.html)
- **Log view options and settings**: compact references, tag names, commit versus author time, columns (author, hash, date, GPG, GitHub checks), a diff preview panel, merged commits' changes shown separately, Git log indexing. OxIDE: Missing (fixed columns). Low. (settings-version-control-log.html)

#### Blame (Annotate)
- **Annotation interactions**: hover shows the commit's details and highlights its changes; commits coloured differently (age or commit colours); bold with an asterisk for lines changed in the current revision; Open on GitHub; issue links. OxIDE: Partial: date and author per line, a click selects the commit in the log (git.md), and code vision shows author marks per declaration (D-548). There's no hover popup and no colour scale (D-156 "Not yet"). Medium. (investigate-changes.html)
- **Annotate options**: View (revision, date, author format, commit number); Ignore Whitespaces (`-w`); Detect Movements Within/Across Files (`-M`, `-C`); commit timestamp; date format. OxIDE: Missing. Low. (investigate-changes.html)
- **Annotate Revision / Annotate Previous Revision / Hide Revision**: step back through history past a formatting commit, or exclude revisions. OxIDE: Missing. Medium. (investigate-changes.html)

#### Resolving conflicts
- **Conflicts dialog**: lists every conflicted file with Accept Yours, Accept Theirs or Merge… per file (or for several at once); Resolve All Simple Conflicts; Revert conflict resolution; Accept and Finish. A Merge Conflicts node in the Commit window, with Resolve and Abort Merge. OxIDE: Partial: conflicted files are coloured and listed, the merge tool opens per file, Accept Left/Right covers a whole file, and the operation is continued or aborted from the Branches popup (git.md, D-308, D-310). There's no list dialog with batch Accept Yours/Theirs. Medium. (resolve-conflicts.html)
- **Merge tool extras**: Resolve simple conflicts (both sides changed one line in non-overlapping places); Apply Non-Conflicting Changes from the left or right side only; a right-click Resolve using Left/Right; compare with Base; an auto-apply non-conflicting setting; a marker popup in the result pane; Save and Close returning to the list. OxIDE: Partial: Apply Non-Conflicting Changes for both sides, per-chunk accept or ignore, Accept Left/Right (git.md). Medium. (resolve-conflicts.html)

#### Changelists
- **Changelists**: named groups of local changes (New, Set Active, Move to Another Changelist Alt+Shift+M, drag, Delete); a changelist per hunk within a file; auto-created changelists on cherry-pick or revert; inactive-changelist highlighting and conflict dialogs; Track context. OxIDE: Missing (D-154 "Not yet: changelists"). Medium (most of their uses are also covered by the staging area, partial commits and worktrees). (managing-changelists.html, settings-version-control-changelist-conflicts.html)

#### Shelve and stash
- **Stash UI**: Git ▸ Stash Changes (message, Keep index); a Stash tab listing stashes with their file diffs; Apply, Pop, Unstash as a new branch, Reinstate Index, Drop, Clear; stash diffs against local or parent. OxIDE: Missing (stash is used only internally, by Smart Checkout and the stash around merge and rebase, `branch_ops.rs`). High. (shelving-and-unshelving-changes.html, settings-version-control-git.html)
- **Shelf**: shelve chosen files or changelists (dialog or silently), the Shelf tab, Unshelve (dialog or silently, by drag), Restore already-unshelved changes, Save to Shelf without reverting, Import Patches to the shelf, shelving base revisions for three-way merges, shelf location, combined stash and shelf tab. OxIDE: Missing. Medium (stash covers the core need). (shelving-and-unshelving-changes.html)
- **Clean working tree using Stash or Shelve** (setting for Update and Smart Checkout). OxIDE: Partial: always stash. Low. (settings-version-control-git.html)

#### Patches
- **Create Patch**: from local changes, a commit or a file revision, to a file or the clipboard (Copy as Patch), with base path, reverse and encoding options; a "When patch is created" setting. OxIDE: Missing (OxIDE highlights `.diff` and `.patch` files, `oxide-lang-diff`, but can't create them). Medium. (using-patches.html)
- **Apply Patch**: from a file or the clipboard, with a diff preview showing conflicts, directory-path mapping and leading-directory stripping, the target changelist, git-format patches filling the author and message, and detecting patches in the clipboard. OxIDE: Missing. Medium. (using-patches.html)

#### Undoing changes
- **Undo Commit**: the last unpushed commit's changes go back into local changes. OxIDE: Missing. High. (undo-changes.html)
- **Revert Commit and Revert Selected Changes**: a new commit reversing a commit or some of its files (several commits, one revert each). OxIDE: Missing (only continuing or aborting a revert already stopped part way; D-428 "Not done: … the details' Revert"). High. (undo-changes.html)
- **Drop Commit and Drop Selected Changes**: remove a commit, or some of its files' changes, from history. OxIDE: Missing. Medium. (undo-changes.html)
- **Reset Current Branch to Here**: Soft, Mixed, Hard or Keep. OxIDE: Missing (only "reset to remote" inside a remote checkout, D-319). High. (undo-changes.html)
- **Get a previous revision of a file** from its history. OxIDE: Partial: Local History's Revert to Revision for recent unsaved or uncommitted states (local-history.md). There's nothing for Git revisions. Medium. (undo-changes.html)

#### Tags
- **New Tag**: lightweight from a log commit, or annotated with Git ▸ New Tag (root, commit expression, message), or moved with Force. OxIDE: Missing (tags can be checked out, pushed and deleted from the Branches popup, `branch_ops::{push_tag, delete_tag}`, but not created). Medium. (use-tags-to-mark-specific-commits.html)
- **Delete a tag from a log commit's menu**; **Go to tag** in the log with completion. OxIDE: Partial: deleting from the Branches popup's Tags group (git.md). Low. (use-tags-to-mark-specific-commits.html)

#### Editing history
- **Edit Commit Message** (F2 on any unpushed commit). OxIDE: Partial: only the last commit, through Amend (git.md). Medium. (edit-project-history.html)
- **Fixup / Squash Into an earlier commit** (then Commit and Rebase), and fixup from file history. OxIDE: Missing. Medium. (edit-project-history.html)
- **Squash Commits**: select several commits ▸ one, with a merged message. OxIDE: Missing. Medium. (edit-project-history.html)
- **Extract Selected Changes to Separate Commit** (split a commit by files). OxIDE: Missing. Low. (edit-project-history.html)

#### Issue tracker navigation
- **Issue navigation patterns**: regex-to-URL rules (presets for JIRA and YouTrack) turning issue IDs in commit messages into links, in the log and in blame, with a preview on hover. OxIDE: Missing (only GitHub URLs, in agents' chat, are given titles: `oxide_git::forge`, D-265). Low. (handling-issues.html, settings-version-control-log.html)

#### GitHub integration
- **GitHub accounts**: OAuth or token sign-in, GitHub Enterprise, several accounts with a default per project, token refresh; Clone over SSH; settings (connection timeout, unread markers). OxIDE: Missing (`oxide_git::forge` reads link titles through the user's `gh` CLI only; there's no account management). Medium. (set-up-a-github-account.html, settings-version-control-github.html)
- **Share Project on GitHub**: create the remote repository (name, remote, private, description) and push. OxIDE: Missing. Low. (manage-projects-hosted-on-github.html)
- **Open on GitHub**: open the file at the current commit and line in the browser, from the editor, the Project view, blame or history. OxIDE: Missing. Medium. (manage-projects-hosted-on-github.html)
- **Pull Requests tool window**: create (base and head, title, description, reviewers, assignees, labels, draft, template) and a post-push notification; list with filters and sort; overview and timeline; check out the branch or open it in a worktree; merge, squash or rebase; close; request review; delete the merged branch. OxIDE: Missing. Medium. (create-and-merge-github-pull-requests.html)
- **PR code review**: Review Mode in the editor (pink markers, reviewer comments in the gutter); add single comments or a pending review, multi-line comments, suggestions with Apply locally or Commit; reply, resolve, react; @mentions; Submit (Approve, Request changes, Comment); viewed-file marks. OxIDE: Missing. Medium. (work-with-github-pull-requests.html)
- **Sync Fork**: adds or reuses an `upstream` remote and rebases onto the original's default branch. OxIDE: Missing. Low. (fork-github-projects.html)
- **Create Gist** from a selection, files or console output (secret or public, open in browser). OxIDE: Missing. Low. (share-code-with-gists.html)
- **GitHub Actions authoring**: completion for contexts (`github.*`, `steps.*`), `needs` and `runs-on`, action names, inputs and versions, cron and Docker images; inspections (cyclic or undefined jobs, undefined parameters); navigation; quick docs; New GitHub Workflow/Action file templates. OxIDE: Partial: the YAML language validates and completes workflows from SchemaStore's schema (`oxide-lang-yaml`). There are no context-aware completions, semantic inspections, navigation or new-file templates. Low. (github-actions.html)

#### GitLab integration
- **GitLab accounts** (tokens, several accounts, a default), Clone from the GitLab list, Share Project on GitLab, Open on GitLab. OxIDE: Missing. Low. (set-up-a-gitlab-account.html, clone-gitlab-project.html)
- **Merge Requests tool window and review**: create (squash, delete source branch), list and filter, timeline, checkout or worktree, Review Mode comments (drafts, multi-line, attachments), Approve, Revoke, Merge, Close. OxIDE: Missing. Low (Medium for GitLab users). (create-and-merge-gitlab-merge-requests.html, work-with-gitlab-merge-requests.html)
- **GitLab snippets** (project or personal, path handling modes, private, copy URL). OxIDE: Missing. Low. (share-code-with-gitlab-snippets.html)
- **GitLab CI/CD authoring**: highlighting of CI expressions, inspections (duplicated or undefined jobs and stages), completion, navigation, Find Usages and Rename of jobs and stages, shell injections in `script` blocks. OxIDE: Partial: schema-based YAML validation and completion through SchemaStore (`oxide-lang-yaml`). There's no job or stage navigation, rename or shell injection. Low. (gitlab-ci-cd.html)

#### Already covered
OxIDE already has these; I checked each against git.md, the decision log and the code:
- **Repository basics**: Git init (welcome, New Project and the Git menu); Clone by URL with progress and cancel; the user's own `git`, hooks and credential helper; a Path to Git executable setting.
- **Commit tool window**: Changes and Unversioned groups with checkboxes, Commit, Commit and Push, Amend of the last commit (message prefilled), Sign-off, Rollback, Show Diff.
- **In the editor**: live gutter change markers with Rollback and Show Diff; file status colours in the Project view and on tabs.
- **Remote operations**: Fetch (prune, optional on open), Pull, and Push (sets the upstream on first push), shown as background tasks.
- **Branch widget**: in the title bar, with incoming and outgoing counts and operation state.
- **Branches popup** (D-317 to D-320): search, recents, favourites, prefix folders, tags, Smart and Force Checkout, New, Rename and Delete, Merge, Rebase, Checkout and Rebase, Pull Using Rebase or Merge, Update a branch you're not on, Compare with, Show Diff with Working Tree, Show History, Push a branch, push and delete tags, Checkout Tag or Revision, continue, skip and abort for a stopped operation.
- **Git tool window**:
  - the Log: graph; a branches pane with its toolbar; text and hash filters with regex and case; Branch, User, Date and Paths filters over the whole history; the changes tree; commit details;
  - the Console;
  - the Worktrees tab: list, new, remove, open.
- **Diff viewer** (side-by-side and unified, editable right side, whitespace and highlight modes, collapse unchanged, revert per chunk).
- **Three-way merge tool**: per-chunk accept or ignore, Apply Non-Conflicting Changes, Accept Left/Right, deleted and binary conflicts.
- **Blame**: an annotation column (plus code vision author marks) whose click jumps to the log.
- **Local History**: show and revert.


## 5. Supported languages

Source: the help extract `09-Supported_languages`, all 35 pages: JSON, HTML, Markdown, XML (plus validation, DTD/XSD generation, schema references, XPath/XSLT, 6 pages), JavaScript (plus Bower, libraries, JSDoc, Chrome debugging, debugger console and configuration, coverage, documentation, postfix templates, linters, ESLint, refactoring), TypeScript (plus refactoring, running/debugging, linting, testing), Language Services, Style Sheets. This section has **no** pages for TOML, YAML, SQL, shell, Dockerfiles, HTTP client or regular expressions, so those aren't assessed here.

OxIDE references are relative to the repo root (`crates/…`, `docs/decisions.md`).

#### JSON

- **Schema widget on the status bar** — shows the schema applied to the file and lets you pick one from the catalog for a custom-named or scratch file ("No JSON schema" → choose). — OxIDE: `Missing` (the schema is chosen only by file name or `$schema`) — Medium — json.html
- **Custom schema mappings** — Settings ▸ JSON Schema Mappings maps files, folders and globs to a local schema file or URL, with the spec version chosen. Schemas apply to YAML too. — OxIDE: `Partial: a fixed list of 10 well-known files (`SCHEMAS` in crates/oxide-lang-json/src/lib.rs) plus a file's own `$schema`; D-329 lists "a settings page for custom schema mappings" as not done` — Medium — json.html
- **Whole SchemaStore catalog for JSON** — any file the schemastore.org catalog names gets its schema automatically, with settings to allow remote downloads, use the catalog, and always fetch the latest bundled schemas. — OxIDE: `Partial: one on/off setting (`json.schemas.enabled`); the JSON server has no catalog, so files outside the 10 hard-coded ones (e.g. `.vscode/*.json`, `rust-project.json`) get nothing unless they name a `$schema`` — Medium — json.html
- **Ignore schema for a file / scope-conflict warnings** — turn a schema off for one file, and get a warning when two mappings cover the same file. — OxIDE: `Missing` — Low — json.html
- **JSON5** — `.json5` files parse as JSON5, and the JSON5 syntax can be applied to all `*.json`. — OxIDE: `Missing` (D-328 "Not done: … `.json5`"; only `.json`, `.jsonc`, `.ipynb`) — Low — json.html
- **HTML descriptions in schemas** — `x-intellij-html-description` is rendered as rich documentation in Quick Documentation. — OxIDE: `Missing` (hover is whatever vscode-json-language-server sends) — Low — json.html

#### HTML

- **Built-in preview and Open in Browser** — View ▸ Open in Browser (built-in preview tab or any configured browser, hover icons popup, Alt+F2), served from a built-in web server, reloading on save or as you type, including linked JS/CSS. — OxIDE: `Missing` (previews exist for Markdown and SVG only; nothing opens an HTML file in a browser) — Medium — editing-html-files.html
- **Wrap with Tag and closing tags filled in** — Surround With ▸ Wrap with Tag, and the closing tag follows the opening one as you type its name. — OxIDE: `Missing` (no surround contribution in crates/oxide-lang-html; no auto-close or linked editing of tags in HTML, XML or JSX) — Medium — editing-html-files.html
- **Generate tags from a dropped file** — dragging a JS, CSS or image file from the Project view into HTML inserts `<script>`/`<link>`/`<img>` (with width and height). — OxIDE: `Missing` (path completion inside `src`/`href` comes from vscode-html-language-server) — Low — editing-html-files.html
- **MDN docs with browser compatibility** — the Documentation popup shows MDN's summary, deprecation (struck through) and limited browser support; Shift+F1 opens MDN. — OxIDE: `Partial: the HTML server's hover (MDN text and link); no compatibility or deprecation styling, no External Documentation action` — Low — editing-html-files.html
- **Images from references** — Ctrl+Shift+I previews a referenced image in a popup; Jump to External Editor opens it in a configurable image editor. — OxIDE: `Partial: go to the file opens the image viewer tab (D-532); no popup preview, no external editor` — Low — editing-html-files.html
- **Open Source Code from URL** — fetch a web page's HTML into the editor. — OxIDE: `Missing` — Low — editing-html-files.html
- **Extract Include File** — refactoring that moves an HTML fragment (or a `<script>` block) into its own file and references it. — OxIDE: `Missing` — Low — editing-html-files.html
- **Custom HTML tags** — Alt+Enter "Add [tag] to custom HTML tags", and a list in the Unknown tag inspection, so framework tags aren't flagged. — OxIDE: `Missing` — Low — editing-html-files.html
- **Full Line completion** — a local ML model completes whole lines in HTML. — OxIDE: `Missing` (no local-model inline completion) — Low — editing-html-files.html

#### Markdown

- **Headings in Structure, File Structure and breadcrumbs; section folding** — the Structure tool window and the File Structure popup list headings so you can jump around a long document. — OxIDE: `Missing` (`markdown_grammar()` in crates/oxide-lang-markdown/src/lib.rs sets no `with_symbols` or `with_scopes`, so there are no symbols or folds; there's no server to provide them either) — High — markdown.html
- **Links to files and headers: completion, navigation, Find Usages, Rename** — completion for relative file paths and `#anchor`s, Ctrl+Click to the header or file, Find Usages on a header, and renaming a header updates its links. — OxIDE: `Missing` (no Markdown language server, e.g. marksman; the language contributes grammars, comments and the preview only) — High — markdown.html
- **Preview rendering of images, block quotes, task lists and HTML** — the preview renders the full CommonMark/GFM document, images included. — OxIDE: `Partial: headings, lists, emphasis, strikethrough, inline code, coloured code blocks, tables and Mermaid (doc_popup.rs uses only ENABLE_STRIKETHROUGH | ENABLE_TABLES); D-316 notes that block quotes, images and task lists render as plain paragraphs, and no raw HTML or footnotes are rendered` — High — markdown.html
- **Preview scroll sync** — the preview scrolls with the source (and you can turn that off). — OxIDE: `Missing` (D-316 "the preview doesn't scroll with the editor") — Medium — markdown.html
- **Floating formatting toolbar and shortcuts** — selecting text shows a toolbar (heading level, bold, italic, strikethrough, code, link, bullet/numbered/check lists) with Ctrl+B/I, Ctrl+Shift+S/C/U. The toolbar can be customised or hidden. — OxIDE: `Missing` — Medium — markdown.html
- **Insert… popup** — Alt+Insert inserts a Link (wrapping the selection, taking a URL from the clipboard), an Image (dialog), a Table (size picker), or a Table of Contents. — OxIDE: `Missing` — Medium — markdown.html
- **Table editing in the editor** — Tab moves between cells, Shift+Enter adds a row, columns re-align as you type, cells are aligned visually without changing the text, a format-fix inspection with preview, and row/column inlay markers to move, insert, remove, select and align. — OxIDE: `Missing` (tables render in the preview; the editable table view is for CSV/TSV only) — Medium — markdown.html
- **List smart keys** — indentation adjusts to the list hierarchy as you type, and lists renumber as you type (sequential, all `1.`, or the previous number). — OxIDE: `Missing` — Medium — markdown.html
- **Run commands from Markdown** — gutter ▶ (Ctrl+Shift+F10) on shell commands in a README's code blocks, run in the file's folder or the project's. — OxIDE: `Missing` (the Markdown language contributes no runnables) — Medium — markdown.html
- **Reformat, hard wrap and Fill Paragraph** — Reformat Code with Markdown code style settings (wrapping, blank lines, indentation), wrapping as you type, and Edit ▸ Fill Paragraph. — OxIDE: `Missing` (no formatter or server) — Medium — markdown.html
- **Coding assistance inside code fences** — fenced code gets its language's completion, inspections and intentions, with settings to turn off injection or errors in fences. — OxIDE: `Partial: fences are highlighted in their language (queries/injections.scm); no completion or diagnostics in them` — Low — markdown.html
- **Drag and drop images or files to insert links**, plus a gutter action to configure an image or convert it to HTML `<img>`. — OxIDE: `Missing` — Low — markdown.html
- **Math** — `$…$` and `$$…$$` TeX/LaTeX rendered in the preview. — OxIDE: `Missing` — Low — markdown.html
- **PlantUML diagrams** — rendered in the preview (Mermaid via a plugin). — OxIDE: `Partial: Mermaid is drawn (D-384); PlantUML is missing` — Low — markdown.html
- **Table of contents** — generate or update a `<!-- TOC -->` list of headings; Alt+Enter "Omit heading from table of contents". — OxIDE: `Missing` — Low — markdown.html
- **Preview layout and styling** — split horizontally or vertically (with a default-layout setting), set the preview font size (with Increase/Decrease actions), and use custom CSS from a file or rules. — OxIDE: `Missing` (the split is side by side only) — Low — markdown.html
- **Line comment as `[//]: # (…)`** — Ctrl+/ comments out a line as an empty link label, inserting the blank line it needs. — OxIDE: `Partial: commenting uses `<!-- -->` block comments (lib.rs CommentContribution)` — Low — markdown.html
- **Export and import** — export to HTML and PDF, and to DOCX via Pandoc; import Word documents (Pandoc configured under Tools ▸ Markdown). — OxIDE: `Missing` — Low — markdown.html

#### XML (XML, validation, DTD/XSD, schema references, XPath, XSLT)

- **XML coding assistance** — structure validation, schema-aware completion, formatting (Ctrl+Alt+L) and indentation by code style, unwrapping and removing tags (Ctrl+Shift+Delete). — OxIDE: `Partial: tree-sitter highlighting, parse errors, folding, sticky headers and element symbols; no language server ("lemminx is Java", D-370), so no completion, validation or formatting` — Low — working-with-xml.html
- **Import unbound namespaces** — Alt+Enter "Create namespace declaration" for a tag or attribute whose namespace isn't bound. — OxIDE: `Missing` — Low — working-with-xml.html
- **Full validation against XSD/DTD** — a Validate action that checks structure against the schema or DTD, results in a Message view, with settings for the default HTML language level and XSD 1.0/1.1. — OxIDE: `Missing` — Low — validating-web-content-files.html
- **Schema and DTD references** — for an unresolved `schemaLocation` or DOCTYPE, quick fixes to fetch the external resource, map it to a local file, ignore it, or add `xsi:schemaLocation`. — OxIDE: `Missing` — Low — referencing-xml-schemas-and-dtds.html
- **Generate DTD from XML; convert DTD to XSD or RELAX NG** — OxIDE: `Missing` — Low — generating-dtd.html
- **Generate an instance document from an XSD, and an XSD from an instance** — OxIDE: `Missing` — Low — generating-instance-document-from-xml-schema.html, generating-xml-schema-from-instance-document.html
- **XPath** — Evaluate XPath (simple and advanced modes, context namespaces and variables, highlighted results or Usage view), Find by XPath across a scope, Show Unique XPath, and XPath Viewer settings (highlight colours, error-stripe markers). — OxIDE: `Missing` — Low — xpath-expression-evaluation.html, xpath-search.html, xpath-expression-generation.html, xpath-plugin-settings.html
- **XSLT** — template and parameter checks, navigation and refactoring, plus XSLT run configurations (input XML, output to console, tab or file, parameters, VM args). — OxIDE: `Missing` (`.xsl` opens as plain XML) — Low — xpath-and-xslt-support.html, xslt-run-configurations.html

#### JavaScript

- **ESLint integration** — ESLint diagnostics as you type, "ESLint: Fix '<rule>'" and "Fix current file", `eslint --fix` on save, automatic or manual configuration (package, config file, working directories, extra options, rules directory), a "Run for files" glob, overriding rule severities, importing code style from the ESLint config, and JavaScript Standard Style. — OxIDE: `Missing` (no ESLint server or runner in crates/; the TypeScript server's diagnostics only) — Medium — eslint.html, linters.html, linting-typescript.html
- **Prettier and code-style options** — reformat with Prettier or `.editorconfig`, plus JS/TS code style settings (decorator wrapping, the Imports tab). — OxIDE: `Partial: formatting is the TypeScript server's; no Prettier integration and no JS code style settings` — Medium — javascript-specific-guidelines.html, typescript-support.html
- **Refactorings** — Move Symbol (F6, raising visibility), Pull Members Up, Rename with comments/strings/text and a scope, renaming the file along with its class, a preview of dynamic usages, Introduce Parameter (optional or required), Variable, Constant and Field, Extract Function (dialog), Superclass, Interface and Type Alias, destructuring parameters, Inline, Change Signature (propagating parameters), and converting default and named exports. — OxIDE: `Partial: LSP rename; OxIDE's own intentions (destructuring, conversions); TypeScript 6 beside 7 gives Extract to constant/function, Move to a new file and TS's other refactors (profile-typescript.md); TypeScript 7 alone has none; no Introduce Parameter/Field, Pull Up, Extract Superclass/Interface, Change Signature, or rename-file-with-class` — Medium — specific-javascript-refactorings.html, specific-typescript-refactorings.html
- **Project security (Safe Mode)** — opening an unfamiliar project asks whether to preview it in Safe Mode (no scripts or runs), trust it, or not open it. — OxIDE: `Missing` (no trust prompt in the docs; this is a platform concern, relevant to Cargo's build scripts too) — Medium — javascript-specific-guidelines.html
- **Inlay hints for JS/TS** — parameter-name hints (with an exclude list), type hints, function return types, method-chain return types, numeric enum values, and hints that are Ctrl+Click links. — OxIDE: `Partial / unverified: the platform shows LSP inlay hints, but the TypeScript servers are started with empty settings and init options (crates/oxide-lang-typescript/src/lib.rs:214-250), and typescript-language-server sends no hints until its `inlayHints` preferences are set; there are no per-kind settings` — Medium — javascript-specific-guidelines.html, typescript-support.html
- **Debugging in Chrome** — a JavaScript Debug configuration for an app on the built-in server, a localhost dev server (Ctrl+Shift+click a URL in the terminal or Run window) or a remote server with URL-to-folder mappings; async stacks, dedicated and service workers, Chrome extensions (Attach to Node.js/Chrome), Reload in Browser, and your own Chrome user data. — OxIDE: `Partial: Node debugging through js-debug (D-526); no browser targets, and no attaching to a running Node (`--inspect`)` — Low — debugging-javascript-in-chrome.html, running-and-debugging-typescript.html
- **Interactive debugger console (REPL)** — evaluate JS with completion during a debug session, previews of objects, `console.group` shown as trees, severity filters, `%c` CSS styling, and links to the source of each log line. — OxIDE: `Partial: the Debug window's Console shows output only; expressions go through Evaluate Expression and watches (debugger.md)` — Low — interactive-debugger-console.html
- **Debugger stepping options** — skip scripts whose URL matches glob patterns (with `!` negation), honour source maps' `ignoreList`, smart step into, and a toggle to ignore source maps. — OxIDE: `Partial: Node's internals are skipped (D-526); none of this is configurable` — Low — configuring-javascript-debugger.html
- **Coverage for JS, TS and CSS** — run with coverage in Chrome; a Coverage tool window, per-file percentages in the Project view, and gutter markers. — OxIDE: `Missing` (profile-typescript.md, Not supported yet: "Code coverage") — Low — capturing-unused-javascript-code.html
- **JSDoc stubs** — typing `/**` + Enter generates `@param`/`@returns`, plus a Fix Doc Comment action. — OxIDE: `Missing` (doc comments are rendered, not generated) — Low — creating-jsdoc-comments.html
- **Postfix templates** — `expr.if`, `.not`, `.var` and the like for JS/TS, with custom templates (`$EXPR$`, `$END$`), a choice of expansion key, and per-template toggles. — OxIDE: `Missing` (none in crates/; D-461 left them out for Java too; Rust's come from rust-analyzer) — Low — using-postfix-templates.html
- **Documentation look-up extras** — an MDN link and Shift+F1 External Documentation, npm package docs from `package.json` or import names, a Documentation tool window (pinned and unpinned tabs), and documentation URLs for libraries. — OxIDE: `Partial: server hover and Quick Documentation; no External Documentation, npm docs or documentation tool window` — Low — viewing-javascript-reference.html, typescript-support.html
- **JavaScript libraries** — download TypeScript definitions (`@types`) by intention, from `package.json` or on the Libraries page; a Node.js Core library; per-folder library scopes (HTML/DOM vs Node); download a CDN-linked library; custom libraries; External Libraries in the Project view. — OxIDE: `Partial: `node_modules` is excluded and the TypeScript server resolves dependencies; no library configuration, `@types` install action or External Libraries node` — Low — configuring-javascript-libraries.html
- **Auto-import options** — ES6 vs CommonJS chosen automatically or by popup, imports added on completion, an auto-import tooltip on unresolved names, the `type` modifier policy (auto/always/never), support for `import defer` and `import source`. — OxIDE: `Partial: the server's add-import quick fixes for ESM and CommonJS (profile-typescript.md); no auto-import tooltip and no settings` — Low — javascript-specific-guidelines.html, typescript-support.html
- **npm install from `package.json`** — Run 'npm install' from the context menu of `package.json`. — OxIDE: `Missing` (scripts run as Package Script configurations; nothing installs dependencies) — Low — javascript-specific-guidelines.html
- **More new-project templates** — Bootstrap, HTML5 Boilerplate, React, React Native, and a Vite playground with onboarding tips. — OxIDE: `Partial: TypeScript ▸ Application and JavaScript ▸ Application only` — Low — javascript-specific-guidelines.html
- **Language version (ES5.1 / ES6+ / Flow), per folder** — OxIDE: `Missing` (no Flow support; the TypeScript server decides the rest) — Low — javascript-specific-guidelines.html
- **Run JavaScript in a browser** — open the HTML file that references the script in a browser. — OxIDE: `Missing` (see HTML: Open in Browser) — Low — javascript-specific-guidelines.html
- **Bower** — package management on the Bower settings page. — OxIDE: `Missing` (Bower is obsolete) — Low — using-bower-package-manager.html

#### TypeScript

- **TypeScript service settings** — choose the TypeScript package (project, bundled, or a custom path, Yarn 2 aware), pass service options when there's no `tsconfig.json`, Show project errors, Show suggestions, the service-powered type engine, and localised messages (`--locale`). — OxIDE: `Partial: the version is chosen automatically (the project's TypeScript, then a global install, TS 7 vs older; profile-typescript.md); no manual package path, options or toggles` — Low — typescript-support.html
- **Project-wide TypeScript errors** — the language service checks the whole project and lists the results in Problems ▸ Project Errors. — OxIDE: `Partial: Project Errors lists whatever a server reports, and the TypeScript server reports open files only` — Low — typescript-support.html
- **Compiling TypeScript** — a TypeScript tool window with compile errors, Compile actions, Recompile on changes, and New ▸ tsconfig.json File. — OxIDE: `Missing` (a `tsc` package script works as a run configuration) — Low — running-and-debugging-typescript.html, typescript-support.html
- **Install type declarations quick fix** — Alt+Enter on an untyped import installs `@types/…` and updates `package.json`. — OxIDE: `Missing` (not offered as an action; unverified whether the server's command is executed) — Low — typescript-support.html
- **Node.js Test Runner loaders** — a Language field set to TypeScript, the tsx or ts-node loader built in, and a custom loader through Node options (`-r jiti/register`). — OxIDE: `Partial: node:test runs and debugs from the gutter (D-372), relying on Node 23.6+ stripping types; no loader choice (only free-form Arguments)` — Low — testing-typescript.html

#### Language Services

- **Memory handling for the TypeScript service** — after an out-of-memory error, restart the service and either add 1000 MB at a time (up to 25% of RAM) or stop at a set limit; a configurable startup timeout. — OxIDE: `Missing` (Language Services shows status and has a manual Restart; no memory limit, automatic restart on OOM, or startup timeout) — Low — language-services.html

#### Style Sheets

- **Sass (indented syntax) and Stylus** — OxIDE: `Missing` (CSS, SCSS and LESS only; D-328 lists `.sass` as not done) — Low — style-sheets.html
- **Style sheet refactorings** — create and move rulesets, introduce variables. — OxIDE: `Missing` (only what vscode-css-language-server offers) — Low — style-sheets.html

### Already covered

**JSON:** highlighting, folding and keys as symbols, JSONC, and validation, completion and hover against `$schema` and SchemaStore for well-known files (D-329). **HTML:** highlighting, `<script>`/`<style>` injection, and the HTML server's completion, hover and formatting (D-401). **Markdown:** the editor/preview split with an Editor / Editor and Preview / Preview menu (D-316), headings, lists, tables, code coloured by language and Mermaid in the preview (D-269, D-384), code-fence highlighting, comments, and New ▸ Markdown File. **XML:** highlighting, folding, element symbols and SVG drawn beside its source (D-370, D-532). **JavaScript/TypeScript:** the TypeScript 7 and ≤6 servers with project-version detection, TypeScript 6 beside 7 for refactors, implementation markers and Super Method, OxIDE's own intentions and Surround/Unwrap, rendered doc comments, regex injection, the Node/Bun/Deno engine choice, package-script run configurations, Jest/Vitest/node:test/bun:test with gutter ▶ and results, Node debugging with js-debug including child processes, Rerun Failed, New Project templates, and Go to Type Declaration (profile-typescript.md, D-370 to D-372, D-526). **Language Services:** a status widget listing each server's state, with Restart. **CSS:** CSS, SCSS and LESS highlighting, plus the CSS server's validation, completion, hover and formatting (D-330).

Not in this section's pages, but checked while here: no CSS colour swatches or colour picker in the editor (no `textDocument/documentColor` in crates/oxide-lsp or the workbench), no Emmet, and `.http` files don't run requests (D-531).


## 6. Integrated tools and Deployment

Sources: `13-Integrated_tools.txt` (Terminal, Rust REPL, Axum, HTTP Client and its 11 reference pages, HTTP Client CLI, LinkedIn Connected Apps, Solana) and `06-Deployment.txt` (14 pages: deployment, server configurations, Remote Host, upload/download, folder diff, remote editing, SSH configurations, SSH terminal). OxIDE was checked in `crates/oxide-workbench/src/docs/pages/terminal.md`, `crates/oxide-workbench/src/terminal.rs`, `crates/oxide-terminal/src/lib.rs`, `crates/oxide-lang-http/src/lib.rs` and `docs/decisions.md` (D-444, D-453, D-531).

#### Terminal

- **Search in the terminal**: Ctrl+F/⌘F searches the whole session (prompt, commands, output), with a Match case toggle. OxIDE: Missing. D-129 lists it as "not yet", and `terminal.rs` has no find. (The Run console has find, D-176/D-273, but the terminal doesn't.) High. terminal-emulator.html
- **Rename a terminal tab**: Rename Session in the tab's context menu. OxIDE: Partial. Tabs take the program's OSC title (D-453 setting) and the Default tab name setting, but there's no manual rename. Medium. terminal-emulator.html
- **Split terminal tabs into groups**: Split Right/Down, Split and Move, dragging a tab to an edge, Unsplit, and Go to Next/Previous Splitter. OxIDE: Missing. Terminal tabs only reorder along one bar (D-344). Medium. terminal-emulator.html
- **Open a terminal tab as an editor tab**: Open as Editor Tab (⌥⇧↩) or drag it to the editor area, and Return to Tool Window. The session keeps running while it moves. OxIDE: Missing. Medium (useful for CLI coding agents). terminal-emulator.html
- **Sessions restored across restarts**: tab names, working directories and shell history are kept when the project or IDE closes. OxIDE: Missing. A reopened project's Terminal starts empty, with no session until used (D-394). Medium. terminal-emulator.html
- **Shell command completion**: a popup of commands, options, paths and git branches as you type (bash/zsh/PowerShell), with configurable keys. OxIDE: Missing. D-453 leaves it out ("no shell integration yet"). Medium. terminal-emulator.html
- **Separators between executed commands** (shell integration): commands are marked off visually. OxIDE: Missing (D-453 "left out"). Low. terminal-emulator.html
- **Drag and drop files into the terminal**: a drop on the output pastes the path, and a drop on the tab bar opens a new tab in that folder. OxIDE: Missing (no drop handling in `terminal.rs`). Medium (sending paths to CLI agents). terminal-emulator.html
- **Clear terminal (⌘K) and keyboard tab switching**: ⌘K clears the screen; ⌥←/⌥→ switch tabs, and ⌥↓ lists all tabs. OxIDE: Missing. The only terminal action is `terminal.newSession`; tabs are switched by clicking. Medium. terminal-emulator.html
- **Ctrl-click a folder to locate it in the Project view**, and a link tooltip with Open: a folder outside the project opens in the file manager. OxIDE: Partial. ⌘-click opens files at `:line:col`, URLs and OSC 8 links (terminal.md "Links"), but there's no folder-to-Project-view jump and no tooltip. Low. terminal-emulator.html
- **Predefined sessions in WSL / Dev Container environments**, grouped by environment. OxIDE: Partial. The ⌄ menu lists local shells (D-444), but there are no environment groups and no WSL/containers. Low (macOS first). terminal-emulator.html
- **Selectable terminal engine** (Reworked/Classic). OxIDE: Missing, deliberately (D-453). Low. terminal-emulator.html

#### Rust REPL console

- **Rust REPL (evcxr)**: an interactive console with highlighting and completion, a variables pane, `:dep` to add crates, history, and Ctrl+Enter to execute. It opens from Tools ▸ Rust ▸ Rust REPL. OxIDE: Missing. Nothing in the code or decisions mentions evcxr, and the only REPL is the debugger's evaluate context. Medium. rust-repl.html

#### Axum / web framework endpoints

- **URL path and query completion for Axum routes**, including in non-Rust files. OxIDE: Missing. Medium. axum.html
- **Go to endpoint definition/usages and route inlay hints**: Ctrl+B between a route's URL and its handler, with inlay hints on route calls. OxIDE: Missing (rust-analyzer gives none of this). Medium. axum.html
- **Endpoints tool window**: endpoints by package, with a generated HTTP request for each (editable, remembered, Submit Request), documentation, and client code examples in several frameworks (saved to scratch). OxIDE: Missing. Medium. axum.html

#### HTTP Client

- **Executing requests from `.http`/`.rest` files**: a gutter ▶ runs one request or all in sequence. OxIDE: Partial. `oxide-lang-http` gives highlighting, JSON/XML/GraphQL injections, requests as symbols, comments, an icon and New ▸ HTTP Request, but "requests don't run yet" (D-531, `lib.rs` header). High for web-service work, Medium overall. http-client-in-product-code-editor.html
- **Response viewer**: the response in the Services/Run window with formatting, opening the response file, JSONPath/XPath extraction, and comparing responses. OxIDE: Missing. Medium. http-client-in-product-code-editor.html
- **Request history and response files**: `http-requests-log.http`, links to the response below scratch requests, and output redirected with `>>`/`>>!`. OxIDE: Missing. Low. http-client-in-product-code-editor.html, exploring-http-syntax.html
- **HTTP Request run configurations**: a run/debug configuration per request, found from Run Anything and Search Everywhere by request name. OxIDE: Missing (no HTTP run type). Low. http-client-in-product-code-editor.html
- **Environments and variables**: `http-client.env.json` and `http-client.private.env.json`, switching environments, in-place `@var`, per-request variables, dynamic variables (`$uuid`, `$timestamp`, `$random.*`, localized), system environment variables, and iterating over collections (`request.iteration()`). OxIDE: Partial. `{{ }}` and variables are highlighted only; nothing resolves them, completes them or picks an environment. Medium. http-client-variables.html
- **Pre-request and response handler scripts (JavaScript)**: `client.test`/`assert`/`log`/`exit`, `client.global` variables and headers, `response.body`/headers/contentType, stream handling, imported JS files, DOM/XML parsing, URLSearchParams, btoa/atob, shell commands, and a crypto API (hashes, HMAC, RSA, ECDSA, JWT signing). OxIDE: Done (D-830, D-833: Boa in a WebAssembly sandbox), except shell commands (no processes in the sandbox, Chris's) and real-time streams (handled once the body has all come). Low to Medium. http-client-reference.html, http-response-reference.html, http-client-crypto-api-reference.html, javascript-api-supported-by-http-client.html, response-handling-examples.html, http-response-handling-api-reference.html
- **OAuth 2.0 authorization**: auth configurations in the env file (authorization code, client credentials, password, device, PKCE), tokens acquired through the browser, `{{$auth.token}}` and `{{$auth.idToken}}`, custom parameters and headers. OxIDE: Missing. Low. oauth-2-0-authorization.html
- **cURL conversion**: pasted cURL becomes an HTTP request, the dialog converts it, and a request can be copied as cURL. OxIDE: Missing. Medium. http-client-in-product-code-editor.html
- **Editing assistance for `.http` files**: completion for hosts, methods, headers and OpenAPI endpoints; header docs; reformat; live templates (`gtr`, `mptr`); custom HTTP methods; and Move HTTP Requests refactoring. OxIDE: Partial. Highlighting, folding through the grammar, and the Structure view's symbols exist; completion, docs, formatting, templates and the Move refactoring don't. Low. http-client-in-product-code-editor.html
- **Request syntax options**: HTTP/2 and Prior Knowledge, `@no-redirect`, `@no-log`, `@no-cookie-jar`, `@timeout`, `@delay`, multipart/form-data with files, and `< file` bodies. OxIDE: Partial (highlighted only, never executed). Low. exploring-http-syntax.html
- **Cookies jar, WebSocket requests, GraphQL over HTTP/WebSocket, proxy settings, client SSL/TLS certificates.** OxIDE: Missing. Low. http-client-in-product-code-editor.html
- **HTTP scratch files** (⌘⇧N ▸ HTTP Request), and scratch files generally. OxIDE: Missing. There are no scratch files; D-426 notes "Scratch files … don't exist yet". Medium (scratch files are a daily IntelliJ habit). http-client-in-product-code-editor.html
- **HTTP Client CLI (`ijhttp`)**: runs `.http` files headless with environments, a log level, response files, Docker localhost resolution and JUnit XML reports. OxIDE: Missing. Low. http-client-cli.html

#### Solana (Experimental plugin)

- **Anchor/Solana support**: detection from Anchor.toml, Anchor.toml completion and inspections, Sync Anchor Keys, Anchor build/test run configurations, a Surfpool localnet, and a Solana tool window (wallet, programs, deploy, copy program ID, transaction and account explorer, custom networks). OxIDE: Missing. No Anchor/Solana profile exists, though it would fit as a Rust tooling profile (ADR 0021). Low (niche). rust-solana-experimental.html

#### LinkedIn Connected Apps (plugin)

- **Feature-usage proficiency levels and a LinkedIn badge**: a status-bar widget, levels tracked locally, OAuth sync. OxIDE: Missing. Low (not an IDE capability). linkedin-connected-apps.html

#### Deployment (FTP/SFTP/WebDAV)

- **Server access configurations**: in-place, local/mounted-folder and remote (FTP/FTPS/SFTP/WebDAV) configurations with root, URL, folder mappings, a default server (with a status-bar widget) and server groups. OxIDE: Missing. Nothing in the code or decisions covers deployment, SFTP or WebDAV. Low for Rust (mostly web/PHP workflows). deploying-applications.html, configuring-synchronization-with-a-remote-host.html, creating-in-place-server-configuration.html, creating-local-server-configuration.html, creating-a-remote-server-configuration.html, server-groups.html
- **Remote Host tool window**: browse a server's files, create, move, rename and delete them, edit the local copy, and compare with it. OxIDE: Missing. Low. accessing-files-on-remote-hosts.html
- **Upload/download**: manual Upload to, from the Commit window, after commit and after VCS update; automatic upload on save (Always, or on explicit save) to the default server; delete remote files when local ones are deleted; a temp file during upload; a File Transfer log window; download from the server. OxIDE: Missing. Low. uploading-and-downloading-files.html
- **Upload customization and exclusions**: exclude by name pattern, excluded paths per server, protocol options (passive mode, permissions, timeouts). OxIDE: Missing. Low. customizing-upload.html, excluding-files-and-folders-from-deployment.html
- **Compare and sync with deployed versions, and the folder Diff Viewer**: compare a file or folder with its remote version; a two-pane folder diff by content, size or timestamp, with per-item upload/download/delete actions and Synchronize Selected/All. OxIDE: Missing. There's no remote diff and no folder-to-folder diff view (`diff.rs` is file diffs). Low (folder diff alone: Medium as a general tool). comparing-deployed-files-and-folders-with-their-local-versions.html
- **Edit individual remote files**: open a remote file in the editor as a temporary copy, with an upload/compare/revert toolbar and a warning before discarding changes. OxIDE: Missing. Low. editing-individual-files-on-remote-hosts.html

#### SSH

- **SSH configurations**: saved host, user and port with password, key-pair (OpenSSH/PuTTY) or agent authentication; per-project or global; Test Connection; OpenSSH config parsing (`ssh -G` or the legacy parser's directives). These are reused by deployment, remote interpreters and SSH sessions. OxIDE: Missing. Medium (they underpin remote work). create-ssh-configurations.html
- **SSH terminal sessions**: Tools ▸ Start SSH Session with a chosen SSH configuration or Vagrant, a default encoding, and the choice asked on every run. OxIDE: Partial. Terminal ⌄ ▸ New SSH Session… runs the system `ssh` to a typed `user@host` (D-444, terminal.md). Since that reads `~/.ssh/config`, aliases work, but there are no saved configurations, no list to pick from and no Vagrant. Low. running-ssh-terminal.html, terminal-emulator.html

#### Already covered

These were checked and OxIDE has them. The Terminal tool window starts sessions in tabs, in the project folder or the chosen start directory, from Open In ▸ Terminal, and in other detected shells from the ⌄ menu (bash/zsh/fish, D-444). Tabs reorder by dragging and show a running spinner. Settings ▸ Tools ▸ Terminal matches RustRover's page: start directory, environment variables, font, size and line height, shell path, default tab name, program title as tab name, minimum contrast, bell, close on exit, mouse reporting, Escape to editor, copy on select, middle-click paste, hyperlinks, Option as Meta, cursor shape (D-453). Path/URL/OSC 8 links open with ⌘-click at `:line:col`. Full-screen programs and the mouse work, there's 10k lines of scrollback, true colour, and IME. Tool windows can be moved to other anchors. `.http`/`.rest` files have highlighting, body language injections, requests as Structure symbols, and New ▸ HTTP Request (D-531). A basic SSH session runs through the system `ssh`.


## 7. AI, Remote development, Dev Containers

References are paths in the OxIDE repo. "Agent docs" means `crates/oxide-workbench/src/docs/pages/coding-agents.md`.

#### AI: in-editor assistance (AI Assistant)

- **Inline code completion (single line and whole block)**: AI Assistant suggests the rest of a line or a whole block as ghost text while you type, following the project's style and naming. OxIDE: `Missing`. Nothing in the code or decisions.md under "inline completion", "ghost text" or "copilot"; `completion.md` covers only the language server's popup. Importance: High. ai-assistant-in-jetbrains-ides.html
- **Next edit suggestions**: after an edit, AI Assistant proposes the next related edit and jumps to the next place that probably needs changing. OxIDE: `Missing`. Importance: Medium. ai-assistant-in-jetbrains-ides.html, ai.html
- **AI Chat with models (no agent needed)**: a chat with a chosen model that answers questions about the project, with files, folders, symbols or commits as context and a switch to agent mode. OxIDE: `Partial`: every chat is an ACP agent session (agent docs). There is no model chat without an agent and no agent-mode toggle. Importance: Low (agents cover most of it). ai-assistant-in-jetbrains-ides.html
- **AI provider setup (subscription, own API keys, local models)**: AI Assistant runs on JetBrains AI, the user's own keys for third-party models, provider accounts or local models. OxIDE: `Partial`: agents use their own sign-in (ADR 0014). OxIDE has no model or provider layer of its own, so there are no API keys or local models. `oxide-acp` parses `authMethods` (`AuthMethod`, lib.rs:49), but the workbench never shows or uses them, so an agent that needs signing in can't do it from OxIDE. Importance: Medium. ai-assistant-in-jetbrains-ides.html, agents-in-rustrover.html
- **Code insights**: AI features in the editor such as explaining code. OxIDE: `Missing` outside the agent chat ("Add to Agent Chat" only attaches the code). Importance: Low. ai.html
- **AI commit message generation**: an agent or AI writes the commit message from the diff. OxIDE: `Missing`: the Commit Message field (`git.md`) has no generate action. Importance: Medium. agents-in-rustrover.html
- **Resolve merge conflicts with an agent**: hand a conflicted merge to an agent. OxIDE: `Missing`: there is a three-way merge tool (`git.md` "Resolving merge conflicts") but no agent action. Importance: Low. agents-in-rustrover.html

#### AI: Agent workspace (JetBrains Air)

- **Agent registry (browse, install, update ACP agents)**: a curated catalogue of ACP agents from an online JSON file (an organization can host its own), installed and updated from the IDE. OxIDE: `Partial`: four built-in agent contributions (Claude, Codex, Gemini, OpenCode), one custom ACP command, and installed agents found on PATH or run through npx (agent docs "Turn an agent on"). There is no registry, browsing, install or update UI. Importance: Medium. agents-in-rustrover.html
- **Agent presets**: saved setups of agent, mode, model and reasoning effort, picked from the toolbar widget or New Session. OxIDE: `Partial`: mode and model (and any `configOptions` the agent sends) are picked in each session's composer; nothing saves them as a preset. Importance: Low. agents-in-rustrover.html
- **Agent widget in the main toolbar and a global prompt (Ctrl twice)**: start a session from anywhere with a prompt popup. OxIDE: `Partial`: there is `agents.newSession` and the Agent Sessions window, but no toolbar widget or global prompt popup. Importance: Low. agents-in-rustrover.html
- **Run an agent in the cloud**: sessions run on remote or cloud infrastructure, not only locally or in a worktree. OxIDE: `Missing` (local and worktree only). Importance: Low. agents-in-rustrover.html
- **Agent sessions in the agent's terminal interface**: a session can use the agent's own TUI instead of the structured chat, and still be managed as a session. OxIDE: `Partial`: a CLI agent can be run by hand in the Terminal, but it isn't a session (it doesn't appear in Agent Sessions and its changes aren't tracked). Importance: Low. agents-in-rustrover.html
- **More context for attachments: folders, commits, screen, skills**: a prompt can attach folders, commits, context from the screen or particular agent skills. OxIDE: `Partial`: files, selections, images and video, drag and drop, and `@` file lookup (agent docs "Adding files and selections"). It can't attach folders, commits, symbols, screen context or skills; decisions.md D-287 left the + menu's "MCP Servers…" and "Skills…" out on purpose. Importance: Medium. agents-in-rustrover.html
- **Review changes with code notes**: while reviewing an agent's diff, add notes on code snippets asking it to explain or rework them. OxIDE: `Partial`: there is a Review diff, Undo and Rollback per file, the Changes sidebar, and plan "Request changes" (agent docs). Diff lines can't carry notes back to the agent. Importance: Medium. agents-in-rustrover.html
- **User-configured MCP servers for agents**: extend agents with external MCP tools and data sources configured in the IDE. OxIDE: `Missing`: only OxIDE's own `oxide` server is passed (`set_mcp_servers` in `crates/oxide-workbench/src/agents.rs`); D-287 says "no MCP configuration is passed to agents". Importance: Medium. ai-assistant-in-jetbrains-ides.html

#### AI: the IDE's MCP server

- **Code intelligence tools for agents**: the IDE's MCP server offers `get_file_problems`/`lint_files` (inspections), `build_project`, `get_symbol_info` (quick docs), `search_symbol`, `analyze_calls` (call hierarchy), `rename_refactoring`, `reformat_file`, and dependency and module listing, so agents check their work deterministically. OxIDE: `Partial`: the `oxide` server has only the Preview tools and the docs tools (`crates/oxide-workbench/src/agent_tools.rs`). It offers no diagnostics, symbols, rename, format, build or call hierarchy, though OxIDE has all of these through LSP. Importance: High. mcp-server.html, agents-in-rustrover.html
- **Execution and run-configuration tools**: `get_run_configurations` (including the run points in a file), `execute_run_configuration` with one-off overrides, and `execute_terminal_command` in the IDE terminal, with a "brave mode" that skips confirmations. OxIDE: `Missing` from the MCP server. Agents run commands themselves through ACP. Importance: Medium. mcp-server.html
- **Editor, file, VCS and search tools**: `get_all_open_file_paths`, `open_file_in_editor`, `list_directory_tree`, `search_text`/`search_regex`/`search_file` (index-backed), `read_file` (including library sources), `apply_patch`, `create_new_file`, `get_repositories`, `git_status`. OxIDE: `Missing` (agents use their own file tools; the trigram index isn't offered to them). Importance: Medium. mcp-server.html
- **Debugger tools**: start a debug session, set breakpoints, read stacks, frames and variables, evaluate. They appear in the IDE's tool list (the `xdebug_*` tools); the page lists them only in part. OxIDE: `Missing` from the MCP server (OxIDE has a DAP debugger). Importance: Low. mcp-server.html
- **MCP server for external clients over a network transport, with auto-configuration**: an Enable switch with a consent dialog; Auto-Configure for detected clients (Claude Code, Codex, VS Code…), globally or per project; Copy SSE, Stdio or HTTP Stream config; a banner suggesting setup when Claude or Codex starts in the terminal. OxIDE: `Partial`: `oxide mcp` over stdio serves only the docs tools to outside agents, and the user adds it by hand (`agents-and-docs.md`, `agent-claude.md`). It has no IDE tools, no live connection to the running IDE, no auto-configure and no terminal banner. Importance: Medium. mcp-server.html
- **Per-tool exposure and router-only mode**: settings to turn each exposed tool on or off, and a router tool that hides rarely used tools to save context. OxIDE: `Missing`. Importance: Low. mcp-server.html

#### Remote development (Gateway, SSH backends, WSL)

- **Remote development over SSH (thin client and remote backend)**: from the Welcome screen or File ▸ Remote Development, connect over SSH and deploy an IDE backend to the host (download, upload, or the company's own build), and work on a remote project with indexing, build, run and debug on the server. OxIDE: `Missing`. decisions.md has no remote backend; the only SSH is the Terminal's "New SSH Session…" (D-444, a plain `ssh` pty). The run configuration reference leaves out "Run on" since there are no remote targets (D-173). Importance: High (for users who build on servers or Linux boxes), otherwise Medium. remote-development-starting-page.html, remote-development-a.html, remote-development-overview.html
- **SSH configurations**: saved host, port, user, password or key pair with passphrase, `~/.ssh/config` parsing, proxy, Test Connection. OxIDE: `Missing` (D-444: "no saved hosts, keys or options"). Importance: Medium. remote-development-a.html
- **Backend management**: choose and change the backend version, custom install path, heap size, stop a backend, uninstall backends, register a backend installed by hand, recent remote projects. OxIDE: `Missing`. Importance: Low (depends on remote development). remote-development-a.html
- **Server-to-client flow (connection links)**: start a headless backend on the server (`remote-dev-server.sh run`) and join it with a tcp, https or gateway link. OxIDE: `Missing`. Importance: Low. remote-development-a.html, security-model.html
- **WSL2 projects**: open a project inside WSL2, either with a backend there or natively as a local project. OxIDE: `Missing` (no WSL handling anywhere; Windows isn't a current target). Importance: Medium (High for Windows users). remote-development-starting-page.html, remote-development-a.html
- **Dev environment providers**: Google Cloud Workstations, Gitpod or Ona, Coder, CodeCanvas, Codespaces, CodeCatalyst through provider plugins. OxIDE: `Missing`. Importance: Low. remote-development-a.html, remote-development-overview.html
- **Port forwarding and reverse port forwarding**: forward a remote app's listening port from the Run window, the control centre or the CLI (`openUrlOnClient`); local-to-remote ports; persisted per project; can be turned off by policy. OxIDE: `Missing`. Importance: Medium (part of remote development). security-model.html
- **Backend control centre**: ping, CPU, RAM and disk of the host, forwarded ports, the backend's log, heap settings with restart, the backend's main window, Collect Host and Client Logs. OxIDE: `Missing`. Importance: Low. work-inside-remote-project.html
- **Files between local and remote**: copy and paste or drag files into the remote project; Download File to Local Machine. OxIDE: `Missing`. Importance: Low. work-inside-remote-project.html
- **Plugins on the remote host and credential storage on the backend**: install plugins on the host (CLI or UI, "On Host"); choose how the backend stores credentials (KeePass, memory only). OxIDE: `Missing`. Importance: Low. work-inside-remote-project.html, faq-about-remote-development.html
- **Fully offline (air-gapped) remote setup**: host backends and clients internally, point the launcher at them, manage client versions. OxIDE: `Missing`. Importance: Low. fully-offline-mode.html
- **Collect logs and diagnostic data**: Help ▸ Collect Logs and Diagnostic Data, which bundles the logs for a support report. OxIDE: `Missing` as an action (there are environment-variable traces like `OXIDE_TRACE_STALLS`, but no log bundle). Importance: Low. remote-development-troubleshooting.html, security-model.html
- **Telemetry consent and data sharing settings**: switches for error reports, anonymous usage statistics and AI code-related data. OxIDE: `Missing` (OxIDE collects no telemetry, so there is nothing to consent to). Importance: Low. security-model.html
- **OpenTelemetry tracing and metrics export**: export the IDE's spans to an OTLP endpoint (for example Jaeger) and write metrics CSVs, including connection metrics for remote sessions. OxIDE: `Missing`. It has its own trace switches (`OXIDE_TRACE_FRAMES`, `OXIDE_TRACE_STEPS`) but no OTLP export. Importance: Low. open-telemetry-tracing-and-metrics.html

#### Dev Containers

- **Start a Dev Container from `devcontainer.json`, mounting or cloning the sources**: a gutter action on `devcontainer.json` ("Create Dev Container and Mount Sources…" or "…and Clone Sources") builds the container with Docker, shows the build in Services, and opens the project inside it, with a remote backend or in "native mode". OxIDE: `Missing`. `devcontainer.json` is only a JSON-with-comments file type (D-397); there is nothing about containers in the code. Importance: Medium (High for teams that standardize on dev containers). start-dev-container-inside-ide.html, connect-to-devcontainer.html, getting-started-with-dev-containers.html
- **Dev Container from the Welcome screen or a Git repository, on local or remote Docker**: build a container from a local `devcontainer.json` or a Git URL (detecting the config automatically), on local Docker or Docker over SSH. OxIDE: `Missing`. Importance: Medium. start-dev-container-from-welcome-screen.html, start-dev-container-for-a-remote-project.html
- **New ▸ Dev Container Config from templates**: generate `.devcontainer/devcontainer.json` from a list of templates. OxIDE: `Missing`. Importance: Low. start-dev-container-from-scratch.html
- **`devcontainer.json` editing support**: completion for properties, Features (including local Features, `devcontainer-feature.json`), variables, and the JetBrains `customizations` (backend, plugins, settings); "Add Modified Settings from IDE". OxIDE: `Partial`: highlighting and JSON with comments; any completion comes from the JSON server's schema catalogue, if it maps the file (D-397). There are no IDE settings or plugins customizations and no Feature references. Importance: Low. customizing-devcontainer-json-file.html, prerequisites-for-dev-containers.html
- **Docker Compose based containers (several services)**: dev containers defined through Compose properties. OxIDE: `Missing`. Importance: Low. connect-to-devcontainer.html
- **Git settings and SSH agent forwarded into the container**: copies `user.name`, `user.email`, `pull.rebase` and aliases from the global `.gitconfig`, and uses the local SSH agent to clone. OxIDE: `Missing`. Importance: Low. customizing-devcontainer-json-file.html, using-ssh-keys.html, forward-credentials.html
- **Recent Dev Containers and their lifecycle**: on closing, keep or stop the container; Welcome screen list with rebuild, stop, delete and collect logs; Show Dev Containers; Manage Dev Container Backends. OxIDE: `Missing`. Importance: Low. recent-dev-containers.html, start-dev-container-inside-ide.html
- **Podman support**: build dev containers through a Podman machine. OxIDE: `Missing`. Importance: Low. podman-integration.html
- **Docker integration and container registries**: Docker connections, a Services ▸ Docker node and registries such as Google Artifact Registry (Docker V2). Dev Containers build on these. OxIDE: `Missing`: Dockerfiles are only a language (highlighting and `docker-langserver`, D-398), with no Docker daemon integration. Importance: Medium. connect-to-registries.html
- **Dev Container CLI (`ijdevc`)**: build a dev container artifact from `devcontainer.json` for CI or pre-built environments. OxIDE: `Missing`. Importance: Low. dev-container-cli.html

#### Already covered

OxIDE has these fully or nearly so:
- **Agent workspace basics:** an ACP agent client (`oxide-acp`, ADR 0014). Installed agents are found on PATH and in the usual install places, or fetched on demand (Claude Code, Codex, Gemini CLI, OpenCode, a custom ACP command).
- **Sessions:** sessions as editor tabs, the Agent Sessions tool window (status, rename, delete, resume through `session/load`, fork), and sessions in their own git worktree with Accept and Rollback.
- **The chat:** a prompt queue with edit, interrupt and remove; slash commands; mode and model pickers (any `configOptions`); permission cards; question forms; plan review.
- **Context and cost:** the context-window meter with compact, plus limit, cost and time meters.
- **Attachments:** files, selections, images and `@` file references.
- **Review and undo:** per-edit diff with Review and Undo, the Changes sidebar (whole session or last turn, rollback), and Local History behind every agent write.
- **Notifications:** alert sounds.
- **The IDE's own MCP server for agents:** served over ACP, with the Preview and documentation tools, plus `oxide mcp` (stdio) for external agents.

On the remote side, OxIDE has only an SSH terminal tab (D-444). For dev containers it has Dockerfile, Compose YAML and `devcontainer.json` language support (D-397, D-398).


## 8. Database tools and SQL

Source: the help extract `12-Database_Tools_and_SQL` (127 pages). URLs are relative to `https://www.jetbrains.com/help/rust/`.

What OxIDE has for this area: `oxide-lang-sql` (tree-sitter-sequel grammar for the common dialects, curated highlights, statement folding, `--`/`/* */` comments, an icon, New ▸ SQL File, and `sql-language-server` over LSP, which gives keyword completion and linting, plus a schema if the user writes a `.sqllsrc.json` connection file; D-401, D-408); `oxide-lang-csv` with `TableView`, an editable windowed table for CSV/TSV (D-386, D-387); SQL highlighted inside Markdown code fences (injection by name). There is **no database connectivity**: the database tool is deferred to a Phase 5 that starts with an ADR (D-527; PLAN.md). `TableModel` was designed so query results could later use it. No grammar's `injections.scm` injects SQL into another language's strings.

#### Connecting: data sources, drivers, sessions

- **Data sources (connection configurations)**: named connection settings (host, port, user, database or file, driver URL, options), created from the Database tool window, copied, deleted, grouped in folders, coloured, shared between projects and IDE instances, exported and imported as ZIP, saved as templates, and stored in `dataSources.xml` (passwords kept apart). Includes quick-start demo data sources and creating one from a JDBC URL. OxIDE: Missing (only sql-language-server's own `.sqllsrc.json`, written by hand, for completion). Importance: Medium (Rust services commonly use Postgres, SQLite or MySQL). managing-data-sources.html, data-source-templates.html, quick-start-with-database-functionality.html
- **Vendor support**: connection pages and DBMS-specific options for about 40 engines: PostgreSQL, MySQL, MariaDB, SQLite, DuckDB, SQL Server (with LocalDB and Kerberos), Oracle (with OCI and Wallet), Redshift (SAML, Okta), Snowflake (key pair, Okta, Duo, Google SSO and MFA), BigQuery (four auth methods), ClickHouse, CockroachDB, Cassandra, MongoDB (with OIDC), Redis, DynamoDB, DocumentDB, Couchbase, Db2, Derby, H2, HSQLDB, Hive, Exasol, Greenplum, Sybase, Vertica, Azure SQL, plus "basic support" for any JDBC driver. OxIDE: Missing. Importance: Medium for PostgreSQL, SQLite and MySQL; Low for the rest. amazon-redshift.html … vertica.html, other-databases.html
- **Drivers**: downloading and pinning driver versions, user driver files and library paths, driver options and VM settings. OxIDE: Missing (a pure-Rust design would use native wire-protocol clients instead of JDBC). Importance: Low. jdbc-drivers.html, data-sources-and-drivers-dialog.html
- **SSH tunnels and SSL**: built-in SSH tunnel (password, key, agent, jump host, a database inside Docker), SSL certificates and truststores, SSL settings copied between sources, Kubernetes port forwarding. OxIDE: Missing. Importance: Medium (reaching staging databases). configuring-ssh-and-ssl.html, connect-to-a-database-with-ssh.html, data-sources-and-drivers-dialog.html
- **Cloud provider connections**: AWS, Google Cloud and Azure accounts that list and create data sources. OxIDE: Missing. Importance: Low. clouds.html, clouds-aws.html, clouds-google-cloud.html, clouds-azure.html
- **Connection options**: time zone, keep-alive, auto-disconnect, a startup query, refresh on connect, object and schema filters, read-only mode, single-database mode. OxIDE: Missing. Importance: Low to Medium (read-only mode matters for production safety). configuring-database-connections.html
- **Transactions**: auto or manual commit, isolation level, Commit and Rollback on the toolbar, per-source defaults. OxIDE: Missing. Importance: Medium (needed once queries run). configuring-database-connections.html, database-output-tool-window.html
- **Sessions**: connections wrapped as sessions with clients (consoles, files, data editors), shown in Services, switched, moved to their own tabs, disconnected. OxIDE: Missing. Importance: Low. managing-connection-sessions.html, connecting-to-a-database.html
- **Connectivity troubleshooting and logs**: step-by-step connection diagnostics, SSL handshake fixes, WSL and local-database notes, SQL logs. OxIDE: Missing (nothing to troubleshoot yet). Importance: Low. connectivity-problems.html, cannot-connect-to-a-database-because-of-sslhandshakeexception.html, troubleshooting-materials.html, cannot-connect-to-mysql-5-1.html

#### Introspection and metadata

- **Schema introspection**: loads catalogs, schemas, tables, columns, keys, indexes, routines and their sources into a cache that drives the tree, completion and resolution; has three introspection levels, pre-introspected system catalogs, MongoDB field sampling, force refresh, and clearing the cache. OxIDE: Missing (sql-language-server can read a schema from its own connection file, which OxIDE neither sets up nor verifies). Importance: Medium (the basis for schema-aware SQL completion). introspection.html, introspection-levels.html, pre-introspected-objects-from-system-catalogs.html, how-to-fetch-more-fields-for-mongodb-introspection.html, cannot-find-a-database-object-in-the-database-tree-view.html
- **DDL data sources and mappings**: treat a folder of `.sql` DDL files (for example, migrations) as a virtual schema for completion, navigation and diagrams; dump a live database to DDL files; sync changes both ways through DDL mappings. OxIDE: Missing. Importance: Medium (sqlx and Diesel projects keep their schema as migration files, so this gives schema-aware SQL without a live database). ddl-data-sources.html, ddl-mappings.html

#### Database Explorer (Database tool window)

- **Database tool window**: a tree of data sources, databases, schemas, tables, columns, keys, indexes, views, routines, users and roles, with speed search, filters, show more schemas, a group viewed as a table, quick documentation, scroll from editor, folders, grouping by prefix, comments and last-refresh times, indent guides, per-kind view options, icons. Includes a quick table backup. OxIDE: Missing. Importance: Medium. database-tool-window.html, database-objects.html, databases.html, schemas.html
- **Object management (create and modify UI)**: create, modify and drop databases, schemas, tables, columns, primary and foreign keys, indexes, views, users and roles (with grants) through the Create/Modify dialogs, which preview the DDL; Confirm Drop; reorder, hide or show columns; set a table read-only. OxIDE: Missing. Importance: Low. create-and-modify-dialogs.html, confirm-drop-dialog.html, working-with-the-data-editor.html, columns.html, primary-keys.html, foreign-keys.html, indexes.html, views.html, database-users-and-roles.html
- **Virtual objects**: virtual foreign keys (with rules and their debugging, used in completion and row navigation), virtual views and virtual columns defined only in the IDE. OxIDE: Missing. Importance: Low. virtual-foreign-keys.html, virtual-views.html, virtual-columns.html
- **Editing object source code**: edit a view's or routine's DDL from the tree, list pending changes in the Database Changes tool window, diff modified against stored versions, warnings about outdated cached sources, state colours; generated DDL saved to SQL files. OxIDE: Missing. Importance: Low. modifying-source-code-of-database-objects.html, database-changes-tool-window.html, working-with-ddl-definitions.html
- **Default schema and search path**: a default schema per console or data source; PostgreSQL and Redshift search paths, kept across restarts. OxIDE: Missing. Importance: Low. schemas.html

#### Query console and running SQL

- **Query consoles**: SQL scratch files attached to a data source, kept outside the project (Scratches and Consoles), created, duplicated, renamed, grouped, given a default schema, with their own Local History. OxIDE: Missing (OxIDE has no scratch files at all). Importance: Medium. query-consoles.html, code-editor-tips-and-ref-db-tools-and-sql.html
- **Query files and attaching SQL files to a data source**: any `.sql` file can be attached to, switched between or detached from data sources and schemas, run in full by a run configuration (against several data sources too), stopped and paused, or run from Search Everywhere. OxIDE: Missing (`.sql` files are edited only; nothing runs them). Importance: Medium (running migrations or seed scripts from the editor). query-files.html, run-sql-files.html, working-with-user-files.html
- **Executing statements**: Ctrl+Enter runs the statement at the caret or the selection (also a selection as one statement); stored procedures; Execute to File; run from the Structure tool window; cancel running statements and connections; resolve modes (Playground or Script). OxIDE: Missing. Importance: Medium. run-a-query.html, run-queries-and-files.html
- **User parameters**: `?`, `:name`, `${x}` style placeholders prompted for at run time, with custom patterns (including ones matching sqlx's `$1` or other host-language placeholders) and arrays. OxIDE: Missing. Importance: Medium (lets queries copied from Rust code run as they are). run-a-query.html
- **Query history**: per-data-source history of executed statements in a searchable dialog. OxIDE: Missing (Local History covers file edits, not executions). Importance: Low. run-a-query.html
- **Explain plans and flame graphs**: Explain Plan and Explain Analyse as a tree/table, a diagram, the raw plan, or a flame graph. OxIDE: Missing. Importance: Low to Medium (query tuning). query-execution-plan.html
- **Cross-database queries**: a Workspace data source that joins tables across different data sources. OxIDE: Missing. Importance: Low. cross-database-queries.html
- **SQL for MongoDB and DynamoDB queries**: SQL translated to MongoDB's JavaScript (with the translation shown), PartiQL for DynamoDB. OxIDE: Missing. Importance: Low. sql-for-mongodb.html, dynamodb.html
- **PL/SQL debugger**: compile with debug info and step through Oracle procedures, packages and triggers. OxIDE: Missing. Importance: Low. debugging-oracle-pl-sql-code.html
- **Database Output and Services tool windows**: a session's output log with transaction controls, result tabs, query plan tabs, and a dropdown of session clients. OxIDE: Missing. Importance: Low (it comes with query execution). database-output-tool-window.html

#### Query results

- **Result display**: results in Services tabs, editor tabs or inline under the statement (In-Editor Results); a new tab per query, custom tab titles, pinned tabs, the query that produced a result, two results side by side, an output tab with the query log. OxIDE: Missing (`TableView` is ready to show results but nothing feeds it). Importance: Medium. viewing-query-results.html
- **Editing results**: edit values in a result set, including multi-table JOIN results, and write them back. OxIDE: Missing. Importance: Low. viewing-query-results.html

#### SQL editing (code assistance)

- **SQL injected into other languages' strings (Rust included)**: string literals, for example sqlx's `query!`/`query_as!`/`query()` or Diesel's `sql_query`, are treated as SQL through injection rules, Alt+Enter Inject language or reference (temporary injection), Edit SQL Fragment in a dedicated pane, Uninject, and a settings page for custom rules; injected SQL can also be run against a data source. OxIDE: Partial. The injection engine exists (D-080, used for regex in `Regex::new`, D-531, and SQL in Markdown fences), but no grammar injects SQL into strings, and there is no per-string Inject language action, fragment editor or user-defined rules. Importance: High (the main way SQL appears in a Rust codebase). running-injected-sql-statements.html
- **Schema-aware completion, resolution and inspections**: tables, columns, aliases and routines completed and resolved against the introspected (or DDL) schema; navigation from SQL to objects; unresolved-reference and other inspections; dragging column names into code. OxIDE: Partial. sql-language-server gives keyword completion and linting, and a schema only if the user writes `.sqllsrc.json`; the server was never seen running (D-408 "Not verified"). Importance: Medium (High inside injected SQL). code-editor-tips-and-ref-db-tools-and-sql.html, introspection.html, columns.html
- **SQL dialects**: a dialect per file, folder or project (Languages & Frameworks ▸ SQL Dialects) or taken from the attached data source, shown in a dialect picker in the editor; Change Dialect for Oracle. OxIDE: Partial. One broad grammar covers the common dialects, and the dialect-named extensions (`.psql`, `.mysql`) are recognised, but there's no dialect choice and nothing depends on one. Importance: Medium (PostgreSQL vs SQLite vs MySQL syntax in sqlx projects). working-with-user-files.html, code-editor-tips-and-ref-db-tools-and-sql.html
- **SQL code style and formatter**: per-dialect formatting rules (alignment, wrapping, indentation, keyword case), preset styles (Modern, Celko, Whitesmiths, Egypt), code styles per data source, the case taken from declarations, and disabling formatting. OxIDE: Missing (no SQL formatter is wired in; at most what sql-language-server might offer, unverified). Importance: Medium. configure-the-sql-code-style.html
- **Edit INSERT statements as a table**: selected INSERT statements open as an editable grid. OxIDE: Missing. Importance: Low. code-editor-tips-and-ref-db-tools-and-sql.html

#### Data editor and viewer (grid)

- **Data editor for tables and results**: double-click a table to open its rows in a grid fetched page by page (row count setting, next and previous pages, go to row, show all rows), with sorting and filtering done by the database (ORDER BY and WHERE fields), default sorting by primary key, quick filters from a cell's value, filtering by search. OxIDE: Missing for databases. `TableView` sorts and filters CSV in memory. Importance: Medium. data-editor-and-viewer.html, tables-sort.html, tables-filter.html, rows.html
- **Grid features beyond OxIDE's TableView**: multi-column (stacked) sort; hiding, moving, pinning and fitting columns, and resetting the view; transpose; heatmaps; Preview DML; the value editor for long or JSON values; image previews; the aggregate view (sum, count and so on of a selection); single-record view; a highlighting language set per column; quick documentation for a cell; the quick-actions toolbar; editing several cells at once; NULL and default values; LOBs saved to files; value completion; cloning rows; pasting CSV lines as rows. OxIDE: Partial. `TableView` has cell editing, row and column insert and delete, column rename, range copy and paste (one value fills a range), single-column sort, a contains-text filter and column resize. The rest is missing (D-386 lists multi-column sort as "not yet"). Importance: Low to Medium (several, such as hiding and moving columns, transpose and multi-column sort, also help CSV editing). tables-view-data.html, cells.html, rows.html, columns.html, editing-csv-and-tsv-files.html
- **Charts and geographic data**: plot result columns as charts (several series, configurable, exportable), and show PostGIS or file geodata on a map. OxIDE: Missing. Importance: Low. tables-view-data.html
- **Submitting changes**: grid edits stay pending (shown in colour) until submitted, with a preview of the generated DML, revert, conflict resolution, auto-submit, and warnings about outdated DDL. OxIDE: Missing (CSV edits go into the text at once, which suits files). Importance: Low. submitting-and-reverting-changes.html, cells.html
- **Related-row navigation**: follow a foreign key to the referenced or referencing rows; jump from a row to its object's DDL. OxIDE: Missing. Importance: Low. foreign-keys.html, rows.html
- **MongoDB document editing**: edit documents in the grid or a separate editor, add and delete documents and fields. OxIDE: Missing. Importance: Low. editing-data-in-mongodb.html
- **Comparing data**: diff the contents of two tables or result sets, with column-insertion detection and a numeric tolerance. OxIDE: Missing (OxIDE's diff viewer is text only). Importance: Low. compare-data.html, viewing-query-results.html

#### DSV (CSV/TSV) files as tables

- **CSV format configuration**: the Configure CSV Format dialog (presets for CSV, TSV and pipe-separated, custom formats with value and row separators, a NULL text, row prefixes and suffixes, quotation patterns with escapes, a quoting policy, trimming whitespace, first column as header) and editing only a selected fragment as a table. OxIDE: Partial. The dialect is detected automatically (`,` `;` tab `|`, quoting, line endings) and the header can be toggled, but there's no settings dialog or custom format, comment lines (`#`) are read as rows, and a selection can't be edited on its own. Importance: Low. editing-csv-and-tsv-files.html
- **Export and import from a CSV table**: export a table through any data extractor to a file or the clipboard (Export Table to Clipboard), or import it into a database table. OxIDE: Missing (copy gives tab-separated text). Importance: Low. editing-csv-and-tsv-files.html
- **Large DSV files**: the data editor pages through large files. OxIDE: Partial. The whole file is read again after each change, which D-387 says isn't suitable for 100 MB exports. Importance: Low to Medium. editing-csv-and-tsv-files.html, data-editor-and-viewer.html

#### Import and export

- **Export of data and structure**: generate DDL for objects (to a console, the clipboard or files, with SQL Generator settings), and export data from the tree, the grid or results to files or the clipboard. OxIDE: Missing. Importance: Low to Medium. export-data.html, exporting-and-importing-data.html
- **Data extractors**: output formats (CSV/TSV and custom DSV, JSON, XML, HTML, Markdown, SQL INSERT/UPDATE, Excel and more), with scriptable custom extractors (Groovy/JS API) and the CSV Formats dialog. OxIDE: Missing. Importance: Low. data-extractors.html
- **Import**: import CSV or other tabular files (and Excel, Parquet and others through data loaders) into new or existing tables, with column mapping, settings and a data preview; copy tables between data sources; restore SQL Server tables. OxIDE: Missing. Importance: Low. import-data.html, data-loaders.html
- **Full dumps and restores**: run mysqldump, pg_dump, pg_restore, psql or mysql (locally or in Docker) from the IDE with option dialogs. OxIDE: Missing. Importance: Low. export-data.html, import-data.html

#### Diagrams

- **Database diagrams**: ER diagrams of a database, schema or chosen tables (keys, relationships, column comments, colours), with pan and zoom, find, undo, and export (PNG, SVG and other formats, clipboard, opening in web editors such as PlantUML or Mermaid); also query and execution-plan diagrams. OxIDE: Missing (OxIDE draws Mermaid in document previews, including Mermaid's `erDiagram`, but can't generate one from a schema). Importance: Low. creating-diagrams.html, databases.html, schemas.html

#### Schema comparison and migration

- **Schema diff and migration**: compare two schemas or objects (as a table, or as DDL side by side, identical items optional) and generate and apply a migration script for chosen changes (Migration dialog, DDL Diff). OxIDE: Missing. Importance: Low to Medium (Rust projects usually write migrations with sqlx-cli, Diesel or refinery). schema-comparison-and-migration.html

#### AI agent support for databases

- **Agents working with databases**: AI agents create data sources from a JDBC URL, import connections from other tools and work with CSV files; RustRover's MCP server gives agents database tools (list connections, introspect a schema, run queries, preview tables, import and export). OxIDE: Missing on the database side. OxIDE's agents and `oxide mcp` exist, with no database tools. Importance: Low (it follows the database tool). managing-data-sources.html, working-with-user-files.html

### Already covered

OxIDE already covers SQL as a language: `.sql`, `.psql`, `.pgsql`, `.mysql`, `.ddl` and `.dml` files are recognised and get syntax highlighting from the broad tree-sitter-sequel grammar, statement folding, line and block comment toggling, a file icon, a New ▸ SQL File entry, and sql-language-server for keyword completion and linting. SQL is also highlighted inside Markdown fences. For DSV files it already has most of RustRover's "Edit as Table": CSV and TSV open as text beside an editable, windowed table (Text / Text and Table / Table), with automatic dialect and header detection, writing back in the file's own style, cell editing, row and column insert, delete and rename, header toggling, range copy and paste, sort by header click, a filter, column resizing, and one shared undo history. General editor features the database pages rely on, such as Local History, Reformat Code (for languages with a formatter), run configurations, diff views and Search Everywhere, exist in OxIDE but aren't applied to SQL or databases. Nothing for database connectivity exists yet. It is planned for Phase 5, starting with an ADR on which databases to support and how to reach them in pure Rust (D-527).
