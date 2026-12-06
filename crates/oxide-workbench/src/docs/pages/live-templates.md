---
id: live-templates
title: Live templates
group: Editing
order: 22
summary: Abbreviations that expand into code with Tab, Enter or Space, Insert Live Template, Surround With, template variables and their functions, and making, sharing and turning off templates in Settings.
---
A live template is a piece of code you insert by typing its abbreviation and pressing Tab. Its placeholders are then filled in one after another. Each language brings its own templates, and you can change them or add your own in **Settings ▸ Editor ▸ Live Templates**. A template only expands where it fits: a statement's template where a statement can go, an item's at the top level of a file, and none in comments or strings.

## Expanding a template

Type the abbreviation and press {{keys:editor.expandLiveTemplateByTab}}. If a template with that abbreviation applies at the caret, it replaces the abbreviation. Elsewhere, Tab indents as usual. If the completion list is open with its first suggestion chosen, Tab expands the template too.

![The Insert Live Template popup in a function, listing the templates that apply there with what each expands to](screenshot:insert-live-template)

Tab is the default key. **By default expand with**, under the list in **Settings ▸ Editor ▸ Live Templates**, makes it Enter or Space instead, and each template's **Expand with** option can choose its own key (or **None**: only from the list below). With Enter, a template expands only while the completion list is closed; with Space, a space after any other word is typed as usual. When two templates with the same abbreviation apply (in different groups), a list opens to choose one.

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
- **Choices:** a placeholder whose expression is `enum("a", "b", …)` lists its choices when you reach it, its current one selected. Choose one with the arrows and Enter, or type something else.
- **Reformatting:** a template with **Reformat according to style** is reformatted by its language's formatter as it goes in and again when you've filled it in, if the language's server can reformat part of a file. (Rust's can't with the stable toolchain, so Rust templates keep the layout they're written with, indented to fit.)
- **One undo step:** undo takes the whole template back to the abbreviation.

## Surround with Live Template

Select some code and press {{action:editor.surroundWithLiveTemplate}} (**Code** menu). It lists the templates containing `$SELECTION$`. The one you choose puts the selection where `$SELECTION$` is. A selection over several lines takes them whole, and keeps their indentation inside the template. Without a selection, it surrounds the caret's line.

**Surround With** ({{action:editor.surroundWith}}) lists the same templates after the language's own ways to surround code, each as "abbreviation. description", and then **Configure Live Templates…**, which opens this page in Settings.

## Making and changing templates

**Settings ▸ Editor ▸ Live Templates** lists every template by group, with a search above. Select one to change it:

- **Abbreviation**, **Description** and **Group:** what you type, what the lists say about it, and the group it's listed in.
- **Template text:** the code. `$NAME$` is a placeholder, `$END$` is where the caret ends, `$SELECTION$` is where the surrounded code goes, and `$$` is a `$`.
- **Edit Variables…:** a dialog with a row per placeholder in the text: its **Name**, **Expression** (where its value comes from), **Default value** (an expression too, used when the expression gives nothing, such as `"0"`) and **Skip if defined** (don't stop there when it has a value). Tab visits the placeholders in the dialog's order; ↑ and ↓ move a row. **OK** keeps the changes, **Cancel** drops them.
- **Options:** **Expand with** (the default key, or Space, Tab, Enter or None) and **Reformat according to style**.
- **Applicable in:** the kinds of place the template applies in, by language. Ticking a kind ticks the kinds under it; unticking one of those leaves the rest. **Everywhere** applies it in every file.

The checkbox beside a template turns it on or off; the one beside a group turns all its templates on, or off when they're all on. A template that's off never expands and isn't listed.

**Add** makes a new template in the selected template's group, **Duplicate** copies the selected one, and **Remove** (or Delete) deletes it. To share templates, select one (or a group) and press ⌘C: they're copied as IntelliJ's template XML. Select a group, or a template in it, and press ⌘V to add templates copied that way (from OxIDE or a JetBrains IDE); one whose abbreviation the group already has gets a `1` after it. A change to a built-in template replaces it with your version. **Restore Defaults** puts back the built-in templates as they ship, keeping your own. Changes take effect with **Apply** or **OK**, unless a group holds a template without an abbreviation or text, or two with the same abbreviation: then the window says which and stays open. Your templates and changes are kept in `settings.toml`, under `live_templates`.

**Export…** saves the selected templates (or the selected group's) as an IntelliJ template set (`.xml`), and **Import…** adds the templates in such a file (from OxIDE or a JetBrains IDE) to their groups, with a `1` added to an abbreviation the group already has.

To make a template from code you've written, select it and choose {{action:editor.saveAsLiveTemplate}} (**Tools** menu). The Settings window opens on this page with a new template holding the selection, applicable in the file's language.

## Expressions

An expression is a string in quotes (`"foo"`), another variable's name (`NAME`), or a function call, which may nest (`capitalize(NAME)`). These functions work in any language:

| Function | Gives |
|---|---|
| `camelCase(s)`, `snakeCase(s)`, `lowercaseAndDash(s)`, `spaceSeparated(s)`, `capitalizeAndUnderscore(s)`, `underscoresToCamelCase(s)`, `underscoresToSpaces(s)` | `s` in that case |
| `capitalize(s)`, `decapitalize(s)`, `firstWord(s)` | `s` with its first letter changed, or its first word |
| `concat(a, b, …)`, `substringBefore(s, sep)`, `regularExpression(s, pattern, replacement)` | strings joined, cut or replaced |
| `enum("a", "b", …)` | the first of the choices; the others are offered there |
| `complete()`, `completeSmart()` | nothing: the completion list opens there |
| `escapeString(s)`, `spacesToUnderscores(s)` | `s` with quotes, backslashes and line breaks escaped, or its spaces as `_` |
| `fileName()`, `fileNameWithoutExtension()`, `filePath()`, `fileRelativePath()`, `lineNumber()` | about the file (its path under the project) and the line |
| `lineCommentStart()`, `blockCommentStart()`, `blockCommentEnd()`, `commentStart()`, `commentEnd()` | the file's language's comment marks |
| `date()`, `time()`, `date("format")`, `time("format")` | today (`yyyy-MM-dd`) or the time (`HH:mm`), in UTC; a format uses Java's `SimpleDateFormat` letters (`yyyy`, `MM`, `MMM`, `dd`, `EEEE`, `HH`, `hh`, `mm`, `ss`, `a`, text in `'quotes'`) |
| `user()`, `clipboard()`, `selection()`, `showParameterInfo()` | your user name, the text on the clipboard, the selection, or nothing (parameter info opens there) |

Languages add their own functions; their pages list them.
