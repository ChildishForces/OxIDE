; Groovy (and Gradle's Groovy build scripts, Jenkinsfiles): OxIDE's own
; query for tree-sitter-groovy (MIT, LICENSE-tree-sitter-groovy; the crate
; ships none), after Java's (this grammar is Java's, with Groovy's
; closures, `def`, command calls and strings added), in IntelliJ's Darcula
; colours: keywords (`def`, primitive types, `this`, `true`, `null` too),
; method declarations, annotations, fields, constants, map keys, strings
; in single and double quotes, Groovydoc. Class names and calls stay
; plain. First match wins: specific patterns first.

((block_comment) @comment.documentation
  (#match? @comment.documentation "^/\\*\\*"))
[
  (line_comment)
  (block_comment)
  (shebang)
] @comment

(annotation
  "@" @annotation
  name: (_) @annotation)
(marker_annotation
  "@" @annotation
  name: (_) @annotation)

((identifier) @constant.static
  (#match? @constant.static "^_*[A-Z][A-Z0-9_]+$"))

(method_declaration
  name: (identifier) @function)
(function_definition
  name: (identifier) @function)
(constructor_declaration
  name: (identifier) @function)
(field_declaration
  declarator: (variable_declarator
    name: (identifier) @field))
(field_access
  object: (this)
  field: (identifier) @field)
(map_item
  key: (identifier) @field)

[
  (boolean_type)
  (integral_type)
  (floating_point_type)
  (void_type)
  (this)
  (super)
  (true)
  (false)
  (null_literal)
] @keyword

[
  (hex_integer_literal)
  (decimal_integer_literal)
  (octal_integer_literal)
  (binary_integer_literal)
  (decimal_floating_point_literal)
  (hex_floating_point_literal)
] @number
(escape_sequence) @string.escape
[
  (character_literal)
  (string_literal)
] @string

[
  "abstract"
  "as"
  "assert"
  "break"
  "case"
  "catch"
  "class"
  "continue"
  "def"
  "default"
  "do"
  "else"
  "enum"
  "extends"
  "final"
  "finally"
  "for"
  "if"
  "implements"
  "import"
  "in"
  "instanceof"
  "interface"
  "native"
  "new"
  "package"
  "private"
  "protected"
  "public"
  "return"
  "static"
  "switch"
  "synchronized"
  "throw"
  "throws"
  "transient"
  "try"
  "volatile"
  "while"
] @keyword
