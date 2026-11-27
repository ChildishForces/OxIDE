; HTML, after tree-sitter-html's `queries/highlights.scm` (MIT,
; LICENSE-tree-sitter-html), modified: IntelliJ's colours (tags in the tag
; colour, attribute names plain, values as strings), entities as escapes,
; brackets plain. `<script>` and `<style>` are JavaScript and CSS
; (injections.scm).

(comment) @comment

(doctype) @keyword

(tag_name) @tag

(erroneous_end_tag_name) @error

(attribute_value) @string

(entity) @string.escape
