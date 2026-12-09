---
id: spelling
title: Spelling and grammar
group: Tool windows
order: 45
summary: The spellchecker and grammar checks: typos in comments, strings, declared names, documents and commit messages; grammar and style in comments and prose; fixes, your dictionaries, and the English dialect.
---
OxIDE checks your spelling as you type, as IntelliJ does, against an English dictionary (American or British), a list of common programming words, each of your languages' own words (their keywords, types and tools), and your own words and dictionaries. A misspelled word gets a green wavy underline; it's a problem of the **Typo** inspection (**Proofreading ▸ Typo** in [Inspections](doc:inspections)), listed in the [Problems](doc:problems) window with the typo icon.

## What's checked

- **Comments** and **string literals**, in every file whose language OxIDE highlights;
- **Declared names**: the names of functions, types, fields and other symbols where they're declared, and parameters. Names are split into words at capital letters, underscores and digits, so `calculteTotal` and `calculte_total` both show `calculte`;
- **Documents**: prose in documents (headings, paragraphs, lists, link text) and `.txt` files, leaving out code spans, code blocks, link targets and markup;
- **Commit messages**, in the Commit window's message box.

Left alone: words of one or two letters, words in capitals (`HTTP`, `JSON`), words with letters outside English's, numbers such as `0xdeadbeef`, hashes and UUIDs, and anything that looks like a web address, an e-mail address, a path or a file name.

## Fixing a typo

Put the caret on the word and press {{action:editor.showIntentionActions}}:

| Fix | What it does |
|---|---|
| **Typo: Change to '…'** | Replaces the word with one of the closest dictionary words (up to five, closest first) |
| **Typo: Rename to '…'** | For a declared name: renames it everywhere, through the language server's rename |
| **Save '…' to dictionary** | Adds the word to your own list, for every project |
| **Save '…' to project-level dictionary** | Adds the word to the project's list, `.oxide/dictionary.txt`, which you can commit to share it |

The same fixes appear in the commit message box. A fix's ▸ opens the Typo inspection's options (Disable inspection, Suppress…); see [Inspections](doc:inspections). There's no **Fix all** for typos, as in IntelliJ: each word's fix is your choice.

![A misspelled word in a comment with Show Context Actions open: suggested spellings first, then saving the word to a dictionary](screenshot:typo-fixes)

## Grammar and style

The **Grammar** inspection (**Proofreading ▸ Grammar**) checks the grammar and style of your comments and prose files, as IntelliJ's Grazie does: a wrong article (`an test`), a repeated word, a wrong word form, agreement and punctuation problems, among others. It reads the same places spelling does, apart from names and string literals; code in backticks and links in comments and documents are left alone. A problem is underlined like a grammar error, with its message at the end of the line, and {{action:editor.showIntentionActions}} offers its fixes (**Replace with '…'**, **Remove '…'**). Spelling is left to the Typo inspection, and a word spelling knows as a programming word (the common list, your languages' words, your own words and dictionaries) is left as you wrote it: `sql`, `glsl` or `ctor` isn't made `SQL`, `GLSL` or `ct or`, nor `config` `configuration`. Save a word to a dictionary and the Grammar inspection leaves it alone too.

It checks English, as **Settings ▸ Editor ▸ Natural Languages ▸ Grammar ▸ English dialect** says: as spelling's English (the default), American, British, Canadian, Australian or Indian. It works on your computer, with nothing sent anywhere. Turn it off, or change its severity, on the [Inspections](doc:inspections) page.

## Other languages

Spelling has American and British English built in. **Settings ▸ Editor ▸ Natural Languages ▸ English** chooses which one: **The interface's** (the default) follows OxIDE's [language](doc:appearance#language-and-region), English (US) or English (UK), and your computer's language when OxIDE is shown in another one; or choose **English (United States)** or **English (United Kingdom)** yourself. The change applies at once: open files are checked again.

The page lists the languages spelling checks; **Add…** offers LibreOffice's dictionaries (French, German, Spanish, Portuguese, Italian, Dutch, Polish, Russian, Ukrainian, the Scandinavian languages, Australian, Canadian and South African English, and more). Choose one and OxIDE fetches its license and shows it; **Download** fetches the dictionary into OxIDE's data folder, where it stays, with its license. Nothing is downloaded until you ask. Press **Apply** or **OK**, and words of that language are accepted too, including words with accented and other non-English letters, which are only checked once another language is added. **Remove** deletes a language's dictionary. Grammar checks stay English.

## Agent instruction files

`AGENTS.md` files (instructions for AI coding agents) and Agent Skills' `SKILL.md` files are checked as documents, for spelling and grammar, and by two inspections of their own (**AI Agents** in [Inspections](doc:inspections)):

- **Agent skill format:** a `SKILL.md` needs front matter (between `---` lines at the top) with a `name` (lower case letters, digits and single hyphens, at most 64 characters, the same as its folder's name) and a `description` (not empty, at most 1,024 characters). Without front matter, {{action:editor.showIntentionActions}} offers **Add front matter**.
- **Broken links in agent instructions:** a link to a file that isn't there, so an agent isn't pointed at something missing. Web links, links within the page and code blocks aren't checked.

## Settings

**Settings ▸ Editor ▸ Natural Languages ▸ Spelling** ({{action:ide.settings}}):

- **Accepted words**: type a word and click **Add to Application** or **Add to Project**; select one in a list and click **Remove**. The project's list is the project's `.oxide/dictionary.txt` (one word a line; lines starting with `#` are comments), read again when it changes on disk.
- **Custom dictionaries**: **Add…** a word list (a `.dic` or `.txt` file with a word on each line) or a Hunspell dictionary (a `.dic` file with its `.aff` affix file beside it, of the same name). Their words count as spelt right, in every project. They're read in the background when you add them, and again when they change on disk (looked at every few seconds while files are checked).
- **Typo inspection**: **Process code** (declared names), **Process literals** (strings) and **Process comments** choose what's checked.

To stop checking altogether, turn off **Proofreading ▸ Typo** in Settings ▸ Editor ▸ Inspections, or choose **Disable inspection** from a typo's options.
