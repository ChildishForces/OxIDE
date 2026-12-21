---
id: lang-xml
title: XML
group: Languages
order: 44
summary: XML checked as you type, validated, completed and described from its XSD or DTD, external schemas fetched or mapped, Reformat Code, XPath, XSLT, and schemas and documents generated.
---
OxIDE edits XML with highlighting, folding, structure, checking as you type, validation and completion against XSD schemas and DTDs, formatting, XPath, schema generation and XSLT. OxIDE's own XML support, built in, does it all: nothing is installed or started for it.

## Files it knows

Many formats are XML underneath, and open as XML:

| Kind | Extensions |
|---|---|
| XML, schemas and stylesheets | `.xml`, `.xsd`, `.xsl`, `.xslt`, `.wsdl` |
| Pictures and feeds | `.svg`, `.rss`, `.atom` |
| Apple's | `.plist`, `.entitlements`, `.stringsdict`, `.xcprivacy`, `.mobileconfig`, `.webloc`, `.xib`, `.storyboard` |
| .NET's and MSBuild's | `.csproj`, `.fsproj`, `.vbproj`, `.props`, `.targets`, `.resx`, `.xaml`, `.slnx`, `.nuspec` |
| IntelliJ's modules | `.iml` |

## Editing

- **Highlighting** of tags, attributes and their values, entities and character references, the XML declaration, DTD declarations, CDATA sections and comments.
- **Folding and sticky lines:** each element with children folds, and the element the top of the editor is inside stays pinned above the text as you scroll, showing its start tag.
- **Structure and breadcrumbs:** elements are listed by their start tags, nested as the document nests them, in the Structure tool window and **File Structure** ({{action:ide.fileStructure}}); the breadcrumbs show the elements down to the caret. See [Navigating code](doc:navigation).
- **Comments:** {{action:editor.commentWithBlockComment}} (and {{action:editor.commentWithLineComment}}) wrap the selection or line in `<!-- -->`.
- **Quotes** close as you type them.
- **New files:** the Project view's **New ▸ XML File**.
- **SVG pictures** open with the picture drawn beside their XML, updated as you type; the tab's menu shows the **Editor**, the **Preview** or both. See [File previews](doc:file-previews).

## Property lists

A property list opens with its keys and values as an outline beside the XML. The buttons at the top right show the text, both, or the outline alone.

- **Rows** are the keys, with their type and value. Click a chevron to open a dictionary or an array (with ⌥ held, everything in it too), or use the left and right arrows.
- **Edit** a key or a value with a double-click, Enter, or by typing. Tab keeps it and goes on to the next cell. A value that isn't right for its type stays open, with the reason under it.
- **Type** and yes-or-no values are lists: click one twice, or its arrow. Changing a type keeps what the new one can hold.
- **Dates** can be written as `2026-01-31` or `2026-01-31 09:30`, in UTC. **Data** is bytes in hexadecimal. In a string with several lines, `↵` stands for each new line.
- **Rows are added** with {{action:editor.startNewLine}}: inside the selected row if it's open, else after it. ⌫ removes one, {{action:editor.moveLineUp}} and {{action:editor.moveLineDown}} move it, and {{action:editor.duplicateLine}} duplicates it. The toolbar and the context menu have these too.
- **Copy and paste** rows as XML, between files too. Other text pastes as a string.
- **Filter rows** by a key, a type or a value.

The outline changes only what you edit: comments and the file's layout stay. Undo works in either side, on the same history. While the XML can't be read, the outline shows the last rows it had, with what's wrong above them.

## Binary property lists

Many of Apple's property lists are in a binary format. OxIDE opens them as the XML they stand for, whatever their extension, and saves them in the binary format again. Find in Files, diffs, the history and staging read them as XML too.

- **The status bar** shows **Binary property list** where a file's encoding is. Click it to convert: choose **UTF-8** to save the file as XML from now on, or **Binary property list** to save an XML property list as binary.
- **While the XML isn't a valid property list** (a tag half typed, a key without a value), saving writes it as XML text, so nothing you typed is lost, and the status bar says why. The next save once it's valid writes the binary format again, as long as the tab is open.
- **Comments** have no place in the binary format: they're gone the next time the file is opened.
- A date with a fraction of a second shows it as an attribute, `<date fraction="0.25">`, since the XML format's own dates stop at seconds. Leave it to keep the date exact, or remove it.

A binary property list that can't be read opens in the [hex view](doc:file-previews#images-fonts-archives-and-binary-files). A `.mobileconfig` that's signed isn't a property list by itself, and opens there too.

## Checking as you type

A document that isn't well-formed is marked where it goes wrong: an element that isn't closed, an end tag with no start, an attribute without quotes or given twice, a stray `&`, an entity that isn't declared, text outside the root element, a second root. A namespace prefix that isn't declared is marked too; {{action:editor.showIntentionActions}} on it offers **Create Namespace Declaration**, which adds `xmlns:prefix="…"` to the root element (with the usual address for well-known prefixes such as `xsi`, `xs` and `xsl`).

## Schemas and DTDs

A document with a schema is checked against it and completed from it. Its schema is the one its root element names, `xsi:noNamespaceSchemaLocation="shop.xsd"` or `xsi:schemaLocation="namespace shop.xsd"`, or its DTD, `<!DOCTYPE shop SYSTEM "shop.dtd">` or the declarations inside the DOCTYPE. Schemas' own includes and imports are read too.

- **Validation**: elements where the schema doesn't allow them (with what it expects there), an element missing children it needs, attributes it doesn't allow or needs, values that aren't of their type (numbers, booleans, dates, a list of choices, a pattern, a range, a length), text where only elements may be.
- **Completion** ({{action:editor.completeCode}}): after `<`, the elements allowed at that place, those expected next first; in a start tag, the attributes not yet written, required ones first; in an attribute's value, its choices (or `true` and `false`); after `</`, the open element's name.

![Completion in an XML document from its XSD schema: after a name, the schema's sequence expects a price, offered with its documentation](screenshot:xml-completion)
- **Hover** shows an element's or attribute's type, its choices, and the schema's documentation for it.
- **Go to Declaration** ({{action:editor.gotoDeclaration}}) on an element or attribute opens the schema where it's declared. In a schema, it goes from a `type`, `ref` or `base` to the declaration of that name.

A schema on the web isn't downloaded by itself. Its address is marked **External resource … isn't fetched**, and {{action:editor.showIntentionActions}} offers **Fetch External Resource**, which downloads it (and what it includes) and keeps it for next time, or **Ignore External Resource**, which stops marking it. To use a local copy instead, add `address = path` to **Settings ▸ Languages & Frameworks ▸ Schemas and DTDs ▸ External schemas and DTDs**.

## Editing

**Reformat Code** ({{action:editor.reformatCode}}) puts each element on a line of its own, indented by its depth, keeps an element holding only text on one line, and leaves mixed content, CDATA and `xml:space="preserve"` as written. **Unwrap Tag** ({{action:editor.showIntentionActions}} on a start tag) takes an element's tags away and keeps what's inside.

## XPath

- **Evaluate XPath…** ({{action:xml.evaluateXPath}}) asks for an expression and selects what it finds in the editor, each node a selection; an expression that gives a number, a string or a true or false says its value in the status bar. Prefixes are those the root element declares.
- **Copy Unique XPath** ({{action:xml.copyUniqueXPath}}) copies the path to the element or attribute at the caret, such as `/shop/item[2]/@size`.

## Generating and converting

From {{action:ide.findAction}}, in an XML file:

- **Generate DTD from XML File…** and **Generate XSD Schema from XML File…** write a schema for documents like the one open: each element with the children, attributes and text it has here. A child that's always there is required, one seen more than once may repeat, an attribute on every one is required, and values are typed as numbers, booleans or dates where they all are.
- **Generate XML Document from XSD Schema…** (in a schema, or a document naming one) writes a sample document for the root element you choose, with the elements and attributes it needs, sample values, and a reference to the schema.
- **Convert Schema…** writes the schema of the file open (an XSD, or a document's DTD) as an XSD, a DTD or a RELAX NG grammar (`xsd`, `dtd` or `rng`).

Each asks where to save the file, beside the one open to start with.

## XSLT

In a stylesheet, `call-template` names and `$variables` complete, and {{action:editor.gotoDeclaration}} goes to the template, variable or parameter. A template or variable that isn't declared is marked (unless the stylesheet imports or includes others), and so is a local variable that's never used.

To run one, add an **XSLT** configuration in Run ▸ Edit Configurations: the stylesheet, the XML file to transform, a file to save the result to (left empty, it's shown in the Run window), and string parameters, `name=value` a line. It runs `xsltproc`, which comes with macOS and most Linux systems.

## Settings

**Settings ▸ Languages & Frameworks ▸ Schemas and DTDs**:

| Setting | What it does |
|---|---|
| **External schemas and DTDs** | Addresses read from a local file instead of the web: a line each, `address = path`, the address as documents name it. |
