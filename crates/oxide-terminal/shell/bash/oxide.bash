# OxIDE's terminal: a tab's own command history (D-861), for bash.
#
# Started as `bash --rcfile <this>`: it reads the startup files bash would
# have read, then gives the tab the history file OxIDE keeps for it
# ($OXIDE_COMMAND_HISTFILE). The way in (an rc file that reads the user's,
# a login shell said through the environment, HISTFILE pointed at the
# tab's file) follows IntelliJ IDEA Community's bash-integration.bash,
# Copyright 2000-2025 JetBrains s.r.o., licensed under the Apache License,
# Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Modified by
# OxIDE: commands are written to the tab's file as they run (not on exit,
# which a closed tab's hang-up skips), and the shell's own history file
# keeps getting every command.

if [ -n "${OXIDE_LOGIN_SHELL-}" ]; then
  unset OXIDE_LOGIN_SHELL
  # As an interactive login shell: /etc/profile, then the first of these.
  if [ -f /etc/profile ]; then . /etc/profile; fi
  if [ -f ~/.bash_profile ]; then . ~/.bash_profile
  elif [ -f ~/.bash_login ]; then . ~/.bash_login
  elif [ -f ~/.profile ]; then . ~/.profile
  fi
else
  if [ -f ~/.bashrc ]; then . ~/.bashrc; fi
fi

__oxide_histfile=${OXIDE_COMMAND_HISTFILE-}
unset OXIDE_COMMAND_HISTFILE
# The shell's own history file, as the startup files left it (theirs wins):
# it keeps getting every command. None (history not saved): none either.
__oxide_shared_histfile=${HISTFILE-}
if [ -n "$__oxide_histfile" ] && [ -n "$__oxide_shared_histfile" ]; then
  # A restored tab: bash reads its own file, after this, not the shared one.
  if [ -s "$__oxide_histfile" ]; then
    HISTFILE=$__oxide_histfile
    __oxide_history_restored=1
  fi
  __oxide_history_first=1
  __oxide_history_last=
  __oxide_history() {
    local status=$? entry number
    entry=$(HISTTIMEFORMAT= builtin history 1)
    entry=${entry#"${entry%%[! ]*}"}
    number=${entry%%[!0-9]*}
    if [ -n "${__oxide_history_first-}" ]; then
      unset __oxide_history_first
      HISTFILE=$__oxide_shared_histfile
      if [ -n "${__oxide_history_restored-}" ]; then
        # On exit, add this session's commands to the shared file rather
        # than write this tab's list over it.
        builtin shopt -s histappend
      else
        # A new tab starts from the shared history, as IntelliJ's do.
        builtin history -w "$__oxide_histfile"
      fi
    elif [ -n "$number" ] && [ "$number" != "$__oxide_history_last" ]; then
      builtin printf '%s\n' "${entry#"$number"  }" >> "$__oxide_histfile"
    fi
    __oxide_history_last=$number
    return $status
  }
  PROMPT_COMMAND="__oxide_history${PROMPT_COMMAND:+; $PROMPT_COMMAND}"
fi
