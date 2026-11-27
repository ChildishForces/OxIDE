; Java, after tree-sitter-java's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-java), modified for OxIDE's first-match rule
; (upstream's leading `(identifier) @variable` dropped, which would win
; everywhere) and IntelliJ's Darcula colours for Java: keywords (primitive
; types, `this`, `true`, `null`, `var` too), method and constructor
; declarations, annotations, fields, static constants and enum constants
; in italic purple, type parameters, Javadoc. As IntelliJ, class names and
; method calls stay plain.

((block_comment) @comment.documentation
  (#match? @comment.documentation "^/\\*\\*"))
[
  (line_comment)
  (block_comment)
] @comment

; Annotations: `@Override`, `@Test(timeout = 1)`
(annotation
  "@" @annotation
  name: (_) @annotation)
(marker_annotation
  "@" @annotation
  name: (_) @annotation)
(annotation_type_declaration
  "@interface" @keyword)

; Constants anywhere, their declarations too (`MAX_SIZE`), before fields;
; fields through `this.`
(field_access
  object: (this)
  field: (identifier) @field)
((identifier) @constant.static
  (#match? @constant.static "^_*[A-Z][A-Z0-9_]+$"))

; Declarations
(method_declaration
  name: (identifier) @function)
(constructor_declaration
  name: (identifier) @function)
(compact_constructor_declaration
  name: (identifier) @function)
(annotation_type_element_declaration
  name: (identifier) @function)
(enum_constant
  name: (identifier) @constant.static)
(field_declaration
  declarator: (variable_declarator
    name: (identifier) @field))
(type_parameter
  (type_identifier) @type.parameter)

; `var` is a keyword where a type goes
((type_identifier) @keyword
  (#eq? @keyword "var"))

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

; Literals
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
  "assert"
  "break"
  "case"
  "catch"
  "class"
  "continue"
  "default"
  "do"
  "else"
  "enum"
  "exports"
  "extends"
  "final"
  "finally"
  "for"
  "if"
  "implements"
  "import"
  "instanceof"
  "interface"
  "module"
  "native"
  "new"
  "non-sealed"
  "open"
  "opens"
  "package"
  "permits"
  "private"
  "protected"
  "provides"
  "public"
  "requires"
  "record"
  "return"
  "sealed"
  "static"
  "strictfp"
  "switch"
  "synchronized"
  "throw"
  "throws"
  "to"
  "transient"
  "transitive"
  "try"
  "uses"
  "volatile"
  "when"
  "while"
  "with"
  "yield"
] @keyword
