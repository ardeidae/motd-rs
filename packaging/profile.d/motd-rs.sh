# /etc/profile.d/motd-rs.sh: show motd-rs once when an interactive login
# shell starts, on systems whose pam_motd does not run it already.
#
# This file is sourced, not run: it must not exit, and it leaves nothing
# behind but MOTD_RS_SHOWN. That variable is exported so that login shells
# started from this session (tmux panes, "bash -l") stay quiet. "su -" and
# "sudo -i" clear the environment: they show it again, as a new login does.
# Like login(1), it stays quiet for users who have a ~/.hushlogin.
case $- in
    *i*)
        if [ -z "${MOTD_RS_SHOWN-}" ] && [ ! -e "${HOME-}/.hushlogin" ] \
            && command -v motd-rs >/dev/null 2>&1; then
            MOTD_RS_SHOWN=1
            export MOTD_RS_SHOWN
            motd-rs
        fi
        ;;
esac
