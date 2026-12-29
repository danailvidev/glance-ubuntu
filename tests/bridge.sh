#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
gjs -m tests/prompt.js
dbus-run-session -- bash -eu <<'TEST'
GIO_USE_VFS=local GLANCE_ISOLATED_BUS=1 gjs -m tests/bridge.js &
pid=$!
gdbus wait --session --timeout 2 org.gnome.Shell
result=$(gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell/Glance --method org.gnome.Shell.Glance.GetPrompt)
test "$result" = "('',)"
wait "$pid"
TEST
