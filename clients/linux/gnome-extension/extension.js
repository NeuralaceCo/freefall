// What an app cannot do for itself on Wayland, over D-Bus: List says where the
// visible windows are (AT-SPI places a button only inside its window), Pointer
// where the mouse is (so moving it stops Freefall), and Open starts an app or
// brings it to the front. It reads no window's contents.
import Gio from 'gi://Gio';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const XML = `<node><interface name="ai.freefall.Windows"><method name="List">
  <arg type="u" direction="out" name="shell_pid"/>
  <arg type="a(us(iiii)(iiii)b)" direction="out" name="windows"/>
</method><method name="Pointer">
  <arg type="i" direction="out" name="x"/><arg type="i" direction="out" name="y"/>
</method><method name="Open">
  <arg type="s" direction="in" name="name"/><arg type="s" direction="out" name="opened"/>
</method></interface></node>`;

const rect = r => [r.x, r.y, r.width, r.height];

export default class FreefallWindows extends Extension {
    enable() {
        this._exported = Gio.DBusExportedObject.wrapJSObject(XML, this);
        this._exported.export(Gio.DBus.session, '/ai/freefall/Windows');
    }

    disable() {
        this._exported.unexport();
        this._exported = null;
    }

    // shell_pid: GNOME Shell itself when the keyboard goes to it (the
    // overview, a system dialog, the lock screen), else 0. windows: pid,
    // title, frame, buffer (with shadows) and focus, bottom to top.
    List() {
        const shell = Main.overview.visible || Main.modalCount > 0 || Main.sessionMode.isLocked;
        const active = global.workspace_manager.get_active_workspace();
        const windows = global.get_window_actors()
            .map(actor => actor.meta_window)
            .filter(w => w && !w.minimized && w.located_on_workspace(active))
            .map(w => [Math.max(0, w.get_pid()), w.get_title() ?? '', rect(w.get_frame_rect()),
                rect(w.get_buffer_rect()), w.has_focus()]);
        return [shell ? new Gio.Credentials().get_unix_pid() : 0, windows];
    }

    Pointer() {
        return global.get_pointer().slice(0, 2).map(Math.round);
    }

    // The app with that name or desktop id, else the shortest name with every
    // word of it ("chrome" is Google Chrome). '' when there is none.
    Open(name) {
        const words = text => text.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(w => w);
        const wanted = words(name);
        if (!wanted.length || Main.sessionMode.isLocked)
            return '';
        const apps = Gio.AppInfo.get_all().filter(a => a.should_show());
        const same = text => words(text).join(' ') === wanted.join(' ');
        const found = apps.find(a => same(a.get_display_name()) || same(a.get_name())) ??
            apps.find(a => same(a.get_id().replace(/\.desktop$/, ''))) ??
            apps.filter(a => wanted.every(w => words(a.get_display_name()).includes(w)))
                .sort((a, b) => a.get_display_name().length - b.get_display_name().length)[0];
        const app = found && Shell.AppSystem.get_default().lookup_app(found.get_id());
        if (!app)
            return '';
        Main.overview.hide();
        // Without a time GNOME leaves an open window behind the one in front.
        app.activate_full(-1, global.display.get_current_time_roundtrip());
        return app.get_name();
    }
}
