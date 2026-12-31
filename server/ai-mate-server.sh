#!/bin/sh
# Forced command for a dedicated AI Mate SSH key. stdout carries Codex RPC.
set -eu
umask 077
unset OPENAI_API_KEY CODEX_API_KEY OPENAI_BASE_URL
export PATH="$HOME/.local/bin:/usr/local/bin:/usr/bin:/bin"
cd "$HOME/ai-mate-empty"
case "${SSH_ORIGINAL_COMMAND:-}" in
    'ai-mate-server status') exec codex login status 2>&1 ;;
    'ai-mate-server models') exec codex debug models ;;
    'ai-mate-server chat') search=disabled ;;
    'ai-mate-server web') search=live ;;
    *) echo 'Unsupported AI Mate command' >&2; exit 64 ;;
esac
exec codex app-server --listen stdio:// \
    --disable shell_tool --disable apps --disable plugins \
    -c 'forced_login_method="chatgpt"' -c "web_search=\"$search\"" -c 'mcp_servers={}'
