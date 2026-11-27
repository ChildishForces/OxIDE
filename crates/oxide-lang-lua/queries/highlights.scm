; Lua, after tree-sitter-lua's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-lua), modified for OxIDE's first-match rule
; (specific patterns first; upstream's generic `(identifier) @variable`
; dropped) and IntelliJ's colours: every keyword (`and`, `nil`, `self`
; too) in the keyword colour, LuaLS's `---` doc comments as documentation,
; fields and table keys as fields, operators plain.

((comment) @comment.documentation
  (#match? @comment.documentation "^---"))
(comment) @comment
(hash_bang_line) @comment

[
  "return"
  "goto"
  "in"
  "local"
  "global"
  "do"
  "end"
  "while"
  "repeat"
  "until"
  "if"
  "then"
  "elseif"
  "else"
  "for"
  "function"
  "and"
  "not"
  "or"
] @keyword

(break_statement) @keyword
(nil) @keyword
[
  (false)
  (true)
] @keyword

((identifier) @keyword
  (#eq? @keyword "self"))

(label_statement
  (identifier) @label)
(goto_statement
  (identifier) @label)

; `<const>`, `<close>`
(attribute
  (identifier) @annotation)

; Definitions: `function M.name()`, `function obj:name()`, `local function
; name()`, `name = function() … end`, `{ name = function() … end }`
(function_declaration
  name: (method_index_expression
    method: (identifier) @function))
(function_declaration
  name: (dot_index_expression
    field: (identifier) @function))
(function_declaration
  name: (identifier) @function)
(assignment_statement
  (variable_list
    .
    name: [
      (identifier) @function
      (dot_index_expression
        field: (identifier) @function)
    ])
  (expression_list
    .
    value: (function_definition)))
(field
  name: (identifier) @function
  value: (function_definition))

; Calls: built-ins, methods, functions
(function_call
  name: (identifier) @function.builtin
  (#match? @function.builtin "^(assert|collectgarbage|dofile|error|getfenv|getmetatable|ipairs|load|loadfile|loadstring|module|next|pairs|pcall|print|rawequal|rawget|rawlen|rawset|require|select|setfenv|setmetatable|tonumber|tostring|type|unpack|xpcall|warn)$"))
(function_call
  name: (method_index_expression
    method: (identifier) @function.method))
(function_call
  name: (dot_index_expression
    field: (identifier) @function))
(function_call
  name: (identifier) @function)

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z_0-9]+$"))
(vararg_expression) @constant

(field
  name: (identifier) @field)
(dot_index_expression
  field: (identifier) @field)

(parameters
  (identifier) @variable.parameter)

(number) @number
(escape_sequence) @string.escape
(string) @string
