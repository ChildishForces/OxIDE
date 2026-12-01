# OxIDE's terminal (D-861): zsh reads its startup files from here (ZDOTDIR),
# and each reads the user's own. See source-original.zsh.
OXIDE_ZSH_FILE=.zshenv
builtin source "$ZDOTDIR/source-original.zsh"
