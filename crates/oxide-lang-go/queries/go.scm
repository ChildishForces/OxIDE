; Go, after tree-sitter-go's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-go), modified for OxIDE's first-match rule (upstream's
; generic `(identifier) @variable` dropped: it would beat later patterns)
; and GoLand's colours: package names as modules, constants and struct
; fields purple, type parameters, labels; operators and punctuation plain.

(comment) @comment

; Declarations
(function_declaration
  name: (identifier) @function)
(method_declaration
  name: (field_identifier) @function.method)
(type_spec
  name: (type_identifier) @type)
(type_parameter_declaration
  name: (identifier) @type.parameter)
(const_spec
  name: (identifier) @constant)
(field_declaration
  name: (field_identifier) @property)
(package_clause
  (package_identifier) @module)
(import_spec
  name: (package_identifier) @module)

; Calls: built-ins, methods, functions
((call_expression
  function: (identifier) @function.builtin)
  (#match? @function.builtin "^(append|cap|clear|close|complex|copy|delete|imag|len|make|max|min|new|panic|print|println|real|recover)$"))
(call_expression
  function: (selector_expression
    field: (field_identifier) @function.method))
(call_expression
  function: (identifier) @function)

(type_identifier) @type
(field_identifier) @property
(label_name) @label

[
  (true)
  (false)
  (nil)
  (iota)
] @keyword

(escape_sequence) @string.escape

[
  (interpreted_string_literal)
  (raw_string_literal)
  (rune_literal)
] @string

[
  (int_literal)
  (float_literal)
  (imaginary_literal)
] @number

[
  "break"
  "case"
  "chan"
  "const"
  "continue"
  "default"
  "defer"
  "else"
  "fallthrough"
  "for"
  "func"
  "go"
  "goto"
  "if"
  "import"
  "interface"
  "map"
  "package"
  "range"
  "return"
  "select"
  "struct"
  "switch"
  "type"
  "var"
] @keyword
