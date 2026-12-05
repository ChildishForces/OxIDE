---
id: completion
title: Completion and documentation
group: Editing
order: 21
summary: Code completion, imports added for you, Parameter Info, hover, Quick Documentation and its tool window, Quick Definition and Type Info, doc comments rendered in place, and semantic highlighting.
---
OxIDE asks the file's language server for completions, signatures and documentation. These features work in any language whose server is running; the `{}` button in the status bar shows each server's state. While a server is still starting, they have nothing to show yet.

## Code completion

Completion suggests what you might type next: names in scope, members, keywords and snippets.

![The completion list under the caret: methods of the value before it, with their signatures](screenshot:completion)

- **As you type:** the list opens by itself when you type part of a name, or a `.` or `::` after one. To open it only on demand, turn off **Settings ▸ Editor ▸ Smart Keys ▸ Show suggestions as you type**; typing still narrows a list you've opened.
- **Case:** by default, the first letter you type must match a suggestion's case (`st` offers `str`, not `String`), as IntelliJ's. **Settings ▸ Editor ▸ General ▸ Code Completion ▸ Match case** makes it None (any case) or All letters.
- **On demand:** {{action:editor.completeCode}} (**Code** menu) opens it at the caret.

In the list:

| Key | What it does |
|---|---|
| ↑ / ↓ | move through the suggestions |
| Enter or Tab | insert the selected suggestion |
| Escape | close the list |

Keep typing to narrow the list. Matching is fuzzy and understands camel humps, so `wcap` finds `with_capacity` and `HM` finds `HashMap`. An exact match of what you typed comes first, then names that start with it, then the rest, each group in the server's order. An exact match is selected; otherwise the server's preferred suggestion is.

Each row shows a badge for its kind (function, field, type and so on), the name with the typed letters highlighted, extra detail in grey (such as the parameters, or the import it would add), and its type at the right.

## What completion inserts

- **The suggestion's text** replaces the word you were typing.
- **Snippets** insert text with placeholders, such as a function's arguments. Each placeholder is outlined: type to fill it in, then Tab moves to the next and ⇧Tab to the previous. Escape, or moving out of the placeholders, ends the snippet.
- **Live templates** are the IDE's own snippets, typed as an abbreviation and expanded with Tab: see [Live templates](doc:live-templates).
- **Imports:** if the suggestion needs an import, the server adds it after you accept, as long as you haven't changed the text since (or the import goes above where you're typing).
- **One undo step:** everything a suggestion changed undoes together.
- **Multiple carets:** with several carets, the suggestion goes in at every caret where you typed the same thing.

Items the language server marks as deprecated are shown muted and struck through in the list, as are deprecated names in the code.

## Postfix completion

In languages that have postfix templates, type an expression, a dot and a template's name, and completion offers code made around the expression: `items.for` becomes a loop over `items`, `ready.if` an `if` on `ready`, `value.log` a line that logs it. The expression can be a name, a chain of members, calls and indexes (`order.lines[0].total`), a string or a number. Choosing a template takes the expression away and writes the code in its place, indented as the line is, with the caret where you go on typing (and its other names to fill in first, with Tab between them). The templates are listed with the server's suggestions, after them. Turn postfix completion off in **Settings ▸ Editor ▸ General ▸ Postfix Completion**, or list templates you don't want there under **Templates turned off** (`log`, `var`). Each language's page lists its templates.

## Documentation beside the completion list

The selected suggestion's documentation shows beside the list: its type or signature, coloured as code, then its documentation. It follows the selection as you move through the list and never takes your keys. It sits to the right of the list, or to the left when there's no room, and never covers the line you're typing.

## Parameter Info

Parameter Info shows the signature of the call you're in, with the parameter the caret is on in bold and the rest faded.

![Parameter Info over a call, its current parameter in bold](screenshot:parameter-info)

- **It opens** when you type `(` or `,` in a call, when you accept a completion that inserts a call, or when you press {{action:editor.parameterInfo}} (**View** menu).
- **It follows the caret:** as you type each argument, the bold moves to the next parameter. The popup stays where it opened.
- **It closes** when the caret leaves the call, on Escape, on a click elsewhere, or when you switch tabs.
- **Settings ▸ Editor ▸ General ▸ Parameter Info:** turn off **Show parameter info popup automatically** to have it only on {{action:editor.parameterInfo}}, or give it a **Delay** after you type `(` or `,`.

If there's no call at the caret, the status bar says "No parameters to show".

## Imports added for you

Where the file's language supports it, OxIDE adds a missing import itself when there's only one thing a name can mean:

- **As you type:** once the caret leaves a name the language server can't find (`HashSet`, say), the one import for it is added. A name with several candidates (`Error`) is left for you: press {{action:editor.showIntentionActions}} on it to choose.
- **When you paste:** names in pasted code are imported the same way. Paste as Plain Text adds none.

In Settings ▸ Editor ▸ General ▸ Auto Import, **Add unambiguous imports on the fly** turns the first off. **Insert imports on paste** sets the second: **Always** (the default), **Never**, or **Ask**. With Ask, the imports found for pasted code are listed in **Select Imports to Add**, each ticked: untick any you don't want and press OK.

## Hover and Quick Documentation

![Quick Documentation for Router: its module, its declaration and its rendered doc comment](screenshot:quick-documentation)

- **Hover:** rest the mouse on a name for half a second to see its documentation in a popup under it. **Settings ▸ Editor ▸ General ▸ Documentation** turns this off, sets the delay, and sets the documentation popups' **font size** (Small, Normal, Large, Larger). Moving to the popup is safe: it stays open while the mouse is over it, and closes a moment after the mouse leaves both the name and the popup.
- **Quick Documentation:** {{action:editor.quickDocumentation}} (**View** menu) shows the documentation for the name at the caret, without the mouse. If there's none, the status bar says "No documentation found".
- **Quick Definition:** {{action:editor.quickDefinition}} (**View** menu) shows the source of the declaration of the name at the caret in a popup, with the file it's in, without leaving the file you're in. On the path of an image, it shows the image (see [File previews](doc:file-previews#images-a-file-names)).
- **External Documentation:** {{action:editor.externalDocumentation}} opens the web page about the name at the caret in your browser, in languages that know where their documentation lives (each language's page says which page it opens).
- **Type Info:** {{action:editor.expressionTypeInfo}} (**View** menu) shows the type of the expression at the caret, or of the selected expression, in a small popup.

A language can add requests of its own to its server in the same way, each an action with its own popup; the language's page lists them.

In the popup:

- **Code** in the documentation is coloured by its language.
- **Web links** open in your browser; links to files open them in the editor.
- **⌘-click** a name in the popup's code to go to its declaration.

The popup closes when you type, move the caret or scroll, on Escape, and on a click elsewhere. Resting the mouse on a problem shows the problem's message instead, and while the debugger is stopped, resting on an expression shows its value (see [The debugger](doc:debugger)).

### The Documentation tool window

The **Documentation** tool window, on the right, shows documentation docked instead of in a popup (**View ▸ Tool Windows ▸ Documentation**, or its stripe button). While it's showing, {{action:editor.quickDocumentation}} shows the documentation for the name at the caret there; pressing {{action:editor.quickDocumentation}} again while its popup is up moves the popup's documentation into the window and opens it.

With **Auto-Update from Source** on (the target in its header, or **Documentation tool window follows the caret** in Settings ▸ Editor ▸ General ▸ Documentation; on at first), the window follows the caret: once the caret has rested a moment somewhere new, it shows the documentation of what's there, and keeps the last it showed when there's nothing. Its links work as the popup's do.

## Rendered doc comments

Documentation comments can be shown formatted, in place of their source lines, as IntelliJ's rendered view does: prose in the interface font, with bold, italics, inline code, lists and links, and code blocks coloured by their language.

- {{action:editor.toggleRenderedDoc}} (**View** menu) switches the doc comment at the caret (or the one for the item on the caret's line) between rendered and source.
- {{action:editor.toggleRenderedDocs}} (**View** menu) renders every doc comment in the file, or, again, shows them all as source.
- **In the gutter:** a rendered comment has a pencil on its first row; click it to show the source. With the mouse over the gutter, a source doc comment shows a book; click it to render it.

The caret doesn't go inside a rendered comment: ↑ and ↓ move over it, ← and → across it. A caret that lands inside one some other way (a search, a go-to) shows it as source. Clicking a link in a rendered comment follows it; web links open in your browser.

Which comments count as documentation depends on the language.

## Semantic highlighting

Files are coloured in two layers. As soon as a file opens, its language's grammar colours it, and keeps up with every keystroke. Once the language server has analysed the file, it adds what only analysis knows: whether a name is a function or a macro, a type or a trait, a constant, a local variable, or something that doesn't resolve at all.

Some styles follow IntelliJ's conventions, where the server reports them: statics in italics, mutable variables underlined, and deprecated items struck through.

Where you edit, the grammar's colours show until the server's arrive, usually a few milliseconds later. The colours themselves come from the theme; see [Appearance](doc:appearance).
