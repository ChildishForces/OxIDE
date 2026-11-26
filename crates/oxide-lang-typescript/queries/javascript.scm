; JavaScript, shared by every grammar here (JS and JSX, TS, TSX).
; Adapted from tree-sitter-javascript 0.25.0's highlights.scm and
; highlights-params.scm (MIT; see LICENSE-tree-sitter-javascript).
; Modified for OxIDE's rule that the first pattern capturing a node wins:
; literals, keywords and definitions first, then calls, builtins and
; constants, then properties and parameters, and plain identifiers last
; (upstream puts `(identifier) @variable` first); `#is-not? local`
; dropped.

; Literals
;---------

(comment) @comment
(hash_bang_line) @comment

(template_substitution
  "${" @punctuation.special
  "}" @punctuation.special)

[
  (string)
  (template_string)
] @string

(escape_sequence) @string.escape
(regex) @string.special
(number) @number

[
  (true)
  (false)
] @boolean

[
  (null)
  (undefined)
] @constant.builtin

(this) @variable.builtin
(super) @variable.builtin

; Keywords
;---------

[
  "as"
  "async"
  "await"
  "break"
  "case"
  "catch"
  "class"
  "const"
  "continue"
  "debugger"
  "default"
  "delete"
  "do"
  "else"
  "export"
  "extends"
  "finally"
  "for"
  "from"
  "function"
  "get"
  "if"
  "import"
  "in"
  "instanceof"
  "let"
  "new"
  "of"
  "return"
  "set"
  "static"
  "switch"
  "target"
  "throw"
  "try"
  "typeof"
  "var"
  "void"
  "while"
  "with"
  "yield"
] @keyword

; Definitions
;------------

(class_declaration
  name: (_) @type)
(class
  name: (_) @type)

(function_expression
  name: (identifier) @function)
(function_declaration
  name: (identifier) @function)
(generator_function_declaration
  name: (identifier) @function)
(method_definition
  name: (property_identifier) @function.method)
(method_definition
  name: (private_property_identifier) @function.method)

(pair
  key: (property_identifier) @function.method
  value: [(function_expression) (arrow_function)])

(assignment_expression
  left: (member_expression
    property: (property_identifier) @function.method)
  right: [(function_expression) (arrow_function)])

(variable_declarator
  name: (identifier) @function
  value: [(function_expression) (arrow_function)])

(assignment_expression
  left: (identifier) @function
  right: [(function_expression) (arrow_function)])

; Calls
;------

(call_expression
  function: (identifier) @function)

(call_expression
  function: (member_expression
    property: [(property_identifier) (private_property_identifier)] @function.method))

(new_expression
  constructor: (identifier) @constructor)

; Builtins and constants
;-----------------------

((identifier) @variable.builtin
 (#match? @variable.builtin "^(arguments|module|console|window|document|globalThis)$"))

((identifier) @function.builtin
 (#eq? @function.builtin "require"))

([
    (identifier)
    (shorthand_property_identifier)
    (shorthand_property_identifier_pattern)
 ] @constant
 (#match? @constant "^[A-Z_][A-Z\\d_]+$"))

((identifier) @constructor
 (#match? @constructor "^[A-Z]"))

(statement_identifier) @label

; Parameters
;-----------

(arrow_function
  parameter: (identifier) @variable.parameter)

; Properties
;-----------

[
  (property_identifier)
  (private_property_identifier)
  (shorthand_property_identifier)
] @property

; Tokens
;-------

[
  ";"
  (optional_chain)
  "."
  ","
] @punctuation.delimiter

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

[
  "-" "--" "-=" "+" "++" "+=" "*" "*=" "**" "**=" "/" "/=" "%" "%="
  "<" "<=" "<<" "<<=" "=" "==" "===" "!" "!=" "!==" "=>" ">" ">="
  ">>" ">>=" ">>>" ">>>=" "~" "^" "&" "|" "^=" "&=" "|=" "&&" "||"
  "??" "&&=" "||=" "??="
] @operator

; Variables, last
;----------------

(identifier) @variable
