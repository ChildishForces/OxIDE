; reStructuredText highlights for OxIDE (D-530): our own (tree-sitter-rst,
; MIT, ships none), in the markup colours Markdown uses: titles bold,
; emphasis and strong, literals as code, links and references, directives
; and roles as keywords, fields and labels, comments.

(comment) @comment

(title) @markup.heading
(section "adornment" @punctuation.special)
(transition) @punctuation.special

(emphasis) @markup.italic
(strong) @markup.strong
(literal) @markup.raw
(literal_block) @markup.raw
(doctest_block) @markup.raw
(interpreted_text) @markup.raw

(directive
  name: (type) @keyword)
(directive "::" @keyword)
(role) @keyword
(substitution_definition (substitution) @constant)
(substitution_reference) @constant

(standalone_hyperlink) @markup.link.url
(reference) @markup.link
(link) @markup.link.url
(target
  name: (name) @label)
(inline_target) @label
(footnote_reference) @label
(citation_reference) @label
(footnote
  name: (label) @label)
(citation
  name: (label) @label)

(field_name) @property
(term) @markup.strong
(classifier) @type
(attribution) @markup.italic

"bullet" @punctuation.special
