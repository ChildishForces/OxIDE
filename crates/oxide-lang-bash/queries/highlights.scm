; Shell highlighting, after tree-sitter-bash's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-bash), modified for OxIDE's first-match rule
; and IntelliJ's Shell Script colours: keywords and the brackets of
; substitutions as keywords, variables purple, function names yellow,
; commands and operators plain.

(comment) @comment

; Variables: `$NAME`, `${NAME…}`, assignments' names, `$@` `$?`.
(simple_expansion) @property
(expansion
  [
    "${"
    "}"
  ] @punctuation.special)
(variable_name) @property
(special_variable_name) @property

; `$(…)`, `` `…` ``, `<(…)`, `$((…))`.
(command_substitution
  [
    "$("
    ")"
    "`"
  ] @punctuation.special)
(process_substitution
  [
    "<("
    ">("
    ")"
  ] @punctuation.special)
(arithmetic_expansion
  [
    "$(("
    "))"
  ] @punctuation.special)

(function_definition
  name: (word) @function)

[
  (string)
  (raw_string)
  (ansi_c_string)
  (translated_string)
  (heredoc_body)
  (heredoc_start)
  (heredoc_end)
] @string

[
  (number)
  (file_descriptor)
] @number

[
  "case"
  "do"
  "done"
  "elif"
  "else"
  "esac"
  "export"
  "fi"
  "for"
  "function"
  "if"
  "in"
  "select"
  "then"
  "unset"
  "until"
  "while"
  "declare"
  "local"
  "readonly"
  "typeset"
] @keyword

; Builtins that change the shell, as IntelliJ's: keywords too.
(command
  name: (command_name
    (word) @keyword)
  (#match? @keyword "^(source|\\.|return|exit|break|continue|shift|eval|exec|trap|set|shopt)$"))
