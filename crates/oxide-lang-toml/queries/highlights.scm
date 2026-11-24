; TOML highlighting, after tree-sitter-toml-ng's `queries/highlights.scm`
; (MIT, LICENSE-tree-sitter-toml-ng), modified: ordered for OxIDE's
; first-match rule (keys before tables, the key itself rather than its
; whole pair), table names as keywords as IntelliJ shows them.

(comment) @comment

; A pair's key.
(pair
  (bare_key) @property)
(pair
  (dotted_key
    (bare_key) @property))
(pair
  (quoted_key) @property)
(pair
  (dotted_key
    (quoted_key) @property))

; `[table]` and `[[array]]` names.
(table
  [(bare_key) (dotted_key) (quoted_key)] @keyword)
(table_array_element
  [(bare_key) (dotted_key) (quoted_key)] @keyword)

(boolean) @boolean

(string) @string

[
  (integer)
  (float)
] @number

[
  (offset_date_time)
  (local_date_time)
  (local_date)
  (local_time)
] @number
