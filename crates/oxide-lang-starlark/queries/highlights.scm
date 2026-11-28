; Starlark highlights for OxIDE (D-530): OxIDE's Python query (itself after
; tree-sitter-python's, MIT, LICENSE-tree-sitter-python), modified for
; Starlark's grammar (tree-sitter-starlark, MIT: no classes, `try` or
; imports) and Bazel: `load` as a keyword, Starlark's and Bazel's built-ins
; (`glob`, `select`, `rule`, `bazel_dep`…) as built-in functions.

(comment) @comment

; Docstrings: a string alone as a file's or function's first statement.
(module
  .
  (expression_statement
    (string) @comment.documentation))
(function_definition
  body: (block
    .
    (expression_statement
      (string) @comment.documentation)))

(function_definition
  name: (identifier) @function)

; Calls: `load`, built-ins, methods, functions; rules (`cc_library(...)`)
; are calls.
((call
  function: (identifier) @keyword)
  (#eq? @keyword "load"))
((call
  function: (identifier) @function.builtin)
  (#match? @function.builtin "^(abs|all|any|bool|dict|dir|enumerate|fail|float|getattr|hasattr|hash|int|len|list|max|min|print|range|repr|reversed|sorted|str|tuple|type|zip|select|glob|package|package_group|exports_files|licenses|workspace|depset|struct|provider|rule|aspect|repository_rule|module_extension|tag_class|existing_rule|existing_rules|module|bazel_dep|use_extension|use_repo|use_repo_rule|register_toolchains|register_execution_platforms|archive_override|git_override|local_path_override|single_version_override|Label|config_setting|filegroup|genrule|alias|test_suite)$"))
(call
  function: (attribute
    attribute: (identifier) @function.method))
(call
  function: (identifier) @function)

((identifier) @constant
  (#match? @constant "^[A-Z][A-Z_0-9]+$"))
((identifier) @keyword
  (#match? @keyword "^(native|attr|ctx)$"))

(attribute
  attribute: (identifier) @property)
(keyword_argument
  name: (identifier) @variable.parameter)
(parameters
  (identifier) @variable.parameter)
(default_parameter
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
  "not"
  "or"
  "not in"
  "as"
  "break"
  "continue"
  "def"
  "del"
  "elif"
  "else"
  "for"
  "if"
  "lambda"
  "pass"
  "return"
  "while"
  "with"
  "match"
  "case"
] @keyword
