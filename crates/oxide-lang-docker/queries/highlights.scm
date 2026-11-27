; Dockerfiles and Containerfiles, after tree-sitter-containerfile's
; `queries/highlights.scm` (MIT, LICENSE-tree-sitter-containerfile),
; modified: OxIDE's capture names; `@spell` dropped. `RUN` bodies are
; Bash (injections.scm).

(comment) @comment

[
  "FROM"
  "AS"
  "RUN"
  "CMD"
  "LABEL"
  "EXPOSE"
  "ENV"
  "ADD"
  "COPY"
  "ENTRYPOINT"
  "VOLUME"
  "USER"
  "WORKDIR"
  "ARG"
  "ONBUILD"
  "STOPSIGNAL"
  "HEALTHCHECK"
  "SHELL"
  "MAINTAINER"
  "CROSS_BUILD"
] @keyword

(image_spec
  (image_tag
    ":" @punctuation.special)
  (image_digest
    "@" @punctuation.special))

(image_alias) @type

(escape_sequence) @string.escape

[
  (double_quoted_string)
  (single_quoted_string)
  (json_string)
] @string

[
  (heredoc_marker)
  (heredoc_end)
] @label

(heredoc_block) @string

(expansion
  [
    "$"
    "{"
    "}"
  ] @punctuation.special)

(expansion_operator) @operator

((variable) @constant
  (#match? @constant "^[A-Z][A-Z_0-9]*$"))

(arg_pair
  name: (unquoted_string) @property)

(env_pair
  name: (unquoted_string) @property)

(label_pair
  key: (_) @property)

(param
  name: (_) @property)

(mount_param
  name: (_) @property)

(mount_param_param) @property

(expose_port) @number
