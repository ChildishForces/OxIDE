; Python, after tree-sitter-python's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-python), modified for OxIDE's first-match rule
; (specific patterns first; upstream's generic `(identifier) @variable`
; dropped) and PyCharm's colours: decorators as annotations, `self` and
; `cls` as keywords, docstrings as doc comments, operators plain.

(comment) @comment

; Docstrings: a string alone as a module's, class's or function's first
; statement.
(module
  .
  (expression_statement
    (string) @comment.documentation))
(class_definition
  body: (block
    .
    (expression_statement
      (string) @comment.documentation)))
(function_definition
  body: (block
    .
    (expression_statement
      (string) @comment.documentation)))

; Decorators
(decorator
  (identifier) @annotation)
(decorator
  (attribute
    attribute: (identifier) @annotation))
(decorator
  (call
    function: (identifier) @annotation))
(decorator
  "@" @annotation)

; Definitions
(function_definition
  name: (identifier) @function)
(class_definition
  name: (identifier) @type)

; Calls: builtins, methods, functions
((call
  function: (identifier) @function.builtin)
  (#match? @function.builtin "^(abs|all|any|ascii|bin|bool|breakpoint|bytearray|bytes|callable|chr|classmethod|compile|complex|delattr|dict|dir|divmod|enumerate|eval|exec|filter|float|format|frozenset|getattr|globals|hasattr|hash|help|hex|id|input|int|isinstance|issubclass|iter|len|list|locals|map|max|memoryview|min|next|object|oct|open|ord|pow|print|property|range|repr|reversed|round|set|setattr|slice|sorted|staticmethod|str|sum|super|tuple|type|vars|zip|__import__)$"))
(call
  function: (attribute
    attribute: (identifier) @function.method))
((call
  function: (identifier) @type)
  (#match? @type "^[A-Z]"))
(call
  function: (identifier) @function)

((identifier) @keyword
  (#match? @keyword "^(self|cls)$"))
((identifier) @constant
  (#match? @constant "^[A-Z][A-Z_0-9]+$"))

(type
  (identifier) @type)
(attribute
  attribute: (identifier) @property)
(keyword_argument
  name: (identifier) @variable.parameter)

[
  (none)
  (true)
  (false)
] @keyword

[
  (integer)
  (float)
] @number

(escape_sequence) @string.escape

(interpolation
  "{" @punctuation.special
  "}" @punctuation.special)

(string) @string

[
  "and"
  "in"
  "is"
  "not"
  "or"
  "is not"
  "not in"
  "as"
  "assert"
  "async"
  "await"
  "break"
  "class"
  "continue"
  "def"
  "del"
  "elif"
  "else"
  "except"
  "exec"
  "finally"
  "for"
  "from"
  "global"
  "if"
  "import"
  "lambda"
  "nonlocal"
  "pass"
  "print"
  "raise"
  "return"
  "try"
  "while"
  "with"
  "yield"
  "match"
  "case"
  "type"
] @keyword
