# OxIDE's terminal: a tab's own command history (D-861), for fish.
#
# Sourced by `fish --init-command`, after the user's configuration: gives
# the tab the history file OxIDE keeps for it ($OXIDE_COMMAND_HISTFILE),
# a command per line as `string escape` writes it. fish keeps its history
# by session name, not file, so a restored tab's commands are read into an
# unsaved session (`fish_history` empty) and each command is added to the
# shared session too. IntelliJ keeps a tab's history for bash only; this
# is OxIDE's.

if set -q OXIDE_COMMAND_HISTFILE
    set -g __oxide_histfile $OXIDE_COMMAND_HISTFILE
    set -e OXIDE_COMMAND_HISTFILE
    # The shared session, as the configuration left it (theirs wins); none
    # (history not saved) or private mode: no tab file either.
    set -g __oxide_shared_history fish
    if set -q fish_history
        set __oxide_shared_history $fish_history
    end
    if test "$__oxide_shared_history" = default
        set __oxide_shared_history fish
    end
    if test -n "$__oxide_shared_history"; and test -z "$fish_private_mode"
        # `history append` came with fish 4.0: older ones keep the shared
        # history in every tab.
        if test -s $__oxide_histfile; and string match -qr '^([4-9]|[1-9][0-9])\.' -- $version
            set -l commands
            while read -l line
                set -a commands (string unescape -- $line | string collect)
            end <$__oxide_histfile
            set -g fish_history ''
            builtin history append -- $commands
            set -g __oxide_history_restored 1
        else if not test -s $__oxide_histfile
            # A new tab starts from the shared history, as IntelliJ's do.
            set -l shared (builtin history search --reverse --null | string split0)
            if set -q shared[1]
                string escape -- $shared >$__oxide_histfile
            end
        end
        function __oxide_history --on-event fish_postexec
            set -l command (string trim --right --chars ' ' -- $argv[1] | string collect)
            test -n "$command"; or return
            # What fish leaves out of its history, left out here too.
            if functions -q fish_should_add_to_history
                fish_should_add_to_history $command; or return
            else if string match -q ' *' -- $command
                return
            end
            string escape -- $command >>$__oxide_histfile
            if set -q __oxide_history_restored
                set -g fish_history $__oxide_shared_history
                builtin history append -- $command
                set -g fish_history ''
            end
        end
    end
end

# Command blocks (S21, IntelliJ's separators between commands): before
# each prompt after a command, the command's exit status, in a title OxIDE
# keeps for itself (OSC 2 `OXIDE_CMD;<status>;1`); the first prompt's
# status is empty. Previous/Next Command and the lines between commands
# come from these.
set -g __oxide_mark_status ''
set -g __oxide_mark_ran 1
function __oxide_mark_postexec --on-event fish_postexec
    set -g __oxide_mark_status $status
    set -g __oxide_mark_ran 1
end
function __oxide_mark_prompt --on-event fish_prompt
    if set -q __oxide_mark_ran
        printf '\e]2;OXIDE_CMD;%s;1\a' $__oxide_mark_status
        set -e __oxide_mark_ran
    end
end
