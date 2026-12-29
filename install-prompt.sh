#!/bin/bash
set -eu
cd "$(dirname "$0")"
uuid=glance-prompt@glance-ubuntu.local
case "$(gnome-shell --version)" in
  *' 50.'*) ;;
  *) printf 'Glance requires GNOME Shell 50.\n' >&2; exit 1 ;;
esac
base="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/$uuid"
mkdir -p "$base"
install -m 600 extension/{metadata.json,extension.js,bridge.js,prompt.js} "$base/"
# Newly installed extensions are discovered on the next GNOME login.
# Merge this UUID only; never override the global user extension switch.
gjs -c '
const {Gio} = imports.gi;
const settings = new Gio.Settings({schema_id: "org.gnome.shell"});
const uuid = ARGV[0];
if (settings.get_boolean("disable-user-extensions")) throw Error("User extensions disabled");
for (const key of ["disabled-extensions", "enabled-extensions"]) {
    const old = settings.get_strv(key);
    const enabled = key === "enabled-extensions";
    if (old.includes(uuid) === enabled) continue;
    const list = enabled ? [...old, uuid] : old.filter(id => id !== uuid);
    if (!settings.set_strv(key, list)) throw Error(`Unable to update ${key}`);
}
Gio.Settings.sync();' "$uuid"
printf 'Glance prompt extension installed. Log out and back in once to load changes.\n'
