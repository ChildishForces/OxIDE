# JavaScript and TypeScript

`oxide-lang-typescript` serves JavaScript, JSX, TypeScript and TSX, and its tooling (`src/tooling/typescript/`) is the JavaScript profile: the engine (Node, Bun or Deno), package scripts, linters and formatters, and TypeScript's compiler. The language model is in [languages.md](languages.md) and [ADR 0021](../adr/0021-languages-own-their-tooling.md); language servers in general are in [`../core.md`](../core.md); JavaScript run configurations, tests and the debugger are in the run-debug-test guide. TypeScript is OxIDE's second language after Rust.

## The grammars and highlighting

- One crate for all four: tree-sitter-javascript 0.25 and tree-sitter-typescript 0.23.2, with queries curated into `javascript.scm`, `jsx.scm`, `typescript.scm` and `javascript-params.scm` (JavaScript only; its parameter pattern can't compile against TypeScript, where parameters are wrapped in `required_parameter`), each grammar getting them in first-match order. Declarations, signatures, fields and top-level variables are symbols; a function body's variables are locals (D-370, maintainer).
- Regular expression literals are injected as `regex` (`injections-javascript.scm`) (D-531).
- File icons are the language's own (TS: TypeScript blue with "TS"; JSX: a three-orbit atom on JavaScript yellow; TSX: the atom on TypeScript blue; shaped like IntelliJ's `javaScript.svg`), for `.ts`/`.mts`/`.cts`, `.tsx` and `.jsx`, since IntelliJ Community has none. Plain JavaScript keeps the platform's icon, and the platform's mapping stays the fallback. New ▸ JSX File and TSX File follow JavaScript and TypeScript File (D-460, maintainer).
- The crate declares serde_json's `preserve_order` itself: its package scripts' order test relied on another crate enabling it (D-515).

## Which TypeScript serves

Supporting TypeScript 7 and earlier is essential (the maintainer: "of paramount importance"). The rule throughout: the project's own TypeScript decides; OxIDE never installs or substitutes one (D-370, D-371, maintainer).

- **TypeScript 7+ serves itself** (`tsc --lsp --stdio`), run from its per-platform native binary (`@typescript/typescript-<os>-<arch>/lib/tsc`, hoisted or nested), so it works without `node` on `PATH`; `bin/tsc` only if that's missing; `@typescript/native-preview` (`tsgo`) counts too. The native binary is looked for beside the package folder, then beside where its link leads (D-371, D-1069).
- **TypeScript 6 and earlier go through `typescript-language-server`** (the project's `node_modules/.bin`, else installed; never installed by OxIDE, `npx_package = None`) (D-370).
- The project's TypeScript decides (the nearest `node_modules` at or above the root), so a project pinned to 5 gets the older server even with a global 7; otherwise a global install decides, followed through links to its package (npm/nvm `lib/node_modules`, Homebrew, Volta). Yarn PnP isn't covered (D-371). This file-based lookup replaces D-370's first version, which asked `node` for the version of `node_modules/typescript`.
- A TypeScript package is known by the `name` in its `package.json` (`Install::name`), not its folder, and its binary from that name, so aliased installs work (VS Code's pnpm `"typescript": "npm:@typescript/typescript6@…"` and `"@typescript/native": "npm:typescript@7…"`), as does Settings' TypeScript package for an aliased folder (D-1069, maintainer).
- Where `node_modules/typescript` is TypeScript 6's compatibility package (`@typescript/typescript6`), the highest 7 anywhere under `node_modules/@typescript` serves (`aliased_native`), with 6 beside it; the compatibility package's `@typescript/old` is found beside it (pnpm's store, through the link) or inside it (npm, unhoisted). With no 7, the main `typescript-language-server` is given that `tsserver` (`primary_init`, `init_for`) (D-1069).
- On purpose, a project whose `typescript` is a real 5 or 6 keeps `typescript-language-server` even with the 7 preview installed beside it: only the compatibility package says the project is on 7. Revisit when TypeScript 7 ships as `typescript` and the compatibility package goes. Measured on VS Code's `main`: TypeScript 7.1's `tsc --lsp --stdio` is about 5 GB resident (D-1069).

### TypeScript 6 beside 7

- TypeScript 6 runs as a companion beside TypeScript 7 for its refactorings (the maintainer chose both at once over a switch): a second `typescript-language-server` spec without problems, only at a root where TypeScript 7 serves the project and TypeScript 6's `tsserver.js` is at or above it (`tsserver6_in`: hoisted to `node_modules/@typescript/old/lib/tsserver.js`, or the compatibility package's `@typescript/old` beside it or inside it, D-1069), pointing `tsserver.path` there through `initializationOptions`; never installed by OxIDE. Why: TypeScript 7.1's plan lists no refactorings and the 7.0.2 server answers no `refactor` actions (D-519, maintainer).
- It's an on-demand companion: it starts only when the user first asks for actions. Its keep-stopping advice names the service's Memory setting; on VS Code's `main` it needs about 7.4 GB (the default 3 GB isn't enough). Revisit when TypeScript 7's server gains refactorings, so 6 beside it can go (D-1070, maintainer).
- Under TypeScript 7 alone, Introduce Variable, Extract Function and Inline still need the TypeScript 6 server beside it (D-912).

### TypeScript-based servers

- Servers built on TypeScript (Vue's, Astro's) take only the project's own TypeScript as `tsdk` (the nearest `node_modules/typescript` above the nearest `package.json`). If it's missing they say "needs the project's own TypeScript"; if there's only TypeScript 7 (no `lib/typescript.js`), "can't load yet". Nothing else is substituted (D-408, maintainer).

### TypeScript's service settings

- `tooling/typescript/service.rs`: the TypeScript package (7 serves from it; 6 and earlier through `tsserver.path`), the messages' locale, `maxTsServerMemory`, implicit project options (check JS, strict null checks, target) (D-1024).
- `compile.rs`: Build Project and Compile TypeScript run the project's `tsc`/`tsgo` as `-p . --pretty false` into the Build window; Recompile on changes after saving a project TypeScript file; a Problems tab for TypeScript (`--noEmit`); New ▸ tsconfig.json. There's no switch to hide suggestion diagnostics: there's no server option and no per-server severity filter (D-1024).

## Engines and package managers

### The engine

- The JavaScript profile owns the project-level engine: Automatic (Deno by `deno.json`/`deno.lock`, Bun by `bun.lock`/`bunfig.toml`, else Node), Node, Bun or Deno. Programs come from `node_modules/.bin` first, then the usual folders, `~/.bun/bin`, `~/.deno/bin`, Volta. The choice reaches run configurations through the server configuration hook (`tool_for`) (D-372).

### Fetching servers and agents

- `agents::installed_or_fetched` (replacing `installed_or_npx`) fetches a missing program through a language-contributed `Fetcher` (`LanguageContributions::fetcher`), shared by agents and servers, npx by default. Setting: JavaScript Runtime ▸ Package manager (Automatic by lockfile, else npm; npm, pnpm, Yarn, Bun; per project); a manager that isn't installed gives way to one that is. Commands: `npx -y --package=`, `pnpm --package= dlx`, `yarn dlx -p` (Yarn 2+; Yarn 1 has no `dlx`), `bunx --package`. It lives in the always-active TypeScript language (`packages.rs`), not the JavaScript profile, so a Python project's pyright is fetched the same way (D-408, maintainer).
- An Install Dependencies notice over `package.json` uses the chosen package manager (in the Build window), and an Install `@types/…` notice offers missing types (D-929).

## Linters and formatters

- Linters and formatters run as companion servers of TypeScript's, started wherever the project uses them; the tools themselves are never installed by OxIDE (D-370): ESLint (VS Code's server, fetched via npx `vscode-langservers-extracted` when it isn't installed, running the project's own `eslint`; it starts where `eslint` is installed and configured; `useFlatConfig` for flat configs), oxlint (`oxlint --lsp`, 1.29+), Biome (`biome lsp-proxy`), oxfmt (`oxfmt --lsp`), the last three from `node_modules/.bin` in the folder or up to three above. Linters give problems, quick fixes and Fix … Problems (`source.fixAll.*`), with fix-on-save per tool (off). Formatters (Biome, then oxfmt, then Prettier) take Reformat Code and format on save over TypeScript's server. Code Quality Tools settings turn each off (D-910).
- Platform additions for this: `LanguageServer::wanted` (asked once per folder), `Companion::formats`, `Companion::fix_all` (`FixAll`), `Companion::plain`, `LspClient::code_actions_only`; format runs begin with Fix Alls (`RunStep::FixNext`, `Fix`; oxlint's arrive through `workspace/applyEdit`) (D-910).
- Prettier starts where installed and configured (`.prettierrc*`, `prettier.config.*`, `prettier` in `package.json`) and formats the JS family plus CSS/SCSS/Less, JSON, Markdown, YAML, HTML, Vue, GraphQL and Handlebars. It has no language server, so OxIDE runs its own in process (`tooling/typescript/prettier.rs`, `oxide-prettier`): full-sync documents; `textDocument/formatting` runs the project's `node_modules/.bin/prettier --stdin-filepath <file>`, so Prettier's config and ignore files apply; one whole-file edit or none; a failure returns Prettier's first error line. No range formatting. JavaScript code style options are whatever Prettier's, Biome's or oxfmt's config says (D-911).
- Icons: TypeScript's main server and TypeScript 6 beside it show `typeScript.svg`; oxlint and oxfmt show oxc's `oxcRound.svg` (from oxc's IntelliJ plugin, MIT, bundled as `oxide-lang-typescript/icons/oxc.svg` with `LICENSE-oxc.txt` beside it); ESLint and Biome keep JavaScript's icon (D-460, D-1125, maintainer).

## Editing

### Completion, imports and inlay hints

- `completion_detail.rs` reads the resolved hover line into the completion row: `(alias) function makeUser(id: number, name: string): User` becomes `(id: number, name: string)` and `User` with a function's icon; a class or interface is shown by its icon alone; long types are cut at 36 characters (D-1123).
- Auto-import: TypeScript opts into the platform's auto-import through `ImportsContribution::unresolved_codes` (2304, 2552, 2503, 2582, 2583, 2591), since it doesn't mark unresolved names as semantic tokens. Import style settings (paths, file endings, `import type`, quotes) go to typescript-language-server's preferences and to both servers' VS Code `typescript.preferences`/`javascript.preferences`. TypeScript 7's add-import fix already writes `require` or `import` correctly; forcing `require()` isn't offered (D-505, D-1025).
- Inlay hints: TypeScript sends hints only when asked, so Settings ▸ Editor ▸ Inlay Hints ▸ JavaScript and TypeScript (parameter names none/literals (default)/all, also-when-same-name off; variable, callback parameter, return and property types off; enum member values on) are sent both as `typescript-language-server`'s `includeInlay…` keys and as VS Code's keys (read by TypeScript 7's server), under `typescript.inlayHints` and `javascript.inlayHints`. The platform's Show inlay hints turns all of them off (D-909).
- External Documentation (⇧F1) follows `textDocument/definition`: TypeScript `lib.*.d.ts` declarations map to MDN pages, package declarations to the package's homepage, else its npm page (`@types/scope__x` → `@scope/x`) (D-1010).
- External Libraries: Node.js Core (`@types/node`), each installed dependency, dev and peer dependency as `name@version`, plus folders from Languages & Frameworks ▸ JavaScript ▸ Libraries (`javascript.libraries.folders`, `javascript.libraries.hidden`) (D-1028).
- Emmet works in JSX and TSX (`className`, `htmlFor`, `<br />`; a lone name expands only if it's an HTML element), with HTML's engine (D-990).
- JSDoc stubs on `/**` + Enter and Fix doc comment; Open Page in Browser for a script (the page whose `<script src>` names it); node:test's TypeScript loader field; the JavaScript debugger page (`skipFiles`, `sourceMaps`, `smartStep`) (D-929).
- Postfix templates are IntelliJ's JavaScript set: if, else, not, null, notnull, undefined, return, log, throw, const, let, var, for, forof, forin, fori, while, await, par, arg, typeof, instanceof, spread; `as` and `cast` in TypeScript (D-1022).

### Intentions

- `queries/intentions-typescript.scm` on the shared engine, with `src/intentions.rs` and `src/rewrites.rs` (syntax only, WebStorm's titles): Convert to function declaration / arrow function (not with a typed declarator, or `this`/`arguments` outside nested functions); Replace with template string (a `+` chain with a string among its first two operands) and back to concatenation; Split into separate declarations; Replace 'forEach' with 'for…of' (a one-parameter arrow without `return`) and back (no `await` loop, no `break`/`continue`/`return`/`await`/`yield` outside nested functions); Add/Remove braces from arrow function; Expand/Use shorthand property; Convert to double/single quotes (not in JSX attributes); Add/Remove braces on statements (not where a dangling `else` would rebind, around a declaration, or a multi-line statement); Convert 'var' to 'const'/'let' (only at function or file top level and when not used before or redeclared); Split/Join declaration and assignment; Replace with 'for…of' for an index loop used only to read `xs[i]`; Replace 'if' with 'switch' and back; Convert to optional chain; Replace with '??' (not for `!== null` alone); Introduce object/array destructuring; Convert require to import; JSX attribute braces; Wrap in fragment (`<>…</>`); Convert to async function (a `.then`/`.catch`/`.finally` chain with one callback of at most one parameter each, rewritten into `await` with `try` for catch/finally and `return await` inside `try`; refused wherever meaning could change) (D-505, D-507, D-509, D-516, D-518, D-533, D-534).
- Surround With: WebStorm's if, if/else, while, do/while, for, try/catch, try/finally, try/catch/finally, `{ }`; Unwrap: if, else, while, do, for, for…in/of, try (D-512).
- Not done: Extract/Inline under TypeScript 7 alone, intentions that need the type checker. In the tests, the helper's caret is the first `|` of an odd run (D-505).

### Refactorings

- `signature.rs` and `classes.rs`: Change Signature for function declarations, methods, and arrows or function expressions bound to a variable (it rewrites declarations and calls, renames parameters in the body including shorthand, drops trailing empty arguments and fills inner ones with `undefined`, keeps rest arguments; conflicts on non-call uses or spread calls; imports and exports skipped); Introduce Parameter (⌥⌘P); Introduce field, Extract interface (TypeScript; methods returning a value without a written type are left out, to avoid an implicit `any`), Extract superclass (`<Name>Base`), Pull up (same file). A rename of the symbol a file is named for renames the file (D-912).

### Hierarchy

- `hierarchy-typescript.scm` (TS and TSX) and `hierarchy-javascript.scm` (classes only): classes and abstract classes are `@type` with what they extend (`B`, `ns.B`; not mixin calls) and implement; interfaces `@interface`; `override` is certain, abstract members `@member.abstract`, others overridable and candidates when the class has supertypes; constructors, `#private` methods and fields are unmarked. Default strategies, since tsserver has no "go to base" (D-492, maintainer).

## New projects

- New Project templates (files only, nothing runs, D-376): Express Server, React (Vite), Vue (Vite), Svelte (Vite), Next.js, Angular, Library, and JavaScript Static Web Page (`templates_more.rs`) (D-1023).

## Superseded and historical decisions

- D-370 (part): the server was chosen by asking `node` for `node_modules/typescript`'s version; replaced by D-371's file-based lookup of TypeScript 7's native binary, then by D-1069's lookup by package name.
- D-372: the JavaScript profile began in the `oxide-profile-typescript` crate; it now lives in `src/tooling/typescript/` (D-564).
- D-408 (part): `installed_or_fetched` replaced `installed_or_npx`.
