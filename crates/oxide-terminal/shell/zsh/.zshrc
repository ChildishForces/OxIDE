# OxIDE's terminal: a tab's own command history (D-861), for zsh.
#
# zsh reads its startup files from here (ZDOTDIR); this reads the user's
# .zshrc, gives ZDOTDIR back (so .zlogin and later shells are theirs), then
# gives the tab the history file OxIDE keeps for it
# ($OXIDE_COMMAND_HISTFILE). The ZDOTDIR way in follows IntelliJ IDEA
# Community's zdotdir/.zshrc, Copyright 2000-2025 JetBrains s.r.o.,
# licensed under the Apache License, Version 2.0
# (http://www.apache.org/licenses/LICENSE-2.0). Modified by OxIDE: the
# tab's own history (IntelliJ keeps one for bash only).

# /etc/zshrc (macOS) set HISTFILE in ZDOTDIR, which was this folder.
if [[ "$HISTFILE" == "$ZDOTDIR/.zsh_history" ]]; then
  HISTFILE="${OXIDE_ORIGINAL_ZDOTDIR:-$HOME}/.zsh_history"
fi
OXIDE_ZSH_FILE=.zshrc
builtin source "$ZDOTDIR/source-original.zsh"
if [[ -n "${OXIDE_ORIGINAL_ZDOTDIR-}" ]]; then
  ZDOTDIR="$OXIDE_ORIGINAL_ZDOTDIR"
else
  builtin unset ZDOTDIR
fi
builtin unset OXIDE_ORIGINAL_ZDOTDIR

__oxide_histfile="${OXIDE_COMMAND_HISTFILE-}"
builtin unset OXIDE_COMMAND_HISTFILE
# The shell's own history file, as the startup files left it (theirs wins):
# it keeps getting every command. None, or nothing saved: no tab file.
__oxide_shared_histfile="${HISTFILE-}"
if [[ -n "$__oxide_histfile" && -n "$__oxide_shared_histfile" ]] && (( ${SAVEHIST:-0} > 0 )) \
    && builtin zmodload zsh/parameter 2>/dev/null; then
  builtin zmodload zsh/datetime 2>/dev/null
  # A restored tab: zsh reads its own file, after this, not the shared one.
  [[ -s "$__oxide_histfile" ]] && HISTFILE="$__oxide_histfile"
  __oxide_history_first=1
  __oxide_history_last=
  __oxide_history() {
    if [[ -n "${__oxide_history_first-}" ]]; then
      builtin unset __oxide_history_first
      HISTFILE="$__oxide_shared_histfile"
      # A new tab starts from the shared history, as IntelliJ's do.
      [[ -s "$__oxide_histfile" ]] || builtin fc -W "$__oxide_histfile"
    elif [[ "$HISTCMD" != "$__oxide_history_last" ]]; then
      # The command just run (HISTCMD is the next one's number), written as
      # zsh writes its own: a backslash before each new line.
      local entry="${history[$(( HISTCMD - 1 ))]-}" nl=$'\n'
      if [[ -n "$entry" && ! ( -o histignorespace && "$entry" == " "* ) ]]; then
        entry="${entry//$nl/\\$nl}"
        if [[ -o extendedhistory || -o sharehistory ]] && [[ -n "${EPOCHSECONDS-}" ]]; then
          entry=": ${EPOCHSECONDS}:0;$entry"
        fi
        builtin print -r -- "$entry" >> "$__oxide_histfile"
      fi
    fi
    __oxide_history_last="$HISTCMD"
  }
  builtin autoload -Uz add-zsh-hook
  add-zsh-hook precmd __oxide_history
fi

# Command blocks (S21, IntelliJ's separators between commands): before
# each prompt after a command, the command's exit status, in a title OxIDE
# keeps for itself (OSC 2 `OXIDE_CMD;<status>;1`); the first prompt's
# status is empty. Previous/Next Command and the lines between commands
# come from these.
__oxide_mark_ran=
__oxide_mark_preexec() { __oxide_mark_ran=1 }
__oxide_mark_precmd() {
  local status_=$?
  if [[ -n "$__oxide_mark_ran" ]]; then
    builtin printf '\e]2;OXIDE_CMD;%s;1\a' "$status_"
  elif [[ -z "${__oxide_mark_seen-}" ]]; then
    builtin printf '\e]2;OXIDE_CMD;;1\a'
  fi
  __oxide_mark_seen=1
  __oxide_mark_ran=
  # The status given back, for the hooks after this one (prompt themes).
  return $status_
}
# First, so it sees the command's status.
precmd_functions=(__oxide_mark_precmd ${precmd_functions[@]})
preexec_functions+=(__oxide_mark_preexec)
