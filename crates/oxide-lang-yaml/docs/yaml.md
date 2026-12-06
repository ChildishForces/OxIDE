---
id: lang-yaml
title: YAML
group: Languages
order: 41
summary: YAML files: highlighting, folding and structure, and checking, completion, documentation and formatting from Red Hat's YAML server, with SchemaStore's schemas for well-known files.
---
OxIDE edits YAML (`.yaml`, `.yml`, and `.clang-format`, `.clang-tidy`, `_clang-format` and `.yamllint`, which are YAML without saying so). Its language server is Red Hat's YAML server, started with `npx` (from the `yaml-language-server` package) when it isn't installed; installing that package yourself makes it start faster.

CI files get more on top of this: see [GitHub Actions and GitLab CI/CD](doc:profile-ci). Docker Compose files are covered in [Docker](doc:profile-docker).

## Editing

- **Highlighting:** keys apart from values, and strings, numbers, booleans, `null`, anchors and aliases (`&base`, `*base`), tags, document markers (`---`) and comments.
- **Folding and sticky lines:** each mapping and list item with nested lines folds, and the key the top of the editor is inside stays pinned above the text as you scroll, so you can see where you are in a long file.
- **Structure and breadcrumbs:** keys are listed, nested as the file nests them, in the Structure tool window and **File Structure** ({{action:ide.fileStructure}}); the breadcrumbs show the path of keys to the caret (`jobs › test › steps`). See [Navigating code](doc:navigation).
- **Comments:** {{action:editor.commentWithLineComment}} comments a line with `#`.
- **New files:** the Project view's **New ▸ YAML File**.

## Schemas

A schema says what a YAML file may contain. The YAML server finds one for well-known files by their names and places, from SchemaStore's catalog: GitHub's workflows and actions, Docker Compose files, GitLab CI/CD, Kubernetes' and many tools' configuration files. The schemas are downloaded when a file needs them. A file can also name its own with a comment on its first line:

```yaml
# yaml-language-server: $schema=https://example.com/deploy.schema.json
```

With a schema:

- **Checks:** keys the schema doesn't allow, required keys that are missing, values of the wrong type, and values not among the ones it lists are marked in the editor, the scroll bar and the [Problems tool window](doc:problems), as syntax errors are without one (a bad indent, a duplicate key, a tab used for indenting).
- **Completion** ({{action:editor.completeCode}}, or as you type a key) offers the keys the mapping may still have, each with its description, and a value's choices.
- **Documentation:** hovering over a key, or {{action:editor.quickDocumentation}} at the caret, shows the schema's description of it.

![Completion in a Docker Compose file from its schema: the keys a service may have, with each one's description](screenshot:yaml-completion)

**Settings ▸ Languages & Frameworks ▸ YAML ▸ Use SchemaStore's schemas** turns SchemaStore's schemas off; a file's own `$schema` comment still applies.

## Formatting

**Code ▸ Reformat Code** ({{action:editor.reformatCode}}) lays the file out with the server's formatter, indenting by two spaces. To reformat on save, turn on **Reformat code** in **Settings ▸ Tools ▸ Actions on Save**.

## Settings

**Settings ▸ Languages & Frameworks ▸ YAML**:

| Setting | What it does |
|---|---|
| **Use SchemaStore's schemas** | Checks and completes well-known files with SchemaStore's schemas, downloaded when needed. On by default. |
