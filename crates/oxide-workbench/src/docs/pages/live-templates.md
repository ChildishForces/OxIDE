---
id: live-templates
title: Live templates
group: Editing
order: 22
summary: Abbreviations that expand into code with Tab, Insert Live Template, Surround with Live Template, template variables and their functions.
---
A live template is a piece of code you insert by typing its abbreviation and pressing Tab. Its placeholders are then filled in one after another. Each language brings its own templates. A template only expands where it fits: a statement's template where a statement can go, an item's at the top level of a file, and none in comments or strings.

## Expanding a template

Type the abbreviation and press {{keys:editor.expandLiveTemplateByTab}}. If a template with that abbreviation applies at the caret, it replaces the abbreviation. Elsewhere, Tab indents as usual. If the completion list is open with its first suggestion chosen, Tab expands the template too.

To see which templates apply, press {{action:editor.insertLiveTemplate}} (**Code** menu). The list shows each template's abbreviation, its description and its group. If you've typed the start of an abbreviation, only the templates starting with it are listed. Choose one with the arrows and press Enter.

## Filling in the placeholders

After a template goes in, its placeholders are outlined and the first one is selected:

| Key | What it does |
|---|---|
| Type | fill in the placeholder (replacing what's suggested) |
| Tab or Enter | go to the next placeholder; after the last, to where the template ends |
| ⇧Tab | go back to the previous placeholder |
| Escape | stop filling in, leaving the text as it is |

- **Linked placeholders:** when a placeholder appears more than once, what you type goes into every copy.
- **Placeholders that follow others:** a placeholder computed from another one, such as a debug print's label or a loop variable's name, changes as you type the one it follows. Once you type in it yourself, it keeps what you typed.
- **Completion:** a placeholder whose expression is `complete()` opens the completion list when you reach it.
- **One undo step:** undo takes the whole template back to the abbreviation.

## Surround with Live Template

Select some code and press {{action:editor.surroundWithLiveTemplate}} (**Code** menu). It lists the templates containing `$SELECTION$`. The one you choose puts the selection where `$SELECTION$` is. A selection over several lines takes them whole, and keeps their indentation inside the template. Without a selection, it surrounds the caret's line.

## Expressions

An expression is a string in quotes (`"foo"`), another variable's name (`NAME`), or a function call, which may nest (`capitalize(NAME)`). These functions work in any language:

| Function | Gives |
|---|---|
| `camelCase(s)`, `snakeCase(s)`, `lowercaseAndDash(s)`, `spaceSeparated(s)`, `capitalizeAndUnderscore(s)`, `underscoresToCamelCase(s)`, `underscoresToSpaces(s)` | `s` in that case |
| `capitalize(s)`, `decapitalize(s)`, `firstWord(s)` | `s` with its first letter changed, or its first word |
| `concat(a, b, …)`, `substringBefore(s, sep)`, `regularExpression(s, pattern, replacement)` | strings joined, cut or replaced |
| `enum("a", "b", …)` | the first of the choices |
| `complete()`, `completeSmart()` | nothing: the completion list opens there |
| `fileName()`, `fileNameWithoutExtension()`, `filePath()`, `lineNumber()` | about the file and the line |
| `date()`, `time()`, `user()`, `clipboard()`, `selection()` | today (`YYYY-MM-DD`, UTC), the time, your user name, the last text copied in OxIDE, the selection |

Languages add their own functions, such as Rust's `rustSuggestIndexName()`.
