; justfiles, after tree-sitter-just's Helix `highlights.scm` (Apache-2.0,
; LICENSE-tree-sitter-just), modified: OxIDE's capture names and
; first-match order; recipes as functions, variables as constants
; (Makefile's colours), punctuation plain. Recipe bodies are Bash
; (injections.scm).

(comment) @comment

(shebang) @comment

(numeric_error) @error

[
  "export"
  "import"
  "mod"
  "alias"
  "set"
  "shell"
  "if"
  "else"
] @keyword

(setting
  left: (identifier) @keyword)

(attribute
  (identifier) @attribute)

(recipe_header
  name: (identifier) @function)

(dependency
  name: (identifier) @function)

(dependency_expression
  name: (identifier) @function)

(function_call
  name: (identifier) @function.builtin)

(module
  name: (identifier) @module)

(alias
  left: (identifier) @constant)

(assignment
  left: (identifier) @constant)

(value
  (identifier) @constant)

(boolean) @constant.builtin

(escape_sequence) @string.escape

[
  (string)
  (external_command)
] @string

[
  "{{"
  "}}"
  "`"
  "```"
] @punctuation.special
