# Bash completion for motd-rs, installed as
# /usr/share/bash-completion/completions/motd-rs. It uses no helper of the
# bash-completion package, so a plain "source" of this file works too.
# tests/packaging.rs compares it with --help.

_motd_rs() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=
    ((COMP_CWORD > 0)) && prev=${COMP_WORDS[COMP_CWORD - 1]}
    # Bash splits "--color=al" into three words: "--color", "=" and "al".
    if [[ $cur == = ]]; then
        cur=
    elif [[ $prev == = ]] && ((COMP_CWORD > 1)); then
        prev=${COMP_WORDS[COMP_CWORD - 2]}
    fi

    local words
    COMPREPLY=()
    case $prev in
        --config | --output)
            # No answer + "default": readline completes file names itself, and
            # gets quotes, spaces and ~ right.
            compopt -o default
            return
            ;;
        --width) words='auto' ;;
        --icons) words='ascii nerd' ;;
        --color) words='auto always never' ;;
        --charset) words='auto utf8 ascii' ;;
        --format) words='text json' ;;
        --deadline) return ;;
        *)
            words='--config --width --icons --color --charset --format --output
                --deadline --check-config --print-default-config --help --version'
            ;;
    esac
    COMPREPLY=($(compgen -W "$words" -- "$cur"))
}

complete -F _motd_rs motd-rs
