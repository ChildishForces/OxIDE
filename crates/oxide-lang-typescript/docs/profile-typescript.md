---
id: profile-typescript
title: JavaScript and TypeScript
group: Languages
order: 92
summary: How OxIDE works with JavaScript and TypeScript projects: detection, the JavaScript engine (Node, Bun or Deno), the package manager, the TypeScript language server, run configurations, tests and new projects.
icon: index.ts
---
OxIDE edits JavaScript, JSX, TypeScript and TSX files in every project, with highlighting, structure, folding and the TypeScript language server. When you open a JavaScript or TypeScript project, the **JavaScript and TypeScript profile** also becomes active: it picks the engine your scripts and tests run on, hides `node_modules`, and adds the project's package scripts as run configurations. See [Languages and profiles](doc:languages-and-profiles) for how languages and profiles fit together.

## Files OxIDE recognizes

| Files | Opened as |
|---|---|
| `.js`, `.mjs`, `.cjs`, `.jsx` | JavaScript (JSX included) |
| `.ts`, `.mts`, `.cts` | TypeScript |
| `.tsx` | TSX |

All of them get:

- **Highlighting** by role: keywords, types, functions and methods, parameters, constants, strings, and JSX tags, components and attributes.
- **Structure and breadcrumbs:** classes, interfaces, enums, type aliases, namespaces, functions, methods, fields and top-level variables are symbols, with IntelliJ's icons. A variable declared inside a function body is not listed.
- **Folding and sticky headers** for classes, functions, methods, arrow functions and control blocks; objects, arrays, JSX elements, template strings, block comments and runs of imports fold too.
- **Documentation comments:** `/** … */` comments are rendered as documentation.
- **Comments:** line comments use `//`, block comments `/* */`.

In the Project view, JavaScript files show the JavaScript icon, TypeScript files (`.ts`, `.mts`, `.cts`) a blue TS icon, and JSX and TSX files an atom on JavaScript's yellow or TypeScript's blue. The Project view's **+** menu makes a **JavaScript File**, **TypeScript File**, **JSX File** or **TSX File**: type the name, and the extension is added if you leave it off.

## When the profile is active

The profile is active when the project folder contains any of these files:

- `package.json`
- `deno.json` or `deno.jsonc`
- `tsconfig.json` or `jsconfig.json`
- `bun.lock`, `bun.lockb` or `bunfig.toml`

A file's project is the **outermost** folder above it that has one of those files. In a monorepo with a `package.json` at the root and one in each package, the project is the workspace root, not the package.

While the profile is active:

- **`node_modules` is excluded** from the Project view and from search.
- **Package folders are marked:** beside a `package.json`, `src` is shown as a sources folder, and `test`, `tests` and `__tests__` as test sources folders.
- The **Runtime** setting appears (see below), and its choice applies to the language's run configurations.

The profile adds no tool windows or actions of its own.

## Choosing the JavaScript engine

Open {{action:ide.settings}} and go to **Settings ▸ Languages & Frameworks ▸ JavaScript Runtime**. Under **Engine**, the **Runtime** setting chooses what scripts, package scripts and tests run on:

| Choice | Engine used |
|---|---|
| **Automatic** (the default) | Deno if there's a `deno.json`, `deno.jsonc` or `deno.lock`; Bun if there's a `bun.lock`, `bun.lockb` or `bunfig.toml`; otherwise Node |
| **Node** | Node |
| **Bun** | Bun |
| **Deno** | Deno |

Automatic looks in the configuration's working folder and the folders above it, and the nearest folder with one of those files (or a `package.json`, which means Node) decides.

The setting is **per project**, so each project keeps its own engine. Each run configuration also has its own **Runtime** field; it's **Project default** unless you pick an engine for that configuration alone.

### Where OxIDE finds Node, Bun and Deno

OxIDE looks for the engine (and the package manager a script runs with) first in the project's `node_modules/.bin`, in that folder or any folder above it (Bun and Deno can be installed as npm packages too), then in the usual program folders and in `~/.bun/bin`, `~/.deno/bin` and `~/.volta/bin`. If it isn't found in any of them, the bare program name is run.

## Choosing the package manager

The same page, **Settings ▸ Languages & Frameworks ▸ JavaScript Runtime**, has a **Package manager** setting under **Engine**. It decides how OxIDE fetches and runs a language server or coding agent that isn't installed, the way `npx` does. It doesn't affect the language server for JavaScript and TypeScript themselves, which OxIDE never fetches (see below).

| Choice | Behavior |
|---|---|
| **Automatic** (the default) | Uses the package manager the project's lockfile names: `pnpm-lock.yaml` for pnpm, `bun.lock` or `bun.lockb` for Bun, `yarn.lock` for Yarn, `package-lock.json` for npm. With no lockfile, npm |
| **npm** | `npx -y --package=<package> <program>` |
| **pnpm** | `pnpm --package=<package> dlx <program>` |
| **Yarn** | `yarn dlx -p <package> <program>` (Yarn 2 and later; Yarn 1 has no `dlx`) |
| **Bun** | `bunx --package <package> <program>` |

If the package manager you chose isn't installed, OxIDE uses the first one that is, trying npm, pnpm, Bun and Yarn in that order, so a server can still start. If none is installed, it reports that it needs a JavaScript package manager (npm, pnpm, Bun or Yarn) to fetch the program.

A coding agent's package manager is chosen as each of its sessions starts, from the setting and lockfile of the project it works in, so changing the setting takes effect on the next session. Use the project's own package manager: another one reads the project's `package.json` as it fetches, and may not understand it (npm stops on a Bun workspace's `workspaces` settings that it can't read).

This setting belongs to the language rather than the profile, so it's there in every project, including ones that aren't JavaScript projects (another language's server may be fetched the same way). It's per project.

## The TypeScript language server

The language server gives you completion, diagnostics, navigation and the other code insight features for all four file types. OxIDE **uses the TypeScript your project uses** and never installs a language server for you.

OxIDE chooses the server like this:

1. **The project's own TypeScript decides.** OxIDE looks for `node_modules/typescript` (or `node_modules/@typescript/native-preview`) in the project folder and each folder above it, and uses the nearest one.
2. **Without one in the project, a global install decides.** OxIDE looks for `tsc` (or `tsgo`, the preview's program) where programs are installed, including `~/.volta/bin`, `~/.bun/bin` and `~/.npm-global/bin`, and follows it back to the TypeScript package it belongs to. Installs from npm, nvm, Homebrew and Volta are recognized.
3. **TypeScript 7 or later serves itself.** TypeScript 7 (the native version, npm's `typescript` 7 or `@typescript/native-preview`) is a language server on its own. OxIDE runs its native binary directly, from its platform package, so it works even when OxIDE was started from the Dock or Finder and `node` isn't on the path. If the platform package is missing, it runs TypeScript's own `bin` script instead, which needs `node`.
4. **TypeScript 6 and earlier go through `typescript-language-server`.** If the TypeScript found is older than 7, or there's none at all, OxIDE runs `typescript-language-server --stdio`, which uses the project's TypeScript itself. OxIDE looks for it in the project's `node_modules/.bin` (or one above it), then on the path and in the usual folders.

**Installs and configuration changes are picked up while it runs.** Installing or updating packages (`npm install` and the like, in the terminal or elsewhere), adding files and editing `tsconfig.json` all reach the server: TypeScript 7 is told of the files that change, those in `node_modules` included, and TypeScript 6 and earlier watch them themselves. A module that couldn't be found stops being an error once it's installed, without restarting the server.

**Completion shows types.** The lookup shows each item's parameters after its name and its type on the right (`makeUser(id: number, name: string)` … `User`), with an icon for what it is, and the documentation of the selected item beside it. TypeScript sends these only when they're asked for, so they're filled in for the rows showing as the lookup opens and as you move through it.

Because the project's TypeScript comes first, a project pinned to TypeScript 5 uses `typescript-language-server` even if TypeScript 7 is installed globally. The same goes for a project that has TypeScript 5 and installs `@typescript/native-preview` to try it: its `typescript` still decides. To use the preview there, choose it under **TypeScript package** in the settings.

### TypeScript installed under another name

Some projects install TypeScript under a name of their own, with npm's aliases: VS Code, for one, has TypeScript 6's compatibility package as its `typescript` and TypeScript 7 as `@typescript/native`:

```json
"typescript": "npm:@typescript/typescript6@^6.0.2",
"@typescript/native": "npm:typescript@7.1.0-dev.20261105.1"
```

OxIDE knows a package by the name inside it, not the folder it's in, and follows pnpm's links into its store. When a project's `typescript` is the compatibility package, OxIDE looks in `node_modules/@typescript` for the TypeScript 7 installed beside it under any name, and serves the project with that, TypeScript 6 beside it as described next. With no TypeScript 7 there, `typescript-language-server` serves, using the compatibility package's TypeScript 6.

### TypeScript 6 beside TypeScript 7

TypeScript 7's server has no refactorings yet: no Extract, Inline, Move to file, or conversions. To get them in a TypeScript 7 project, install TypeScript 6 beside it the way Microsoft describes, with its `@typescript/typescript6` package, and `typescript-language-server`:

```sh
npm install -D @typescript/typescript6 typescript-language-server
```

OxIDE then runs TypeScript 6 beside 7, through `typescript-language-server`, for the same files. It isn't started with the project: it loads the whole project again, which on a large one takes gigabytes beside TypeScript 7's. It starts the first time you ask for actions ({{action:editor.showIntentionActions}} or Refactor This), with a notice saying so, and serves for the rest of the session. Once it's ready, {{action:editor.showIntentionActions}} lists both servers' actions, TypeScript 7's first, each title once: **Extract to constant**, **Extract to function**, **Move to a new file** and the rest come from TypeScript 6. Problems, completion and navigation still come from TypeScript 7 alone. Without both packages nothing changes and nothing is said.

TypeScript 6 uses no more memory than **Memory for the service** allows (3 GB unless you change it). A very large project needs more: VS Code's own source takes about 7.5 GB. If TypeScript 6 runs out, it stops, is started again, and after the third time OxIDE stops starting it and says which setting to raise.

Extract to constant (or function) then starts a rename of what it made, in place: type its name and press Enter, or Escape to keep TypeScript's. A refactoring like that has no preview: TypeScript makes the change only when it runs, and the preview says so.

If no server can be found, editing still works (highlighting, structure and folding), just without code insight. To get it, add TypeScript to your project's dependencies, or install TypeScript 7 globally, which needs nothing else. `typescript-language-server` is only needed for projects on TypeScript 6 or earlier. After installing, use {{action:ide.restartLanguageServers}}.

Yarn Plug'n'Play projects (with no `node_modules`) aren't supported: OxIDE finds TypeScript through `node_modules`.

### The language service's settings

**Settings ▸ Languages & Frameworks ▸ TypeScript**:

- **TypeScript package**: a TypeScript package folder to use for every project instead of the automatic choice (`…/node_modules/typescript`, or TypeScript 7's `@typescript/native-preview`).
- **Messages' language**: the language TypeScript's errors are written in.
- **Memory for the service (MB)**: the most TypeScript 6 and earlier may use before it restarts (TypeScript 7 manages its own). A service that stops is started again by itself (see [Language servers](doc:languages-and-profiles)).
- **Files outside a project** (no tsconfig.json or jsconfig.json covers them): **Check JavaScript files**, **Strict null checks** and the **Target** JavaScript version.

### Compiling and project-wide errors

In a project with a `tsconfig.json`, **Build ▸ Build Project** ({{action:build.buildProject}}) and **Compile TypeScript** ({{action:ide.findAction}}) run the project's `tsc` (or TypeScript 7's `tsgo`) on it, and the Build window lists its errors by file. With **Recompile on changes** on (Settings ▸ Languages & Frameworks ▸ TypeScript ▸ Compiler), it compiles each time you save a TypeScript file.

The language server reports errors in the files you have open. The Problems window's **TypeScript** tab checks the whole project (`tsc --noEmit`) and lists every file's errors; it runs when the tab is shown and again after you save. New ▸ **tsconfig.json** in the Project view makes a starting one.

### Implementation markers

JavaScript, JSX, TypeScript and TSX files get the gutter's [implementation markers](doc:navigation#implementation-markers-in-the-gutter):

- **Interfaces** and their methods and properties: a down arrow once something implements them.
- **Classes:** a down arrow once something extends or implements them. Abstract methods get a down arrow when implemented; other methods get one when overridden.
- **Methods that implement or override** another get an up arrow:
  - straight away with `override`;
  - otherwise once OxIDE finds the method they override, by following the class's `extends` and `implements` to their definitions (up to three levels).
  - Private (`#name`) methods, constructors and fields aren't marked.

Clicking a down arrow lists what the TypeScript language server finds as implementations; clicking an up arrow goes to the method above. A class that extends a call (a mixin, `extends Mixin(Base)`) isn't followed.

### Context actions

Besides the TypeScript language server's quick fixes (such as adding a missing import: `import` in an ES module, `const { … } = require(…)` in CommonJS), {{action:editor.showIntentionActions}} offers OxIDE's own rewrites for JavaScript and TypeScript:

- **Invert 'if' condition**, **Merge nested 'if's**, **Replace 'if else' with '?:'**;
- **Invert conditional expression**, **Replace '?:' with 'if else'**;
- **Flip** a comparison's operands, **Apply De Morgan's law**;
- **Convert to function declaration** (`const f = () => …`) and **Convert to arrow function**, when the function doesn't use `this` or `arguments`;
- **Replace with template string** (`"a" + x` becomes `` `a${x}` ``);
- **Split into separate declarations** (`let a = 1, b = 2;`).
- **Replace 'forEach' with 'for…of'** and back, when it means the same (no `return` in the callback; no `break`, `continue`, `return` or `await` in the loop).
- **Replace with 'for…of'** on an indexed `for` loop whose index only reads `xs[i]`;
- **Replace 'if' with 'switch'** (each condition compares one value with `===`, `||` for several cases) and **Replace 'switch' with 'if'** (when no case falls through);
- **Add braces to arrow function** and **Remove braces from arrow function** (`=> x` and `=> { return x; }`);
- **Add braces** and **Remove braces** on an `if`, `else`, `for`, `while` or `do` body;
- **Replace with string concatenation** (a template string, the reverse of the above);
- **Expand shorthand property** (`{ a }` to `{ a: a }`) and **Use shorthand property**, in objects and destructuring;
- **Convert to double quotes** and **Convert to single quotes**;
- **Convert 'var' to 'const'**, or to `let` when it's assigned again, where block scope can't change what it means (at a function's or the file's top level, not used before its declaration);
- **Split into declaration and assignment** and **Join declaration and assignment**;
- **Convert to optional chain expression** (`a && a.b && a.b.c` to `a?.b?.c`) and **Replace with '??'** (`a != null ? a : b`, or both `null` and `undefined` tested with `===`);
- **Introduce object destructuring** and **Introduce array destructuring** from neighboring declarations that read one object's properties (`const a = o.a; const b = o.b;`) or one array's first elements;
- **Convert require to import** for a top-level `require`;
- **Convert to async function** on a function's head, when it returns (or ends with) a promise chain: each `.then` becomes an `await`, a `.catch` and `.finally` a `try` around them. It isn't offered where the result could differ: a `.then` with two callbacks, a callback that returns early or uses `this`;
- in JSX, **Wrap attribute value in braces** and **Remove braces from attribute value**, and **Wrap in fragment** on an element's opening tag.

The TypeScript 7 server offers no refactorings of its own yet; see [TypeScript 6 beside TypeScript 7](doc:profile-typescript#typescript-6-beside-typescript-7) for how to get them.

OxIDE's own refactorings for JavaScript and TypeScript work with any server:

- **Change Signature** ({{action:refactoring.changeSignature}}) on a function declaration, a method, or an arrow or function expression given to a `const`: its name, its visibility (a TypeScript method's), its return type, `async`, and its parameters renamed, reordered, added (with what calls pass) or removed. Every call the server finds is rewritten; parameters' default values stay, and a renamed parameter is renamed in the body. A call that spreads its arguments (`f(...args)`), or a use that only passes the function along, is listed as a problem first.
- **Introduce Parameter** ({{action:refactoring.introduceParameter}}) on a selected expression: it becomes the function's last parameter, typed when it's a literal, and calls pass the expression.
- With {{action:editor.showIntentionActions}}:
  - **Introduce field** on an expression selected in a method: a field declared at the class's top, set to the expression before the statement, which then uses `this.<field>`;
  - **Extract interface** on a TypeScript class's name: an interface of its public fields with types and its public methods (those whose return type is written, or that return nothing), declared before the class, which then implements it;
  - **Extract superclass** on a class's name: an empty base class before it, which it extends (taking over its `extends`), ready for members to be pulled up;
  - **Pull '…' up to '…'** on a method or field of a class whose superclass is in the same file: the member moved into the superclass.
- **Rename** on a class in a file of the same name (`Cart` in `Cart.ts`) renames the file too, and the server updates the imports of it.

### JSDoc comments

Type `/**` on the line above a function, a method or an arrow function given to a `const`, and press Enter: the comment is written with a `@param` for each parameter and `@returns` when the function returns something, the caret on its first line. On a doc comment whose `@param`s no longer match the function's parameters, {{action:editor.showIntentionActions}} offers **Fix doc comment**: it writes the `@param` lines again in the parameters' order, keeping what each one said for names still there and dropping those for parameters that are gone, and adds `@returns` when the function returns something.

### Installing packages

When a package's dependencies aren't installed (its `package.json` lists some and `node_modules` is missing or out of date), a notice over `package.json` offers to run the project's package manager's install (`npm install`, `pnpm install`, `yarn install` or `bun install`: the one [chosen for the project](doc:profile-typescript#choosing-the-package-manager)). **Install Dependencies** in {{action:ide.findAction}} runs it too. It runs in the Build window, and the notices are checked again when it ends.

A TypeScript file that imports a package that has no type declarations of its own gets a notice offering **Install @types/…** (for `lodash`, `@types/lodash`; for `@scope/pkg`, `@types/scope__pkg`), added as a dev dependency.

{{action:editor.surroundWith}} offers if, if/else, while, do/while, for, try/catch, try/finally and a block; {{action:editor.unwrap}} removes an if, else, loop or try around the caret.

### Inlay hints

The server's hints show in the code: by default, parameter names before literal arguments (`area(width: 3, height: 4)`) and the values of enum members that don't write them (`Red = 0`). **Settings ▸ Editor ▸ Inlay Hints ▸ JavaScript and TypeScript** chooses them:

- **Parameter names:** none, for literal arguments, or for all arguments; and whether to show one when the argument already has the parameter's name.
- **Variable types**, **callback parameter types**, **function return types** and **property types**, where the code doesn't write them (off by default).
- **Enum member values** (on by default).

**Settings ▸ Editor ▸ Inlay Hints ▸ Show inlay hints** turns them all off, as it does for every language.

## Imports added for you

JavaScript and TypeScript files get the editor's [imports added for you](doc:completion#imports-added-for-you): a name the language server can't find ("Cannot find name") is imported when there's one place it can come from, as you type and when you paste. **Settings ▸ Editor ▸ General ▸ Auto Import ▸ TypeScript/JavaScript** sets how imports are written, whether added this way, from completion or by a quick fix:

- **Paths in imports**: the shortest, relative (`./util`), non-relative (through the tsconfig's `paths` and `baseUrl`), or relative within a project.
- **File endings in imports**: as the project already does, none, none and no `/index`, or `.js` (as Node's ES modules need).
- **Use 'import type' for types**: an import of something used only as a type is `import type { … }`.
- **Quotes**: as the file does, single or double.

Whether an import is `import` or `require(…)` follows the file: TypeScript writes the kind the file already uses.

## JavaScript libraries

The Project view's [External Libraries](doc:project-view#external-libraries) lists what the project's code can use: **Node.js Core** (Node's own modules, from the project's `@types/node`), and each package named in `package.json`'s dependencies, dev dependencies and peer dependencies that's installed in `node_modules`, with its version (`express@5.1.0`). **Settings ▸ Languages & Frameworks ▸ JavaScript ▸ Libraries** adds folders of your own (a library kept outside the project, one per line) and hides any listed library by name.

![Postfix templates after a dot in TypeScript: .if, .not, .return, .log, .const and the rest, with what each one turns the expression into](screenshot:typescript-completion)

## Postfix templates

After an expression and a dot (see [Postfix completion](doc:completion#postfix-completion)): `.if`, `.else` (`if (!expr)`), `.not`, `.null`, `.notnull`, `.undefined`, `.return`, `.log`, `.throw`, `.const`, `.let`, `.var`, `.for` and `.forof` (`for (const item of expr)`), `.forin`, `.fori` (`for (let i = 0; i < expr; i++)`), `.while`, `.await`, `.par`, `.arg`, `.typeof`, `.instanceof`, `.spread`, and in TypeScript `.as` and `.cast`.

## External Documentation

{{action:editor.externalDocumentation}} opens the web page about the name at the caret, found from where it's declared: MDN's page for JavaScript's built-ins (`Array.prototype.map`) and the browser's APIs (`Element.addEventListener`), and for a name from a package, the package's homepage (from its `package.json`), else its page on npm (`@types/` packages lead to the package they describe).

## Linters and formatters: ESLint, oxlint, Biome, oxfmt, Prettier

Where your project uses them, OxIDE runs them beside the TypeScript server, through their own language servers. Nothing is installed for you: each is your project's own copy, from `node_modules`.

| Tool | When it runs | What it does |
|---|---|---|
| ESLint | `eslint` installed and configured (`eslint.config.*`, `.eslintrc*` or `eslintConfig` in package.json) | Problems as you type, its quick fixes ({{action:editor.showIntentionActions}}), **Fix ESLint Problems** |
| oxlint | `oxlint` installed (1.29 or later) | Problems as you type, its quick fixes, **Fix oxlint Problems** |
| Biome | `@biomejs/biome` installed | Problems, quick fixes, **Fix Biome Problems**, and it formats |
| oxfmt | `oxfmt` installed | It formats |
| Prettier | `prettier` installed and configured (`.prettierrc*`, `prettier.config.*`, or `prettier` in package.json) | It formats JavaScript and TypeScript, and the project's CSS, SCSS, Less, JSON, Markdown, YAML, HTML, Vue and GraphQL files |

ESLint's server is VS Code's, fetched with `npx` the first time (as the JSON and HTML servers are); it runs your project's ESLint, with its configuration. The Fix … Problems commands are in the editor's context menu and in {{action:ide.findAction}}.

**Formatting:** where Biome, oxfmt or Prettier runs, {{action:editor.reformatCode}} and formatting on save use it instead of the language's own server; where more than one does, Biome, then oxfmt, then Prettier. Prettier runs as your project's `prettier --stdin-filepath`, so it reads your configuration and `.prettierignore`; a file it can't parse is left as it is, and the status bar says why.

**On save:** **Settings ▸ Languages & Frameworks ▸ JavaScript ▸ Code Quality Tools** has, for each linter, a switch to apply its fixes when you save ({{action:file.saveAll}}), before formatting. The same page turns each tool off. Installing a tool while the project is open takes effect after **Restart Language Servers**.

## Run configuration types

The language adds three run configuration types. Create and edit them in {{action:run.editConfigurations}}; see [Run configurations](doc:run-configurations) for the dialog. Every type has a **Runtime** field (Project default, Automatic, Node, Bun or Deno) and a **Working directory** (the project root when empty).

### JavaScript File

Runs one script on the engine.

| Field | What it's for |
|---|---|
| **File** | The script to run, relative to the working directory, for example `src/main.ts` |
| **Arguments** | The script's own arguments |

| Engine | Command |
|---|---|
| Node | `node <file> <arguments>` |
| Bun | `bun run <file> <arguments>` |
| Deno | `deno run -A <file> <arguments>` |

TypeScript files run as they are on Bun and Deno, and on Node 23.6 or later.

### Package Script

Runs a script from `package.json` or a task from `deno.json`.

| Field | What it's for |
|---|---|
| **Script** | The script or task's name, for example `dev` |
| **Arguments** | Passed on to the script |

| Engine | Command |
|---|---|
| Node | `pnpm run <script>` if there's a `pnpm-lock.yaml`, `yarn run <script>` if there's a `yarn.lock`, otherwise `npm run <script> -- <arguments>` |
| Bun | `bun run <script>` |
| Deno | `deno task <script>` |

On Node the package manager comes from the lockfile, not from the Package manager setting.

### JavaScript Tests

Runs tests: a whole file or folder, a `describe` block, one test, or all of them.

| Field | What it's for |
|---|---|
| **Test runner** | Automatic, Jest, Vitest, node:test or bun:test |
| **Tests** | A test file or folder, for example `src/math.test.ts`; empty runs all of them |
| **Test** | One test or `describe` as `describe > test`, one per line; a `describe` alone runs all its tests. Empty runs every test in **Tests** |
| **Arguments** | Passed on to the test runner |
| **TypeScript loader** | How node:test on Node runs TypeScript: **Automatic** (Node's own type stripping for TypeScript tests, nothing for JavaScript), **None (JavaScript)**, **Node's type stripping** (`--experimental-strip-types`), or a loader installed in the project: **tsx** (`--import tsx`) or **ts-node** (`--import ts-node/register`) |

**Automatic** chooses the runner in this order:

1. **The test file's imports:** `bun:test`, `node:test`, `vitest` or `@jest/globals`.
2. **The package's dependencies:** Vitest if `package.json` lists `vitest` in `dependencies` or `devDependencies`, else Jest if it lists `jest`.
3. **The engine's own runner:** bun:test on Bun, node:test otherwise.

How each runner runs:

| Runner | How it runs |
|---|---|
| **Jest** | The project's Jest (`node_modules/jest`) on the chosen engine. If it isn't installed, the run stops and says so (`npm i -D jest`) |
| **Vitest** | `vitest run` from the project's `node_modules/vitest` on the chosen engine. If it isn't installed, the run says so (`npm i -D vitest`) |
| **node:test** | `node --test` on Node; `bun test` on Bun; `deno test -A` on Deno |
| **bun:test** | Always `bun test` |

Results appear in the test tree as each test starts and finishes with Jest, Vitest and node:test on Node. With Bun's and Deno's test commands, results arrive when the run ends. See [Tests](doc:tests) for the test tree and rerunning failed tests.

## Detected package scripts

In a JavaScript project, OxIDE offers each script in the project's `package.json` and each task in its `deno.json` or `deno.jsonc` as a ready-made Package Script configuration. They're named after the command they run on the project's engine, for example `npm run dev`, `pnpm run build`, `bun run test` or `deno task start`. They appear in the run configuration list: pick one with {{action:run.chooseRun}}. If you edit one in {{action:run.editConfigurations}}, your edited copy is kept as your own configuration.

## Running tests from the gutter

In a test file, a ▶ appears in the gutter beside each test and each group of tests. Click it to run that test or group from its menu, or put the caret inside one and use {{action:run.runContext}}. Afterwards the gutter shows each test's result.

A file counts as a test file when:

- its name contains `.test.` or `.spec.` (for example `math.test.ts`, `app.spec.jsx`), or
- it's inside a folder named `__tests__`, `test`, `tests` or `spec`, or
- it imports `bun:test`, `node:test`, `vitest` or `@jest/globals`.

Groups are calls to `describe`, `suite` or `context`, and tests are calls to `it`, `test` or `specify`, nested as they are in the file. Modifiers such as `.only`, `.skip`, `.todo`, `.concurrent`, `.each(…)` and `.skipIf(…)` are understood. A test needs a literal name (a string or template literal with no substitutions) to get a ▶. The same calls work for Jest, Vitest, node:test and bun:test; running one creates a JavaScript Tests configuration with the runner set to Automatic.

Deno's own `Deno.test` calls don't get a ▶, though a JavaScript Tests configuration on Deno runs them with the rest of the file.

## Coverage

**Run with Coverage** works on JavaScript Tests configurations and, with c8 in the project, on files and package scripts run with Node. The lines run, run in part and not run show in the editor's gutter and the Coverage tool window, as for any language (see [Coverage](doc:coverage)).

- **Jest** measures with its own coverage (`--coverage`), **node:test** with Node's (`--experimental-test-coverage`), **bun:test** with Bun's.
- **Vitest** needs its coverage package in the project: `npm i -D @vitest/coverage-v8`.
- **A file or a package script** is run under **c8** (`npm i -D c8`), which measures Node and the processes it starts.

## Debugging JavaScript and TypeScript

Every JavaScript and TypeScript run configuration on Node can be debugged: a file, a package script, or tests (Jest, Vitest or `node:test`). Press {{action:debug.debugContext}} with the caret on a ▶'s line, or choose Debug for a configuration. The debugger stops at breakpoints in JavaScript and TypeScript files (Node runs TypeScript by stripping its types, so lines match), steps, and shows the call stack and variables, with values inline in the editor. View Breakpoints offers stopping on uncaught and on caught exceptions.

OxIDE debugs with js-debug, Microsoft's JavaScript debugger (the one VS Code uses). The first time you debug, OxIDE asks to download it (about 1 MB) from GitHub, checks it, and keeps it in its own folder. It runs on Node.

js-debug follows every Node process the configuration starts: the script a package manager runs, or a test runner's workers. The Debug window shows the newest one.

**Settings ▸ Build, Execution, Deployment ▸ Debugger ▸ JavaScript** sets how stepping goes:

- **Do not step into Node.js internals** (on by default): Step Into steps over Node's own code, which is also left out of the stack.
- **Do not step into these files:** globs separated by semicolons (`**/node_modules/**; **/vendor/*.js`), treated the same way.
- **Use source maps** (on by default): breakpoints and stepping follow the source maps a build writes, so TypeScript and bundled code are debugged as you wrote them.
- **Smart step into** (on by default): code that source maps don't cover, such as a compiler's helpers, is stepped through without stopping.

Bun and Deno can't be debugged yet: js-debug doesn't support them.

### Debugging in a browser

A **JavaScript Debug** configuration (Run ▸ Edit Configurations ▸ +) debugs a page in Chrome, Chrome Canary or Edge: give its **URL** (your development server's, `http://localhost:3000`). Debug opens the browser on it, with a profile of its own, and breakpoints in the project's scripts stop there, as in Node; workers and frames the page starts are followed. **Remote URL mappings** say which project folder serves which URL, one a line (`http://localhost:3000/ = public`); left empty, URLs are looked for from the project's folder, and source maps are followed. Run, rather than Debug, opens the page in your default browser.

## Running JavaScript in a browser

In a JavaScript file, **Open Page in Browser** ({{action:javascript.openInBrowser}}, also in {{action:ide.findAction}}) finds the HTML page in the project that loads the script with a `<script src>` (relative to the page, or to the project's folder for `/js/app.js`), the nearest page first, and opens it in your browser through OxIDE's built-in web server, as [Open in Browser](doc:lang-html) does for an HTML file. If no page loads the script, it says so. See [Debugger](doc:debugger) for the other languages.

## New JavaScript and TypeScript projects

{{action:ide.newProject}} offers these templates:

| Template | What it creates |
|---|---|
| **TypeScript ▸ Application** | `package.json` (an ES module with `start`, `build` and `test` scripts, and TypeScript and `@types/node` as dev dependencies), a `tsconfig.json`, `src/index.ts` and a `.gitignore`. Node 23.6 or later runs `src/index.ts` as it is |
| **JavaScript ▸ Application** | `package.json` (an ES module with `start` and `test` scripts), `src/index.js` and a `.gitignore` |
| **TypeScript ▸ Express Server** | An Express 5 server in `src/server.ts` that answers on port 3000 (`npm start`, or `npm run dev` to restart on changes), with Express's and Node's types |
| **TypeScript ▸ React App (Vite)** | React 19 on Vite: `index.html`, `src/main.tsx`, `src/App.tsx`, a `vite.config.ts`; `npm run dev` serves it, `npm run build` builds it |
| **TypeScript ▸ Vue App (Vite)** | Vue 3 on Vite with a single-file component, `src/App.vue` |
| **TypeScript ▸ Svelte App (Vite)** | Svelte 5 on Vite, `src/App.svelte` |
| **TypeScript ▸ Next.js App** | Next.js 15 with the App Router: `app/layout.tsx`, `app/page.tsx`, a `next.config.ts` |
| **TypeScript ▸ Angular App** | Angular 20: an `angular.json`, `src/main.ts` and a standalone component in `src/app/app.ts`; `npm start` serves it |
| **TypeScript ▸ Library** | An npm package that `tsc` builds into `dist/` with its type declarations, its `exports` set, and a `node:test` test |
| **JavaScript ▸ Static Web Page** | `index.html`, `style.css` and `script.js`, with no build |

The package name comes from the folder's name. The templates only write files: nothing is installed, so run your package manager's install to fetch the dependencies.

## Not supported yet

- Debugging on Bun or Deno (see above).
- Watch mode for tests, and Deno's tests with coverage.
- Yarn Plug'n'Play projects.
- A tool window for `package.json` scripts: use the detected Package Script configurations instead.
