; Rust injections for OxIDE (D-080).
;
; The macro rules are tree-sitter-rust 0.24.2 queries/injections.scm
; Copyright (c) 2017 Maxim Sokolov and tree-sitter contributors, MIT licence
; (see LICENSE-tree-sitter-rust next to this file). Modified by OxIDE: doc
; comments added.

; Code inside macro calls and macro_rules! is parsed as Rust.
((macro_invocation
  (token_tree) @injection.content)
 (#set! injection.language "rust")
 (#set! injection.include-children))

((macro_rule
  (token_tree) @injection.content)
 (#set! injection.language "rust")
 (#set! injection.include-children))

; Doc comments are Markdown. Consecutive `///` (or `//!`) lines are one
; document; the `///` markers are left out.
((line_comment
  doc: (doc_comment) @injection.content)
 (#set! injection.language "markdown")
 (#set! injection.combined))

((block_comment
  doc: (doc_comment) @injection.content)
 (#set! injection.language "markdown"))

; The pattern given to `Regex::new` (and `RegexBuilder::new`, `RegexSet`'s),
; as a regular expression (D-531).
((call_expression
  function: (scoped_identifier
    path: (_) @_type
    name: (identifier) @_new)
  arguments: (arguments
    .
    [
      (string_literal (string_content) @injection.content)
      (raw_string_literal (string_content) @injection.content)
    ]))
  (#match? @_type "(^|::)(Regex|RegexBuilder|bytes::Regex)$")
  (#eq? @_new "new")
  (#set! injection.language "regex"))
