//! The AT-SPI bus over zbus (Linux only): the registry's applications, the
//! pid behind each connection, and per-object Accessible, Component, Text,
//! Action and EditableText calls. The walk rules live in `atspi`.
//!
//! Never run on real Linux by its author: cross-checked from macOS; the Xvfb
//! end-to-end test exercises it against at-spi2-core and a GTK app.

use std::collections::HashMap;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, OwnedObjectPath, OwnedValue, Type, Value};

use crate::atspi::{MAX_NODES, MAX_TEXT, NodeInfo, ObjRef, ROLE_PASSWORD_TEXT, Source, press_action_index, role};

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const TEXT: &str = "org.a11y.atspi.Text";
const EDITABLE: &str = "org.a11y.atspi.EditableText";
const ACTION: &str = "org.a11y.atspi.Action";
/// ATSPI_COORD_TYPE_SCREEN.
const COORD_SCREEN: u32 = 0;
/// ATSPI_COORD_TYPE_WINDOW. On Wayland an app does not know its place on
/// screen, and GTK 4 then answers 0,0 for every element in screen coordinates.
const COORD_WINDOW: u32 = 1;
/// A busy application must not stall the client.
const CALL_TIMEOUT: Duration = Duration::from_millis(1500);
/// Elements asked about at once. One question at a time took 0.5 s for a
/// calculator, longer than the brain waits for a table.
const AT_ONCE: usize = 8;

type Reply<'a> = Pin<Box<dyn Future<Output = Result<zbus::Message, String>> + 'a>>;

fn read<R: DeserializeOwned + Type>(reply: &Result<zbus::Message, String>) -> Result<R, String> {
    reply.as_ref().map_err(Clone::clone)?.body().deserialize().map_err(e)
}

/// Wait for every reply, in the order asked.
fn all(mut asked: Vec<Reply>) -> Vec<Result<zbus::Message, String>> {
    let mut out: Vec<_> = asked.iter().map(|_| None).collect();
    zbus::block_on(std::future::poll_fn(|cx| {
        for (reply, got) in asked.iter_mut().zip(&mut out) {
            if got.is_none()
                && let Poll::Ready(r) = reply.as_mut().poll(cx)
            {
                *got = Some(r);
            }
        }
        if out.iter().all(Option::is_some) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }));
    out.into_iter().flatten().collect()
}

fn e<E: std::fmt::Display>(err: E) -> String {
    format!("at-spi: {err}")
}

pub struct DbusSource {
    conn: Connection,
    coords: u32,
    /// Read ahead by `children`, taken by `info`; emptied when a walk starts.
    ahead: HashMap<ObjRef, Result<NodeInfo, String>>,
}

impl DbusSource {
    /// Connect to the accessibility bus (its address comes from the session
    /// bus), turning toolkit accessibility on for apps that wait for it.
    /// Called only for Private mode (an element table of the bound target)
    /// and Drive (the front app's); other full-screen sessions never connect,
    /// so they never switch it on.
    pub fn connect(wayland: bool) -> Result<DbusSource, String> {
        let session = Connection::session().map_err(e)?;
        // org.a11y.Status.IsEnabled = true: GTK4 and Qt only expose their
        // trees once an assistive technology is announced. Best effort.
        let _ = session.call_method(
            Some("org.a11y.Bus"),
            "/org/a11y/bus",
            Some("org.freedesktop.DBus.Properties"),
            "Set",
            &("org.a11y.Status", "IsEnabled", Value::from(true)),
        );
        let address: String = session
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some("org.a11y.Bus"),
                "GetAddress",
                &(),
            )
            .map_err(e)?
            .body()
            .deserialize()
            .map_err(e)?;
        let conn = zbus::blocking::connection::Builder::address(address.as_str())
            .map_err(e)?
            .method_timeout(CALL_TIMEOUT)
            .build()
            .map_err(e)?;
        Ok(DbusSource {
            conn,
            coords: if wayland { COORD_WINDOW } else { COORD_SCREEN },
            ahead: HashMap::new(),
        })
    }

    fn call<B, R>(&self, dest: &str, path: &str, iface: &str, method: &str, body: &B) -> Result<R, String>
    where
        B: Serialize + DynamicType,
        R: DeserializeOwned + Type,
    {
        self.conn
            .call_method(Some(dest), path, Some(iface), method, body)
            .map_err(e)?
            .body()
            .deserialize::<R>()
            .map_err(e)
    }

    fn prop<T>(&self, dest: &str, path: &str, iface: &str, name: &str) -> Result<T, String>
    where
        T: TryFrom<OwnedValue>,
        T::Error: std::fmt::Display,
    {
        let v: OwnedValue = self.call(dest, path, "org.freedesktop.DBus.Properties", "Get", &(iface, name))?;
        T::try_from(v).map_err(e)
    }

    fn ask<'a, B>(&'a self, o: &'a ObjRef, iface: &'a str, method: &'a str, body: B) -> Reply<'a>
    where
        B: Serialize + DynamicType + 'a,
    {
        let conn = self.conn.inner();
        Box::pin(async move {
            conn.call_method(Some(o.bus.as_str()), o.path.as_str(), Some(iface), method, &body)
                .await
                .map_err(e)
        })
    }

    /// What `info` returns, for up to `AT_ONCE` elements in one go.
    fn infos(&self, objs: &[ObjRef]) -> Vec<Result<NodeInfo, String>> {
        const PROPS: &str = "org.freedesktop.DBus.Properties";
        let asked = objs.iter().flat_map(|o| {
            [
                self.ask(o, ACCESSIBLE, "GetInterfaces", ()),
                self.ask(o, ACCESSIBLE, "GetRole", ()),
                self.ask(o, ACCESSIBLE, "GetRoleName", ()),
                self.ask(o, ACCESSIBLE, "GetState", ()),
                self.ask(o, PROPS, "Get", (ACCESSIBLE, "Name")),
                self.ask(o, PROPS, "Get", (ACCESSIBLE, "Description")),
                // An error for an element without Component: no place.
                self.ask(o, COMPONENT, "GetExtents", (self.coords,)),
            ]
        });
        let replies = all(asked.collect());
        let text = |r| {
            read::<OwnedValue>(r)
                .ok()
                .and_then(|v| String::try_from(v).ok())
                .unwrap_or_default()
        };
        objs.iter()
            .zip(replies.chunks(7))
            .map(|(o, r)| {
                let role_name: String = read(&r[2])?;
                let mut name = text(&r[4]);
                if name.is_empty() && !matches!(role(&role_name).0, "group" | "window" | "text" | "image") {
                    name = self.label(o).unwrap_or_default();
                }
                Ok(NodeInfo {
                    interfaces: read(&r[0])?,
                    role: read(&r[1])?,
                    role_name,
                    states: read(&r[3])?,
                    name,
                    description: text(&r[5]),
                    extents: read::<(i32, i32, i32, i32)>(&r[6])
                        .ok()
                        .map(|(x, y, w, h)| [x, y, w, h]),
                })
            })
            .collect()
    }

    /// Application names for `--private`, with each application's pid.
    pub fn app_names(&mut self) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        for app in self.apps().unwrap_or_default() {
            if let (Some(pid), Some(name)) = (
                self.pid(&app.bus),
                self.prop::<String>(&app.bus, &app.path, ACCESSIBLE, "Name").ok(),
            ) {
                out.push((pid, name));
            }
        }
        out
    }
}

impl DbusSource {
    /// The name of the label that names `o`: GTK 4 gives menu items and form
    /// fields no name of their own, only this link.
    fn label(&self, o: &ObjRef) -> Option<String> {
        const LABELLED_BY: u32 = 2;
        type Relations = Vec<(u32, Vec<(String, OwnedObjectPath)>)>;
        let relations: Relations = self.call(&o.bus, &o.path, ACCESSIBLE, "GetRelationSet", &()).ok()?;
        let (_, labels) = relations.into_iter().find(|(kind, _)| *kind == LABELLED_BY)?;
        // Only the same application's own label.
        let (bus, path) = labels.into_iter().find(|(bus, _)| *bus == o.bus)?;
        let named: String = self.prop(&bus, path.as_str(), ACCESSIBLE, "Name").unwrap_or_default();
        if !named.is_empty() {
            return Some(named);
        }
        // A menu item's label has only text. Password text is never read.
        let kind: u32 = self.call(&bus, path.as_str(), ACCESSIBLE, "GetRole", &()).ok()?;
        (kind != ROLE_PASSWORD_TEXT)
            .then(|| self.call(&bus, path.as_str(), TEXT, "GetText", &(0i32, MAX_TEXT)).ok())
            .flatten()
    }
}

impl Source for DbusSource {
    fn apps(&mut self) -> Result<Vec<ObjRef>, String> {
        self.ahead.clear();
        let kids: Vec<(String, OwnedObjectPath)> = self.call(REGISTRY, ROOT, ACCESSIBLE, "GetChildren", &())?;
        Ok(kids
            .into_iter()
            .map(|(bus, path)| ObjRef {
                bus,
                path: path.as_str().to_string(),
            })
            .collect())
    }

    fn pid(&mut self, bus: &str) -> Option<u32> {
        self.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetConnectionUnixProcessID",
            &(bus,),
        )
        .ok()
    }

    fn info(&mut self, o: &ObjRef) -> Result<NodeInfo, String> {
        match self.ahead.remove(o) {
            Some(info) => info,
            None => self.infos(std::slice::from_ref(o)).remove(0),
        }
    }

    fn children(&mut self, o: &ObjRef) -> Result<Vec<ObjRef>, String> {
        let kids: Vec<(String, OwnedObjectPath)> = self.call(&o.bus, &o.path, ACCESSIBLE, "GetChildren", &())?;
        let kids: Vec<_> = kids
            .into_iter()
            .map(|(bus, path)| ObjRef {
                bus,
                path: path.as_str().to_string(),
            })
            .collect();
        // Only this application's: the walk checks any other one first.
        let own: Vec<_> = kids
            .iter()
            .filter(|k| k.bus == o.bus)
            .take(MAX_NODES)
            .cloned()
            .collect();
        for some in own.chunks(AT_ONCE) {
            let read = self.infos(some);
            self.ahead.extend(some.iter().cloned().zip(read));
        }
        Ok(kids)
    }

    fn text(&mut self, o: &ObjRef, max: i32) -> Option<String> {
        self.call(&o.bus, &o.path, TEXT, "GetText", &(0i32, max)).ok()
    }

    fn do_action(&mut self, o: &ObjRef, preferred: &[&str]) -> Result<(), String> {
        // The count and one name at a time, never GetActions: Ubuntu 22.04's
        // at-spi2-atk aborts the application on it (press_action_index).
        let count: i32 = self.prop(&o.bus, &o.path, ACTION, "NActions")?;
        if count <= 0 {
            return Err("bad_command: the element has no action".into());
        }
        // GetName(i) is the untranslated name `preferred` holds (#1142);
        // GetLocalizedName(i), in the desktop's language, only when it fails.
        let untranslated = |i: i32| -> Option<String> { self.call(&o.bus, &o.path, ACTION, "GetName", &(i,)).ok() };
        let localized =
            |i: i32| -> Option<String> { self.call(&o.bus, &o.path, ACTION, "GetLocalizedName", &(i,)).ok() };
        // Only a known press-like action: the first action of an unknown
        // element could do anything (delete, expand, open a menu).
        let index = press_action_index(count as usize, untranslated, localized, preferred)
            .ok_or("bad_command: the element has no press action (click, press, activate, toggle, jump or open)")?;
        let ok: bool = self.call(&o.bus, &o.path, ACTION, "DoAction", &(index,))?;
        if ok {
            Ok(())
        } else {
            Err("bad_command: the action was refused".into())
        }
    }

    fn grab_focus(&mut self, o: &ObjRef) -> Result<(), String> {
        let ok: bool = self.call(&o.bus, &o.path, COMPONENT, "GrabFocus", &())?;
        if ok {
            Ok(())
        } else {
            Err("bad_command: focus was refused".into())
        }
    }

    fn insert_text(&mut self, o: &ObjRef, text: &str) -> Result<(), String> {
        let caret: i32 = self.prop(&o.bus, &o.path, TEXT, "CaretOffset").unwrap_or(-1);
        let position = if caret >= 0 {
            caret
        } else {
            self.prop(&o.bus, &o.path, TEXT, "CharacterCount").unwrap_or(0)
        };
        let length = text.chars().count() as i32;
        let ok: bool = self.call(&o.bus, &o.path, EDITABLE, "InsertText", &(position, text, length))?;
        if ok {
            Ok(())
        } else {
            Err("bad_command: the field refused the text".into())
        }
    }
}
