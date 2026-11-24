; YAML highlighting, after tree-sitter-yaml's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-yaml), modified: keys first (OxIDE's
; first-match rule; upstream lists strings first, for Neovim's last-match
; one), punctuation left plain.

(comment) @comment

; Mapping keys.
(block_mapping_pair
  key: (flow_node
    [
      (double_quote_scalar)
      (single_quote_scalar)
    ] @property))
(block_mapping_pair
  key: (flow_node
    (plain_scalar
      (string_scalar) @property)))
(flow_mapping
  (_
    key: (flow_node
      [
        (double_quote_scalar)
        (single_quote_scalar)
      ] @property)))
(flow_mapping
  (_
    key: (flow_node
      (plain_scalar
        (string_scalar) @property))))

(boolean_scalar) @boolean

(null_scalar) @constant.builtin

[
  (double_quote_scalar)
  (single_quote_scalar)
  (block_scalar)
  (string_scalar)
] @string

[
  (integer_scalar)
  (float_scalar)
] @number

[
  (anchor_name)
  (alias_name)
] @label

(tag) @type

[
  (yaml_directive)
  (tag_directive)
  (reserved_directive)
] @attribute

(escape_sequence) @escape
