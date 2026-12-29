import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

const xml = `<node><interface name="org.gnome.Shell.Glance">
    <method name="GetPrompt"><arg type="s" direction="out"/></method>
</interface></node>`;

export class Bridge {
    constructor(visible) {
        this.visible = visible;
        this.token = '';
        this.timer = 0;
    }

    export() {
        this.object = Gio.DBusExportedObject.wrapJSObject(xml, this);
        this.object.export(Gio.DBus.session, '/org/gnome/Shell/Glance');
    }

    GetPrompt() {
        if (!this.visible()) {
            this.token = '';
        } else if (!this.token) {
            this.token = GLib.uuid_string_random();
            // Notice dismissal even while the daemon is processing a frame.
            if (!this.timer) {
                this.timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 50, () => {
                    if (this.token && this.visible()) return GLib.SOURCE_CONTINUE;
                    this.token = '';
                    this.timer = 0;
                    return GLib.SOURCE_REMOVE;
                });
            }
        }
        return this.token;
    }

    destroy() {
        if (this.timer) GLib.Source.remove(this.timer);
        this.timer = 0;
        this.token = '';
        this.object?.unexport();
    }
}
