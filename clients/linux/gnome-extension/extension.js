// What an app cannot do for itself on Wayland, over D-Bus: List says where the
// visible windows are (AT-SPI places a button only inside its window), Pointer
// where the mouse is (so moving it stops Freefall), and Open starts an app or
// brings it to the front. It reads no window's contents. Follow shows
// Freefall's pointer while a run controls the screen, and the button in the
// top bar starts a run without a terminal.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

const XML = `<node><interface name="ai.freefall.Windows"><method name="List">
  <arg type="u" direction="out" name="shell_pid"/>
  <arg type="a(us(iiii)(iiii)b)" direction="out" name="windows"/>
</method><method name="Pointer">
  <arg type="i" direction="out" name="x"/><arg type="i" direction="out" name="y"/>
</method><method name="Open">
  <arg type="s" direction="in" name="name"/><arg type="s" direction="out" name="opened"/>
</method><method name="Follow"/></interface></node>`;

const rect = r => [r.x, r.y, r.width, r.height];
// There: safety checks are off for runs started from the top bar.
const UNCHECKED = GLib.build_filenamev([GLib.get_home_dir(), '.freefall', 'no-safety-checks']);

const Button = GObject.registerClass(class FreefallButton extends PanelMenu.Button {
    _init() {
        super._init(0.5, 'Freefall');
        this.add_child(new St.Icon({icon_name: 'input-mouse-symbolic', style_class: 'system-status-icon'}));

        const row = new PopupMenu.PopupBaseMenuItem({activate: false, reactive: false, can_focus: false});
        this._entry = new St.Entry({hint_text: 'What should Freefall do?', can_focus: true, x_expand: true, style: 'width: 22em;'});
        this._entry.clutter_text.connect('activate', () => this._run(this._entry.text.trim()));
        row.add_child(this._entry);
        this.menu.addMenuItem(row);

        this._status = new PopupMenu.PopupMenuItem('', {reactive: false});
        this._status.label.clutter_text.line_wrap = true;
        this._status.label.style = 'max-width: 24em;';
        this._status.visible = false;
        this.menu.addMenuItem(this._status);
        this._stop = this.menu.addAction('Stop', () => this._halt());
        this._stop.visible = false;

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        const checks = new PopupMenu.PopupSwitchMenuItem('Safety checks', !GLib.file_test(UNCHECKED, GLib.FileTest.EXISTS));
        checks.connect('toggled', (_item, on) => {
            if (on) {
                GLib.unlink(UNCHECKED);
            } else {
                GLib.mkdir_with_parents(GLib.path_get_dirname(UNCHECKED), 0o700);
                GLib.file_set_contents(UNCHECKED, '');
            }
        });
        this.menu.addMenuItem(checks);
        this.menu.connect('open-state-changed', (_menu, open) => {
            // The menu takes the focus right after this signal.
            if (open)
                GLib.idle_add_once(GLib.PRIORITY_DEFAULT_IDLE, () => !this._gone && this._entry.grab_key_focus());
        });
    }

    _say(text) {
        this._status.label.text = text;
        this._status.visible = text !== '';
    }

    // The Freefall that `setup-gnome` was run from. null: it is gone.
    _launch(args) {
        try {
            const command = Gio.DesktopAppInfo.new('ai.freefall.app.desktop').get_commandline();
            const [program] = GLib.shell_parse_argv(command)[1];
            return Gio.Subprocess.new([program, ...args], Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_MERGE);
        } catch (error) {
            console.warn(`Freefall: ${error.message}`);
            return null;
        }
    }

    _run(text) {
        if (!text || this._child)
            return;
        const checks = GLib.file_test(UNCHECKED, GLib.FileTest.EXISTS) ? ['--no-safety-checks'] : [];
        // Typing the request here is the yes to this run.
        this._child = this._launch(['--mode', 'drive', '--yes', ...checks, '--text', text]);
        if (!this._child) {
            this._say('Freefall is not installed. Run `freefall client setup-gnome` again.');
            return;
        }
        this._entry.text = '';
        this.menu.close();
        this._stop.visible = true;
        this._say(`Working on: ${text}`);
        let said = '';
        let last = '';
        const output = Gio.DataInputStream.new(this._child.get_stdout_pipe());
        const next = () => output.read_line_async(GLib.PRIORITY_DEFAULT, null, (_stream, result) => {
            let line = null;
            try {
                [line] = output.read_line_finish_utf8(result);
            } catch {
                // Not text, or closed: the run is over either way.
            }
            if (line === null) {
                this._child.wait_async(null, child => {
                    this._child = null;
                    if (this._gone)
                        return;
                    said ||= child.get_successful() ? 'Done.' : last || 'Freefall did not start.';
                    this._stop.visible = false;
                    this._say(said);
                    Main.notify('Freefall', said);
                });
                return;
            }
            last = line;
            const found = line.match(/^(?:say|error|stopped): (.+)/);
            if (found && !this._gone)
                this._say(said = found[1]);
            next();
        });
        next();
    }

    _halt() {
        const child = this._child;
        this._launch(['stop']);
        // Freefall reads that once the screen is shared. Before, end it.
        GLib.timeout_add_once(GLib.PRIORITY_DEFAULT, 2000, () => child === this._child && child?.send_signal(15));
    }

    destroy() {
        this._gone = true;
        if (this._child)
            this._halt();
        super.destroy();
    }
});

export default class FreefallWindows extends Extension {
    enable() {
        this._exported = Gio.DBusExportedObject.wrapJSObject(XML, this);
        this._exported.export(Gio.DBus.session, '/ai/freefall/Windows');
        this._button = new Button();
        Main.panel.addToStatusArea(this.uuid, this._button);
    }

    disable() {
        this._exported.unexport();
        this._exported = null;
        this._button.destroy();
        this._button = null;
        this._unfollow();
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

    // Freefall's pointer, on the screen and in what others see of it, until
    // the caller leaves the bus.
    FollowAsync(_args, invocation) {
        this._unfollow();
        const gicon = Gio.icon_new_for_string(GLib.build_filenamev([this.path, 'pointer.svg']));
        this._mark = new St.Icon({gicon, icon_size: 36, reactive: false});
        Main.uiGroup.add_child(this._mark);
        const follow = () => {
            const [x, y] = global.get_pointer();
            this._mark.set_position(x, y);
            Main.uiGroup.set_child_above_sibling(this._mark, null);
            return GLib.SOURCE_CONTINUE;
        };
        follow();
        this._tick = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 33, follow);
        this._caller = Gio.bus_watch_name_on_connection(Gio.DBus.session, invocation.get_sender(),
            Gio.BusNameWatcherFlags.NONE, null, () => this._unfollow());
        invocation.return_value(null);
    }

    _unfollow() {
        if (!this._mark)
            return;
        GLib.source_remove(this._tick);
        Gio.bus_unwatch_name(this._caller);
        this._mark.destroy();
        this._mark = null;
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
        const time = global.display.get_current_time_roundtrip();
        // GNOME would pick the app's newest window, also a tooltip, which takes no keys.
        const {NORMAL, DIALOG, MODAL_DIALOG} = Meta.WindowType;
        const window = app.get_windows().find(w => [NORMAL, DIALOG, MODAL_DIALOG].includes(w.window_type));
        if (window)
            Main.activateWindow(window, time);
        else
            app.activate_full(-1, time);
        return app.get_name();
    }
}
