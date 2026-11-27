; C, after tree-sitter-c's `queries/highlights.scm` (MIT, LICENSE-tree-sitter-c),
; modified for OxIDE's first-match rule (functions, macros and constants
; before identifiers; upstream's generic `(identifier) @variable` dropped:
; it would win over them) and CLion's colours: macros in the macro colour,
; fields purple, characters as strings, operators and punctuation plain.

(comment) @comment

; Preprocessor
(preproc_def
  name: (identifier) @function.macro)
(preproc_function_def
  name: (identifier) @function.macro)
[
  "#define"
  "#elif"
  "#elifdef"
  "#elifndef"
  "#else"
  "#endif"
  "#if"
  "#ifdef"
  "#ifndef"
  "#include"
  (preproc_directive)
] @keyword
(system_lib_string) @string

; Functions
(function_declarator
  declarator: (identifier) @function)
(function_declarator
  declarator: (parenthesized_declarator
    (identifier) @function))
(call_expression
  function: (identifier) @function)
(call_expression
  function: (field_expression
    field: (field_identifier) @function.method))

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z\\d_]+$"))

(field_identifier) @property
(statement_identifier) @label

[
  (type_identifier)
  (primitive_type)
  (sized_type_specifier)
] @type

[
  "break"
  "case"
  "const"
  "continue"
  "default"
  "do"
  "else"
  "enum"
  "extern"
  "for"
  "goto"
  "if"
  "inline"
  "register"
  "restrict"
  "return"
  "sizeof"
  "static"
  "struct"
  "switch"
  "typedef"
  "union"
  "volatile"
  "while"
  (type_qualifier)
  (storage_class_specifier)
] @keyword

(escape_sequence) @string.escape

[
  (string_literal)
  (char_literal)
  (concatenated_string)
] @string

[
  (true)
  (false)
  (null)
] @keyword

(number_literal) @number
