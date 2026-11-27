; The HTML part every component format shares, as HTML's (oxide-lang-html,
; after tree-sitter-html, MIT): tags in the tag colour, attribute names
; plain, values as strings. Each format's own patterns come first.

(comment) @comment

(doctype) @keyword

(tag_name) @tag

(erroneous_end_tag_name) @error

(attribute_value) @string
