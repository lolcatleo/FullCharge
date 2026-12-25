#!/bin/sh
# Installs Fullcharge for all users. "install.sh remove" takes it away again.
set -eu
cd "$(dirname "$0")"
if [ "$(id -u)" -ne 0 ]; then
    echo "Run this with sudo: sudo ./install.sh" >&2
    exit 1
fi
bin=/usr/local/bin
share=/usr/local/share
policy=/usr/share/polkit-1/actions/io.github.lolcatleo.fullcharge.policy
icon=$share/icons/hicolor/256x256/apps/fullcharge.png
if [ "${1:-}" = remove ]; then
    rm -f "$bin/fullcharge" "$share/applications/fullcharge.desktop" "$icon" "$policy"
    echo "Fullcharge is removed."
    exit 0
fi
install -Dm755 fullcharge "$bin/fullcharge"
install -Dm644 fullcharge.desktop "$share/applications/fullcharge.desktop"
install -Dm644 fullcharge.png "$icon"
mkdir -p "$(dirname "$policy")"
sed "s|@BIN@|$bin|" io.github.lolcatleo.fullcharge.policy > "$policy"
chmod 644 "$policy"
echo "Fullcharge is installed. Open it from your app menu or run: fullcharge"
