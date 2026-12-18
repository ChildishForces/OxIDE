# Writing an OxIDE plugin

A plugin adds to OxIDE without rebuilding it ([ADR 0018](adr/0018-plugin-api.md)). Version 1 of the plugin API offers:

- **a language**: a tree-sitter grammar compiled to WebAssembly, its queries (highlighting, injections), folds, structure, comments, a file icon, and a language server. All of this is data, with no code.
- **inspections**: code that reads a file and reports problems, with quick fixes (since 1.3).
- **actions**: code that runs on the active file and edits it.
- **annotators**: code that styles ranges of a file over its colors (since 1.1), with **colors** of its own the user can change.

There are three examples in the repository:
- [`plugins/lang-zig`](../plugins/lang-zig), a language pack;
- [`plugins/text-tools`](../plugins/text-tools), an inspection with a quick fix, and two actions;
- [`plugins/rainbow-brackets`](../plugins/rainbow-brackets), an annotator that colors brackets by how deeply they nest.

## A plugin is a folder

```text
my-plugin/
  plugin.toml          what it is and what it contributes
  grammar/lang.wasm    a language's grammar (tree-sitter build --wasm)
  queries/*.scm        its queries
  icons/lang.svg       its file icon
  plugin.wasm          code (a WebAssembly component), if it has any
```

- **Installed plugins** live in OxIDE's data folder, under `plugins/<id>/`. On macOS that's `~/Library/Application Support/OxIDE/plugins/`.
- **While developing**, point `OXIDE_PLUGIN_PATH` at your plugin's folder, or a folder of plugins, and start OxIDE: `OXIDE_PLUGIN_PATH=~/src/my-plugin oxide`. Plugins load at startup.
- **To share one**, zip the folder's contents into a `.oxideplugin` file. Settings ▸ Plugins ▸ Install from Disk… installs it:
  ```sh
  cd my-plugin && zip -r ../my-plugin.oxideplugin . -x 'target/*'
  ```

## `plugin.toml`

```toml
id = "zig"                  # lower case, digits, - . _ ; stable
name = "Zig"
version = "0.1.0"           # a new version asks again before running programs
oxide = ">=0.2"             # the OxIDE versions it works with (a Cargo-style range); default: any
vendor = "You"              # who publishes it
homepage = "https://example.com/zig-plugin"  # http(s) only
license = "MIT OR Apache-2.0"  # an SPDX expression
icon = "icon.svg"           # an SVG in its folder, shown at 32 px
depends = ["lsp-tools"]     # plugins it needs: it doesn't load without them
optional_depends = ["rainbow-brackets"]  # plugins it works with if they're there
description = "Highlighting, structure and zls for Zig."
authors = ["You"]
component = "plugin.wasm"   # only if it has inspections, actions or annotators
```

Unknown keys are errors, so a misspelling is reported in Settings ▸ Plugins rather than ignored.

A plugin with `depends` loads only if each plugin named is installed, turned on and loads itself; otherwise Settings ▸ Plugins lists it with the reason ("needs Zig, which is turned off"). Turning it on also turns on the plugins it needs that are off, when that makes it load: its row in Settings ▸ Plugins names them ("Turning it on also turns on Zig"), and they're turned on with it only if, when you flip the switch, they're still what it needs. Otherwise (they changed meanwhile, or one of them can't load anyway) only the plugin itself is turned on, and the page says so. `optional_depends` never stops it loading. Either way, it loads after the plugins it names, so their color keys and keymaps come first, and its code can ask whether one is there with `host.plugin-active(id)`.

`oxide` is a version requirement, as Cargo writes them: `">=0.3"`, or `">=0.3, <0.5"` for a range. A release candidate counts as its release (`0.3.0-rc.1` meets `>=0.3`). A plugin made for another OxIDE isn't loaded: Settings ▸ Plugins lists it with the reason ("needs OxIDE >=0.3; this is 0.2.5"), and Install from Disk refuses it, keeping the version already installed.

### A language

```toml
[[language]]
id = "zig"
name = "Zig"
extensions = ["zig", "zon"]
file_names = []                   # names it owns, besides extensions (`Zigfile.*`)
interpreters = []                 # programs whose #! line makes a file its own
grammar = "grammar/zig.wasm"
grammar_name = "zig"              # its tree-sitter name; default: the id
highlights = "queries/highlights.scm"
injections = "queries/injections.scm"
query_style = "neovim"            # or "tree-sitter" (the default)
line_comment = "//"
block_comment = ["/*", "*/"]
doc_comments = ["///"]            # rendered in place, as OxIDE does for Rust
icon = "icons/zig.svg"
scopes = ["function_declaration", "block"]   # sticky headers and folding
folds = []                        # node kinds that fold on their own
fold_runs = ["comment"]           # kinds whose runs of lines fold together
symbols = [{ kind = "function_declaration", suffix = "()" }]  # breadcrumbs, Structure
injection_names = ["zig"]         # names in code fences and injections; default: id and extensions

[language.hierarchy]              # the gutter's implements / implemented markers
query = "queries/hierarchy.scm"
up = "supers"                     # or "declaration", "implementation"
down = "implementation"           # or "references"

[language.intentions]             # ⌥Enter's rewrites, Surround With, Unwrap
query = "queries/intentions.scm"
and = ["and"]                     # defaults are C's: !, &&, ||, if (…) {…}
or = ["or"]
surround = [{ title = "if", head = "if ($0) {", tail = "}" }]

[language.server]
command = "zls"                   # looked up on PATH and the usual install folders
args = []
settings = { enable_inlay_hints = true }   # workspace/configuration
init_options = {}                 # initializationOptions, if other than settings
```

#### Its files

A file is the language's if its extension is one of `extensions`, its name matches one of `file_names` (`Zigfile`, or `Zigfile.*` for any name starting so), or it has no extension and its `#!` line runs one of `interpreters` (`#!/usr/bin/env zig` and `#!/usr/local/bin/zig` both run `zig`; a version after the name, as in `zig0.14`, is ignored). A name wins over an extension, so `file_names` can claim a file whose extension another language has. Such a file gets everything an extension would give it: highlighting, comments, folding, the language server and the icon. A language needs at least one of the three; one with no `extensions` treats its files as having its id for an extension, so its server sees them by that.

#### The grammar

Build it with the tree-sitter CLI, version 0.27 (`npm i tree-sitter-cli@0.27`), in the grammar's folder (the one with `src/parser.c`):

```sh
tree-sitter build --wasm -o grammar/lang.wasm .
```

Grammar loading is lazy. A plugin language's first file costs about 20 ms to load the grammar, plus about 4 ms for a parser per open file. Parsing a file when it opens is about twice as slow as a built-in grammar, and re-parsing as you type takes about the same time (D-373).

#### Queries

Highlight capture names are tree-sitter's (`keyword`, `function.method`, `type.builtin`, …). They're coloured by the theme, falling back by prefix: `keyword.import` uses `keyword` if the theme has no colour for it.

Most published queries are written for Neovim. Set `query_style = "neovim"` for them:
- **Precedence:** the *last* pattern that captures a node wins, as in Neovim (OxIDE's own queries let the first win).
- **`#lua-match?`:** translated to a regex `#match?`.

With either style, `@spell`, `@nospell`, `@conceal` and captures starting with `_` are ignored.

#### Implementation markers

`[language.hierarchy]` gives the language the gutter's implements / implemented markers (I↑, O↑, I↓, O↓), as built-in languages have. `query` is a tree-sitter query with these captures (OxIDE's own rule: the first pattern that captures a node wins; `query_style` doesn't apply):

| Capture | Is |
|---|---|
| `@interface` | an interface (a trait, a protocol): marked when implemented |
| `@type` | a type (a class, a struct): marked when implemented or subclassed |
| `@implementation` | a block implementing its `@super`s, not marked itself (an `impl Trait for T`, an extension) |
| `@name` | the name of what the pattern captures |
| `@super` | a supertype as written in it (`Base`, `pkg.Iface`, `Base<T>`); several may be captured, across patterns |
| `@member` | an interface's required member; in a type with supertypes, a member that may implement one |
| `@member.provided` | an interface's member with a default |
| `@member.overriding` | a member that certainly implements or overrides one (an `override` keyword) |
| `@member.overridable` | a type's member that subtypes may override |
| `@member.abstract` | a type's member without a body, which subtypes implement |
| `@member.candidate` | something that may implement an interface's wherever it is (implicit interfaces), found by `up` alone |

A member belongs to the innermost interface, type or implementation around it. `(#set! what "property")` in a member's pattern says what it is in its tooltip (default `method`); put it inside the pattern's outer parentheses. Captures starting with `_` are the pattern's own, for predicates (`(#eq? @_a "Override")`).

How the server is asked:
- **`up`**, for a member that implements or overrides one:
  - `supers` (the default): the definitions of its type's supertypes, then a member of the same name there, up to three levels;
  - `declaration`: the server's declaration goes there;
  - `implementation`: the server answers implementation both ways (a concrete member gives what it implements).
- **`down`**, for what implements an interface, type or member:
  - `implementation` (the default): the server's implementation;
  - `references`: references to the type, kept where they're a supertype as written, for servers without implementation.

The query and grammar load when the first file of the language is shown. If the query doesn't compile, the plugin's error is printed and the language has no markers.

#### Context actions, Surround With and Unwrap

`[language.intentions]` gives the language OxIDE's own ⌥Enter rewrites (Invert 'if' condition, Merge nested 'if's, Replace 'if else' with '?:' and back, Invert conditional expression, Flip, Apply De Morgan's law), Surround With's templates and Unwrap/Remove. `query` captures the shapes they work on:

| Capture | Parts | Is |
|---|---|---|
| `@if` | `@if.condition`, `@if.then`, `@if.else` (a block), `@if.elseif` (an else that's another if) | an if statement |
| `@ternary` | `@ternary.condition`, `@ternary.then`, `@ternary.else` | a conditional expression |
| `@binary` | `@binary.left`, `@binary.operator`, `@binary.right` | a binary expression |
| `@not` | `@not.operand` | a logical not |
| `@paren` | `@paren.inner` | parentheses |
| `@true`, `@false` | | boolean literals |
| `@effect` | | a call, an assignment…: operands with one aren't swapped |
| `@return` | `@return.value` | a return statement |
| `@assign` | `@assign.target`, `@assign.value` | an assignment statement |
| `@unwrap` | `@unwrap.body`, `(#set! title "else")` | a statement Unwrap can remove, keeping its block |

How the language writes code, each optional (C's by default): `not` (`"!"`), `and` and `or` (lists; the first is written), `negated` and `flipped` (pairs of operators, `[["<", ">="]]`), `true`, `false`, and templates `if_else`, `return`, `assign` and `ternary` (none by default; then "Replace 'if else' with '?:'" isn't offered). Templates use `$c` the condition, `$t`/`$e` the statements, `$i` the indent, `$u` one indent unit, `$x` a value, `$v` an assignment's target and `$a`/`$b` a ternary's branches: Python's `if_else` is `"if $c:\n$i$u$t\n$ielse:\n$i$u$e"`. `surround` lists Surround With's templates: `title`, `head`, `tail` (lines after the body; empty for none), `$0` where the caret goes.

#### The language server

A plugin's server runs only after the user allows it. The first time a file of the language opens, OxIDE asks: "Allow the Zig plugin to run a program?", showing the command line. The answer is remembered until the plugin's version or the command changes. If the program isn't installed, nothing is asked and the server shows as not found.

### Inspections and actions

```toml
[[inspection]]
id = "todo"                 # passed to your inspect()
name = "TODO comment"       # shown as the problems' source, and in Settings
description = "TODO and FIXME comments."   # Settings' description pane
level = "weak_warning"      # error, warning (default), weak_warning or information
enabled = true              # on to start with (default)
fix_all = true              # ⌥⏎ offers Fix all (default); false if a fix needs a choice
cleanup = false             # Code Cleanup applies its fixes too (default false; needs fix_all)
extensions = []             # the files it looks at; all if empty

[[action]]
id = "sort-lines"           # passed to your run-action() or perform-action()
title = "Sort Lines"
keys = "cmd+alt+s"          # optional; never a plain key
menu = "edit"               # "code" (default), "edit", "tools" or "none"
places = ["editor-popup"]   # also: "project-view-popup", "generate", "main-toolbar" (1.4)
icon = "icons/sort.svg"     # an SVG in the folder, 16 px; needed on the toolbar
update = false              # true: your update-action() decides when it's enabled (1.4)
extensions = []             # the files it applies to; all if empty
```

An inspection is one of OxIDE's own, as `plugin.<id>.<inspection id>` (`plugin.text-tools.todo`): it's listed in **Settings ▸ Editor ▸ Inspections** under **Plugins ▸** your plugin's name, where the user turns it off or changes its severity; ⌥⏎ on a problem offers to suppress it with a `noinspection plugin.text-tools.todo` comment or to disable it; and **Code ▸ Inspect Code…** runs it over the project. Its problems take the inspection's severity, `level` until the user changes it.

A problem can carry quick fixes (code implementing the world `inspector`, 1.3). ⌥⏎ on the problem, or **Show Quick Fixes** in the Problems tool window, lists each by its title with a preview of what it changes, and applies it as one undo step. Under it, **Fix all '…' problems in file** applies each problem's first fix, unless `fix_all = false` (for fixes that need a choice); with `cleanup = true`, **Code ▸ Code Cleanup…** applies them too, which `fix_all = false` doesn't allow (the manifest says so).

Actions show in their menu and in Find Action (⇧⌘A) as `plugin.<id>.<action id>`, and in their `places`:

- `editor-popup`: the end of the editor's context menu;
- `project-view-popup`: the end of the Project view's context menu, run on the files and folders selected there;
- `generate`: **Code ▸ Generate…** (⌘N), with the language server's, whether there's a server or not;
- `main-toolbar`: a button left of the run configurations, with the action's `icon` and its title as the tooltip.

With `update = true` (code implementing the world `actions`, 1.4), OxIDE calls `update-action` to decide whether the action is enabled, shown, and what it's called now, as IntelliJ's `AnAction.update` does. It's called off the UI thread whenever the editor's file, text or carets change, and when a context menu opens (the menu waits for it a moment, 150 ms at most). It's called again just before the action runs, which runs only if it's still enabled. In the main menu an action that isn't shown is disabled instead, and keeps its manifest title.


### Annotators and colors

An annotator styles ranges of a file, drawn over the grammar's colors and the language server's (IntelliJ's annotators). It runs on every open file when it opens, after each change once the file is parsed again, and when the theme changes:

```toml
[[annotator]]
id = "brackets"             # passed to your annotate()
name = "Rainbow brackets"   # shown in its errors
extensions = []             # the files it looks at; all if empty
tokens = ["(", ")", "[", "]", "{", "}"]   # the syntax tree's leaves it's given
```

- **Tokens** are the leaves of the file's syntax tree whose kind is in `tokens`, in order, each with its byte range and kind. Kinds are the grammar's names, including anonymous ones such as `(`, and differ between grammars: Bash's command substitution opens with `$(` and closes with `)`. Brackets in strings and comments are part of those nodes, not leaves of their own, so they never come as tokens. Injected code (a fenced block in Markdown) isn't included. A file without a grammar gets no tokens, only its text.
- **What it returns:** ranges of the text, each with a style, which is a syntax color key. A key can be the theme's (`keyword`, `string`) or one of the plugin's own colors. A longer key falls back to its prefix, as captures do. A key with no color in the theme draws nothing. Only the style's color, weight and lines are used: the language server's marks (unused, deprecated) still show over it. At most 1,000,000 ranges from a run are drawn.
- **Edits:** the rows an edit touches lose the plugin's styles until the file is annotated again, a few milliseconds later.

A plugin's own colors have a default for dark themes and one for light ones. Each key starts with the plugin's id and a dot:

```toml
[colors.dark]
"rainbow-brackets.1" = "#e6c07b"
"rainbow-brackets.2" = { color = "#d197d9", bold = true }

[colors.light]
"rainbow-brackets.1" = "#9a6a00"
```

Values are written as a theme's `[syntax]` values: a color, or a table with `color`, `bold`, `italic`, `underline` and `strikethrough`. A key belongs to the first plugin that gives it; another plugin's value for it is left out, with a message. A plugin's theme can refer to its colors (`"syntax.rainbow-brackets.1"`) if it extends a built-in theme. The keys show under **Settings ▸ Editor ▸ Color Scheme** with the theme's own, where the user can change them. A theme that sets a key wins. Restore Defaults returns a theme to the one it extends: to that theme's value for a key if it sets one, and to the plugin's only if it doesn't. A theme without `extends` keeps its own values, because Restore Defaults has nothing to return it to. Style keys are at most 128 bytes; a longer one is left plain.

### Keymaps

A plugin can offer predefined keymaps, which show in **Settings ▸ Keymap**'s list beside the built-in ones (D-902). List their files in the manifest:

```toml
keymaps = ["my-editor.toml"]
```

Each file names the keymap and gives the actions it changes their whole list of shortcuts; actions it doesn't name keep the default keys, and `[]` takes an action's keys away:

```toml
id = "my-editor"            # unique; a built-in keymap's id wins
name = "My Editor"          # shown in the list

[keys]
"editor.deleteLine" = ["cmd+shift+k"]
"editor.commentWithLineComment" = ["cmd+/", "cmd+k, cmd+c"]   # a two-stroke shortcut
"editor.duplicateLine" = []
```

Shortcuts are written as the keymap writes them (`cmd`, `ctrl`, `alt`, `shift`, then the key); two strokes are separated by a comma. Action ids are in the actions reference in OxIDE's documentation (Help ▸ OxIDE Documentation). A file that doesn't read is left out, and the reason printed.

### Themes

A plugin can offer themes, which show in **Settings ▸ Appearance & Behavior ▸ Appearance**'s list after the built-in ones (S21). List their files in the manifest:

```toml
themes = ["themes/solarized.toml"]
```

Each file is a theme as a user writes one in the `themes` folder (see Appearance in OxIDE's documentation): usually `name = "…"`, `extends = "Dark"` (or another built-in) and the keys it changes. A user's theme of the same name takes its place; a file that doesn't load is left out and the reason printed.

### Language packs

A plugin can translate OxIDE's UI (S21). List its packs in the manifest:

```toml
translations = ["i18n/de.toml"]
```

Each is a catalogue (`language`, `name`, `[messages]` mapping English text to its translation, plural forms as tables, and for another English `[words]` respelling words wherever they appear), described under Language and region in OxIDE's documentation. The pack's language shows in **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Language and Region**; a user's pack with the same code replaces it.

## Code: a WebAssembly component

Code implements one or more of the worlds in [`wit/oxide-plugin.wit`](../wit/oxide-plugin.wit) (`oxide:plugin@1.4.0`). The world `plugin` has inspections and actions:

```wit
export inspect: func(inspection: string, path: string, text: string) -> list<problem>;
export run-action: func(action: string, context: action-context) -> result<action-result, string>;
import host;   // log(message), plugin-active(id) (1.2)
```

The world `inspector` (1.3) has inspections with quick fixes. When code exports it, OxIDE runs inspections through it rather than `inspect`:

```wit
export inspect-file: func(inspection: string, context: inspect-context) -> list<finding>;
import host;
```

The world `actions` (1.4) has actions with an update step. When code exports it, OxIDE runs actions through it rather than `run-action`:

```wit
export update-action: func(action: string, event: action-event) -> presentation;
export perform-action: func(action: string, event: action-event) -> result<action-outcome, string>;
import host;
```

The world `annotator` (1.1) has annotators:

```wit
export annotate: func(annotator: string, context: annotate-context) -> list<annotation>;
import host;
```

A component made for an earlier 1.x still loads: the interface only grows by new worlds, types and functions. To implement several, make a world of your own that includes them (`world mine { include plugin; include inspector; }`; in Rust, `generate!`'s `inline` and `generate_all`, as Text Tools does). OxIDE calls each world through an instance of its own, so the two don't share state.

- **Positions:** byte offsets (UTF-8) into the text given.
- **Problems:** a range and a message. They're shown at the inspection's severity (`level` in `plugin.toml`, or the user's choice); the severity a problem carries is ignored. A range outside the text, or one that splits a character, is dropped.
- **Findings** (`inspector`) are problems with fixes: each fix has a title and edits (ranges in the text given). A fix with no title or no edits, an edit outside the text or splitting a character, or edits that overlap, is dropped whole; the problem stays.
- **Action events** (`actions`) give the place, the project's folder, the editor's file and text (none without an editor), its language (the grammar's name), every caret (where it is and its selection, the primary first), and in `project-view-popup` the selected files and folders, each with its text if it's a text file of 2 MB or less. An outcome's edits apply to files the event gave the text of, as ranges in that text; `created` makes new files inside the project (a relative path is from its folder) that don't exist yet; `carets` puts the editor's carets afterwards, in its new text. All of it is checked first: an edit to a file it wasn't given or one changed since, a range outside the text or overlapping another, or a new file outside the project or already there, and nothing is changed. Otherwise each file changes as one undo step.
- **Actions** (`plugin`'s `run-action`) get the file's path, its text and the selection. They return edits (ranges in that text, applied together as one undo step) and an optional message. An error shows to the user. If the text changed while the action ran, nothing is applied.
- **Annotators** get the file's path, its language (the grammar's name), its text and its tokens. They return styled ranges. A range outside the text, or one that splits a character, is dropped. If the text changed while the annotator ran, its result is dropped and it runs again on the new text.

In Rust, with [`wit-bindgen`](https://github.com/bytecodealliance/wit-bindgen):

```toml
# Cargo.toml
[lib]
crate-type = ["cdylib"]

[dependencies]
wit-bindgen = "0.63"
```

```rust
wit_bindgen::generate!({ world: "plugin", path: "wit" }); // a copy of OxIDE's wit/

struct MyPlugin;

impl Guest for MyPlugin {
    fn inspect(inspection: String, path: String, text: String) -> Vec<Problem> { Vec::new() }
    fn run_action(action: String, context: ActionContext) -> Result<ActionResult, String> {
        Err(format!("no action {action}"))
    }
}

export!(MyPlugin);
```

```sh
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/my_plugin.wasm plugin.wasm
```

Any language that builds WebAssembly components (C, Go, JavaScript, Python through their component tooling) works too.

### What code may do

- **No files, network, environment or processes:** what a call needs comes in as arguments.
- **Where it runs:** on worker threads, one call at a time per plugin. Inspections run on every open file when it opens and after typing rests for 250 ms, one file at a time, with OxIDE's own; and on every file Inspect Code looks at. Annotators run when a file opens and after each parse, one file at a time.
- **Time limits:** an inspection or an annotator gets 2 seconds, and an action 5. A call that runs over is stopped, and the next call gets a fresh instance (its state is lost).
- **Memory:** each instance of a plugin may use up to 256 MB. Growing past that fails; the call that needed it fails with "it used more than its 256 MB of memory and was stopped", and the next call gets a fresh instance, as after a time limit.
- **First call:** compiles the component, taking tens of ms. The compiled code is cached in the data folder (`plugin-cache/`).

## Settings ▸ Plugins

The page lists every plugin found, with:
- its icon (a generic plugin icon if it has none), version, description and what it adds;
- who publishes it, its license, and a link to its homepage;
- any error in its manifest, or the OxIDE versions it needs if this isn't one of them;
- a switch to turn it on or off, which also turns on the plugins it needs that are off, as its row says (see `depends` above);
- Show in Finder;
- Remove, for installed plugins: it deletes the folder and forgets what the user allowed it to run. If another window replaced the plugin while you were asked, nothing is removed.

Install from Disk… takes a `.oxideplugin` file, replacing an installed plugin with the same id. **Enable All** and **Disable All** turn every plugin on or off. Changes apply once you click **Apply Now**, which builds the window again with the plugins as they are (other windows take them when they open again), or **Restart OxIDE**.

A project can name the plugins it needs in `.oxide/plugins.toml`, committed with it:

```toml
required = ["zig", "gleam"]
```

When it opens, a notification names those that aren't installed, are turned off, or can't load (made for another OxIDE, with the reason), with **Turn Them On** when some are only turned off (it turns on what it named, if that's still what they need, and the window is built again with them) and **Open Plugins**. To start once without any plugin (to see whether one causes a problem), run `oxide --disable-plugins`: nothing is changed for the next start, and the Plugins page still lists, turns on and removes them, without reading their icons.

## Not yet (later versions)

The whole list, in order, is in [the plugin API roadmap](plugin-roadmap.md). The main parts:

- Code that reads project files or runs programs, such as finding a server, run configurations or test-output readers.
- UI: tool windows and panels.
- Installing, removing or switching without a restart.
- A marketplace.
