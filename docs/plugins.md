# Writing an OxIDE plugin

A plugin adds to OxIDE without rebuilding it ([ADR 0018](adr/0018-plugin-api.md)). Version 1 of the plugin API offers:

- **a language**: a tree-sitter grammar compiled to WebAssembly, its queries (highlighting, injections), folds, structure, comments, a file icon, and a language server. All of this is data, with no code.
- **inspections**: code that reads a file and reports problems.
- **actions**: code that runs on the active file and edits it.

There are two examples in the repository:
- [`plugins/lang-zig`](../plugins/lang-zig), a language pack;
- [`plugins/text-tools`](../plugins/text-tools), an inspection and two actions.

## A plugin is a folder

```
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
description = "Highlighting, structure and zls for Zig."
authors = ["You"]
component = "plugin.wasm"   # only if it has inspections or actions
```

Unknown keys are errors, so a misspelling is reported in Settings ▸ Plugins rather than ignored.

### A language

```toml
[[language]]
id = "zig"
name = "Zig"
extensions = ["zig", "zon"]
file_names = []                   # exact names, besides extensions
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

[language.server]
command = "zls"                   # looked up on PATH and the usual install folders
args = []
settings = { enable_inlay_hints = true }   # workspace/configuration
init_options = {}                 # initializationOptions, if other than settings
```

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

#### The language server

A plugin's server runs only after the user allows it. The first time a file of the language opens, OxIDE asks: "Allow the Zig plugin to run a program?", showing the command line. The answer is remembered until the plugin's version or the command changes. If the program isn't installed, nothing is asked and the server shows as not found.

### Inspections and actions

```toml
[[inspection]]
id = "todo"                 # passed to your inspect()
name = "TODO comment"       # shown as the problems' source
extensions = []             # the files it looks at; all if empty

[[action]]
id = "sort-lines"           # passed to your run-action()
title = "Sort Lines"
keys = "cmd+alt+s"          # optional; never a plain key
menu = "edit"               # "code" (default), "edit" or "none"
extensions = []             # the files it applies to; all if empty
```

Actions show in their menu and in Find Action (⇧⌘A) as `plugin.<id>.<action id>`.

## Code: a WebAssembly component

Code implements the world `plugin` in [`wit/oxide-plugin.wit`](../wit/oxide-plugin.wit) (`oxide:plugin@1.0.0`):

```wit
export inspect: func(inspection: string, path: string, text: string) -> list<problem>;
export run-action: func(action: string, context: action-context) -> result<action-result, string>;
import host;   // log(message)
```

- **Positions:** byte offsets (UTF-8) into the text given.
- **Problems:** a range, a severity (`error`, `warning`, `weak-warning`) and a message. Weak warnings show as warnings for now.
- **Actions** get the file's path, its text and the selection. They return edits (ranges in that text, applied together as one undo step) and an optional message. An error shows to the user. If the text changed while the action ran, nothing is applied.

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
- **Where it runs:** on worker threads, one call at a time per plugin. Inspections run when a file opens and after typing pauses for 400 ms.
- **Time limits:** an inspection gets 2 seconds and an action 5. A call that runs over is stopped, and the next call gets a fresh instance (its state is lost).
- **First call:** compiles the component, taking tens of ms. The compiled code is cached in the data folder (`plugin-cache/`).

## Settings ▸ Plugins

The page lists every plugin found, with:
- its version, description and what it adds;
- any error in its manifest;
- a switch to turn it on or off;
- Show in Finder;
- Remove, for installed plugins: it deletes the folder and forgets what the user allowed it to run.

Install from Disk… takes a `.oxideplugin` file, replacing an installed plugin with the same id. Changes apply when OxIDE restarts, and the page offers Restart OxIDE.

## Not yet (later versions)

- Code that reads project files or runs programs, such as finding a server, run configurations or test-output readers.
- UI: tool windows and panels.
- Installing, removing or switching without a restart.
- A marketplace.
