# OxIDE's terminal (D-861): read the user's own startup file
# $OXIDE_ZSH_FILE from their ZDOTDIR (else HOME), with ZDOTDIR theirs
# while it runs, and note it if the file changed it.
#
# Follows IntelliJ IDEA Community's zdotdir/source-original.zsh, Copyright
# 2000-2025 JetBrains s.r.o., licensed under the Apache License, Version
# 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Modified by OxIDE
# (names).

__oxide_file="${OXIDE_ORIGINAL_ZDOTDIR:-$HOME}/$OXIDE_ZSH_FILE"
if [[ -f "$__oxide_file" && "$ZDOTDIR" != "${OXIDE_ORIGINAL_ZDOTDIR:-$HOME}" ]]; then
  __oxide_zdotdir="$ZDOTDIR"
  if [[ -n "${OXIDE_ORIGINAL_ZDOTDIR-}" ]]; then
    ZDOTDIR="$OXIDE_ORIGINAL_ZDOTDIR"
  else
    builtin unset ZDOTDIR
  fi
  builtin source "$__oxide_file"
  if [[ -n "${ZDOTDIR-}" ]]; then
    OXIDE_ORIGINAL_ZDOTDIR="$ZDOTDIR"
  else
    builtin unset OXIDE_ORIGINAL_ZDOTDIR
  fi
  ZDOTDIR="$__oxide_zdotdir"
fi
builtin unset __oxide_file __oxide_zdotdir OXIDE_ZSH_FILE
