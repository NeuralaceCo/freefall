// What an app cannot do for itself on Wayland, over D-Bus: List says where the
// visible windows are (AT-SPI places a button only inside its window), Pointer
// where the mouse is (so moving it stops Freefall), and Open starts an app or
// brings it to the front. It reads no window's contents. Follow shows
// Freefall's pointer while a run controls the screen. The button in the top bar
// and Ctrl+Space, held to speak, start a run without a terminal; a little
// window shows what Freefall heard and what it is doing.
import Clutter from 'gi://Clutter';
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

// The Mac app's colours (Theme.swift).
const COLORS = {Done: '#38c98b', Stopped: '#ffbb2e', Error: '#ff5577'};
const TALK = '<Control>space';

// What Freefall heard and what it is doing, in the corner where apps keep the
// fewest buttons. Clicks go through it: Freefall works on what is below.
class Window {
    constructor() {
        this._label = new St.Label({reactive: false, visible: false, style: 'width: 22em; padding: 14px 18px; ' +
            'border-radius: 16px; background-color: rgba(28,28,34,0.94); color: #ffffff; border: 1px solid rgba(255,255,255,0.18);'});
        this._label.clutter_text.set({line_wrap: true, ellipsize: 0});
        Main.uiGroup.add_child(this._label);
    }

    // `seconds`: gone after that long. Without it, it stays.
    show(state, text, hint = '', seconds = 0) {
        this._forget();
        const plain = t => GLib.markup_escape_text(t.length > 200 ? `${t.slice(0, 200)}…` : t, -1);
        // The theme's colour wins over one that starts with the text: \u200b first.
        this._label.clutter_text.set_markup(`\u200b<span foreground="${COLORS[state] ?? '#ff7246'}">●</span>  <b>${plain(state)}</b>` +
            (text ? `\n${plain(text)}` : '') + (hint ? `\n<span size="small" alpha="65%">${plain(hint)}</span>` : ''));
        const area = Main.layoutManager.getWorkAreaForMonitor(Main.layoutManager.primaryIndex);
        this._label.show();
        this._label.set_position(area.x + 24, area.y + area.height - this._label.get_preferred_size()[3] - 24);
        Main.uiGroup.set_child_above_sibling(this._label, null);
        if (seconds) {
            this._timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, seconds, () => {
                this._timer = 0;
                this._label.hide();
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    _forget() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }

    destroy() {
        this._forget();
        this._label.destroy();
    }
}

const Button = GObject.registerClass(class FreefallButton extends PanelMenu.Button {
    _init() {
        super._init(0.5, 'Freefall');
        this._window = new Window();
        this.add_child(new St.Icon({icon_name: 'input-mouse-symbolic', style_class: 'system-status-icon'}));

        const row = new PopupMenu.PopupBaseMenuItem({activate: false, reactive: false, can_focus: false});
        this._entry = new St.Entry({hint_text: 'Type here, or hold Ctrl+Space and speak', can_focus: true, x_expand: true, style: 'width: 22em;'});
        this._entry.clutter_text.connect('activate', () => this._ask(this._entry.text.trim()));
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
            return Gio.Subprocess.new([program, ...args],
                Gio.SubprocessFlags.STDIN_PIPE | Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_MERGE);
        } catch (error) {
            console.warn(`Freefall: ${error.message}`);
            return null;
        }
    }

    _ask(text) {
        if (text && this._run(['--text', text], 'Thinking', text)) {
            this._entry.text = '';
            this.menu.close();
        }
    }

    // Ctrl+Space went down: record until Ctrl is let go. The run starts at
    // once, so the speech model is ready and shows the words so far.
    talk() {
        if (this._child)
            return;
        const file = GLib.build_filenamev([GLib.get_user_runtime_dir(), `freefall-voice-${GLib.uuid_string_random()}`]);
        let mic;
        try {
            mic = Gio.Subprocess.new(['pw-record', '--raw', '--rate', '24000', '--channels', '1', '--format', 's16', file],
                Gio.SubprocessFlags.STDOUT_SILENCE | Gio.SubprocessFlags.STDERR_SILENCE);
        } catch {
            this._window.show('Error', 'Speaking needs pw-record: sudo apt install pipewire-bin', '', 8);
            return;
        }
        const child = this._run(['--voice', file], 'Listening', '');
        const finish = () => {
            mic.send_signal(2);
            mic.wait_async(null, () => {
                if (child && child === this._child)
                    child.get_stdin_pipe().close(null);
                else
                    GLib.unlink(file);
            });
        };
        if (!child) {
            finish();
            return;
        }
        // Freefall removes the recording when it opens it, unless it ends before that.
        child.wait_async(null, () => GLib.unlink(file));
        GLib.timeout_add(GLib.PRIORITY_DEFAULT, 40, () => {
            if (child === this._child && global.get_pointer()[2] & Clutter.ModifierType.CONTROL_MASK)
                return GLib.SOURCE_CONTINUE;
            if (child === this._child)
                this._show('Thinking', this._text);
            // The end of the last word is still on its way.
            GLib.timeout_add_once(GLib.PRIORITY_DEFAULT, 200, finish);
            return GLib.SOURCE_REMOVE;
        });
    }

    _show(state, text) {
        if (this._gone)
            return;
        [this._state, this._text] = [state, text];
        this._window.show(state, text, state === 'Listening' ? 'Let go of Ctrl+Space when you are done.' : 'Move the mouse to stop.');
        this._say(text ? `${state}: ${text}` : state);
    }

    // One run: its process, or null when there is none to start.
    _run(request, state, text) {
        if (this._child)
            return null;
        const checks = GLib.file_test(UNCHECKED, GLib.FileTest.EXISTS) ? ['--no-safety-checks'] : [];
        // Asking here is the yes to this run.
        this._child = this._launch(['--mode', 'drive', '--yes', ...checks, ...request]);
        if (!this._child) {
            const missing = 'Freefall is not installed. Run `freefall client setup-gnome` again.';
            this._say(missing);
            this._window.show('Error', missing, '', 8);
            return null;
        }
        this._stop.visible = true;
        this._show(state, text);
        let said = '';
        let last = '';
        let stopped = false;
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
                    const end = stopped ? 'Stopped' : child.get_successful() ? 'Done' : 'Error';
                    said ||= end === 'Error' ? last || 'Freefall did not start.' : this._text;
                    this._stop.visible = false;
                    this._say(said ? `${end}: ${said}` : end);
                    this._window.show(end, said, '', end === 'Error' ? 12 : 6);
                });
                return;
            }
            last = line;
            const [, kind, words] = line.match(/^(say|error|stopped|now|heard|task): (.+)/) ?? [];
            if (kind === 'now' && ['Thinking', 'Working'].includes(words) && this._state !== 'Listening')
                this._show(words, this._text);
            else if (kind === 'heard' || kind === 'task')
                this._show(this._state, words);
            else if (['say', 'error', 'stopped'].includes(kind))
                said = words;
            stopped ||= kind === 'stopped';
            next();
        });
        next();
        return this._child;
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
        this._window.destroy();
        super.destroy();
    }
});

export default class FreefallWindows extends Extension {
    enable() {
        this._exported = Gio.DBusExportedObject.wrapJSObject(XML, this);
        this._exported.export(Gio.DBus.session, '/ai/freefall/Windows');
        this._button = new Button();
        Main.panel.addToStatusArea(this.uuid, this._button);
        this._talk = global.display.grab_accelerator(TALK, Meta.KeyBindingFlags.IGNORE_AUTOREPEAT);
        if (this._talk === Meta.KeyBindingAction.NONE) {
            console.warn('Freefall: Ctrl+Space belongs to something else');
            return;
        }
        Main.wm.allowKeybinding(Meta.external_binding_name_for_action(this._talk), Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW);
        this._keys = global.display.connect('accelerator-activated', (_display, action) => {
            if (action === this._talk)
                this._button.talk();
        });
    }

    disable() {
        this._exported.unexport();
        this._exported = null;
        if (this._keys) {
            global.display.disconnect(this._keys);
            global.display.ungrab_accelerator(this._talk);
            this._keys = 0;
        }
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
