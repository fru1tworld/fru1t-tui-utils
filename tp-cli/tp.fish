# `builtin cd` skips fish's own directory history, so the previous directory
# for `tp -` is tracked here on every PWD change.
set -q __tp_pwd; or set -g __tp_pwd $PWD

function __tp_track_pwd --on-variable PWD
    test "$PWD" = "$__tp_pwd"; and return
    set -g __tp_oldpwd $__tp_pwd
    set -g __tp_pwd $PWD
end

function tp
    if test (count $argv) -eq 1; and test "$argv[1]" = -
        if not set -q __tp_oldpwd
            echo "tp: no previous directory" >&2
            return 1
        end
        builtin cd -- $__tp_oldpwd
        return
    end

    set -l output (tp-cli $argv)
    or return

    if string match -q '__TP_CD__:*' -- $output
        builtin cd -- (string replace '__TP_CD__:' '' -- $output)
    else
        string join \n -- $output
    end
end

# Candidates come from `tp-cli --complete`
complete -c tp -f -a '(tp-cli --complete (commandline -opc)[2..] (commandline -ct) 2>/dev/null)'
