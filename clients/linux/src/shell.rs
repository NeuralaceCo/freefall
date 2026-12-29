//! GNOME on Wayland: which window has the keyboard and where each one is,
//! from the add-on in `gnome-extension/`. Without it an app only knows where
//! a button is inside its own window, and GTK 4 does not say which window is
//! active.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use freefall_client_core::privacy::TargetBinding;

use crate::monitor::DEFAULT_APP_ID;

pub const UUID: &str = "freefall-windows@freefall";
const FILES: [(&str, &str); 3] = [
    ("metadata.json", include_str!("../gnome-extension/metadata.json")),
    ("extension.js", include_str!("../gnome-extension/extension.js")),
    ("pointer.svg", include_str!("../gnome-extension/pointer.svg")),
];

/// What a run without the add-on says.
pub const MISSING: &str = "the GNOME add-on is not running, so Freefall cannot tell which app is in front: it lists no \
     buttons, and typing asks you each time. Run `freefall-linux setup-gnome`, then log out and back in.";

/// `[x, y, w, h]` in screen points.
pub type Rect = (i32, i32, i32, i32);

/// The add-on's `List`: GNOME Shell's pid when the keyboard goes to it (the
/// overview, a system dialog, the lock screen), else 0; then each visible
/// window's pid, title, frame, frame with shadows, and focus, bottom to top.
pub type Reply = (u32, Vec<(u32, String, Rect, Rect, bool)>);

/// The process the keyboard goes to.
pub fn front_pid(reply: &Reply) -> Option<u32> {
    match reply.0 {
        0 => reply.1.iter().find(|w| w.4).map(|w| w.0),
        shell => Some(shell),
    }
    .filter(|pid| *pid != 0)
}

/// How far to move what `app` reports for one of its windows, whose own
/// extents and title are given. The size picks the frame or the one with
/// shadows; the title, then focus, picks between windows of the same size.
/// None: the add-on lists no such window.
pub fn offset(reply: &Reply, app: TargetBinding, title: &str, extents: [i32; 4]) -> Option<[i32; 2]> {
    let [x, y, w, h] = extents;
    reply
        .1
        .iter()
        .filter(|win| win.0 == app.pid)
        .filter_map(|win| {
            let r = [win.2, win.3]
                .into_iter()
                .find(|r| (r.2 - w).abs() <= 1 && (r.3 - h).abs() <= 1)?;
            Some(((win.1 == title, win.4), [r.0 - x, r.1 - y]))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, offset)| offset)
}

/// Write the add-on where GNOME looks for it.
pub fn install(data_home: &Path) -> std::io::Result<PathBuf> {
    let dir = data_home.join("gnome-shell/extensions").join(UUID);
    std::fs::create_dir_all(&dir)?;
    for (name, text) in FILES {
        std::fs::write(dir.join(name), text)?;
    }
    Ok(dir)
}

/// `gsettings get org.gnome.shell enabled-extensions` with the add-on added;
/// None when it is there already.
pub fn enabled_with(list: &str) -> Option<String> {
    if list.contains(&format!("'{UUID}'")) {
        return None;
    }
    let inner = list.trim().trim_start_matches("@as").trim();
    let inner = inner.strip_prefix('[')?.strip_suffix(']')?.trim();
    let comma = if inner.is_empty() { "" } else { ", " };
    Some(format!("[{inner}{comma}'{UUID}']"))
}

/// GNOME gives the stop shortcut only to an app it knows by this file. The
/// program must exist, or GNOME skips the file.
fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Freefall\nExec=\"{}\"\nTerminal=true\nNoDisplay=true\n",
        exe.display()
    )
}

/// `freefall-linux setup-gnome`.
pub fn setup() -> Result<String, String> {
    let home = |var: &str| std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from);
    let data = home("XDG_DATA_HOME")
        .or_else(|| home("HOME").map(|h| h.join(".local/share")))
        .ok_or("no home folder")?;
    let dir = install(&data).map_err(|e| format!("cannot write the add-on: {e}"))?;
    let exe = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let exe = exe.map_or_else(std::env::current_exe, Ok).map_err(|e| e.to_string())?;
    let apps = data.join("applications");
    std::fs::create_dir_all(&apps)
        .and_then(|()| std::fs::write(apps.join(format!("{DEFAULT_APP_ID}.desktop")), desktop_entry(&exe)))
        .map_err(|e| format!("cannot write the app file: {e}"))?;
    let settings = |args: &[&str]| -> Result<String, String> {
        let out = std::process::Command::new("gsettings")
            .args(args)
            .output()
            .map_err(|e| format!("gsettings: {e}"))?;
        if !out.status.success() {
            return Err(format!("gsettings: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let list = settings(&["get", "org.gnome.shell", "enabled-extensions"])?;
    if let Some(list) = enabled_with(&list) {
        settings(&["set", "org.gnome.shell", "enabled-extensions", &list])?;
    }
    Ok(format!(
        "add-on installed in {}. Log out and back in once, so GNOME loads it.",
        dir.display()
    ))
}

/// Where the pointer was put, and when; oldest first.
type Places = VecDeque<(Instant, [f64; 2])>;

/// The places Freefall put the pointer lately. Wayland does not say who moved
/// it, so a pointer that is anywhere else was moved by the user.
#[derive(Clone, Default)]
pub struct Posted(Arc<Mutex<Places>>);

impl Posted {
    /// The desktop acts on a posted move within this time.
    const LAG: Duration = Duration::from_secs(1);

    /// Call before the move is posted.
    pub fn add(&self, x: f64, y: f64) {
        let mut points = self.0.lock().unwrap();
        points.push_back((Instant::now(), [x, y]));
        // The last one always stays: the pointer rests there.
        while points.len() > 1 && points[0].0.elapsed() > Self::LAG {
            points.pop_front();
        }
    }

    /// Where Freefall left the pointer.
    pub fn last(&self) -> Option<[f64; 2]> {
        self.0.lock().unwrap().back().map(|(_, p)| *p)
    }

    /// The pointer went from `was` to `now`: by the user's hand?
    pub fn moved_by_user(&self, was: (i32, i32), now: (i32, i32)) -> bool {
        let near = |p: &[f64; 2]| (p[0] - f64::from(now.0)).abs() <= 2.0 && (p[1] - f64::from(now.1)).abs() <= 2.0;
        was != now && !self.0.lock().unwrap().iter().any(|(_, p)| near(p))
    }
}

#[cfg(target_os = "linux")]
fn ask<B, R>(session: &zbus::blocking::Connection, method: &str, body: &B) -> Option<R>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
    R: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    session
        .call_method(
            Some("org.gnome.Shell"),
            "/ai/freefall/Windows",
            Some("ai.freefall.Windows"),
            method,
            body,
        )
        .ok()?
        .body()
        .deserialize()
        .ok()
}

/// Ask the add-on. None: not GNOME, or it is not running.
#[cfg(target_os = "linux")]
pub fn read(session: &zbus::blocking::Connection) -> Option<Reply> {
    ask(session, "List", &())
}

/// Start the app called `name`, or bring it to the front: its full name, ""
/// when there is none. None: the add-on is not running.
#[cfg(target_os = "linux")]
pub fn open(session: &zbus::blocking::Connection, name: &str) -> Option<String> {
    ask(session, "Open", &(name,))
}

/// Show Freefall's pointer until `session` closes. An add-on from before it
/// had one says no, which costs only the picture.
#[cfg(target_os = "linux")]
pub fn follow(session: &zbus::blocking::Connection) {
    let _: Option<()> = ask(session, "Follow", &());
}

/// Report the user's own pointer moves (whole-screen Drive). Fails without
/// the add-on; losing it later stops the run, as any lost monitor does.
#[cfg(target_os = "linux")]
pub fn start_mouse_monitor(posted: Posted, tx: std::sync::mpsc::Sender<crate::monitor::Signal>) -> Result<(), String> {
    use freefall_client_core::safety::{UserEvent, UserEventKind};
    let session = zbus::blocking::Connection::session().map_err(|e| format!("session bus: {e}"))?;
    let mut was: (i32, i32) = ask(&session, "Pointer", &()).ok_or("the GNOME add-on is not running")?;
    std::thread::Builder::new()
        .name("freefall-mouse".into())
        .spawn(move || {
            let start = Instant::now();
            // Three moves in 0.25 s are a takeover (InputArbiter).
            while let Some(now) = ask(&session, "Pointer", &()) {
                let moved = UserEvent {
                    kind: UserEventKind::MouseMove,
                    tag: 0,
                    t: start.elapsed().as_secs_f64(),
                };
                if posted.moved_by_user(was, now) && tx.send(crate::monitor::Signal::User(moved)).is_err() {
                    return; // the session ended
                }
                was = now;
                std::thread::sleep(Duration::from_millis(50));
            }
        })
        .map(|_| ())
        .map_err(|err| format!("mouse thread: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: TargetBinding = TargetBinding { pid: 7, start_time: 1 };

    fn reply(shell: u32) -> Reply {
        let win = |pid, title: &str, x, y, focus| {
            let frame = (x, y, 360, 616);
            (pid, title.to_string(), frame, (x - 25, y - 25, 410, 666), focus)
        };
        (
            shell,
            vec![
                win(8, "B", 0, 0, false),
                win(7, "A", 100, 50, false),
                win(7, "A2", 493, 108, true),
            ],
        )
    }

    #[test]
    fn only_a_pointer_freefall_did_not_place_is_the_users() {
        let posted = Posted::default();
        assert!(!posted.moved_by_user((5, 5), (5, 5)), "at rest");
        assert!(posted.moved_by_user((5, 5), (9, 5)));
        posted.add(100.4, 200.0);
        posted.add(300.0, 200.0);
        assert!(!posted.moved_by_user((5, 5), (100, 200)), "seen on its way");
        assert!(!posted.moved_by_user((100, 200), (300, 200)));
        assert!(posted.moved_by_user((300, 200), (306, 200)));
    }

    #[test]
    fn a_window_is_placed_by_its_app_size_title_and_focus() {
        let r = reply(0);
        assert_eq!(offset(&r, APP, "A2", [0, 0, 360, 616]), Some([493, 108]));
        assert_eq!(offset(&r, APP, "A", [0, 0, 360, 616]), Some([100, 50]));
        assert_eq!(
            offset(&r, APP, "renamed", [0, 0, 360, 616]),
            Some([493, 108]),
            "the one in use"
        );
        assert_eq!(
            offset(&r, APP, "A", [0, 0, 410, 666]),
            Some([75, 25]),
            "extents with shadows"
        );
        assert_eq!(
            offset(&r, APP, "A", [100, 50, 360, 616]),
            Some([0, 0]),
            "an X11 app knows its place"
        );
        assert_eq!(offset(&r, APP, "A", [0, 0, 200, 200]), None);
        assert_eq!(offset(&r, TargetBinding { pid: 9, ..APP }, "A", [0, 0, 360, 616]), None);
    }

    #[test]
    fn the_keyboard_goes_to_the_focused_window_or_the_shell() {
        assert_eq!(front_pid(&reply(0)), Some(7));
        assert_eq!(front_pid(&reply(55)), Some(55));
        assert_eq!(front_pid(&(0, Vec::new())), None);
    }

    #[test]
    fn the_add_on_joins_the_enabled_ones_once() {
        let own = format!("'{UUID}'");
        assert_eq!(enabled_with("@as []"), Some(format!("[{own}]")));
        assert_eq!(enabled_with("['dock@x']\n"), Some(format!("['dock@x', {own}]")));
        assert_eq!(enabled_with(&format!("['dock@x', {own}]")), None);
        assert_eq!(enabled_with("nonsense"), None, "never overwritten");
        let meta: serde_json::Value = serde_json::from_str(FILES[0].1).unwrap();
        assert_eq!(meta["uuid"], UUID);
    }
}
