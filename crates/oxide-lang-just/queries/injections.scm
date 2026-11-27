; Recipe bodies and backtick commands are Bash, after tree-sitter-just's
; Helix `injections.scm` (Apache-2.0, LICENSE-tree-sitter-just), modified:
; only its global default (a recipe with its own `#!` line is left as
; text; `set shell` to another shell isn't followed).

(recipe_body
  !shebang
  (#set! injection.language "bash")
  (#set! injection.include-children)) @injection.content

(external_command
  (command_body) @injection.content
  (#set! injection.language "bash"))
