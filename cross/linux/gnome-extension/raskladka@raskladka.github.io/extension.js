// SPDX-License-Identifier: GPL-3.0-or-later
// Raskladka helper for GNOME Shell 45+.
//
// Outside programs cannot switch the input source on current GNOME (the
// `org.gnome.desktop.input-sources current` key is ignored, Shell.Eval is
// disabled), and on Wayland they cannot see the focused window or read the
// clipboard. This extension exports exactly that on the session bus as
// org.raskladka.Shell, for the raskladka program.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Keyboard from 'resource:///org/gnome/shell/ui/status/keyboard.js';

const BUS_NAME = 'org.raskladka.Shell';
const OBJECT_PATH = '/org/raskladka/Shell';
const IFACE = `<node>
  <interface name="org.raskladka.Shell">
    <method name="Sources"><arg type="a(ss)" direction="out" name="sources"/></method>
    <method name="Current"><arg type="i" direction="out" name="index"/></method>
    <method name="Activate"><arg type="u" direction="in" name="index"/></method>
    <method name="FocusApp"><arg type="s" direction="out" name="wmClass"/></method>
    <method name="GetClipboard"><arg type="s" direction="out" name="text"/></method>
    <method name="SetClipboard"><arg type="s" direction="in" name="text"/></method>
    <signal name="SourceChanged"><arg type="i" name="index"/></signal>
    <signal name="SourcesChanged"/>
    <signal name="FocusChanged"><arg type="s" name="wmClass"/></signal>
  </interface>
</node>`;

class Service {
    constructor() {
        this._manager = Keyboard.getInputSourceManager();
    }

    Sources() {
        const sources = this._manager.inputSources;
        return Object.keys(sources)
            .map(Number)
            .sort((a, b) => a - b)
            .map(i => [sources[i].type, sources[i].id]);
    }

    Current() {
        const cur = this._manager.currentSource;
        return cur ? cur.index : -1;
    }

    Activate(index) {
        const source = this._manager.inputSources[index];
        if (source)
            source.activate(true);
    }

    FocusApp() {
        const win = global.display.focus_window;
        return win ? (win.get_wm_class() || '') : '';
    }

    GetClipboardAsync(_params, invocation) {
        St.Clipboard.get_default().get_text(St.ClipboardType.CLIPBOARD, (_clip, text) => {
            invocation.return_value(new GLib.Variant('(s)', [text || '']));
        });
    }

    SetClipboard(text) {
        St.Clipboard.get_default().set_text(St.ClipboardType.CLIPBOARD, text);
    }
}

export default class RaskladkaExtension extends Extension {
    enable() {
        this._service = new Service();
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this._service);
        this._dbus.export(Gio.DBus.session, OBJECT_PATH);
        this._nameId = Gio.bus_own_name_on_connection(
            Gio.DBus.session, BUS_NAME, Gio.BusNameOwnerFlags.NONE, null, null);

        const manager = this._service._manager;
        this._sourceId = manager.connect('current-source-changed', () => {
            this._dbus.emit_signal('SourceChanged', new GLib.Variant('(i)', [this._service.Current()]));
        });
        this._sourcesId = manager.connect('sources-changed', () => {
            this._dbus.emit_signal('SourcesChanged', null);
        });
        this._focusId = global.display.connect('notify::focus-window', () => {
            this._dbus.emit_signal('FocusChanged', new GLib.Variant('(s)', [this._service.FocusApp()]));
        });
    }

    disable() {
        const manager = this._service._manager;
        manager.disconnect(this._sourceId);
        manager.disconnect(this._sourcesId);
        global.display.disconnect(this._focusId);
        Gio.bus_unown_name(this._nameId);
        this._dbus.unexport();
        this._dbus = null;
        this._service = null;
    }
}
