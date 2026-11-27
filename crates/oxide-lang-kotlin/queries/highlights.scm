; Kotlin: OxIDE's own query for tree-sitter-kotlin-ng (MIT,
; LICENSE-tree-sitter-kotlin; the crate ships none), in IntelliJ's Darcula
; colours for Kotlin: keywords (`true`, `false`, `null` too: this grammar
; reads them as identifiers), function declarations, annotations,
; properties (declared, `val`/`var` constructor parameters, and read through
; `.`), constants in italic purple, type parameters, KDoc, string templates
; (`${…}`; a simple `$x` is the string's own text to this grammar) in the
; keyword colour. As IntelliJ, class names and calls
; stay plain. First match wins: specific patterns first.

((block_comment) @comment.documentation
  (#match? @comment.documentation "^/\\*\\*"))
[
  (line_comment)
  (block_comment)
  (shebang)
] @comment

; Annotations: `@Serializable`, `@Suppress("x")`
(annotation
  "@" @annotation)
(annotation
  (user_type
    (identifier) @annotation))
(annotation
  (constructor_invocation
    (user_type
      (identifier) @annotation)))

((identifier) @keyword
  (#match? @keyword "^(true|false|null)$"))
((identifier) @constant.static
  (#match? @constant.static "^_*[A-Z][A-Z0-9_]+$"))

; Declarations
(function_declaration
  name: (identifier) @function)
(type_parameter
  (identifier) @type.parameter)
(class_parameter
  [
    "val"
    "var"
  ]
  (identifier) @field)
(class_body
  (property_declaration
    (variable_declaration
      (identifier) @field)))
(source_file
  (property_declaration
    (variable_declaration
      (identifier) @field)))

; Calls stay plain; a property read through `.` is a property.
(call_expression
  (navigation_expression
    (_)
    (identifier) @variable .))
(navigation_expression
  (_)
  (identifier) @field .)

; Strings: their text, and templates in the keyword colour
(interpolation
  [
    "$"
    "${"
    "}"
  ] @punctuation.special)
(escape_sequence) @string.escape
[
  (string_content)
  (character_literal)
] @string
(string_literal
  "\"" @string)
(multiline_string_literal
  [
    "\"\"\""
    "\"\"\"\""
  ] @string)
(number_literal) @number
(float_literal) @number

[
  "abstract"
  "actual"
  "annotation"
  "as"
  "by"
  "catch"
  "class"
  "companion"
  "const"
  "constructor"
  "crossinline"
  "data"
  "do"
  "dynamic"
  "else"
  "enum"
  "expect"
  "external"
  "final"
  "finally"
  "for"
  "fun"
  "if"
  "import"
  "in"
  "infix"
  "init"
  "inline"
  "inner"
  "interface"
  "internal"
  "is"
  "lateinit"
  "noinline"
  "object"
  "open"
  "operator"
  "out"
  "override"
  "package"
  "private"
  "protected"
  "public"
  "return"
  "sealed"
  "suspend"
  "tailrec"
  "throw"
  "try"
  "typealias"
  "val"
  "value"
  "var"
  "vararg"
  "when"
  "where"
  "while"
  (this_expression)
  (super_expression)
] @keyword
