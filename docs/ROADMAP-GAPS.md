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

**Done** (D-650 to D-657).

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

**Done** (D-658 to D-662).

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

**Done** (D-663 to D-669).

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

**Done** (D-710 to D-755; follow-ups D-815, D-818).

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

**Done** (D-881 to D-891).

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

**Done** (D-900 to D-917).

### S17. Remote development

**Goal:** Working on a project on another machine over SSH, in WSL2, with SSH configurations, and with ports forwarded both ways.

**Notes:** **Starts with an ADR, and Chris chooses** how OxIDE splits: a thin client with a backend on the remote machine (RustRover's way), or a local UI with remote files, processes and language servers. Its options and a recommendation come first, and the stage's work follows the decision. The split decides what S18's containers build on.

**Needs:** S1 to S16 settled enough that the backend's boundary is clear.

- [ ] SSH configurations (§6 SSH; Medium)
- [ ] **Remote development over SSH (thin client and remote backend)** (§7 Remote development; High)
- [ ] SSH configurations (§7 Remote development; Medium)
- [ ] WSL2 projects (§7 Remote development; Medium)
- [ ] Port forwarding and reverse port forwarding (§7 Remote development; Medium)

Low gaps placed here by S19 (D-918):

- [ ] Remote development / WSL (§1, L89, Low)
- [ ] SSH configurations and SSH terminal (§1, L247, Low)
- [ ] Rsync and deployment (§1, L251, Low)
- [ ] WSL toolchain (§2, L278, Low)
- [ ] Git from WSL (§4, L645, Low)
- [ ] Predefined sessions in WSL / Dev Container environments (§6, L923, Low)
- [ ] Server access configurations (§6, L962, Low)
- [ ] Remote Host tool window (§6, L963, Low)
- [ ] Upload/download (§6, L964, Low)
- [ ] Upload customization and exclusions (§6, L965, Low)
- [ ] Edit individual remote files (§6, L967, Low)
- [ ] SSH terminal sessions (§6, L972, Low)
- [ ] Run an agent in the cloud (§7, L998, Low)
- [ ] Backend management (§7, L1017, Low)
- [ ] Server-to-client flow (connection links) (§7, L1018, Low)
- [ ] Dev environment providers (§7, L1020, Low)
- [ ] Backend control centre (§7, L1022, Low)
- [ ] Files between local and remote (§7, L1023, Low)
- [ ] Plugins on the remote host and credential storage on the backend (§7, L1024, Low)
- [ ] Fully offline (air-gapped) remote setup (§7, L1025, Low)

### S18. Dev Containers and Docker

**Goal:** Starting a Dev Container from `devcontainer.json` (mounting or cloning the sources), from the welcome screen or a Git repository, on local or remote Docker, and Docker integration with registries.

**Notes:** **Starts with an ADR, and Chris chooses:** how containers are run (the Docker CLI, its API, or the Dev Container CLI) and how much of S17's remote backend they share.

**Needs:** S17's ADR, and whatever of S17 it decides containers rest on.

- [ ] Start a Dev Container from `devcontainer.json`, mounting or cloning the sources (§7 Dev Containers; Medium)
- [ ] Dev Container from the Welcome screen or a Git repository, on local or remote Docker (§7 Dev Containers; Medium)
- [x] Docker integration and container registries (§7 Dev Containers; Medium) (D-896 to D-899)

Low gaps placed here by S19 (D-918):

- [ ] New ▸ Dev Container Config from templates (§7, L1034, Low)
- [ ] `devcontainer.json` editing support (§7, L1035, Low)
- [ ] Docker Compose based containers (several services) (§7, L1036, Low)
- [ ] Git settings and SSH agent forwarded into the container (§7, L1037, Low)
- [ ] Recent Dev Containers and their lifecycle (§7, L1038, Low)
- [ ] Podman support (§7, L1039, Low)
- [ ] Dev Container CLI (`ijdevc`) (§7, L1041, Low)

### S19. Sweep of the Low gaps

**Goal:** go through GAPS.md's Low gaps that no stage picked up, and promote, schedule or close each one.

**How it was swept (D-918):** each of the 368 Low gaps was checked against the code, the user docs and the decisions as they are after S16 (five reviewers for §1 to §6; §7 and §8 by hand), and classed as done, partial, open, not applicable, or belonging to a stage that waits on a decision. Chris chose to build the small ones (under about half a day each) in this stage, and to put the medium and large ones into new stages, S21 to S26.

| Class | Count | Where it went |
|---|---|---|
| Done since GAPS.md was written | 20 | Closed below |
| Not applicable | 9 | Closed below |
| Waits on a decision | 64 | Added to S17, S18, L1, P5a and P5b |
| Small, partial or open | 123 (116 after merging repeats) | Built in this stage (below) |
| Medium or large, partial or open | 152 | S21 to S26 |

**Small gaps, built here:**

*§1*

- [x] Inspections widget and per-file highlighting level (§1, L97, also L562; D-923): The editor-corner problems widget with counts and a level cycling All/Errors/Off exists (D-590); missing IntelliJ's level popup (click only cycles) and a per-file level remembered across sessions (D-590 "Not done")
- [x] Run a file or module from the Project view (§1, L103; D-923): Run/Debug a file's program and its tests from the tree menu are done (D-620, project-view.md:153-154); Run with Coverage is not in the tree's menu (coverage.md lists only the run widget and gutter)
- [x] Restore Default Settings (§1, L118; D-922): No action backs up settings.toml and restarts with defaults; only per-page Restore Defaults (inspections, live templates, themes)
- [x] Resize tool windows from the keyboard (§1, L128; D-920): No stretch/resize tool window actions in the action list; tool-windows.md describes mouse dragging only
- [x] Assign a shortcut from Find Action (⌥⏎ on a result) (§1, L140; D-920): Find Action only shows shortcuts (search-everywhere.md:74); adding one happens only on the Keymap page
- [x] Jump to the last tool window (F12) (§1, L161, also L473; D-920): No such action (only toolwindow.* toggles, hideActive, hideAll); JumpToLastWindow appears only in the ported keymap XMLs
- [x] VCS Operations popup (⌃V) (§1, L163, also L652; D-920): No quick-list action; Vcs.QuickListPopupAction appears only in the ported keymap XMLs
- [x] Quick Switch Scheme (⌃`) (§1, L168, also L474; D-920): No such popup; the gear's Theme ▸ and Keymap ▸ menus remain the only quick switch
- [x] A separate console font (§1, L174; D-921): Terminal has its own font, size and line height (terminal.md:154); the Run/Debug console still follows the editor font, no console.font setting
- [x] Double-modifier shortcuts that can be changed or turned off (§1, L185; D-923): Double Shift (Search Everywhere) and double Ctrl (Run Anything) are hard-coded in kit/window.rs:832-858; not rebindable or disableable
- [x] Conflict warnings, including with system shortcuts (§1, L186; D-923): Adding a shortcut moves it and says so, two-stroke prefix clashes are warned (keymap.md); no prompt to share/keep both and no OS-shortcut clash detection
- [x] File colours by scope (§1, L191, also L293; D-923): File Colors by scope tint the Project view and editor tabs (D-736, scopes.md:63-67); search results (Search Everywhere, Recent Files, Find) aren't tinted
- [x] Cleaning caches (Invalidate Caches, Delete Leftover IDE Directories) (§1, L196, also L324; D-922): No action clears the search index, plugin-cache/ or other caches
- [x] Bulk disable, and starting without third-party plugins (§1, L205; D-922): Only a per-plugin switch on Settings ▸ Plugins; no bulk disable or start-without-plugins flag (Safe Mode is about project trust, not plugins)
- [x] Command-line launcher setup (§1, L215; D-922): `oxide` with paths, --line, --wait and mcp works (getting-started.md:24-58), but there's no in-app "Install shell command" putting it on PATH
- [x] Submit a Bug Report, Submit Feedback and Contact Support (§1, L220; D-931): No Help menu items; where reports go is a decision for Chris, and there are no logs to attach. Submit a Bug Report and Submit Feedback open a new issue on OxIDE's GitHub repository (user, D-931); there's no support channel for Contact Support
- [x] Cargo offline mode (--offline everywhere) (§1, L226; D-926): `--offline` appears only in Cargo command completion tables (cargo_options.rs); no setting applying it to sync, build and run
- [x] Confirm before exiting the IDE (§1, L230; D-921): No confirm-exit setting or dialog (System Settings has only reopen projects and open project in)
- [x] Closing a tool window with a running process: Terminate, Disconnect or Ask (§1, L231; D-921): No setting; only Confirm rerun with process termination exists (D-642, run.confirm_rerun)
- [x] Default project directory (§1, L232; D-921): New Project starts beside the latest project or home; no default-directory setting
- [x] Password storage (Keychain / KeePass) (§1, L238; D-923): GitHub tokens are kept in the system keychain via keyring (D-880, github.rs:76); no Passwords settings page or choice of store (KeePass, don't save)
- [x] Date format override and "pretty" relative dates (§1, L239; D-921): No date-format setting; relative "ago" times are fixed (agents.rs:4546)
- [x] Web browsers and preview (§1, L245; D-923): Open in Browser through a built-in web server is done (D-907, D-908 browser-only preview); no default-browser choice and no reload on save/change
- [x] Diff & Merge settings (§1, L249; D-921): Tools ▸ Diff & Merge has Automatically apply non-conflicting changes (settings.rs:1222); context lines still fixed at four, no "go to next file after last change" or merge-gutter highlighting options
- [x] Startup Tasks (§1, L252; D-922): No run configurations launched on project open (D-750: "OxIDE has no startup tasks a project can carry")

*§2*

- [x] Toolchain update notification (§2, L277; D-926): No check for a newer stable/beta and no `rustup update` offer; D-754 lists it as not built (the only `rustup update` mention is Terminal completion)
- [x] Ferrocene toolchain (§2, L279; D-926): No mention of Ferrocene/CriticalUp anywhere; would need criticalup.toml detection and adding rust-src to it
- [x] Toolchain fields in the New Project wizard (§2, L286; D-926): New Project shows toolchain version, location and stdlib status (D-755 `ProjectTemplate::details`); no Install Rustup / Download via Rustup inside the wizard (only in Settings ▸ Rust ▸ Toolchain, D-754)
- [x] Copy Path variants (§2, L297, also L449; D-925): Still Absolute Path, Path From Project Root and File Name only (project-view.md:141); no From Source/Repository Root, GitHub URL copy (Open on GitHub exists, D-887) or Copy Reference with line
- [x] Rustfmt / external linter toggles in the Cargo window (§2, L312; D-926): The window now has Reformat Cargo Project and Run External Linter buttons (D-619, profile-rust.md:178); no toggles there for the on-the-fly external linter (it's in Settings ▸ Rust ▸ External Linters)
- [x] Configuration folders (§2, L335; D-925): Edit Configurations groups by type only (run-configurations.md "Edit Configurations")
- [x] Temporary configurations limit; error mark on broken configurations (§2, L337; D-925): Limit still fixed (`TEMPORARY_LIMIT = 5`, run_configs.rs:413) and no error mark on an invalid configuration's icon; Command line explains why it can't run
- [x] Wasm-pack configuration type (§2, L343; D-926): No wasm-pack run configuration type (only the WebAssembly Lib template, D-755)
- [x] Non-suspending breakpoints with hit message and stack-trace logging (§2, L360; D-924): Log points with `{expr}` messages exist (debugger.md "Conditions, hit counts and log messages"); no "Breakpoint hit" message option, no stack-trace logging, no Shift-click quick logging breakpoint
- [x] Remove once hit (§2, L361; D-924): No user-facing temporary breakpoint option (only Run to Cursor's internal one)
- [x] Dependent breakpoints (§2, L362; D-924): No "Disable until hitting the following breakpoint"
- [x] Use file name only (§2, L364; D-924): No base-file-name breakpoint option
- [x] Copy Stack (§2, L373; D-924): No Copy Stack action found
- [x] Quick Evaluate / Alt-click (§2, L375; D-924): Hover values and Evaluate Expression on the selection exist; no Quick Evaluate (⌥⌘F8 / Alt-click) or value tooltip settings
- [x] Force Step Over / Into / Run to Cursor (§2, L383; D-924): Only plain Step Over/Into/Out and Run to Cursor (debugger.md toolbar)
- [x] Run to Cursor by clicking a line number (§2, L385; D-924): Clicking a number toggles a breakpoint; no click-to-run-to-line option
- [x] Debugger behaviour settings (§2, L394; D-924): Only the stop sound (debugger.md); no show/focus-on-breakpoint, hide on termination, centre execution point or remove-breakpoint mode settings
- [x] Show integers as hex (§2, L399; D-924): No hex display option for Variables (DAP `format.hex` not used)
- [x] Run all tests configuration created on open (§2, L411; D-926): Detected configs are per-member `cargo test <pkg>` (run.rs:1258); an "All Tests" (`cargo test`) exists only from the project folder's right-click (run.rs:1997), not as a detected `--workspace` configuration
- [x] Stop gracefully vs terminate (§2, L414; D-925): Stop sends ⌃C/SIGINT only (run.rs:1106, `interrupt`); no second-press or separate Terminate (kill) while running
- [x] Sorting test results (§2, L419; D-925): No sorting in the test runner (tests.md toggles: Show Passed/Ignored, Expand/Collapse, gear)
- [x] Test Runner settings (§2, L420; D-925): Gear now has Set Auto-Test Delay (D-634) and failures are opened; Track Running Test, inline statistics toggle, scroll options, open source at exception, single-click navigate, select first failed are missing (DECISIONS.md:9321 lists them as not built)
- [x] Option to disable structured test output (§2, L423; D-926): `RUSTC_BOOTSTRAP=1` always set for test JSON (run.rs:1039); only passing your own `--format` avoids it, no setting

*§3*

- [x] Sort Lines / Reverse Lines (§3, L451; D-919): Sort Lines and Remove Duplicate Lines still exist only in the example text-tools plugin (D-380, DECISIONS.md:4597); nothing built in and no Reverse Lines
- [x] Transpose (§3, L452; D-919): No transpose action anywhere in oxide-ui's action list or the editor
- [x] Split a string literal on Enter (§3, L453; D-919): No string-splitting Enter handler found; Enter only breaks the line
- [x] Toggle a file read-only / writable (§3, L456; D-923): Library files open read-only and the status bar says so (editor.md "Read-only files"); no lock toggle or Make Writable
- [x] Recursive and level folding (§3, L461; D-919): Collapse/Expand/Collapse All/Expand All/Fold Selection/Custom Folding exist (editor.md "Code folding", D-590); no Expand/Collapse Recursively, Expand All to level 1–5, or Expand/Collapse Doc Comments
- [x] Tab limit and closing policy (§3, L468; D-921): No tab limit setting or automatic closing (no match in settings.rs)
- [x] Smart Keys and completion-popup settings (§3, L488; D-921): Smart Keys has pair brackets, pair quote, surround selection and Show suggestions as you type (D-583, D-590, settings.rs:1135); no case-sensitive completion or the other Smart Keys/Code Completion options
- [x] Sticky lines: per-language disable and a right-click menu (§3, L498; D-921): Only global on/off and max count (editor.sticky_lines, editor.sticky_lines_max); no per-language disable, context menu or own colour keys
- [x] Skip an occurrence and Select All Occurrences from the find bar (§3, L501; D-919): Add Next, Unselect and Select All Occurrences exist (editor.md "Multiple carets"); no skip (F3 after ⌃G) and no find-bar Select All
- [x] Recent Files: show edited only (§3, L511; D-920): Recent Files exists (search-everywhere.md "Recent Files"); pressing ⌘E again doesn't filter to edited files
- [x] Context Info (§3, L516; D-920): Sticky lines and breadcrumbs show the enclosing declaration; no ⌃⇧Q Context Info popup
- [x] Scroll caret to centre, caret to page top/bottom, move by paragraph (§3, L517; D-919): None of these actions exist in oxide-ui's action list (only Page Up/Down)
- [x] Next Occurrence of the Word at Caret (§3, L518; D-919): No find-word-at-caret action; Find Next still needs the find bar's query
- [x] Select In popup (§3, L519; D-920): Select Opened File and Open In ▸ Finder/Terminal exist separately; no ⌥F1 Select In popup
- [x] Navigation bar with keyboard focus and Open In ▸ File Path (§3, L520; D-920): Keyboard focus to the status-bar breadcrumbs now exists (Focus Status Bar, D-915); Open In has no File Path popup (lib.rs:6590 lists file manager and Terminal only)
- [x] VCS status colours in Structure (§3, L527; D-927): No VCS colouring of Structure items
- [x] Bookmark files, folders and tabs (§3, L532; D-927): Files and folders can be bookmarked from the Project view (D-733); no Bookmark Open Tabs or tab bookmarks
- [x] Bookmark descriptions and Next/Previous Bookmark (§3, L533; D-927): No bookmark descriptions or Next/Previous Bookmark actions (only mnemonics and numbered go-tos, D-905)
- [x] Bookmarks per VCS branch (§3, L534; D-927): Restore workspace on branch switch keeps files, run config and breakpoints (D-886, git.md:335), not bookmarks
- [x] Hover documentation settings (§3, L540; D-921): No setting to turn hover docs off, set the delay or popup font size (none in settings.rs)
- [x] Quick Definition (§3, L542; D-927): Quick Definition popup exists (completion.md:65, S4); ⌘-hover still only underlines the link with no definition/info popup
- [x] More Rust inlay hints (§3, L544; D-927): Only type, parameter-name and chain hints are configurable (profile-rust.md "Inlay hints"); no reborrow/adjustment, lifetime elision, binding-mode or closure hints
- [x] Code vision: implementations count (§3, L545; D-927): Usages and authors over declarations (D-481); no "N implementations" lens (code_vision.rs has no implementation count)
- [x] Parameter Info delay setting (§3, L546; D-921): No Parameter Info setting
- [x] Copy tooltip text (§3, L547; D-920): No ⌥-click to copy a tooltip
- [x] Toggle the intention preview and hide the bulb (§3, L571; D-921): Preview and bulb always show (code-actions.md:22–24); no toggle or Show intention bulb setting
- [x] Auto-Indent Lines (§3, L577; D-919): No Auto-Indent Lines action (⌃⌥I)
- [x] Exclude from formatting (§3, L579; D-923): No "Do not format" globs or formatter:off markers
- [x] Share templates (§3, L595; D-923): Copy and paste as IntelliJ template XML works (live-templates.md:54); no export/import of settings or sync
- [x] docs.rs gutter icon on dependencies (§3, L604; D-927): External Documentation opens docs.rs for code items (profile-rust.md:415), but Cargo.toml dependencies have no docs.rs gutter icon
- [x] Autosave settings (§3, L612; D-921): Saves on tab close, app switch and quit always (D-076); no settings and no idle save
- [x] Labels and automatic labels (§3, L617; D-923): Put Label exists (local-history.md "Labels", D-815–817); no automatic labels for tests, runs or commits (D-817 "Not done")
- [x] Revert Selected and Later Changes, search by content, Create Patch (§3, L619; D-923): Revert of a change and every later one exists in folder history (local-history.md:53); searching revisions by content and Create Patch from Local History are not done (DECISIONS.md:11080)

*§4*

- [x] Whitespace-only change colour, markers on the scrollbar (§4, L648; D-928): Gutter markers exist (git.md "Change markers"); no whitespace-only colour, and the editor's scrollbar marks (`set_stripe_marks`) are fed only by diff.rs/merge.rs, not by VCS changes in normal editors
- [x] Highlight folders containing changes (§4, L649; D-928): Only files take status colours; tree.rs subtree colours serve ignored folders only (D-881), nothing for changed descendants/children
- [x] Highlight recently changed files; check for conflicts with the server (§4, L650; D-928): No such settings or code found
- [x] Periodic background fetch, check remote for incoming changes (§4, L658; D-928): Only "Fetch when the project opens" (settings.rs:1335, D-160); no periodic fetch or incoming-commit marks from a background check
- [x] Fetch tags policy (§4, L660; D-928): No Auto/Sync/Always/Never setting; fetch has no tags option
- [x] Post-commit notification with Edit Commit Message (§4, L670; D-928): No notification after a commit; Edit Commit Message exists only in the log's menu
- [x] Rollback dialog (§4, L672; D-928): Commit-window Rollback still runs at once with no confirmation, file list or "Delete local copies of added files" (lib.rs:20713; D-152 "Not yet"); only agent-chat rollbacks are confirmed (D-264)
- [x] Checkout and Update (§4, L692; D-928): Branch menu has Checkout and Update separately (git.md:322-325); no combined action
- [x] Two-dot range in the Branch filter (§4, L696; D-928): The git query passes branch strings straight to `git log` (oxide-git cli.rs:639-642) so ranges could reach git, but the in-memory filter (log.rs:330) matches only ref names; ranges aren't parsed, documented or tested
- [x] Copy branch name (§4, L698; D-928): No Copy Branch Name / Ctrl+C on a branch found
- [x] Lock/Unlock and Prune (§4, L703; D-928): Locked and missing worktrees are marked (git_worktrees.rs:130, D-428); prune runs only implicitly on Remove (worktree.rs:122); no Lock, Unlock or Prune actions
- [x] PR title on a worktree row, Open Review, PR in a worktree (§4, L704; D-928): PR integration now exists with Checkout in Worktree (D-888, git.md:554); the worktree row shows no PR title and has no Open Review
- [x] More whitespace and highlighting modes (§4, L712; D-928): Has Do not ignore/Trim/Ignore whitespaces and Words/Characters/Lines (diff.rs:968-991); missing Ignore whitespaces and empty lines, Split changes, and None highlighting
- [x] Delete a tag from a log commit's menu; Go to tag (§4, L757; D-928): Tags are deleted from the Branches popup (lib.rs:22251 Op::DeleteTag); the log commit menu has New Tag only, and there's no Go to tag with completion
- [x] Sync Fork (§4, L774; D-928): Not found

*§5*

- [x] Ignore schema for a file / scope-conflict warnings (§5, L813; D-929): Turning a schema off for one file exists (status bar "No JSON schema", a `none` mapping; D-906, oxide-lang-json/docs/json.md); no warning when two mappings cover the same file
- [x] JSON5 (§5, L814; D-929): `.json5` isn't a JSON extension (oxide-lang-json/src/lib.rs:78 lists json, jsonc, ipynb; schemas.rs only matches json5 catalog patterns) and there's no "apply JSON5 to *.json" option
- [x] Open Source Code from URL (§5, L824; D-929): Nothing fetches a page's HTML into an editor
- [x] Table of contents (§5, L845; D-929): Insert ▸ Table of Contents generates/updates `<!-- TOC -->` and honours `<!-- omit from toc -->` (commands.rs:606-634, markdown.md:88); no Alt+Enter "Omit heading from table of contents" intention
- [x] Line comment as `[//]: # (…)` (§5, L847; D-929): Commenting still uses `<!-- -->` block comments only (oxide-lang-markdown/src/lib.rs:148, `line: None`)
- [x] Debugger stepping options (§5, L870; D-929): `skipFiles` is hard-coded to Node internals (oxide-lang-typescript/src/run.rs:842); no user glob list, ignoreList toggle, source-map toggle or smart step into
- [x] JSDoc stubs (§5, L872; D-929): No `/**`+Enter stub generation or Fix Doc Comment (no @param generation anywhere)
- [x] npm install from `package.json` (§5, L877; D-929): Nothing runs an install from package.json (templates.rs only writes files; profile-typescript.md "nothing is installed")
- [x] Run JavaScript in a browser (§5, L880; D-929): Open in Browser through the built-in web server exists for HTML files (D-907); nothing finds and opens the HTML page referencing a .js file
- [x] Install type declarations quick fix (§5, L888; D-929): No @types install action (no installTypes/types handling in the crate)
- [x] Node.js Test Runner loaders (§5, L889; D-929): node:test runs and debugs from the gutter (D-372; profile-typescript.md "JavaScript Tests"); no Language field or tsx/ts-node loader choice, only free-form Arguments

*§6*

- [x] Ctrl-click a folder to locate it in the Project view (§6, L922; D-929): ⌘-click opens files at :line:col, URLs and OSC 8 links (terminal.md "Links"); folders aren't links, so no Project view jump, no file-manager open, no link tooltip

*§7*

- [x] Resolve merge conflicts with an agent (§7, L991; D-929)
- [x] Per-tool exposure and router-only mode (§7, L1011; D-929)
- [x] Collect logs and diagnostic data (§7, L1026; D-929)

*§8*

- [x] Export and import from a CSV table (§8, L1128; D-929)

**Closed: done since GAPS.md was written:**

- Richer context attachments (§1, L110): The composer's + menu attaches Folder…, Commit… and Skills… besides files, images and screenshots (coding-agents.md:65-68)
- Disabling inspections and choosing a profile (§1, L145): Inspection profiles with per-inspection on/off, severities, scopes, Inspect Code and Run Inspection by Name (D-710, D-712, D-724; inspections.md)
- Initial run configuration for a new project (§2, L287): Detected `cargo run <bin>` (`run -p P --bin B`) and `cargo test <pkg>` configurations appear on open and the first is selected in the title bar (D-175, oxide-lang-rust/src/run.rs:1236)
- Override File Type (§2, L321): Project view's Override File Type (Plain text or another language) and Revert, remembered with the project (D-734, project-view.md:152)
- Show this page / Activate / Focus tool window (§2, L333): `LaunchOptions` show_page, activate, focus in Edit Configurations (D-637, run_configs.rs:281, run-configurations.md:185)
- Font ligatures toggle (§3, L481): Settings ▸ Editor ▸ Font ▸ Enable ligatures (editor.font.ligatures, D-589)
- Colour scheme editor (§3, L487): Settings ▸ Editor ▸ Color Scheme with per-capture and per-key colours, styles and a preview (D-592, color_scheme_page.rs)
- Analyze code on commit (§3, L563): Commit check Analyze code with "Commit contains problems" and Review code analysis (D-652, commit.check.analyze)
- Reformat or run rustfmt on commit (§3, L580): Commit checks Reformat code and Rust's Run rustfmt (D-652, commit.check.reformat)
- New ▸ Cargo Crate in the Project view (§3, L586): New ▸ Cargo Crate (Binary or Library, added to members) (D-752, profile-rust.md:381)
- Surround with live template (§3, L593): Surround with Live Template… action and Surround With listing `$SELECTION$` templates (D-646)
- Retention setting (§3, L620): Advanced Settings ▸ Duration of storing changes in Local History (days), 0 turns it off (local-history.md:80, D-816); files changed outside are kept once seen
- Commit options (§4, L667): Commit Options has Author (with history authors), Sign-off and Run Git hooks (`--no-verify`) (git.md:112-119)
- Push tags (§4, L678): Push dialog has Push tags All / Current Branch (git.md:264; oxide-git push.rs TagMode)
- Commit and Push settings (§4, L680): "Show Push dialog for Commit and Push" and "only when committing to protected branches" (git.md:270)
- Synchronous branch control across roots (§4, L697): Several roots with "Execute branch operations on all roots" (D-891; git.md:50)
- Directory history from the Project view (§4, L720): Show History works on folders and is in the Project view's Git submenu (git.md:390)
- Clean working tree using Stash or Shelve (§4, L742): Update Project's "Clean working tree before update": stash or shelf, also in settings (git.md:225-227)
- Request history and response files (§6, L940): `http-requests-log.http`, per-response files, `<>` references in scratches and `>>`/`>>!` redirection (http-client.md "The response history", "Writing requests"; oxide-lang-http/src/run.rs:11; D-801, D-831)
- HTTP Request run configurations (§6, L941): ▶ makes a temporary "HTTP Request" configuration `file | request` that can be saved (D-801, http-client.md "Running requests"); saved ones are in Run Anything, and requests are symbols (oxide-lang-http/src/lib.rs:148)

**Closed: not applicable:**

- Learn tab (JetBrains Academy Rust courses) (§1, L90): JetBrains Academy course content and service; OxIDE has no course platform to connect to, nothing found in code or docs
- Password storage policy (§4, L644): By design git's own credential helper handles remote credentials and git never prompts (ADR 0007, DECISIONS.md "credentials come from git's own helper"); GitHub tokens already go to the system secret store (D-887)
- Custom HTML tags (§5, L826): OxIDE has no Unknown-tag inspection to suppress (vscode-html-language-server doesn't flag unknown tags), so there is nothing to whitelist
- Language version (ES5.1 / ES6+ / Flow), per folder (§5, L879): OxIDE delegates JS semantics to the TypeScript server, where tsconfig/jsconfig `target`/`lib` set the level per folder; Flow (Meta's, declining) would be a separate language
- Bower (§5, L881): Bower is deprecated/obsolete; not worth supporting
- Selectable terminal engine (§6, L924): OxIDE has one terminal engine by design (D-453); IntelliJ's Classic/Reworked choice is a legacy migration switch
- Feature-usage proficiency levels and a LinkedIn badge (§6, L958): Not an IDE capability; JetBrains' account/marketing feature
- Telemetry consent and data sharing settings (§7, L1027): OxIDE collects no telemetry, so there is nothing to consent to
- OpenTelemetry tracing and metrics export (§7, L1028): no telemetry to export; the trace variables serve local debugging

**Done** (D-918 to D-931). Three items that turned out bigger moved on: L378 to S22, L702 to S24, L815 to S25.

### S20. Updates and distribution

**Goal:** update checks, patch updates and What's New, at the very end (Chris, D-582).

**Notes:** **Starts with an ADR, and Chris chooses** how OxIDE is signed, hosted and updated.

**Needs:** Everything else.

- [ ] IDE update checks and What's New (§1 Install, first run and updates; Medium)

### S21. Workbench, settings and help

**Goal:** the medium and large Low gaps of §1 that S19 found still open (D-918), in the order they're listed unless a later one is wanted sooner. Each is re-checked against the code first.

- [x] Welcome screen "Customize" pane (§1, L86, medium; D-934): Welcome screen now has Import Settings… (D-903, getting-started.md:61) besides recent projects/New/Open/Clone, but still no Customize pane (theme, Sync with OS, accessibility, keymap) and no "All settings" for new-project defaults. Customize on the welcome screen: theme and Sync with OS, Zoom IDE, accessibility, keymap, Import Settings and All settings (the Settings window; its project-built pages need a project window)
- [x] Borrow-checker lifetime visualisation (§1, L98, large) (D-940): Nothing draws a variable's lifetime on a borrow error; only rustc/clippy diagnostics and Apply Fix exist (profile-rust.md:304)
- [x] Share in Playground (§1, L101, medium; D-937): No Playground/Gist posting anywhere; only the GitHub token scope `gist` is requested (github_dialogs.rs:43)
- [x] Agent authorisation and provider chooser (§1, L111, medium; D-937): ACP `authMethods` are parsed (oxide-acp/src/lib.rs:49) but never used; no per-agent auth source, API key entry or Test Connection UI
- [x] Voice input and quick-start gesture (§1, L112, medium) (D-939; no gesture: double Ctrl is Run Anything's): No dictation/speech input; double Ctrl is taken by Run Anything (oxide-ui kit/window.rs:847, D-618), so no AI quick-start gesture
- [x] Sound signals for editor line marks and notifications (§1, L123, medium; D-934): Sounds cover agent, run, test and debugger events only (sounds.rs:54-64, appearance.md "Alert sounds"); no caret-line mark sounds (error, warning, breakpoint, VCS change, fold) and no per-notification-group sounds. Line status sounds (error, warning, breakpoint, change, fold) and notification sounds by kind; OxIDE's notifications have no groups, so by level
- [x] Keyboard focus for the gutter (§1, L125, medium; D-934): D-915 gives keyboard focus to the title bar and status bar only; no gutter focus action or accessible gutter icons. Focus Gutter (⌥⇧6 F): arrows among icons, Enter or Space clicks, Esc back, the tooltip read to screen readers
- [x] Colour vision deficiency and contrast options (§1, L126, medium; D-934): Only dark.toml and light.toml ship (crates/oxide-ui/themes); no red-green adjustment, contrast scrollbars or High Contrast theme. Red-green adjustment and contrast scrollbars as overlays on any theme, and a High Contrast theme
- [x] Code folding defaults (§1, L131, medium; D-934): Folding, custom regions and remembered folds exist (editor.md "Code folding"), but no setting for what collapses by default on open. Fold by default: imports, file header, doc comments, custom regions, from the server's kinds; method bodies have no kind servers send, so aren't offered
- [x] Code style per language (tabs and indents, spaces) (§1, L132, medium; D-934): Global/per-project Editor ▸ Code Style ▸ Indents (editor.md:158) plus Markdown's own Code Style page (oxide-lang-markdown format.rs:790); no per-language tabs-and-indents pages, and .editorconfig isn't applied. Indents by language and EditorConfig (indent, trailing spaces, final newline, margin)
- [x] Power Save Mode (§1, L144, medium; D-934): No power-save switch anywhere in code, docs or decisions. File ▸ Power Save Mode: inspections, code vision, completion popup, server checks after edits and background fetch paused
- [x] Collect Logs and Diagnostic Data, and CPU profiling snapshots (§1, L147, medium; D-933): Collect Logs and Diagnostic Data is done (D-929: a zip of the IDE's state); still no log files or CPU profiling capture. Log files (logs/oxide.log, stderr copied, two runs kept) and Capture CPU Usage Data (macOS's sample) now too
- [x] Export and import settings (ZIP), including from a previous version's folder (§1, L151, medium; D-936): File ▸ Manage IDE Settings ▸ Import Settings… reads VS Code's and JetBrains IDEs' settings (D-903); no Export Settings and no import of OxIDE's own exported settings with component choice. Export Settings and Import Settings from ZIP: settings, your themes, your keymaps, chosen; OxIDE keeps one data folder, so there's no previous version's folder to import from
- [ ] Settings sync across machines (Backup and Sync) (§1, L152, large): Nothing exists; it needs a hosted service, likely a decision for Chris
- [x] Project settings shared through VCS (§1, L153, medium; D-936): Run configurations, scopes, the Project Default inspection profile and the project dictionary are shareable (.oxide/run.toml, scopes.toml, inspections.toml, dictionary.txt); code style and other per-project settings still live in the data folder. Share Project Settings through Version Control: .oxide/settings.toml read and written
- [x] UI language (localisation) and region (§1, L154, large) (D-938; the framework, English only): English only; no i18n framework or locale setting
- [x] Navigation bar at the top, with keyboard focus (⌥Home) (§1, L159, medium; D-935): Breadcrumbs are reachable by keyboard via Focus Status Bar (D-915, accessibility.md), but they can't move to the top and there's no Jump to Navigation Bar action that opens their popup. Navigation bar at the top, in the status bar or hidden, and Jump to Navigation Bar (⌥Home)
- [x] Configurable status bar widgets (§1, L160, medium; D-935): Fixed widget set (getting-started.md:136-142, plus profile widgets like the JSON schema and linter ones); no show/hide or reorder, no read-only lock toggle, no internal-error indicator. Right-click the status bar for its widgets, each shown or hidden; a Read-only widget
- [x] More bundled themes, and themes from plugins (§1, L169, medium; D-934): Still Dark and Light plus user TOML themes; plugins can contribute keymaps (docs/plugins.md:177) but not themes, and no High Contrast/Darcula-style extras. Darcula, IntelliJ Light and High Contrast bundled; plugins' themes from their manifest
- [x] Import and export colour schemes (.icls, or a plugin jar) (§1, L171, medium; D-934): No .icls reader; Import Settings maps a JetBrains theme only to Light or Dark (import-settings.md); D-339 still lists it as not done. Import Scheme (.icls or a theme file) and Export Scheme (.icls)
- [x] Semantic highlighting (a distinct colour per local and parameter) (§1, L172, medium; D-934): No per-variable (rainbow) colouring found; semantic tokens are coloured by type only (profile-rust.md:419). Semantic highlighting: a colour per local and parameter from its name, eight scheme colours
- [x] Mouse shortcuts and abbreviations (§1, L183, medium; D-935): Keymap has no mouse shortcuts (D-902 notes it) and no Find Action abbreviations. Mouse shortcuts (modified clicks, middle, back, forward) and abbreviations for Find Action
- [x] Named custom keymaps (§1, L184, medium; D-935): Predefined keymaps from other editors and plugins can be chosen (D-902), with your overrides under [keymap]; still no named copies to duplicate, rename, remove or share. Your own keymaps: Duplicate, Rename, Delete, Export and Import
- [x] Special Files and Folders, Show Log in Finder, and Edit Custom Properties (§1, L195, medium; D-933): Data folder documented, OXIDE_STATE_DIR/OXIDE_PLUGIN_PATH for development only; still no paths dialog, no log folder, no user-facing relocation. Special Files and Folders and Show Log in Finder; IntelliJ's custom properties and VM options are the JVM's, which OxIDE doesn't have
- [x] Install, enable or disable without a restart (§1, L202, medium; D-936): Changes still apply after Restart OxIDE (docs/plugins.md:263, listed under "Not yet"). Apply Now builds the window again with the plugins read again (other windows when they open)
- [x] Required plugins per project (§1, L203, medium; D-936): No project file listing required plugins and no notification. .oxide/plugins.toml's required list; a notification with Turn Them On and Open Plugins
- [x] `diff` from the command line (§1, L211, medium; D-936): oxide CLI takes paths, --line/--column, --wait, mcp (D-900, main.rs:465-500); no diff subcommand. oxide diff A B [C]
- [x] `merge` from the command line (as git's mergetool) (§1, L212, medium; D-936): No merge subcommand; --wait (D-900) would make it usable as mergetool once added. oxide merge LOCAL REMOTE BASE [OUTPUT], waiting, nothing marked in git
- [x] Headless `format` (§1, L213, medium; D-936): No format subcommand. oxide format [-r] [-m] headless, through the IDE's Reformat
- [x] Headless `inspect`, and viewing offline results (§1, L214, large; D-936): Inspect Code exists in the IDE (D-712) but no headless run, file output or offline-results import. oxide inspect PROJECT OUTPUT [-d] headless, JSON results, View Offline Inspection Results
- [x] Contextual help (F1 or ? in a dialog or tool window) (§1, L219, medium; D-935): Help ▸ OxIDE Documentation with search and agent access exist; dialogs, settings pages and tool windows have no help link to their page. ? Help in Settings and Help in each tool window's Options open the docs there; dialogs have no help button yet (they're many, each its own)
- [x] Internal error indicator and error reports (§1, L221, medium; D-933): No panic/crash capture or status-bar error indicator. Panics recorded, the status bar's count, IDE Internal Errors with Report and Clear All
- [x] Autosave options and safe write (§1, L233, medium; D-933): Saves on tab close, app switch and quit (getting-started.md:144-152); no idle or terminal-switch save settings, and editor saves use plain std::fs::write (oxide-editor/src/lib.rs:5435), so no safe write or backup. Save on switching to the Terminal and safe write (runs already saved first)
- [x] HTTP/SOCKS proxy settings (§1, L237, medium; D-933): oxide-net uses the environment's https_proxy/http_proxy/all_proxy/no_proxy (D-767, oxide-net/src/lib.rs:27); no proxy settings page, PAC, SOCKS or proxy authentication UI. HTTP Proxy page: environment, none or manual HTTP/SOCKS with exceptions and a keychain password, Check Connection; PAC files aren't read
- [x] Terminal extras (§1, L244, medium; D-937): Command completion popups (D-791) and per-session command history (D-861) are done; still no command separators/blocks, fallback-font setting, column width, Override IDE shortcuts, or Run Commands using IDE
- [x] Diagrams settings (§1, L248, large) (D-941; Rust's package and module diagrams; database diagrams stay P5a's): No diagrams subsystem (D-734 notes it); the DB and explain-plan diagram parts would belong to P5a
- [x] External diff and merge tools (§1, L250, medium; D-933): No external diff/merge tool configuration. External diff and merge tools with %N parameters

### S22. Build, run, debug and tests

**Goal:** the medium and large Low gaps of §2 that S19 found still open (D-918), in the order they're listed unless a later one is wanted sooner. Each is re-checked against the code first.

- [x] More project templates and cargo-generate (§2, L285, medium; D-942): Binary, Library, Procedural Macro and WebAssembly Lib now exist (D-755, templates.rs:24); custom cargo-generate templates from a Git URL and installing cargo-generate are missing, which D-755 says needs Chris's decision (running `cargo generate` from the network)
- [x] Project view appearance options (§2, L292, medium; D-943): Only tree indent guides exist (`appearance.tree_indent_guides`, D-229) and folders are always first; no File Details, Members, Show Excluded Files, Sort By, Folders Always on Top toggle or File Nesting
- [x] Rust submenu in the Project view (§2, L299, medium; D-944; Create Gist stays with S24's GitHub work): Reformat Cargo Project with Rustfmt (D-593/D-619) and the Rust REPL (D-913) exist as actions but there is no Rust submenu in the tree's menu, no per-file Reformat with Rustfmt there, and no Share in Playground or Create Gist
- [x] Code style schemes and Rust code style settings (§2, L307, medium; D-945): Editor ▸ Code Style has Indents and Markdown pages and Rustfmt settings exist (D-593, D-680); no project/IDE schemes, no Rust code style page or preview, no Copy/Set-from; RustRover's own formatter is NA (formatting is rustfmt)
- [x] Reload policy and Load Cargo Changes button (§2, L318, medium; D-946): Still only "Sync when Cargo.toml changes" on/off (tooling/rust/mod.rs:202); no External-changes-only option and no floating Load Cargo Changes button when off
- [x] Configuration templates (edit defaults per type) (§2, L334, medium; D-947): No per-type default values editable in Edit Configurations
- [x] Remote Debug configuration (gdbserver / lldb-server / debugserver) (§2, L346, medium; D-953): No remote-stub configuration (symbol file, sysroot, path mappings); only Attach to Process locally (D-877)
- [x] Breakpoint management conveniences (§2, L363, medium; D-958): No drag to move/copy, groups, descriptions, Alt+Enter intentions, Bookmarks-window listing or middle/Alt-click disable (View Breakpoints and Enabled checkbox only)
- [x] Thread states and freezing threads (§2, L372, medium; D-956): Thread picker above Frames only (debugger.md); no state icons and no freeze/unfreeze
- [x] Evaluate dialog: multiline code fragments, several non-modal dialogs (§2, L376, medium; D-955): Still one field evaluated as you type (debugger.md "Evaluate Expression"); no code-fragment mode or multiple dialogs
- [x] A Watches tab and dragging expressions from the editor (§2, L378, medium; moved from S19, D-924; D-954): Add, Edit, Duplicate, Remove and Remove All Watches exist (D-872, D-924); still no separate Watches tab or drag from the editor
- [x] Inline values that change colour; field popup; inline watches (§2, L377, medium; D-957): Inline values on first mentioning line only; no changed-value colouring, no popup from the hint, no inline watches
- [x] Set Execution Point to Cursor (§2, L380, medium; D-950): DAP `gotoTargets`/`goto` not used anywhere; no draggable execution arrow
- [x] Attach to an Unstarted Process (§2, L389, medium; D-952): Attach to Process exists for running ones only (D-877); no wait-for-pattern attach
- [x] Debug window layout and toolbar customisation (§2, L393, medium; D-954; tabs reorder along their row, not into other areas): Tabs and toolbar are fixed; no show/hide/move tabs, restore layout or toolbar customisation
- [x] Parallel Stacks view (§2, L402, large; D-959): No graph of all threads' stacks
- [x] Choice of debugger (LLDB/GDB, bundled, auto-download) (§2, L405, large; D-951; bundling and downloading left to S20, Chris's choice): lldb-dap only, user-installed, path settable; no GDB choice or bundled/auto-updated debugger (bundling overlaps S20 distribution)
- [x] Type renderers choice (§2, L406, medium; D-951; RustRover's bundled renderers aren't ours to ship): Always loads rustc's pretty-printers (profile-rust.md); no bundled renderers or none/rustc/bundled choice
- [x] Run tests from the Commit tool window (§2, L413, medium; D-948): Commit checks have Reformat, Optimize imports, rustfmt, Analyze code, Check TODO (D-652), no Run Tests check
- [x] Test history (last 10 sessions) (§2, L422, medium; D-949): No saved past test runs; a rerun replaces the tree

**Done** (D-942 to D-959). Left to other stages: bundling and downloading a debugger to S20 (D-951), Create Gist to S24 (D-944). Dragging a selection in the editor (S23's L455) came with the Watches tab (D-954), so S23 re-checks it first.

### S23. Editing, navigation and code insight

**Goal:** the medium and large Low gaps of §3 that S19 found still open (D-918), in the order they're listed unless a later one is wanted sooner. Each is re-checked against the code first.

- [x] Assign a shortcut to an intention (§3, L570, medium; moved from S19, D-920; D-960): most intentions are a language server's code actions that come and go with the caret, so a shortcut needs a stored "run the code action titled …" action of its own
- [x] CamelHumps caret movement and double-click selection (§3, L454, medium; D-961): Camel humps are used only by the fuzzy matcher (oxide-ui/src/fuzzy.rs); word moves and double-click have no hump mode or setting
- [x] Drag and drop text (§3, L455, medium; D-962): No drag-to-move/copy of a selection in the editor; dragging always starts a new selection
- [x] Show hidden (special) characters (§3, L457, medium; D-963): No rendering of zero-width/invisible Unicode as named chips in the editor (only the terminal and MCP tools mention them)
- [x] Folding settings (§3, L462, medium; D-964): Fold arrows still show on hover only (editor.md:88), no Code Folding settings page for default folds, and no red error fold
- [x] Detach a tab into its own window (§3, L469, large; D-965): D-917 floats tool windows only; editor tabs still can't be dragged out or opened in a window of their own
- [x] Tab layout options (§3, L470, medium; D-966): One fixed tab bar; no placement, multiple rows, sorting, new-tab position or close-button settings in settings.rs
- [x] More split commands (§3, L471, medium; D-967): Split Right/Down, Split and Move, Unsplit, Next and Previous Splitter and dragging tabs onto groups exist (editor.md "Splitting the editor"); no Open in Right Split from the Project view, Move To/Open In Opposite Group, Unsplit All, drag-to-edge split or Stretch Editor, and the split arrangement isn't remembered
- [x] Switcher (§3, L472, medium; D-968): Recent Files (⌘E) covers files only (search-everywhere.md "Recent Files"); no held ⌃Tab Switcher listing tool windows with Backspace to close
- [x] Breadcrumbs placement (§3, L475, medium; D-969): Breadcrumbs only in the status bar, on or off (appearance.breadcrumbs); no top/bottom-of-editor placement or per-language setting
- [x] Lens mode on the scrollbar (§3, L476, medium; D-970): No hover preview over the scrollbar/error stripe (the stripe only shows a problem's message, D-590)
- [x] Virtual space (§3, L485, medium; D-971): Virtual space still exists only for column selection (D-213); no "allow caret after end of line" setting
- [x] Code style settings per language (§3, L486, medium; D-972): Global indent kind/size (Editor ▸ Code Style), Markdown's code style page (D-679), rustfmt arguments (D-593) and Prettier options (D-911); no per-language tabs/spaces/wrapping/braces/margin pages for other languages
- [x] Search for settings and options as results (§3, L493, medium; D-973): Search Everywhere's Actions tab finds commands only (search-everywhere.md "The tabs"); no settings/options results or `/` prefixes
- [x] Filter results by type and Open in Find Tool Window (§3, L494, medium; D-974): No type filter or Open in Find Window in search.rs
- [x] Assign a shortcut from the results, abbreviations, maths expressions, a Git tab (§3, L495, medium; D-975): None of these in search.rs; tabs are All, Classes, Files, Symbols, Actions and Text (D-904)
- [x] Multiple rectangular selections and Alt-double-click/drag to add selections (§3, L502, medium; D-976): ⌥⇧-click adds a caret and ⌥-drag selects one column block (editor.md); no several rectangular blocks or ⌥⇧-drag/double-click to add selections
- [x] LightEdit and `-e --wait` (§3, L505, medium; D-977): `--wait` now works as `$EDITOR` (D-900), but there's no LightEdit mode: a single file still opens with its project
- [x] Sorting and filters in File Structure and Structure (§3, L526, medium; D-978): File order with speed search only (navigation.md "File Structure popup"); no alphabetical/visibility sort or narrow-down toggle
- [x] Bookmarks tool window and lists (§3, L531, medium; D-979): Still one popup (Show All Bookmarks); no Bookmarks tool window or named lists (D-905 notes it as a separate gap)
- [x] Documentation tool window (§3, L539, medium; D-980): Documentation is a popup only; no docked, caret-following doc tool window
- [x] Add crate dependencies on paste (§3, L551, medium; D-981): No offer to add a crate to Cargo.toml on paste (auto-import on paste is for `use` only)
- [x] Completion for crates not yet in dependencies (§3, L552, medium; D-981): Crate completion from crates.io exists only inside Cargo.toml (D-720); not in Rust code
- [x] Problems window extras (§3, L565, medium; D-982): Read-only preview, quick fixes, filter and grouping exist (problems.md); no copy of descriptions, details dialog, F4, tab cycling, editable preview or Rustfmt tab
- [x] Variable lifetime visualization (§3, L566, large; D-983): Nothing; rust-analyzer gives no borrow lifetimes, so it needs analysis of its own
- [x] Intention settings (§3, L569, medium; D-984): No Editor ▸ Intentions page listing intentions with descriptions or a disable switch
- [x] Refactoring preview in the Find window and conflict dialog (§3, L584, medium; D-985): Change Signature and Move preview in a Find tab with Do Refactor and have a Problems Detected Continue/Cancel dialog (D-610, code-actions.md:120,147); usages can't be excluded there and Rename and other refactorings have no such preview
- [x] Emmet (§3, L598, large; D-990): No Emmet anywhere
- [x] Recent Changes (§3, L618, medium; D-986): Listed as not done (DECISIONS.md:11080)
- [x] Copyright profiles (§3, L623, medium; D-987): No copyright profiles or Update Copyright
- [x] Grammar and style checks (§3, L627, large; D-988): Only spelling (D-725–727); no grammar engine (needs a decision on one)
- [x] More natural languages and AI agent spec analysis (§3, L628, medium; D-989): American English dictionary only (spelling.md:8); no other languages or AGENTS.md/SKILL.md analysis

**Done** (D-960 to D-990). Chris chose Harper for grammar (D-988), dictionaries downloaded on request (D-989) and an estimated variable lifetime (D-983).

### S24. Version control

**Goal:** the medium and large Low gaps of §4 that S19 found still open (D-918), in the order they're listed unless a later one is wanted sooner. Each is re-checked against the code first.

- [x] Add to VCS / ask when files are created (§4, L640, medium; D-991): Project view ▸ Git ▸ Add exists for unversioned files (D-881, git.md "Ignoring files"); missing: a global Git ▸ Add action with Ctrl+Alt+A, the prompt on new files, the Ask/Add silently/Do not add setting, and force-adding ignored files
- [x] Update a recent project from the Home screen (§4, L659, medium; D-992): Recent-project rows have no Version Control popup (update, branches, worktree)
- [x] New Worktree from the Home screen (§4, L702, medium; moved from S19, D-928; D-992): a branch's menu has New Worktree… (D-928); the Welcome screen has no Git to offer it from (goes with L659 below)
- [x] Amend an older commit (choose which) (§4, L668, medium; D-993): Amend targets the last commit only (git.md:160); Fixup… from the log is a workaround, but there's no choice of target commit in Amend
- [x] Warnings: CRLF, detached HEAD, during a rebase (§4, L671, medium; D-994): No CRLF line-separator warning (core.autocrlf fix) or detached-HEAD/rebase commit warning found
- [x] Commit window options (§4, L673, medium; D-995): Window/Float view modes now come with every tool window (D-917) and changes can group by repository (D-891); missing: toggle commit controls, Local Changes as a Git-window tab, double-click Diff/Source option, Group By directory or module
- [x] Compare with Current, whole-tree diff (§4, L695, medium; D-996): Compare with Current opens the commits popup (D-320; git.md:326, 419); no Git-window tab, combined changed-file list, or Swap Branches
- [x] Configure GPG Key and signature status (§4, L707, medium; D-997): git's own commit.gpgsign applies since OxIDE runs the user's git; no key picker and no signature status in details or as a log column (no gpg/%G? code found)
- [x] Diff viewer extras (§4, L713, large; D-998): Tabs only, always aligned and synced; no commit-hash tooltip, annotate in diff gutter, pane switch key, Ctrl+Shift+D popup, separate window, align/sync toggles or editor settings
- [x] External diff and merge tools (§4, L714, medium; done by D-933, the same gap as §1's L250): Diff & Merge settings page has only auto-apply (settings.rs:1220); no external tool configuration
- [x] Merge commit review (§4, L723, medium; D-999): A merge's files are against its first parent only (cli.rs:472, D-155); no per-parent changes or three-way view of resolutions
- [x] Log view options and settings (§4, L725, large; D-1000): Only Show Details and Show/Hide Branches toggles; fixed columns, no compact refs/tag names/author vs commit time/column choice/diff preview/merged changes option/log indexing
- [x] Annotate options (§4, L729, medium; D-1001): No View, Ignore Whitespaces, Detect Movements, timestamp or date-format options for blame
- [x] Extract Selected Changes to Separate Commit (§4, L763, medium; D-1002): Not found (Drop Selected Changes exists, but no split)
- [x] Issue navigation patterns (§4, L766, medium; D-1003): No regex-to-URL issue link rules; only agent chat links GitHub/GitLab URLs (oxide_git::forge, agents/log.rs)
- [x] Share Project on GitHub (§4, L770, medium; D-1004): No create-repository-and-push action found
- [x] Create Gist (§4, L775, medium; D-1005): Not found (the token requests the `gist` scope, but nothing uses it)
- [x] GitHub Actions authoring (§4, L776, large; D-1006): Only SchemaStore schema validation/completion via JSON Schema (D-906); no context-aware completion, inspections, navigation, quick docs or templates
- [x] GitLab accounts, clone, share, open (§4, L779, large; D-1008): No GitLab integration (only link titles in agent chat)
- [x] GitLab snippets (§4, L781, medium; D-1008): Not found; depends on GitLab accounts
- [x] GitLab CI/CD authoring (§4, L782, large; D-1007): Only SchemaStore schema validation/completion; no job/stage navigation, Find Usages, rename, inspections, or shell injections (oxide-lang-yaml has no injections.scm)

**Done** (D-991 to D-1008). Left to other work: Find Usages and Rename for CI files' jobs and stages (no profile hook for references or renames, D-1007), and GitLab merge requests (not among these items, D-1008).

### S25. Other languages

**Goal:** the medium and large Low gaps of §5 that S19 found still open (D-918), in the order they're listed unless a later one is wanted sooner. Each is re-checked against the code first.

- [x] Generate tags from a dropped file (§5, L821, medium; D-1009): No drop-into-editor handling exists (no file-drop contribution in oxide-workbench/editor; only chat and terminal take drops)
- [x] MDN docs with browser compatibility (§5, L822, medium; D-1010): Server hover with MDN text and link only; no compatibility/deprecation styling, and HTML/CSS contribute no External Documentation (the platform action exists, only Rust uses it: oxide-lang-rust/src/requests.rs)
- [x] Images from references (§5, L823, medium; D-1009): Go to file opens the image viewer tab (D-532); no Ctrl+Shift+I image popup preview, no external image editor setting
- [x] HTML descriptions in schemas (§5, L815, medium; moved from S19, D-929; D-1011): nothing reads `x-intellij-html-description`; hover is the JSON server's, which ignores it, so showing it needs OxIDE to resolve schemas itself
- [x] Extract Include File (§5, L825, medium; D-1012): No such refactoring in oxide-lang-html (src: editing.rs, lib.rs only)
- [x] Coding assistance inside code fences (§5, L841, large; D-1013): Fences are highlighted (queries/injections.scm) and shell fences run (D-678); no completion, diagnostics or intentions in fences and no settings for them
- [x] Drag and drop images or files to insert links (§5, L842, medium; D-1009): Insert ▸ Image… dialog with size and "Convert to HTML" exists (markdown.md "Inserting", commands.rs:128); dropping files into the editor and the image gutter action are missing
- [x] Math (§5, L843, large; D-1014): `$$` math is only preserved by Reformat (markdown.md:116); nothing renders TeX in the preview
- [x] PlantUML diagrams (§5, L844, medium; D-1015): Mermaid is drawn (D-384, oxide-lang-mermaid); no PlantUML anywhere (D-672 lists it as a Low gap); needs a choice of renderer (Java jar or a server)
- [x] Preview layout and styling (§5, L846, medium; D-1016): The editor/preview split is horizontal only (oxide-workbench/src/editors.rs:658), with no layout setting, preview font size actions or custom CSS
- [x] Export and import (§5, L848, large; D-1017): No HTML/PDF/DOCX export or Pandoc import (no pandoc or export code in crates)
- [x] XML coding assistance (§5, L852, large; D-1018): Still tree-sitter only (highlighting, folding, symbols; oxide-lang-xml/src/lib.rs:7 "No language server and no tooling"); no schema completion, validation, formatting or unwrap/remove tag
- [x] Import unbound namespaces (§5, L853, medium; D-1018): No namespace quick fix anywhere
- [x] Full validation against XSD/DTD (§5, L854, large; D-1018): No XSD/DTD validation (xsd is only an extension in lib.rs:19)
- [x] Schema and DTD references (§5, L855, medium; D-1018): No fetch/map/ignore quick fixes for schemaLocation or DOCTYPE
- [x] Generate DTD from XML; convert DTD to XSD or RELAX NG (§5, L856, medium; D-1019): Nothing
- [x] Generate an instance document from an XSD, and an XSD from an instance (§5, L857, medium; D-1019): Nothing
- [x] XPath (§5, L858, large; D-1019): No Evaluate/Find by XPath or Show Unique XPath (XPath exists only inside HTTP client scripts, sxd-xpath in oxide-lang-http/scripts)
- [x] XSLT (§5, L859, large; D-1019): `.xsl`/`.xslt` open as plain XML (lib.rs:21); no checks, navigation or XSLT run configuration
- [x] Debugging in Chrome (§5, L868, medium; D-1020): Attach to a running Node now exists (D-877, typescript lib.rs:366 DebugAttach "Node.js"); still no browser (Chrome) targets, URL-to-folder mappings, workers/extensions or Reload in Browser
- [x] Interactive debugger console (REPL) (§5, L869, medium; D-1020): TypeScript's "Debugger Console" evaluates with history and Tab completion (D-873, typescript lib.rs:362); no object previews/trees in it, console.group trees, severity filters, %c styling or source links per log line
- [x] Coverage for JS, TS and CSS (§5, L871, medium; D-1021): The platform's LCOV coverage (D-878: Run with Coverage, gutter, Coverage window) exists, but JS/TS configurations set `coverage: None` (run.rs:259/351/784) and docs say coverage isn't supported; Chrome/CSS coverage also absent
- [x] Postfix templates (§5, L873, medium; D-1022): No platform postfix templates; only Rust's come from rust-analyzer
- [x] Documentation look-up extras (§5, L874, medium; D-1010): Server hover/Quick Documentation only; TS contributes no External Documentation (platform action exists, Rust-only), no npm docs, no Documentation tool window
- [x] JavaScript libraries (§5, L875, large; D-1028): Unchanged: server resolves node_modules; no library configuration, @types download, scopes, or External Libraries node (none in the Project view for any language)
- [x] Auto-import options (§5, L876, medium; D-1025): Server's add-import quick fixes and completion imports; TS doesn't opt into the platform's on-the-fly/paste auto-import (no ImportsContribution in oxide-lang-typescript; D-601) and has no ES6/CommonJS or `type` modifier settings
- [x] More new-project templates (§5, L878, medium; D-1023): Still only TypeScript ▸ Application and JavaScript ▸ Application (profile-typescript.md "New JavaScript and TypeScript projects")
- [x] TypeScript service settings (§5, L885, medium; D-1024): Version chosen automatically (project, global, TS 7 vs 6; profile-typescript.md "The TypeScript language server"); no manual package path, no-tsconfig options, project-errors/suggestions toggles or locale
- [x] Project-wide TypeScript errors (§5, L886, medium; D-1024): Project Errors lists what servers report (problems.md:23), and the TypeScript server reports open files only; no project-wide check (e.g. tsc --noEmit) feeding it
- [x] Compiling TypeScript (§5, L887, medium; D-1024): No TypeScript tool window, Compile actions, recompile on change or New ▸ tsconfig.json
- [x] Memory handling for the TypeScript service (§5, L893, medium; D-1024): Language Services has a manual Restart only (oxide-workbench/src/services.rs:6); no OOM restart, memory limit or startup timeout
- [x] Sass (indented syntax) and Stylus (§5, L897, medium; D-1026): CSS, SCSS and LESS only; `.sass` still listed as not done (D-328 / DECISIONS.md:3807), no Stylus
- [x] Style sheet refactorings (§5, L898, medium; D-1027): No create/move ruleset or introduce variable beyond the CSS server's actions (oxide-lang-css has only lib.rs)

### S26. Tools, agents and CSV tables

**Goal:** the medium and large Low gaps of §6, §7, §8 that S19 found still open (D-918), in the order they're listed unless a later one is wanted sooner. Each is re-checked against the code first.

- [x] Separators between executed commands (§6, L919, medium; D-937): Still no shell integration (D-453 left out; DECISIONS.md:10988 "Revisit: with shell integration")
- [x] OAuth 2.0 authorization (§6, L944, medium; D-1029): No OAuth/`$auth` support in the HTTP client (no hits in crates)
- [x] Editing assistance for `.http` files (§6, L946, medium; D-1030): Completion of methods, headers, content types, variables and endpoint URLs, variable hover, Add Request templates (http-client.md; server.rs; D-914); no header docs, reformat, `gtr`/`mptr` live templates, OpenAPI completion or Move HTTP Requests
- [x] Request syntax options (§6, L947, medium; D-1031): Requests now run, with `@no-redirect`, `@no-log`, `@timeout`, `@connection-timeout`, multipart files and `< file` bodies (parse.rs:286-292, D-807); no HTTP/2 / Prior Knowledge, no `@delay`, and `@no-cookie-jar` is parsed with no jar behind it
- [x] Cookies jar, WebSocket, GraphQL, proxy, client certificates (§6, L948, large; D-1031): Only proxies (oxide-net `Proxy::Env`/`Url`, the environment's by default); no cookie jar (D-807), WebSocket or GraphQL requests, or client SSL/TLS certificates
- [x] HTTP Client CLI (`ijhttp`) (§6, L950, medium; D-1032): No headless command runs `.http` files (oxide-app's only subcommand-like mode is `mcp`)
- [x] Anchor/Solana support (§6, L954, large; D-1033): No Anchor.toml or Solana code anywhere
- [x] Agent presets (§7, L996, medium; D-1035)
- [x] Agent widget in the main toolbar and a global prompt (Ctrl twice) (§7, L997, medium; D-1035)
- [x] Agent sessions in the agent's terminal interface (§7, L999, medium; D-1035)
- [x] Debugger tools (§7, L1009, medium; D-1034)
- [x] CSV format configuration (§8, L1127, medium; D-1036)
- [x] Large DSV files (§8, L1129, medium; D-1036)

## Later

Not in the stages: one area to loop back to, and two that are Phase 5.

### L1. AI in the editor

**Left for now (Chris, D-582); loop back to it** once the stages are under way. It covers inline and full-line completion, next edit suggestions, AI provider setup and AI commit messages. When it comes back, it starts with an ADR for Chris: which models and providers (local, an API, agents over ACP), and what leaves the machine.

- [ ] Full Line code completion (§3 Code completion; Medium)
- [ ] **Inline code completion (single line and whole block)** (§7 AI: in-editor assistance; High)
- [ ] Next edit suggestions (§7 AI: in-editor assistance; Medium)
- [ ] AI provider setup (subscription, own API keys, local models) (§7 AI: in-editor assistance; Medium)
- [ ] AI commit message generation (§7 AI: in-editor assistance; Medium)

Low gaps placed here by S19 (D-918; D-1034; D-1035; D-1035; D-1035; D-1036; D-1036):

- [ ] ML-ranked completion (§3, L553, Low)
- [ ] Full Line completion (§5, L827, Low)
- [ ] AI Chat with models (no agent needed) (§7, L987, Low)
- [ ] Code insights (§7, L989, Low)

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

Low gaps placed here by S19 (D-918):

- [ ] Database tools (§1, L246, Low)
- [ ] Drivers (§8, L1068, Low)
- [ ] Cloud provider connections (§8, L1070, Low)
- [ ] Connection options (§8, L1071, Low)
- [ ] Sessions (§8, L1073, Low)
- [ ] Connectivity troubleshooting and logs (§8, L1074, Low)
- [ ] Object management (create and modify UI) (§8, L1084, Low)
- [ ] Virtual objects (§8, L1085, Low)
- [ ] Editing object source code (§8, L1086, Low)
- [ ] Default schema and search path (§8, L1087, Low)
- [ ] Query history (§8, L1095, Low)
- [ ] Explain plans and flame graphs (§8, L1096, Low)
- [ ] Cross-database queries (§8, L1097, Low)
- [ ] SQL for MongoDB and DynamoDB queries (§8, L1098, Low)
- [ ] PL/SQL debugger (§8, L1099, Low)
- [ ] Database Output and Services tool windows (§8, L1100, Low)
- [ ] Editing results (§8, L1105, Low)
- [ ] Edit INSERT statements as a table (§8, L1113, Low)
- [ ] Grid features beyond OxIDE's TableView (§8, L1118, Low)
- [ ] Charts and geographic data (§8, L1119, Low)
- [ ] Submitting changes (§8, L1120, Low)
- [ ] Related-row navigation (§8, L1121, Low)
- [ ] MongoDB document editing (§8, L1122, Low)
- [ ] Comparing data (§8, L1123, Low)
- [ ] Export of data and structure (§8, L1133, Low)
- [ ] Data extractors (§8, L1134, Low)
- [ ] Import (§8, L1135, Low)
- [ ] Full dumps and restores (§8, L1136, Low)
- [ ] Database diagrams (§8, L1140, Low)
- [ ] Schema diff and migration (§8, L1144, Low)
- [ ] Agents working with databases (§8, L1148, Low)

### P5b. Plugin marketplace

**Phase 5** (D-527, confirmed in D-582): finding, installing and trusting plugins.

- [ ] Plugin marketplace (browse, search, install, suggested plugins) (§1 Plugins; Medium)

Low gaps placed here by S19 (D-918):

- [ ] Plugin updates (check, notify, auto-update) and update sources (§1, L201, Low)
- [ ] Custom plugin repositories (§1, L204, Low)
