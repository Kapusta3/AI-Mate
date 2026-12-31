#!/bin/sh
# Run from the repository root with /bin/sh. No login or network required.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/.local/bin" "$tmp/ai-mate-empty"
cat > "$tmp/.local/bin/codex" <<'EOF'
#!/bin/sh
set -eu
case "$*" in
    'login status') echo 'Logged in using ChatGPT' >&2 ;;
    'debug models') echo models ;;
    'app-server --listen stdio:// '*)
        case "$*" in
            *'web_search="live"'*) mode=web ;;
            *'web_search="disabled"'*) mode=chat ;;
            *) exit 2 ;;
        esac
        while read -r line; do echo "$mode $line"; done ;;
    *) exit 3 ;;
esac
EOF
[ -x "$tmp/.local/bin/codex" ] || chmod +x "$tmp/.local/bin/codex"
server="$PWD/server/ai-mate-server.sh"
cd "$tmp"
run_server() {
    HOME="$PWD" SSH_ORIGINAL_COMMAND="ai-mate-server $1" /bin/sh "$server"
}
[ "$(run_server status)" = 'Logged in using ChatGPT' ]
[ "$(run_server models)" = models ]
if run_server 'chat; echo invalid' 2>/dev/null; then exit 1; fi
printf 'A1\nA2\n' | run_server chat > a &
first=$!
printf 'B1\nB2\n' | run_server web > b &
second=$!
wait "$first"
wait "$second"
[ "$(cat a)" = "$(printf 'chat A1\nchat A2')" ]
[ "$(cat b)" = "$(printf 'web B1\nweb B2')" ]
echo OK
