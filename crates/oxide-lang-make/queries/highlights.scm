; Makefiles, after tree-sitter-make's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-make), modified: OxIDE's first-match order and
; capture names; targets as functions (IntelliJ's), text left plain
; (recipes are Bash, injections.scm); punctuation plain.

(comment) @comment

; Special targets, then the rest.
((targets
  (word) @keyword)
  (#match? @keyword "^\\.(PHONY|SUFFIXES|DEFAULT|PRECIOUS|INTERMEDIATE|SECONDARY|SECONDEXPANSION|DELETE_ON_ERROR|IGNORE|LOW_RESOLUTION_TIME|SILENT|EXPORT_ALL_VARIABLES|NOTPARALLEL|ONESHELL|POSIX)$"))

(targets
  (word) @function)

[
  "ifeq"
  "ifneq"
  "ifdef"
  "ifndef"
  "else"
  "endif"
  "if"
  "or"
  "and"
  "foreach"
  "define"
  "endef"
  "vpath"
  "undefine"
  "export"
  "unexport"
  "override"
  "private"
  "include"
  "sinclude"
  "-include"
] @keyword

[
  "subst"
  "patsubst"
  "strip"
  "findstring"
  "filter"
  "filter-out"
  "sort"
  "word"
  "words"
  "wordlist"
  "firstword"
  "lastword"
  "dir"
  "notdir"
  "suffix"
  "basename"
  "addsuffix"
  "addprefix"
  "join"
  "wildcard"
  "realpath"
  "abspath"
  "call"
  "eval"
  "file"
  "value"
  "shell"
  "error"
  "warning"
  "info"
] @function.builtin

[
  "$"
  "$$"
] @punctuation.special

(automatic_variable) @constant

(variable_assignment
  name: (word) @constant)

(variable_reference
  (word) @constant)

(string) @string
