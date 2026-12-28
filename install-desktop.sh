#!/bin/bash
set -eu
umask 077
mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/glance.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Glance
Comment=Calibrate face recognition for Glance
Icon=camera-web
Exec="$HOME/.local/bin/glance" ui
Terminal=false
Categories=Settings;
Actions=FaceCheck;

[Desktop Action FaceCheck]
Name=Check face without unlocking
Exec="$HOME/.local/bin/glance" check-ui
EOF
