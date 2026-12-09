---
id: lang-json
title: JSON and JSON Schema
group: Languages
order: 40
summary: JSON, JSON with comments and JSON5: highlighting, folding and structure, formatting, and checking, completion and documentation from JSON Schema (a file's $schema, your project's mappings and SchemaStore's catalog), with the status bar's schema widget.
---
OxIDE edits JSON (`.json`), JSON with comments (`.jsonc`) and JSON5 (`.json5`: comments, trailing commas, unquoted keys and single-quoted strings). Its language server is VS Code's JSON server, started with `npx` (from the `vscode-langservers-extracted` package) when it isn't installed; installing that package yourself makes it start faster.

## Files it knows

Besides `.json`, `.jsonc` and `.json5`, these open as JSON without the extension saying so:

- **JSON:** `.babelrc`, `.eslintrc`, `.prettierrc`, `.stylelintrc`, `.jshintrc`, `.swcrc`, `.watchmanconfig`, and lock files (`Package.resolved`, `composer.lock`, `Pipfile.lock`, `flake.lock`, `deno.lock`).
- **JSON5:** Bun's lockfile, `bun.lock` (JSON with trailing commas, which plain JSON would flag).
- **JSON with comments** (comments aren't errors in these): `tsconfig.json` and its variants (`tsconfig.base.json`, `tsconfig.app.json`, `tsconfig.node.json`, `tsconfig.lib.json`, `tsconfig.spec.json`, `tsconfig.build.json`), `jsconfig.json`, `devcontainer.json` and `.devcontainer.json`, `deno.json` and `biome.json`.

Jupyter notebooks (`.ipynb`) open as their JSON.

## Editing

- **Highlighting:** keys apart from string values, and numbers, `true`, `false`, `null` and comments.
- **Folding and sticky lines:** each object and array folds, and the key whose value the top of the editor is inside stays pinned above the text as you scroll.
- **Structure and breadcrumbs:** keys are listed, nested as the file nests them, in the Structure tool window and **File Structure** ({{action:ide.fileStructure}}); the breadcrumbs show the path of keys to the caret (`scripts › build`). See [Navigating code](doc:navigation).
- **Comments:** in JSON with comments and JSON5, {{action:editor.commentWithLineComment}} comments a line with `//`. Plain JSON has no comments.
- **Quotes and brackets** close as you type them.
- **New files:** the Project view's **New ▸ JSON File**.

### Formatting

**Code ▸ Reformat Code** ({{action:editor.reformatCode}}) lays the file out with the server's formatter: a key a line, indented by the file's indent. To reformat on save, turn on **Reformat code** in **Settings ▸ Tools ▸ Actions on Save**.

## Checks

The server marks syntax errors as you type (a missing comma or quote, a trailing comma in plain JSON, a comment in plain JSON) in the editor, the scroll bar and the [Problems tool window](doc:problems). With a schema it also checks what the file contains: keys the schema doesn't allow, required keys that are missing, values of the wrong type, numbers out of range, strings that don't match the schema's pattern, and values not among the ones it lists.

## JSON Schema

A schema says what a JSON file may contain. With one, keys and values are checked as you type, completed from the schema, and described when you hover over them. A file gets its schema, in this order:

1. **Its own `$schema`:** `"$schema": "https://…"` at the top of the file.
2. **Your project's mappings** (below).
3. **SchemaStore's catalog:** the schemas of some 700 kinds of JSON file, by name: `package.json`, `tsconfig.json`, GitHub's workflows' JSON files, and many tools' configuration files. A copy comes with OxIDE and is refreshed from schemastore.org once a week.

Schemas are downloaded when a file needs them, through OxIDE's own connection (its proxy settings apply). Descriptions a schema writes in HTML for IntelliJ (`x-intellij-html-description`) are shown in hovers and completion with their formatting, links and lists, in place of the plain description. All of it can be turned off in **Settings ▸ Languages & Frameworks ▸ JSON**: **Validate against JSON schemas**, and **Use SchemaStore's catalog** for the catalog alone.

### Completion and documentation

With a schema, completion ({{action:editor.completeCode}}, or as you type in a key or value) offers the keys the object may still have, each with its description, and for a value the ones the schema lists (an enum, `true` and `false`) or its default. Choosing a key adds its quotes, the colon and an empty value of the right kind (`""`, `{}` or `[]`) with the caret inside.

![Completion in package.json from its schema: the keys an npm package may have, with each one's description](screenshot:json-completion)

Hovering over a key, or {{action:editor.quickDocumentation}} at the caret, shows the schema's description of it, its type and its allowed values.

### The status bar's schema

In a JSON file, the status bar's right end says which schema it has: "JSON: package.json", for example, or "No JSON schema". Click it to choose another: type to search the catalog's schemas, or choose **No JSON schema** to turn checking off for the file. Your choice is saved as a mapping for that file.

![The status bar's schema widget opened in package.json: a search field over the catalog's schemas, with the file's own, package.json, selected](screenshot:json-schema-widget)

### Schema mappings

**Settings ▸ Languages & Frameworks ▸ JSON ▸ JSON schema mappings** lists your project's own, a line each:

```text
config/app.json -> schemas/app.schema.json
deploy/*.json -> https://example.com/deploy.schema.json
package.json -> none
```

The left side is a file's path from the project's folder, or a pattern (`*` for any name, `**` for any folders). The right side is a schema's address, a path from the project's folder, or `none` for no schema. A mapping comes before SchemaStore's catalog: a file it maps isn't given the catalog's schema too. Mappings belong to the project.

When more than one of your mappings matches a file and they name different schemas, the first one wins, and the status bar's schema says so with **⚠ N mappings**. Remove or narrow the others to settle it.

## JSON5

JSON5 files are highlighted, folded and formatted as JSON is, and comment with `//`, but the JSON server doesn't check them or complete them against a schema, since JSON5 isn't JSON.

## Settings

**Settings ▸ Languages & Frameworks ▸ JSON**:

| Setting | What it does |
|---|---|
| **Validate against JSON schemas** | Checking, completion and documentation from schemas. On by default. |
| **Use SchemaStore's catalog** | Schemas by file name from SchemaStore's catalog. On by default; off, only a file's `$schema` and your mappings give it one. |
| **JSON schema mappings** | Your project's mappings from files to schemas (above). |
