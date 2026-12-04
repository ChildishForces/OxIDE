---
id: lang-json
title: JSON and JSON Schema
group: Languages
order: 40
summary: JSON and JSON with comments, checked and completed against JSON Schema: a file's $schema, your project's mappings and SchemaStore's catalog, and the status bar's schema widget.
---
OxIDE edits JSON (`.json`), JSON with comments (`.jsonc`, `tsconfig.json` and the like) and JSON5 (`.json5`: comments, trailing commas, unquoted keys and single-quoted strings) with highlighting, folding, sticky headers, keys in the Structure window and the breadcrumbs, and formatting with {{action:editor.reformatCode}}. Its language server is VS Code's JSON server, started with `npx` when it isn't installed.

## JSON Schema

A schema says what a JSON file may contain. With one, keys and values are checked as you type, completed from the schema, and described when you hover over them. A file gets its schema, in this order:

1. **Its own `$schema`:** `"$schema": "https://…"` at the top of the file.
2. **Your project's mappings** (below).
3. **SchemaStore's catalog:** the schemas of some 700 kinds of JSON file, by name: `package.json`, `tsconfig.json`, GitHub's workflows' JSON files, and many tools' configuration files. A copy comes with OxIDE and is refreshed from schemastore.org once a week.

Schemas are downloaded when a file needs them, through OxIDE's own connection (its proxy settings apply). Descriptions a schema writes in HTML for IntelliJ (`x-intellij-html-description`) are shown in hovers and completion with their formatting, links and lists, in place of the plain description. All of it can be turned off in **Settings ▸ Languages & Frameworks ▸ JSON**: **Validate against JSON schemas**, and **Use SchemaStore's catalog** for the catalog alone.

## The status bar's schema

In a JSON file, the status bar's right end says which schema it has: "JSON: package.json", for example, or "No JSON schema". Click it to choose another: type to search the catalog's schemas, or choose **No JSON schema** to turn checking off for the file. Your choice is saved as a mapping for that file.

## Schema mappings

**Settings ▸ Languages & Frameworks ▸ JSON ▸ JSON schema mappings** lists your project's own, a line each:

```text
config/app.json -> schemas/app.schema.json
deploy/*.json -> https://example.com/deploy.schema.json
package.json -> none
```

The left side is a file's path from the project's folder, or a pattern (`*` for any name, `**` for any folders). The right side is a schema's address, a path from the project's folder, or `none` for no schema. A mapping comes before SchemaStore's catalog: a file it maps isn't given the catalog's schema too. Mappings belong to the project.

When more than one of your mappings matches a file and they name different schemas, the first one wins, and the status bar's schema says so with **⚠ N mappings**. Remove or narrow the others to settle it.

JSON5 files are highlighted, folded and formatted as JSON is, but the JSON server doesn't check them against a schema, since JSON5 isn't JSON.
