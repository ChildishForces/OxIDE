# Roadmap: closing the gaps to RustRover

**Where this comes from:** [`GAPS.md`](../GAPS.md), the review of RustRover's help against OxIDE on `phase-4` (2026-11-29). This roadmap stages its High and Medium gaps (D-581).

**The ordering:**
- **Daily-use value first** (Chris): cheap, high-impact fixes to editing, formatting, Rust intelligence and building come first, then version control, then breadth. A stage may mix areas.
- **High gaps are in bold.** The checkboxes count 40 High and 222 Medium gaps, 262 in all, each in exactly one place.
- **Repeated gaps are kept:** where the help describes a gap twice (Build, F2, macro expansion, font family, Refactor This and so on), both entries sit in the same stage and close together.
- **One importance changed:** the HTTP client's "Executing requests" is listed as Medium, as GAPS.md says overall ("High for web-service work").

**Low gaps** aren't listed. They stay in GAPS.md, can be picked up next to a related stage, and S19 sweeps whatever is left.

**Areas that needed Chris's decision** (D-581, decided in D-582):
- **Remote development** (S17) and **Dev Containers and Docker** (S18) are stages. Each begins with an ADR for Chris on how it's built.
- **Updates and distribution** is the very last stage (S20).
- **Later:** AI in the editor is left for now, to loop back to (L1). The database tools and the plugin marketplace are Phase 5 (P5).

## How to work a stage

1. **Re-verify each gap against the code first.** GAPS.md's states and importances are reviewers' judgement. If a gap already exists, tick it with a note saying so instead of building it again.
2. **Keep the platform and the languages apart** (D-070, ADR 0021):
   - the mechanism goes in the platform (pairs, highlights, actions on save, call hierarchy, templates);
   - what's Rust's goes in `oxide-lang-rust` and its Cargo tooling (raw-string pairs, `expandMacro`, rustfmt, the templates);
   - `tests/profile_boundary.rs` stays green.
3. **Commit at each gap or small group of gaps.** Log anything non-trivial as a D-entry, update the user docs that change (D-431), and tick the boxes here in the same commit.
4. **Run the usual checks before each commit:** `cargo fmt --all`, `cargo clippy --workspace --release --all-targets` (zero warnings) and `cargo test --workspace`. Drawing and layout changes also need the `--verify-partial` runs and `OXIDE_VERIFY_LAYOUT=panic`.
5. **When a stage is done,** add a line to its section with the D-entries it took.

## Stages

| Stage | | High | Medium |
|---|---|---|---|
| S1 | Typing and navigation essentials | 6 | 15 |
| S2 | Editor appearance and settings | 2 | 10 |
| S3 | Save and format | 3 | 4 |
| S4 | Rust intelligence | 5 | 12 |
| S5 | Build, run and test | 2 | 19 |
| S6 | Live templates | 1 | 1 |
| S7 | VCS: commit and push | 5 | 3 |
| S8 | VCS: history and compare | 3 | 10 |
| S9 | VCS: rewrite history, stash and patches | 6 | 9 |
| S10 | Markdown | 3 | 7 |
| S11 | Agents and MCP | 1 | 8 |
| S12 | Terminal, HTTP client and tools | 1 | 15 |
| S13 | Project, inspections and Cargo.toml | 0 | 25 |
| S14 | Debugger depth | 0 | 13 |
| S15 | VCS breadth and hosting | 0 | 18 |
| S16 | Workbench, keymaps and other languages | 0 | 24 |
| S17 | Remote development | 1 | 4 |
| S18 | Dev Containers and Docker | 0 | 3 |
| S19 | Sweep of the Low gaps | – | – |
| S20 | Updates and distribution | 0 | 1 |
| L1 | AI in the editor (later) | 1 | 4 |
| P5a | Database tools (later) | 0 | 16 |
| P5b | Plugin marketplace (later) | 0 | 1 |

### S1. Typing and navigation essentials

**Goal:** The editor's everyday keys: brackets and quotes that close themselves, the symbol at the caret highlighted, and the jumps (errors, edits, locations, methods, braces) RustRover users press without thinking. Tabs that pin, reopen and preview.

**Notes:** The platform pairs characters, Rust adds its raw-string `#` pairs, and `documentHighlight` goes through `LspClient` as usual. F2 / ⇧F2 become Next / Previous Highlighted Error in the editor, and F2 stays Set Value in the debugger's variables, by focus, as in IntelliJ. Where: `oxide-editor` (the key path, `Buffer`), the workbench's `navigation.rs` and `editors.rs`, the Keymap.

**Needs:** Nothing.

**Done** (D-583 to D-587).

- [x] **Next/Previous Highlighted Error (F2 / ⇧F2)** (§1 Keyboard shortcuts; High) (D-584)
- [x] Complete Current Statement (⇧⌘⏎) (§1 Keyboard shortcuts; Medium) (D-587)
- [x] Preview tab and Space quick-preview (§2 Project tool window; Medium) (D-587)
- [x] **Auto-closing brackets and quotes** (§3 Editing basics; High) (D-583)
- [x] Start New Line / Start New Line Before Current (§3 Editing basics; Medium) (D-587)
- [x] Complete Current Statement (§3 Editing basics; Medium) (D-587)
- [x] Paste from History (§3 Editing basics; Medium) (D-587)
- [x] Smart paste / Paste as Plain Text (§3 Editing basics; Medium) (D-587)
- [x] Move element left/right (§3 Editing basics; Medium) (D-587)
- [x] Pin tabs (§3 Editor window, tabs and splits; Medium) (D-587)
- [x] Reopen Closed Tab (§3 Editor window, tabs and splits; Medium) (D-587)
- [x] Preview tab (§3 Editor window, tabs and splits; Medium) (D-587)
- [x] **Next / Previous Highlighted Error** (§3 Navigation; High) (D-584)
- [x] **Last Edit Location** (§3 Navigation; High) (D-585)
- [x] Recent Locations (§3 Navigation; Medium) (D-587)
- [x] Next / Previous Change (§3 Navigation; Medium) (D-587)
- [x] **Highlight usages of the element at the caret** (§3 Navigation; High) (D-586)
- [x] Move caret to the matching brace (§3 Navigation; Medium) (D-587)
- [x] Next / Previous Method (§3 Navigation; Medium) (D-587)
- [x] **Pair insertion settings and Rust's raw-string `#` pairing** (§3 Paired characters; High) (D-583)
- [x] Next/Previous Change in the editor (§4 Change tracking in the editor and file status; Medium) (D-587)

### S2. Editor appearance and settings

**Goal:** The editor's font family (with fallback and ligatures) and its size, zooming the editor and the IDE, the UI font, the editor's visual aids, the theme following the OS, and a colour scheme editor.

**Notes:** The font family touches glyph rendering, so re-measure with `text-sample` against `tools/coretext-sample.js` (D-069) and run every `--verify-partial`. Zooming and the font size go through layout, so run with `OXIDE_VERIFY_LAYOUT=panic`.

**Needs:** Nothing.

**Done** (D-588 to D-592).

- [x] Custom UI font and size (§1 Accessibility; Medium) (D-591)
- [x] Editor font zoom with ⌘/Ctrl+wheel or pinch (§1 Accessibility; Medium) (D-589)
- [x] Smart keys and completion toggles (§1 Accessibility; Medium) (D-590)
- [x] Sync theme with OS (§1 UI themes, colours and fonts; Medium) (D-591)
- [x] Colour scheme editor (§1 UI themes, colours and fonts; Medium) (D-592)
- [x] **Editor font family (with fallback and ligatures)** (§1 UI themes, colours and fonts; High) (D-589)
- [x] Zoom IDE (§1 IDE zoom level; Medium) (D-591)
- [x] Fold selection and custom folding regions (§3 Code folding; Medium) (D-590)
- [x] Error stripe interaction and the inspections widget (§3 Editor window, tabs and splits; Medium) (D-590)
- [x] **Editor font family** (§3 Fonts and editor settings; High) (D-589)
- [x] Change the font size from the editor (§3 Fonts and editor settings; Medium) (D-589)
- [x] Show line numbers, whitespace, method separators and a right margin (hard wrap guide) (§3 Fonts and editor settings; Medium) (D-589)

### S3. Save and format

**Goal:** Actions on Save (reformat, optimize imports, strip trailing spaces), a Rustfmt settings page, and Reformat File for a file, a folder or the whole Cargo project.

**Notes:** The platform runs a save pipeline that languages contribute steps to, and Rust's step is rustfmt with its options. Saving reformats only when Actions on Save asks it to. This changes D-124 (Reformat Code), so the change gets a new entry. S7's commit checks reuse the pipeline.

**Needs:** Nothing.

**Done** (D-593).

- [x] **Rustfmt settings and Reformat File options** (§1 Quick start guide; High) (D-593)
- [x] Strip trailing spaces on save (§3 Fonts and editor settings; Medium) (D-593)
- [x] **Reformat on save (Actions on Save)** (§3 Formatting; High) (D-593)
- [x] Optimize Imports (§3 Formatting; Medium) (D-593)
- [x] Reformat File dialog and reformatting folders or the whole Cargo project (§3 Formatting; Medium) (D-593)
- [x] Rustfmt settings (§3 Formatting; Medium) (D-593)
- [x] **Actions on Save** (§3 Save and revert; High) (D-593)

### S4. Rust intelligence

**Goal:** What rust-analyzer can already answer and OxIDE doesn't ask: Expand Macro, Call Hierarchy, Refactor This and dedicated refactoring actions, Generate, Type Info and Quick Definition, error explanations, and conditional compilation (features, targets, inactive code). SQL is injected into sqlx's and Diesel's query strings.

**Notes:** Call Hierarchy is LSP `callHierarchy` in the platform, with a tool window like `hierarchy.rs`. `expandMacro` and `rustc --explain` belong to `oxide-lang-rust`. The SQL injection is the syntax half only, an `injections.scm` in `oxide-lang-rust` using `oxide-lang-sql`; schema-aware SQL stays with the database tools (P5a). Run postfix completion live before marking it done.

**Needs:** Nothing. The Cargo feature toggles pair well with S5's profile switcher.

**Done** (D-594 to D-599; follow-ups D-600 onwards).

- [x] **Expand macro** (§1 Quick start guide; High)
- [x] Type Info and Quick Definition (§1 Quick start guide; Medium)
- [x] Refactor This popup (⌃T) (§1 Keyboard shortcuts; Medium)
- [x] Generate popup (⌘N / Alt+Insert in the editor) (§1 User interface; Medium)
- [x] **Call Hierarchy** (§3 Call hierarchy; High) (D-596)
- [x] **Macro expansion** (§3 Code reference information; High)
- [x] External documentation (§3 Code reference information; Medium)
- [x] Type Info (§3 Code reference information; Medium) (D-595)
- [x] Inline error messages and explanations (§3 Code reference information; Medium)
- [x] Auto-import settings (§3 Code completion; Medium) (D-599, D-601)
- [x] Postfix completion (§3 Code completion; Medium)
- [x] **Refactor This** (§3 Refactoring and code generation; High)
- [x] Generate popup (§3 Refactoring and code generation; Medium)
- [x] Cargo feature toggles (§3 Conditional compilation; Medium) (D-599, D-602)
- [x] Target triple switcher (§3 Conditional compilation; Medium) (D-599, D-602)
- [x] Greyed-out inactive code (§3 Conditional compilation; Medium)
- [x] **SQL injected into other languages' strings (Rust included)** (§8 SQL editing; High) (D-594; the syntax half — schema-aware SQL is P5a)

### S5. Build, run and test

**Goal:** Build without running (⌘F9) and jump to the first error, the Cargo tool window running things, Run Anything, profiles, before-launch tasks and compound configurations, running from the Project view, break on panic, and a test runner on a par with RustRover's (auto-rerun, nextest, `assert_eq!` diffs, doctests).

**Notes:** Build is a platform action that the active profile answers (Cargo's `build`). Break on panic is a Rust profile's DAP breakpoint on `rust_panic`. Coverage is in S14.

**Needs:** Nothing.

**Done** (D-613 to D-626).

- [x] Cargo tool window actions (§1 Quick start guide; Medium): D-619, run on double-click, Execute Cargo Command, rustfmt, Run External Linter
- [x] Build action (§1 Quick start guide; Medium): D-614, Build ▸ Build Project and Build Selected Configuration
- [x] Run Anything (double Ctrl) (§1 Keyboard shortcuts; Medium): D-618
- [x] Show the first error in the editor when a build fails (§1 Reference: Cargo settings; Medium): D-614, with IntelliJ's setting
- [x] Run / Debug / Run with Coverage from the tree (§2 Project tool window; Medium): D-620, Run and Debug a file's program; its tests are the next gap's, Coverage is S14's
- [x] Run a target by double-click (§2 Cargo tool window; Medium): D-619, its right-click menu D-640
- [x] Execute Cargo Command button (§2 Cargo tool window; Medium): D-619, Run Anything with `cargo ` typed
- [x] Before launch tasks (§2 Run/debug configurations; Medium): D-615, Build, another configuration, a command; chains with cycle protection, exit codes, commands in Run tabs, Build Project, Launch Web Browser, IntelliJ's launch options and Allow multiple instances (D-637)
- [x] Run several configurations at once / compound configurations (§2 Run/debug configurations; Medium): D-617, the Compound type; ⌘-click in the run widget's list, D-641 (debugging a compound is S14's)
- [x] Cargo configuration options (§2 Cargo run/debug configuration; Medium): D-616, Channel, Backtrace and all features in tests; required features, terminal emulation, root privileges and input from a file (D-638; Windows elevation not yet)
- [x] Profile switcher (dev / release / custom) (§2 Switch Cargo profiles; Medium): D-616, in the status bar
- [x] **Build Project / Build configuration (Ctrl+F9)** (§2 Build and run; High): D-614, ⌘F9 (`cargo build --workspace --all-targets`)
- [x] Build Output tab with Apply fix (§2 Build and run; Medium): D-614; a message's own text, a choice of its fixes (D-636)
- [x] Run Anything popup (double Ctrl) (§2 Run Anything; Medium): D-618, D-639 (HTTP requests wait for S12)
- [x] **Break on panic** (§2 Breakpoints; High): D-613, a function breakpoint on `rust_panic`, on by default; on RustRover's Debugger ▸ Rust page (D-635)
- [x] Run tests in a folder / file from the Project view (§2 Run tests; Medium): D-621, a file's module or target, a folder under `tests`; several selected files, the project's and a member's folders, Debug for folders (D-633)
- [x] Rerun Automatically (auto-test) (§2 Run tests; Medium): D-625, a toggle in the Run window; IntelliJ's icon and Set Auto-Test Delay (D-634)
- [x] Failed line in test inspection (§2 Explore test results; Medium): D-622, a warning underline with the failure's message; IntelliJ's mark (D-629); the test's own frame, Run/Debug quick fixes, doctests' lines (D-631)
- [x] View difference for `assert_eq!` failures (§2 Explore test results; Medium): D-623, ⌘D or the test's menu; `<Click to see difference>` in the output (D-632)
- [x] Doctest ▶ markers and doctest runs (§2 Doctests; Medium): D-624, `cargo test --doc` filtered by the item; `#[doc]` and `/** */` examples (D-631)
- [x] cargo-nextest as test runner (§2 Nextest; Medium): D-626, the Cargo page's Test runner (not run live: nextest isn't installed here)

### S6. Live templates

**Goal:** A live template engine with variables, Insert Live Template (⌘J), expanding with Tab, and a settings page to create and edit templates. Rust's `p`, `fmt`, `tfn`, `for`… come from the language.

**Notes:** Templates are a new `LanguageContributions` field, which plugins can use later (D-043). The engine is platform code and names no language.

**Needs:** Nothing.

**Done** (D-627, D-628).

- [x] **Live templates** (§3 Live templates; High) (D-627)
- [x] Create and edit templates (§3 Live templates; Medium) (D-628, D-643 to D-647)

### S7. VCS: commit and push

**Goal:** Commit chunks and lines, an optional staging-area mode, commit checks before committing, a Push dialog to review what goes, and force push with lease and protected branches.

**Notes:** Where: `oxide-git` (gix, plus `cli.rs` for what gix doesn't do) and the workbench's `commit.rs`. Commit checks reuse S3's pipeline, plus analysis and TODO.

**Needs:** S3, for the commit checks.

- [x] **Partial commits: chunks and lines** (§4 Commit; High) (D-653)
- [x] **Git staging area mode** (§4 Commit; High) (D-655)
- [x] Commit from the gutter (§4 Commit; Medium) (D-654; moving a change to a changelist waits for S9's changelists)
- [x] **Commit checks** (§4 Commit; High) (D-652)
- [x] Commit message history, completion and inspections (§4 Commit; Medium) (D-651)
- [x] **Push Commits dialog** (§4 Push; High) (D-650)
- [x] **Force push (`--force-with-lease`) and protected branches** (§4 Push; High) (D-650)
- [x] Push Rejected handling (§4 Push; Medium) (D-650)

### S8. VCS: history and compare

**Goal:** A context menu on the log's commits, a file's history and a selection's history, comparing with a revision, branch or tag, comparing commits, getting a file from a revision, and blame's extras.

**Needs:** Nothing. The log menu's rewriting items come in S9.

- [x] Get from Branch / Get from Revision (§4 Merge, rebase and cherry-pick; Medium)
- [x] New Branch from a commit (§4 Branches; Medium)
- [x] **Compare with Revision / Branch or Tag, for a file or folder** (§4 Diff viewer; High)
- [x] Moving across files (§4 Diff viewer; Medium)
- [x] **A commit context menu in the log** (§4 Log and history investigation; High)
- [x] **File history (Show History)** (§4 Log and history investigation; High)
- [x] Show History for Selection (§4 Log and history investigation; Medium)
- [x] Compare two commits (§4 Log and history investigation; Medium)
- [x] Compare a commit's file with the local version, and Get from Revision (§4 Log and history investigation; Medium)
- [x] Annotation interactions (§4 Blame; Medium)
- [x] Annotate Revision / Annotate Previous Revision / Hide Revision (§4 Blame; Medium)
- [x] Get a previous revision of a file (§4 Undoing changes; Medium)
- [x] New Tag (§4 Tags; Medium)

### S9. VCS: rewrite history, stash and patches

**Goal:** Undo, revert, reset, drop and cherry-pick from the log, interactive rebase with fixup and squash, editing a commit's message, and the stash, shelf, patches and changelists.

**Notes:** Anything that rewrites history asks first and says how to get back (the reflog).

**Needs:** S8, for the log's context menu.

- [x] **Interactive rebase** (§4 Merge, rebase and cherry-pick; High)
- [x] **Cherry-pick from the log** (§4 Merge, rebase and cherry-pick; High)
- [x] Cherry-Pick Selected Changes (§4 Merge, rebase and cherry-pick; Medium)
- [x] Changelists (§4 Changelists; Medium)
- [x] **Stash UI** (§4 Shelve and stash; High)
- [x] Shelf (§4 Shelve and stash; Medium)
- [x] Create Patch (§4 Patches; Medium)
- [x] Apply Patch (§4 Patches; Medium)
- [x] **Undo Commit** (§4 Undoing changes; High)
- [x] **Revert Commit and Revert Selected Changes** (§4 Undoing changes; High)
- [x] Drop Commit and Drop Selected Changes (§4 Undoing changes; Medium)
- [x] **Reset Current Branch to Here** (§4 Undoing changes; High)
- [x] Edit Commit Message (§4 Editing history; Medium)
- [x] Fixup / Squash Into an earlier commit (§4 Editing history; Medium)
- [x] Squash Commits (§4 Editing history; Medium)

### S10. Markdown

**Goal:** Headings in Structure and breadcrumbs, and section folding, links to files and headings that complete, navigate and rename, a preview that shows images, block quotes, task lists and HTML, and the editing helpers.

**Notes:** All of it is in `oxide-lang-markdown` and its preview. Raw HTML in the preview renders only what OxIDE's renderer can draw (no webview, PLAN §2.14).

**Needs:** Nothing.

**Done** (D-670 to D-680). Web images in the preview await Chris's decision (D-672).

- [x] **Headings in Structure, File Structure and breadcrumbs; section folding** (§5 Markdown; High) (D-670)
- [x] **Links to files and headers: completion, navigation, Find Usages, Rename** (§5 Markdown; High) (D-671)
- [x] **Preview rendering of images, block quotes, task lists and HTML** (§5 Markdown; High) (D-672; web images await a decision)
- [x] Preview scroll sync (§5 Markdown; Medium) (D-673)
- [x] Floating formatting toolbar and shortcuts (§5 Markdown; Medium) (D-675)
- [x] Insert… popup (§5 Markdown; Medium) (D-676)
- [x] Table editing in the editor (§5 Markdown; Medium) (D-674, D-677; no inlay markers or visual-only alignment)
- [x] List smart keys (§5 Markdown; Medium) (D-674)
- [x] Run commands from Markdown (§5 Markdown; Medium) (D-678)
- [x] Reformat, hard wrap and Fill Paragraph (§5 Markdown; Medium) (D-679, D-680)

### S11. Agents and MCP

**Goal:** Code intelligence, run and VCS tools in OxIDE's MCP server, a network transport that clients configure themselves, user-configured MCP servers and an agent registry, and line notes on an agent's changes sent back with the next prompt.

**Notes:** The tools call the same actions as S3–S5, S7 and S8, so they come after them.

**Needs:** S3, S4 and S5 (and S7/S8 for the VCS tools).

- [x] Review changes with line notes sent back to the agent (§1 Get started with Air; Medium) (D-697)
- [x] Agent registry (browse, install, update ACP agents) (§7 AI: Agent workspace; Medium) (D-695)
- [x] More context for attachments: folders, commits, screen, skills (§7 AI: Agent workspace; Medium) (D-696)
- [x] Review changes with code notes (§7 AI: Agent workspace; Medium) (D-697)
- [x] User-configured MCP servers for agents (§7 AI: Agent workspace; Medium) (D-694)
- [x] **Code intelligence tools for agents** (§7 AI: the IDE's MCP server; High) (D-692)
- [x] Execution and run-configuration tools (§7 AI: the IDE's MCP server; Medium) (D-692)
- [x] Editor, file, VCS and search tools (§7 AI: the IDE's MCP server; Medium) (D-692)
- [x] MCP server for external clients over a network transport, with auto-configuration (§7 AI: the IDE's MCP server; Medium) (D-691, D-693)

Done: D-690 to D-697.

### S12. Terminal, HTTP client and tools

**Goal:** Search in the terminal, its tabs (rename, split, keep across restarts), running `.http` requests with a response viewer and environments, scratch files, External Tools, and Local History for folders and deleted files.

**Needs:** Nothing.

- [x] External Tools (§1 Reference: Tools; Medium): D-818 to D-821
- [x] Scratch files and Scratches and Consoles (§2 Project tool window; Medium): D-800
- [x] History of folders, the project and several files; restore deleted files (§3 Local History; Medium): D-815 to D-817 (labels too; limits D-816)
- [x] **Search in the terminal** (§6 Terminal; High): D-789
- [x] Rename a terminal tab (§6 Terminal; Medium): D-787
- [x] Split terminal tabs into groups (§6 Terminal; Medium): D-786
- [x] Open a terminal tab as an editor tab (§6 Terminal; Medium): D-788
- [x] Sessions restored across restarts (§6 Terminal; Medium): D-793 (names, shells, folders; not the output, as IntelliJ; the shell's own history, not one per tab)
- [x] Shell command completion (§6 Terminal; Medium): D-791 (commands, subcommands and options from specs, branches, paths; no shell integration)
- [x] Drag and drop files into the terminal (§6 Terminal; Medium): D-792
- [x] Clear terminal (⌘K) and keyboard tab switching (§6 Terminal; Medium): D-790
- [x] Executing requests from `.http`/`.rest` files (§6 HTTP Client; Medium): D-801, D-806, D-807. Scripts left out (JavaScript, D-808)
- [x] Response viewer (§6 HTTP Client; Medium): D-801, D-802
- [x] Environments and variables (§6 HTTP Client; Medium): D-803, D-805, D-807
- [x] cURL conversion (§6 HTTP Client; Medium): D-804
- [x] HTTP scratch files (§6 HTTP Client; Medium): D-800 (⇧⌘N ▸ HTTP Request), D-801 (`<>` references in scratches)

Done: D-786 to D-859 (review fixes D-834 to D-859; scripts D-830, D-833), answers D-860.

### S13. Project, inspections and Cargo.toml

**Goal:** Inspect Code, inspection profiles, severities and suppression, the Project view (errors, options, its context menu, new Rust files, modules and crates), toolchain and environment settings, project trust and Safe Mode, scopes, Cargo.toml's crate completion and version hints, and spellchecking.

**Notes:** Project trust (Safe Mode) changes what runs when a project opens, so it gets a D-entry, and Chris checks it before it ships.

**Needs:** Nothing.

- [x] Project trust / Safe Mode (§1 Install, first run and updates; Medium) (D-750)
- [x] More project templates and toolchain setup in New Project (§1 Quick start guide; Medium) (D-755)
- [x] Project view behaviour options (§1 Migrating from VS Code / another JetBrains IDE; Medium): Options ▸ Behavior, the preview tab already there (D-730)
- [x] Ignored files and folders by pattern (§1 Performance tuning; Medium): D-732
- [x] Named scopes (local or shared) with the scope pattern language (§1 Scopes and file colours; Medium): in Find in Files and the Project view's views (D-735), and file colours (D-736)
- [x] Toolchain settings and setup (§2 Rust toolchain and standard library; Medium) (D-754)
- [x] Project-level environment variables (§2 Environment variables; Medium) (D-751)
- [x] View options: Open Files with Single Click, Always Select Opened File (autoscroll from source), Open Directories with Single Click (§2 Project tool window; Medium): D-730
- [x] Errors highlighted in the project tree (§2 Project tool window; Medium): D-731
- [x] Context menu: Find Usages, Find in Files / Replace in Files on a folder, Inspect Code, Refactor, Bookmarks, Reformat Code and Optimize Imports on a file or directory, Compare With / Compare File with Editor, Local History, Reload from Disk, External Tools, Override File Type, Diagrams (§2 Project tool window; Medium): D-733, D-734. Not built: External Tools (S12's item) and Diagrams (no diagrams subsystem); a folder's Local History is S12's. S12 built External Tools (D-818) and a folder's Local History (D-815)
- [x] New Rust File attached to its module (§2 Add items to your project; Medium) (D-752, D-753)
- [x] New Rust Module (§2 Add items to your project; Medium) (D-752)
- [x] New Cargo Crate (§2 Add items to your project; Medium) (D-752)
- [x] Attach / Detach Cargo projects (§2 Attach Cargo projects; Medium) (D-753)
- [x] Trust dialog, Safe Mode and Trusted Locations (§2 Project security; Medium) (D-750)
- [x] Inspect Code / Run Inspection by Name (§3 Inspections and problems; Medium) (D-712, D-714; on named scopes and the Project view's selection: D-737, D-739; files read off the UI thread: D-718)
- [x] Code Cleanup and Fix All in file (§3 Inspections and problems; Medium) (D-710, D-713)
- [x] Inspection profiles and severities (§3 Inspections and problems; Medium) (D-710; per-scope severities: D-724)
- [x] Suppress or disable from Alt+Enter (§3 Inspections and problems; Medium) (D-710)
- [x] External linter settings (§3 Inspections and problems; Medium) (D-711)
- [x] Crate name and version completion from crates.io (§3 Cargo.toml; Medium) (D-720, D-721)
- [x] Crate version hints (§3 Cargo.toml; Medium) (D-722)
- [x] Cargo.toml inspections (§3 Cargo.toml; Medium) (D-722)
- [x] Spellchecking (§3 Natural languages; Medium) (D-725 to D-727)
- [x] Project security (Safe Mode) (§5 JavaScript; Medium) (D-750)

### S14. Debugger depth

**Goal:** Muting breakpoints, rerunning, several sessions, Show Execution Point, not stepping into the standard library, Attach to Process, the LLDB console, memory and disassembly views, and coverage.

**Notes:** Coverage needs a tool (likely cargo-llvm-cov), which gets a D-entry.

**Needs:** S5.

- [x] Debugger memory and disassembly views (§1 Quick start guide; Medium): D-875, D-876
- [x] Run with Coverage and the Coverage tool window (§1 Quick start guide; Medium): D-878
- [x] Mute Breakpoints (§2 Breakpoints; Medium): D-870
- [x] Rerun in the Debug window (Ctrl+F5) (§2 Start the debugger session; Medium): D-869 (⌘R, IntelliJ's macOS key)
- [x] Several debug sessions at once, as tabs (§2 Start the debugger session; Medium): D-869
- [x] Variables context menu: Compare Value with Clipboard, Inspect (separate window), Jump to Source (F4), Jump to Type Source, Add to Watches, Copy Value (§2 Examine suspended program; Medium): D-872
- [x] Show Execution Point (Alt+F10) (§2 Examine suspended program; Medium): D-871
- [x] Do not step into stdlib (§2 Step through; Medium): D-874
- [x] Attach to Process (Ctrl+Alt+F5) (§2 Attach to process; Medium): D-877 (⌥⇧F5, IntelliJ's macOS key)
- [x] LLDB console tab (§2 Debug tool window; Medium): D-873
- [x] Memory View (§2 Memory, Disassembly, Hex views; Medium): D-876
- [x] Disassembly view (§2 Memory, Disassembly, Hex views; Medium): D-875
- [x] Run with Coverage, coverage suites and Coverage tool window (§2 Code coverage; Medium): D-878 (cargo-llvm-cov)

Done: D-869 to D-878.

### S15. VCS breadth and hosting

**Goal:** Dialogs for pull, update, merge and rebase, managing remotes and roots, restoring the workspace on a branch switch, and GitHub (accounts, Open on GitHub, pull requests and their review).

**Notes:** Accounts store tokens, so use the system keychain.

**Needs:** S7 to S9.

- [x] Clone from a hosting service, shallow clone, unshallow (§4 Repository setup and cloning; Medium) (D-889)
- [x] Add to .gitignore / .git/info/exclude (§4 Repository setup and cloning; Medium) (D-881)
- [x] Manage Remotes / Define remote (§4 Repository setup and cloning; Medium) (D-882)
- [x] Several Git roots in one project / Directory Mappings (§4 Repository setup and cloning; Medium) (D-891)
- [x] Pull dialog with options (§4 Fetch, pull and Update Project; Medium) (D-883)
- [x] Update Project dialog (§4 Fetch, pull and Update Project; Medium) (D-884)
- [x] Update Info tab (§4 Fetch, pull and Update Project; Medium) (D-884)
- [x] Merge dialog with options (§4 Merge, rebase and cherry-pick; Medium) (D-883)
- [x] Rebase dialog with options (§4 Merge, rebase and cherry-pick; Medium) (D-883)
- [x] Restore workspace on branch switch (§4 Branches; Medium) (D-886)
- [x] Deleted-branch notification with Restore, View Commits and Delete Tracked Branch (§4 Branches; Medium) (D-886)
- [x] New Worktree dialog (§4 Worktrees; Medium) (D-886)
- [x] Conflicts dialog (§4 Resolving conflicts; Medium) (D-885)
- [x] Merge tool extras (§4 Resolving conflicts; Medium) (D-885)
- [x] GitHub accounts (§4 GitHub integration; Medium) (D-887)
- [x] Open on GitHub (§4 GitHub integration; Medium) (D-887)
- [x] Pull Requests tool window (§4 GitHub integration; Medium) (D-888)
- [x] PR code review (§4 GitHub integration; Medium) (D-890)

### S16. Workbench, keymaps and other languages

**Goal:** More keymaps and chords, accessibility, floating tool windows, Search Everywhere's text tab, the CLI's `--line` and `--wait`, importing settings, and the other languages' gaps (JSON schemas, HTML, JS/TS tooling, Axum endpoints, a Rust REPL).

**Notes:** Before starting JS/TS inlay hints, check live whether they already show.

**Needs:** Nothing.

- [x] Import settings from another IDE or VS Code (§1 Install, first run and updates; Medium; D-903)
- [x] Other predefined keymaps (VS Code, IntelliJ Classic, macOS System Shortcuts and so on) and keymaps from plugins (§1 Migrating from VS Code / another JetBrains IDE; Medium; D-902)
- [x] Screen reader support (§1 Accessibility; Medium; D-916)
- [x] Keyboard focus for the main toolbar and status bar (§1 Accessibility; Medium; D-915)
- [x] Floating / undocked / windowed tool windows (§1 User interface; Medium; D-917)
- [x] Two-stroke (chord) shortcuts (§1 Configure keyboard shortcuts; Medium; D-901)
- [x] Open at a line and column (`--line N --column M <file>`) (§1 Command-line interface; Medium; D-900)
- [x] `--wait` (use the IDE as `$EDITOR` / `git commit` editor) (§1 Command-line interface; Medium; D-900)
- [x] Include non-project items (§3 Search Everywhere; Medium; D-904)
- [x] Text tab (§3 Search Everywhere; Medium; D-904)
- [x] Mnemonic bookmarks (§3 Bookmarks; Medium; D-905)
- [x] Schema widget on the status bar (§5 JSON; Medium; D-906)
- [x] Custom schema mappings (§5 JSON; Medium; D-906)
- [x] Whole SchemaStore catalog for JSON (§5 JSON; Medium; D-906)
- [x] Built-in preview and Open in Browser (§5 HTML; Medium; D-907, D-908) — Open in Browser is the preview (Chris's choice)
- [x] Wrap with Tag and closing tags filled in (§5 HTML; Medium; D-907)
- [x] ESLint integration (§5 JavaScript; Medium; D-910) — with oxlint, Biome and oxfmt too (Chris)
- [x] Prettier and code-style options (§5 JavaScript; Medium; D-911)
- [x] Refactorings (§5 JavaScript; Medium; D-912)
- [x] Inlay hints for JS/TS (§5 JavaScript; Medium; D-909)
- [x] Rust REPL (evcxr) (§6 Rust REPL console; Medium; D-913)
- [x] URL path and query completion for Axum routes (§6 Axum / web framework endpoints; Medium; D-914)
- [x] Go to endpoint definition/usages and route inlay hints (§6 Axum / web framework endpoints; Medium; D-914)
- [x] Endpoints tool window (§6 Axum / web framework endpoints; Medium; D-914)

### S17. Remote development

**Goal:** Working on a project on another machine over SSH, in WSL2, with SSH configurations, and with ports forwarded both ways.

**Notes:** **Starts with an ADR, and Chris chooses** how OxIDE splits: a thin client with a backend on the remote machine (RustRover's way), or a local UI with remote files, processes and language servers. Its options and a recommendation come first, and the stage's work follows the decision. The split decides what S18's containers build on.

**Needs:** S1 to S16 settled enough that the backend's boundary is clear.

- [ ] SSH configurations (§6 SSH; Medium)
- [ ] **Remote development over SSH (thin client and remote backend)** (§7 Remote development; High)
- [ ] SSH configurations (§7 Remote development; Medium)
- [ ] WSL2 projects (§7 Remote development; Medium)
- [ ] Port forwarding and reverse port forwarding (§7 Remote development; Medium)

### S18. Dev Containers and Docker

**Goal:** Starting a Dev Container from `devcontainer.json` (mounting or cloning the sources), from the welcome screen or a Git repository, on local or remote Docker, and Docker integration with registries.

**Notes:** **Starts with an ADR, and Chris chooses:** how containers are run (the Docker CLI, its API, or the Dev Container CLI) and how much of S17's remote backend they share.

**Needs:** S17's ADR, and whatever of S17 it decides containers rest on.

- [ ] Start a Dev Container from `devcontainer.json`, mounting or cloning the sources (§7 Dev Containers; Medium)
- [ ] Dev Container from the Welcome screen or a Git repository, on local or remote Docker (§7 Dev Containers; Medium)
- [x] Docker integration and container registries (§7 Dev Containers; Medium) (D-896 to D-899)

### S19. Sweep of the Low gaps

**Goal:** go through GAPS.md's Low gaps that no stage picked up, and promote, schedule or close each one.

### S20. Updates and distribution

**Goal:** update checks, patch updates and What's New, at the very end (Chris, D-582).

**Notes:** **Starts with an ADR, and Chris chooses** how OxIDE is signed, hosted and updated.

**Needs:** Everything else.

- [ ] IDE update checks and What's New (§1 Install, first run and updates; Medium)

## Later

Not in the stages: one area to loop back to, and two that are Phase 5.

### L1. AI in the editor

**Left for now (Chris, D-582); loop back to it** once the stages are under way. It covers inline and full-line completion, next edit suggestions, AI provider setup and AI commit messages. When it comes back, it starts with an ADR for Chris: which models and providers (local, an API, agents over ACP), and what leaves the machine.

- [ ] Full Line code completion (§3 Code completion; Medium)
- [ ] **Inline code completion (single line and whole block)** (§7 AI: in-editor assistance; High)
- [ ] Next edit suggestions (§7 AI: in-editor assistance; Medium)
- [ ] AI provider setup (subscription, own API keys, local models) (§7 AI: in-editor assistance; Medium)
- [ ] AI commit message generation (§7 AI: in-editor assistance; Medium)

### P5a. Database tools

**Phase 5** (D-527, confirmed in D-582): connections, introspection, the Database tool window, consoles, results and SQL code assistance. It starts with its ADR. S4's syntax-level SQL injection doesn't wait for this.

- [ ] Data sources (connection configurations) (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] Vendor support (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] SSH tunnels and SSL (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] Transactions (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] Schema introspection (§8 Introspection and metadata; Medium)
- [ ] DDL data sources and mappings (§8 Introspection and metadata; Medium)
- [ ] Database tool window (§8 Database Explorer; Medium)
- [ ] Query consoles (§8 Query console and running SQL; Medium)
- [ ] Query files and attaching SQL files to a data source (§8 Query console and running SQL; Medium)
- [ ] Executing statements (§8 Query console and running SQL; Medium)
- [ ] User parameters (§8 Query console and running SQL; Medium)
- [ ] Result display (§8 Query results; Medium)
- [ ] Schema-aware completion, resolution and inspections (§8 SQL editing; Medium)
- [ ] SQL dialects (§8 SQL editing; Medium)
- [ ] SQL code style and formatter (§8 SQL editing; Medium)
- [ ] Data editor for tables and results (§8 Data editor and viewer; Medium)

### P5b. Plugin marketplace

**Phase 5** (D-527, confirmed in D-582): finding, installing and trusting plugins.

- [ ] Plugin marketplace (browse, search, install, suggested plugins) (§1 Plugins; Medium)
