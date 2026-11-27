; Nix, after tree-sitter-nix's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-nix), modified for OxIDE's first-match rule
; (specific patterns first; upstream's generic `(identifier) @variable`
; and `@property` dropped) and IntelliJ's colours: attribute names
; (bindings, `inherit`, selections) as properties, functions applied,
; built-ins, `true`/`false`/`null` as keywords, paths and URIs as strings,
; `${ }` in the keyword colour, operators plain.

(comment) @comment

[
  "if"
  "then"
  "else"
  "let"
  "inherit"
  "in"
  "rec"
  "with"
  "assert"
  "or"
] @keyword

((identifier) @keyword
  (#match? @keyword "^(true|false|null)$"))
((identifier) @variable.builtin
  (#match? @variable.builtin "^(builtins|__currentSystem|__currentTime|__langVersion|__nixPath|__nixVersion|__storeDir)$"))

; Functions applied: `f x`, `lib.mkIf x`; built-ins first
((apply_expression
  function: (variable_expression
    (identifier) @function.builtin))
  (#match? @function.builtin "^(abort|baseNameOf|derivation|dirOf|fetchGit|fetchTarball|fetchTree|fetchurl|fromTOML|import|isNull|map|placeholder|removeAttrs|scopedImport|throw|toString)$"))
(apply_expression
  function: (variable_expression
    (identifier) @function))
(apply_expression
  function: (select_expression
    attrpath: (attrpath
      attr: (identifier) @function .)))

; Attribute names
(binding
  attrpath: (attrpath
    (identifier) @property))
(inherited_attrs
  attr: (identifier) @property)
(select_expression
  attrpath: (attrpath
    (identifier) @property))
(has_attr_expression
  (attrpath
    (identifier) @property))

; `{ pkgs, lib ? null, ... }:` and `x:`
(formal
  name: (identifier) @variable.parameter)
(function_expression
  universal: (identifier) @variable.parameter)
(ellipses) @keyword

[
  (integer_expression)
  (float_expression)
] @number

(interpolation
  "${" @punctuation.special
  "}" @punctuation.special)
(escape_sequence) @string.escape
(dollar_escape) @string.escape

[
  (string_fragment)
  (path_fragment)
  (hpath_expression)
  (spath_expression)
  (uri_expression)
] @string
(string_expression
  "\"" @string)
(indented_string_expression
  "''" @string)
