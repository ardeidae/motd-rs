# Fish completion for motd-rs, installed as
# /usr/share/fish/vendor_completions.d/motd-rs.fish.
# tests/packaging.rs compares it with --help.

# No file names, except for the options that take one (-F).
complete -c motd-rs -f
complete -c motd-rs -l config -r -F -d 'Read this config file instead of searching for one'
complete -c motd-rs -l width -x -a 'auto' -d 'Output width in columns, at least 20'
complete -c motd-rs -l icons -x -a 'ascii nerd' -d 'Icon set (nerd needs a Nerd Font)'
complete -c motd-rs -l color -x -a 'auto always never' -d 'When to use colours'
complete -c motd-rs -l charset -x -a 'auto utf8 ascii' -d 'Output character set'
complete -c motd-rs -l format -x -a 'text json' -d 'Output format'
complete -c motd-rs -l output -r -F -d 'Write the report to a file instead of stdout'
complete -c motd-rs -l deadline -x -d 'Give up on slow sections after this many milliseconds'
complete -c motd-rs -l check-config -d 'Check the config file'
complete -c motd-rs -l print-default-config -d 'Print the default config file, with comments'
complete -c motd-rs -s h -l help -d 'Print the help'
complete -c motd-rs -s V -l version -d 'Print the version'
