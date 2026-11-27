; A recipe's shell lines are Bash (OxIDE's, after Helix's and
; nvim-treesitter's Makefile injections).
((shell_text) @injection.content
  (#set! injection.language "bash"))
