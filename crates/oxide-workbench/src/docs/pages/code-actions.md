---
id: code-actions
title: Code actions and refactoring
group: Editing
order: 22
summary: Context actions and quick fixes, Refactor This, Generate, extracting and inlining, Change Signature, Move, renaming in place, reformatting code, and how problems show in the editor.
---
The language server knows what can be fixed, rewritten or generated at any place in your code. OxIDE offers it through IntelliJ's commands: context actions for what applies at the caret, Rename for names, and Reformat Code for layout. They work wherever the file's language server is running.

## Context actions and quick fixes

Press {{action:editor.showIntentionActions}} (**Code** menu, or **Show Context Actions** at the top of the editor's right-click menu) to see what you can do at the caret, or with the selection.

![The context actions for a function: Inline into all callers, Generate a documentation template and more](screenshot:context-actions)

A list opens under the caret, with what the language server offers and what OxIDE itself can do there:

- **Quick fixes** come first: fixes for a problem on those lines, the server's preferred fix leading.
- **Then OxIDE's own intentions**, where the file's language has them: small rewrites such as **Invert 'if' condition**, **Merge nested 'if's**, **Invert conditional expression**, **Replace '?:' with 'if else'**, **Flip** a comparison's operands and **Apply De Morgan's law**. Where the server already offers the same thing, only the server's is listed. Where the language server shows a type as an inlay hint and says how to write it into the code, **Specify type explicitly** writes it in.
- **Then everything else**, in the server's order: refactorings (extract, inline, rewrite), source actions (such as organizing imports) and generators (code the server can write for you).

Some languages run a second server beside the main one, where it's installed: a linter's, say, or an older version's for what the newer one can't do yet. Its problems show with the main server's, its actions join the list (each title once, the main server's first), and {{action:editor.reformatCode}} uses it when the main server can't format. The language's page says which.

When something can be done at the caret, a **bulb** appears in the gutter on its line (red when there's a quick fix for a problem there), a moment after you stop typing or moving. Click it to open the same list. Turn it off with **Settings ▸ Editor ▸ General ▸ Intentions ▸ Show intention bulb**; the list is still there.

Beside the list, a **preview** shows the code the selected entry would leave, as IntelliJ does. It follows the selection as you move through the list; a change to other files says how many. Some of the server's refactorings are worked out only when they run; their preview says so instead. {{action:editor.quickDocumentation}} in the list hides the preview, or shows it again; OxIDE remembers which (**Show intention preview** in the same settings). When one of those names something new (an extracted constant, say), renaming it starts in place as soon as it's made.

Servers are told each file's indentation (as the status bar shows it), so what they add, and Reformat Code, indents the way the file does.

Each row has a badge for its kind:

| Badge | Kind |
|---|---|
| `!` (red) | a quick fix |
| `R` (amber) | a refactoring |
| `S` (blue) | a source action |
| `+` (green) | anything else |

Choose one with the arrow keys and press Enter. Its change is applied as one undo step in each file it touches. If nothing applies at the caret, the status bar says "No context actions here".

### A shortcut for an intention

Press → on a row (or click its chevron) for its submenu, and choose **Assign Shortcut…** to give that intention keys of its own, as in IntelliJ. **Settings ▸ Keymap** opens at it, listed as **Intention: *its title***, waiting for the keys. Afterwards, pressing them applies the intention at the caret straight away, without the list; where it isn't offered, the status bar says so. You can also find the action with {{action:ide.findAction}}.

An intention is known by its title, so one whose title names what's at the caret (an import of a particular name, say) only matches where the title is the same.

### Turning intentions off

**Settings ▸ Editor ▸ Intentions** lists the intentions each language describes: OxIDE's own and, where its language server says which of its actions is which, the server's, grouped by language. Select one to read what it does, with an example of code before and after where its language gives one. Untick it to leave it out of the context actions list; a language's checkbox turns all of its intentions off or on, and the search field finds intentions by name, language or what they do. Turning one off for one language leaves the same intention on in others.

From the list itself, a row's submenu has **Disable '…'**: it turns that intention off for the file's language at once, and the status bar says where to turn it on again. A server's action that its language doesn't describe is turned off by its title (so only actions with exactly that title go), and the page lists those under **Turned off from ⌥⏎**, to turn on again. Quick fixes can't be turned off here: they belong to the problems they fix (see [Inspections](doc:inspections)).

## Surround With and Unwrap/Remove

{{action:editor.surroundWith}} (**Code ▸ Surround With…**) puts the selected lines, or the caret's line without a selection, inside a statement: an `if`, an `if`/`else`, a loop, a `try`… The choices depend on the file's language. The lines are indented one level inside, and the caret goes where you type next (the condition, say). After the language's choices come the [live templates](doc:live-templates#surround-with-live-template) that surround code, then **Configure Live Templates…**.

{{action:editor.unwrap}} (**Code ▸ Unwrap/Remove…**) does the reverse: it lists the statements around the caret, innermost first. **Unwrap** removes the statement but keeps what was in its block, one level less indented; **Remove** deletes it, block and all. With the caret in an `else` branch, Unwrap keeps the `else` branch.

Both lists show a preview of the result beside them, as context actions do.

## How context actions change files

A context action can change more than the file you're in:

- **Open files** change in their editors, so you can undo the change there.
- **Other files** in the project change on disk.
- **When an action changes one other file** (generating a function in another module, say), that file opens in a tab first, so the change is undoable and the caret lands on what was added.

An action is applied whole or not at all. OxIDE refuses it if a file it would change is outside the project or read-only, or if you've typed since the server worked it out; ask again and you'll get a fresh one. Actions that would rename or delete files aren't supported yet.

## Renaming a symbol

Press {{action:refactoring.rename}} (**Refactor ▸ Rename…**, also in the editor's right-click menu) on a name to rename it everywhere the language server finds it.

1. The name becomes editable where it stands, selected, so typing replaces it.
2. Type the new name.
3. Press Enter to rename. Escape, or a click elsewhere, cancels.

Every file the rename changes is changed as one undo step in that file, and the status bar says how many files changed. Occurrences elsewhere in the file don't update while you type; they change when you press Enter.

If there's nothing to rename at the caret, the status bar gives the language server's reason.

Press {{action:refactoring.rename}} again while renaming in place for the **Rename** dialog, IntelliJ's, with the name typed so far: **Refactor** renames, as Enter does, and **Preview** lists every place the rename would change in the **Find** tool window, in a **Refactoring Preview** tab, to look through before pressing **Do Refactor** there (or **Cancel**).

Before renaming, OxIDE checks whether the new name is already used where the symbol lives: in a local variable's scope, or for anything else in its file. If it is, **Problems Detected** says where, since code there may come to refer to something else: **Continue** renames anyway, **Cancel** stops.

In languages whose files are named after what they declare (a class in a file of the same name), renaming that symbol renames its file too, and the code importing the file follows.

To rename a file or folder, use the [Project view](doc:project-view): renaming or moving a file there also lets the language server update the code that refers to it.

## Refactor This, Generate, Extract and Inline

These list or run the language server's own refactorings at the caret or for the selection, in the same list as context actions, with a preview of the result beside it.

- **Refactor This:** {{action:refactoring.refactorThis}} (**Refactor** menu, and the editor's right-click menu) lists every refactoring the server offers here.
- **Generate:** {{action:editor.generate}} (**Code** menu, and the right-click menu) lists what the server can generate here: implementations, constructors, accessors, missing members.
- **Introduce Variable** ({{action:refactoring.introduceVariable}}), **Introduce Constant** ({{action:refactoring.introduceConstant}}) and **Extract Method** ({{action:refactoring.extractMethod}}), under **Refactor ▸ Extract/Introduce**, extract the selected expression (or the one at the caret).
- **Inline:** {{action:refactoring.inline}} (**Refactor** menu) puts a variable's or function's body where it's used.

Extract and Inline run at once when the server offers a single way to do it, and list the choices when it offers several (a variable or a function to inline, for instance). After an extraction, the new name is ready to rename in place, as with {{action:refactoring.rename}}: type the name you want and press Enter, or Escape to keep the server's. If there's nothing to do, the status bar says so.

## Introduce Parameter

Select an expression inside a function and press {{action:refactoring.introduceParameter}} (**Refactor ▸ Extract/Introduce**): the expression becomes the function's new last parameter, named after it, and every call the language server finds passes the expression in its place. Problems are listed first, as for Change Signature below (a call that spreads its arguments, a use that isn't a call). It's available where the file's language offers it.

## Change Signature

{{action:refactoring.changeSignature}} (**Refactor** menu) on a function: on its name, anywhere in its declaration (its attributes and comments too), or on a call to it. Elsewhere in a body it says the caret should be on a function or method. It's available where the file's language says how to read its functions.

On a method that implements a trait's, OxIDE first asks whether to refactor the trait's method instead: **Yes** changes the trait's method, its every implementation and all their calls; **No** (or **Cancel**) changes the one you're on.

The **Change Signature** dialog shows:

- **Visibility**, typed or picked from the list (not for a trait's method or its implementation, which have none of their own), the **Name** and the **Return type** (empty, or `()`, for none).
- **Parameters**, one row each: **Pattern**, **Type** and **Default value**. **↑** and **↓** reorder a row, **−** removes it and **+** adds one. A new parameter's default value is what existing calls pass for it; leave it empty and calls get an empty place to fill in.
- **Async** and **Unsafe**.
- The **Signature Preview**, as the declaration will read.

The **Return type** and **Type** fields complete types as you type (or press {{keys:editor.completeCode}}): the language's built-in types, those in scope where the function is, and the project's others, each with the module it's from. Choosing one that isn't in scope there adds its import when you refactor, as does typing the name of a type that only one module of the project has; a qualified path (`crate::foo::S`) is written as it is.

What you type is checked as you go: a name that isn't an identifier, a type, pattern, visibility or default value that doesn't parse, or a parameter without a type disables **Refactor** and **Preview** and says which.

**Refactor** rewrites the declaration and every use the language server finds, across the project and inside macros' arguments (`println!`, `assert_eq!`):

- **Arguments follow their parameters,** with their comments; removed ones are dropped and new ones get their default value. A receiver (`&self`, or the first argument of `Type::method(&x, …)`) stays first. A call with the wrong number of arguments is left as it is.
- **Lists keep their layout:** one on several lines stays that way, a new item on a line of its own, its trailing comma kept; one left with a single item closes up.
- **A parameter renamed** is renamed where the body uses it, except where a binding of the same name hides it (a `let`, a closure's or a `match` arm's); a struct shorthand `S { a }` becomes `S { a: b }`. A parameter whose pattern was or becomes more than a name (`(a, b)`) renames nothing.
- **A default value's names** that the call's file can't see are imported there.
- **A use that isn't a call** (the function passed as a value, or imported) takes the new name only.

Before changing anything, OxIDE looks for problems and lists them in **Problems Detected**, where **Continue** goes ahead and **Cancel** stops:

- the new name is already taken where the function is (another function in the same `impl`, trait or module);
- with the new visibility, the function can't be seen any more from a module that calls it.

It refuses a function in another crate (a dependency's), and one with a parameter switched off by `#[cfg(…)]`.

**Preview** lists the declaration, its implementations and every use in the **Find** tool window, in a **Refactoring Preview** tab: look through them, then press **Do Refactor** there to make the change, or **Cancel**.

### Excluding usages from a refactoring

In a **Refactoring Preview** tab (Change Signature's, Move's or Rename's), select a usage and press ⌫ (Delete), or right-click it and choose **Exclude**, to leave it out: it's struck through, and **Do Refactor** leaves that code as it is. Excluding a file or folder excludes everything under it. **Include** (or ⌫ again) puts it back. Move plans the move again without the references excluded; Change Signature leaves those calls as they are; Rename leaves those occurrences.

## Move

{{action:refactoring.move}} (**Refactor** menu) moves items of a module (functions, types, traits, impls, constants, inline modules) to another file. Put the caret on an item (anywhere in it, or just after it), put a caret on each of several, or select them; then the **Move Module Items** dialog opens:

- **From:** the file they're in.
- **To:** the file to move them to, as a path. A file that doesn't exist yet is made, and declared with a `mod` in its parent module's file.
- **Items to move:** the module's items, each with a checkbox, those at the carets or in the selection ticked. A struct, enum, type alias or trait is grouped with its impls (**struct Foo and impls**): tick the group to move them all.
- **Search for references:** on, the code that uses the items follows them; off, only the items move.

**Refactor** and **Preview** need another file and an item ticked.

Before anything changes, OxIDE looks for problems and lists them in **Problems Detected**, where **Continue** goes ahead and **Cancel** stops:

- the file already has an item of the same name;
- code that won't see what it uses once it's moved: a moved item using something private to its old module, or other code using a moved item's private fields or methods, or reaching it through a module the target isn't visible from;
- moving to another crate: an inherent impl without its type (or a type without its inherent impls), or a trait impl that breaks the orphan rules.

**Refactor** then moves the items, with their comments and attributes, to the end of the file, and:

- **makes them `pub`** where code outside the target uses them, and widens a `pub(in …)` to the module holding both places (`pub` in another crate);
- **fixes the moved code's paths:** `super::` paths become `crate::` ones, and what its old module had in scope, or imported, is imported where it's gone (a function by its module, `mod1::bar()`, a type by itself);
- **fixes the paths to them** in the same style: `foo()` keeps its name and gets an import, `mod1::foo()` becomes `mod2::foo()` importing `mod2`, a group `use a::{foo, bar}` loses `foo` to an import of its own, and a re-export through a glob (`pub use inner::*`) is used where it's the only way in;
- **imports traits** whose methods the moved code calls, and the moved traits where the rest calls theirs;
- **tidies the imports** of the files it changed: unused ones removed, groups of one unwrapped, an emptied module closed up.

**Preview** lists the items and every reference to them in the **Find** tool window, in a **Refactoring Preview** tab: look through them, then press **Do Refactor** there to make the move, or **Cancel**.

The status bar says where they went. It's available where the file's language supports it.

### Moving files and folders

In the **Project** tool window, select files or folders and press {{keys:refactoring.move}}, or choose **Move…** from their menu. Cutting and pasting them into another folder, or dragging them onto one, asks the same way, with that folder filled in. The **Move** dialog opens (titled with the language's name where the language moves them itself, such as **Move (…)**):

- what moves: **Move file …**, **Move directory …**, or **Move specified files**;
- **To directory:** the folder to move them to, as a path from the project's folder (or an absolute one). It's made if it doesn't exist;
- **Search for references:** on, the code follows the move; off, only the files move;
- **Open moved files in editor:** opens each moved file afterwards.

Where the language supports it, a file that's one of its modules moves as a module: its folder of submodules goes with it, and moving a module's folder moves its file too. Then:

- the module's declaration (with its comments and attributes) leaves its old parent module for the module whose folder the target is, placed after that module's other module declarations, else after its imports, else before its first item;
- it's made public there where code outside its new parent uses it, and restricted visibility is widened to the module holding both places;
- the moved files' paths to their old surroundings are fixed (relative ones replaced, imports added where needed), and so are the paths to the moved module everywhere else, in the same style as the item move above;
- the files and folders move, and open tabs follow them.

Before anything changes, **Problems Detected** lists what wouldn't be visible after the move (an item, a field or a module private to the old place), with **Continue** and **Cancel**. Some moves are refused with a message: into the same folder ("Please choose target directory different from current"), or where the new parent module already has a module of that name. If no module owns the target folder, OxIDE asks "File will not be included in module tree after move. Continue?": **OK** moves the files without changing any code.

Files the language doesn't move as modules (other kinds of file, a module declared with an explicit path, or, for Rust, a package of the 2015 edition) move as any file does, with what the language server offers for renamed files.

If the target folder already has a file of the same name, OxIDE asks first, as JetBrains IDEs do: "File '…' already exists in directory '…'". **Overwrite** moves the one there to the Trash and moves yours; **Skip** leaves yours where it is. Moving several files or a folder adds **Overwrite for all** and **Skip for all**.

References to files written in the code follow every move, in the moved files and in the files that name a moved one: in Rust, a module's `#[path = "…"]` and the file an `include!`, `include_str!` or `include_bytes!` names keep naming the same file, rewritten relative to where each now is. (With **Search for references** off, only the moved files' own are rewritten.)

## Reformatting code

{{action:editor.reformatCode}} (**Code ▸ Reformat Code**) asks the language server to lay out the file in its formatter's style.

- **With a selection**, only the selection is reformatted, if the server can format part of a file; otherwise it reformats the whole file, as IntelliJ does.
- The changes are one undo step, and the caret stays with the code it was on.
- If the file is formatted already, the status bar says "Already formatted".

### Leaving code unformatted

The **Formatter** section of **Settings ▸ Editor ▸ Code Style** has two ways to keep the formatter off code, as IntelliJ's:

- **Do not format:** files the formatter leaves alone, as patterns separated by semicolons (`*.min.js`, `generated/**`), matched against the file's path in the project or its name. Reformat Code, Reformat File, the project tree's Reformat Code and Actions on Save skip them.
- **Turn formatter on/off with markers in code comments:** a comment containing `@formatter:off` keeps the formatter's changes away from it and the lines after it, up to a comment containing `@formatter:on` (or the file's end). A change touching those lines is dropped, so the formatter's other changes still apply.

### Reformat File and Optimize Imports

- {{action:editor.reformatFile}} (**Code ▸ Reformat File…**) asks how: **Only the selected text** (when there's a selection) and **Optimize imports** too. It remembers your choices for next time.
- {{action:editor.optimizeImports}} (**Code ▸ Optimize Imports**) removes the file's unused imports, through its language server (the server's organize imports action, or the action its language names instead; see its language's page). If there's nothing to do, the status bar says "Imports are already optimized".

### Actions on Save

Saving can tidy files first. In **Settings ▸ Tools ▸ Actions on Save**:

| Setting | Default | What it does |
|---|---|---|
| **Reformat code** | off | Reformats each changed file when you save it |
| **Optimize imports** | off | Optimizes each changed file's imports when you save it |
| **Run code cleanup** | off | Fixes each changed file's problems whose inspections are cleanup ones, first (see [Code Cleanup](doc:inspections#code-cleanup)) |

They run when you save with {{action:file.saveAll}}, which saves every changed file, each once its language server has answered. A server that doesn't answer within three seconds leaves the file as it is, saved. Saves made for you (switching to another app, closing a tab, quitting) don't run them. The settings can differ per project.

### Trailing spaces

Every save removes the spaces and tabs at the ends of the lines you've changed since the file was last saved, but never on the line the caret is on, so you don't lose the space you just typed. In **Settings ▸ Editor ▸ General ▸ On Save**:

- **Remove trailing spaces on**: **Modified lines** (the default), **All lines** or **None**;
- **Keep trailing spaces on the caret line** (on);
- **Keep trailing spaces in these files** (`*.md; *.markdown`): files where trailing spaces mean something, such as the two that end a line in Markdown.

## Problems in the editor

The language server's errors and warnings show in the editor as you work:

- **A wavy underline** marks the code with the problem. Rest the mouse on it to read the message.
- **The message after the line:** the problem on the caret's line (an error before a warning) is written after the line in the problem's color. To show the line's Git blame there instead, or nothing, change **After the caret's line, show** in Settings ▸ Editor ▸ General ▸ Appearance.
- **Error Description:** {{action:editor.showErrorDescription}} (**View** menu) shows the problem at the caret in full, with where it came from. If the language server links a page explaining it (a compiler's error code, a lint's documentation), its code is a link to that page.
- **Faded code** is code the language server says is unused or inactive (switched off by conditional compilation, for instance). **Struck-through** names are deprecated. Their colors are **Syntax ▸ diagnostic.unnecessary** and **diagnostic.deprecated** in Settings ▸ Editor ▸ Color Scheme (see [Editing colors in Settings](doc:appearance#editing-colors-in-settings)).
- **Marks on the scrollbar** show where the file's problems are, so you can see them in a long file at a glance. They stay even when the scrollbar's thumb is hidden. Rest the mouse on a mark to read its problem beside it, and click it to go there.
- **The problems widget** at the top right of the editor counts the file's problems by severity: errors, warnings, weak warnings (with grammar errors) and typos, each with its icon, only those the file has. A check means none show at the level you chose. Click the counts to go to the next problem, or its ⌃ and ⌄ to go back and on. Click the level (**All**), or press {{keys:editor.configureHighlightingLevel}} ({{action:editor.configureHighlightingLevel}}), for a menu of the levels: **All Problems**, **Errors Only**, or **None** to hide every problem in this file. The level is remembered for the file, across restarts, and also decides what {{keys:editor.gotoNextError}} visits.
- **The status bar** shows how many problems the current file has.

OxIDE shows the problems reported for the text on screen, and asks the server again after you edit, so they follow your changes within moments. Some checks run only when a file is saved, so a problem they find can take a moment to appear or go.

For every problem in the file or the whole project in one list, open the Problems tool window ({{action:toolwindow.problems}}). See [Problems](doc:problems). Press {{action:editor.showIntentionActions}} on a problem to see its quick fixes.

## Actions from plugins

Plugins can add their own commands to the **Edit** and **Code** menus, and their own checks, whose problems show in the editor like the language server's. See [Plugins](doc:plugins).
