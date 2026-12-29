import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Bridge} from './bridge.js';
import {promptVisible} from './prompt.js';

export default class GlancePrompt extends Extension {
    enable() {
        this.bridge = new Bridge(() => !Main.sessionMode.isGreeter && promptVisible(Main.screenShield));
        this.bridge.export();
    }

    disable() {
        this.bridge?.destroy();
        this.bridge = null;
    }
}
