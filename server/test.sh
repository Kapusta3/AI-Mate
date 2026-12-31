#!/bin/sh
set -eu
cd "$(dirname "$0")"
if SSH_ORIGINAL_COMMAND='ai-mate-server chat' sh ./ai-mate-server.sh 2>/dev/null; then exit 1; fi
exec python3 -B -m unittest test_alma
