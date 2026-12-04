---
id: lang-xml
title: XML
group: Languages
order: 44
summary: XML checked as you type, validated, completed and described from its XSD or DTD, external schemas fetched or mapped, Reformat Code, XPath, XSLT, and schemas and documents generated.
---
OxIDE edits XML (`.xml`, `.xsd`, `.xsl`, `.xslt`, `.svg`, `.plist`, `.wsdl` and other XML formats) with highlighting, folding and its elements in Structure and the breadcrumbs. OxIDE's own XML support, built in, does the rest: nothing is installed or started for it.

## Checking as you type

A document that isn't well-formed is marked where it goes wrong: an element that isn't closed, an end tag with no start, an attribute without quotes or given twice, a stray `&`, an entity that isn't declared, text outside the root element, a second root. A namespace prefix that isn't declared is marked too; {{action:editor.showIntentionActions}} on it offers **Create Namespace Declaration**, which adds `xmlns:prefix="…"` to the root element (with the usual address for well-known prefixes such as `xsi`, `xs` and `xsl`).

## Schemas and DTDs

A document with a schema is checked against it and completed from it. Its schema is the one its root element names, `xsi:noNamespaceSchemaLocation="shop.xsd"` or `xsi:schemaLocation="namespace shop.xsd"`, or its DTD, `<!DOCTYPE shop SYSTEM "shop.dtd">` or the declarations inside the DOCTYPE. Schemas' own includes and imports are read too.

- **Validation**: elements where the schema doesn't allow them (with what it expects there), an element missing children it needs, attributes it doesn't allow or needs, values that aren't of their type (numbers, booleans, dates, a list of choices, a pattern, a range, a length), text where only elements may be.
- **Completion** ({{action:editor.completeCode}}): after `<`, the elements allowed at that place, those expected next first; in a start tag, the attributes not yet written, required ones first; in an attribute's value, its choices (or `true` and `false`); after `</`, the open element's name.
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
