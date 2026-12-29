//! The core's `Accessibility` over AT-SPI: read the bound target's tree, and
//! act on its elements without the pointer (Action, Component.GrabFocus,
//! EditableText). Generic over the D-Bus seam so it is tested on any OS.

use freefall_client_core::backend::{Accessibility, AxAction};
use freefall_client_core::privacy::{AxNode, ProcessProbe, SECURE_ROLE, TargetBinding};
use freefall_client_core::protocol::AxElement;

use crate::atspi::{self, Listed, PRESS_ACTIONS, Source};
use crate::shell::{self, Reply};

pub struct AtspiAx<S: Source> {
    pub src: S,
    probe: Box<dyn ProcessProbe>,
    /// Objects behind the last tree read (the session re-reads right before acting).
    listed: Vec<Listed>,
    last_target: Option<TargetBinding>,
    /// Wayland, whole screen: asks the desktop where its windows are. None:
    /// the apps know (X11), or the frame is one window (Private mode).
    places: Option<Places>,
    launcher: Option<Launcher>,
}

/// The GNOME add-on's answer; None when it is not running.
pub type Places = Box<dyn FnMut() -> Option<Reply>>;
/// Opens an app by name (`shell::open`).
pub type Launcher = Box<dyn FnMut(&str) -> Option<String>>;

impl<S: Source> AtspiAx<S> {
    pub fn new(src: S, probe: Box<dyn ProcessProbe>) -> Self {
        AtspiAx {
            src,
            probe,
            listed: Vec::new(),
            last_target: None,
            places: None,
            launcher: None,
        }
    }

    pub fn with_places(mut self, places: Places) -> Self {
        self.places = Some(places);
        self
    }

    pub fn with_launcher(mut self, launcher: Launcher) -> Self {
        self.launcher = Some(launcher);
        self
    }

    fn shell(&mut self) -> Option<Reply> {
        self.places.as_mut().and_then(|ask| ask())
    }
}

impl<S: Source> Accessibility for AtspiAx<S> {
    fn open_app(&mut self, name: &str) -> Option<String> {
        self.launcher.as_mut().and_then(|open| open(name))
    }

    fn front(&mut self) -> Option<(TargetBinding, String)> {
        let pid = match self.shell() {
            Some(reply) => Some(shell::front_pid(&reply)?),
            None => None,
        };
        atspi::front_app(&mut self.src, self.probe.as_ref(), pid)
    }

    fn tree(&mut self, target: TargetBinding, region: [f64; 4], frame: [u32; 2]) -> Result<Vec<AxNode>, String> {
        // GNOME Shell's own rows (reply.0 is its pid) are in screen points.
        let shell = match &self.places {
            Some(_) => self.shell().or(Some((0, Vec::new()))).filter(|r| r.0 != target.pid),
            None => None,
        };
        let (roots, listed) = atspi::read_tree(
            &mut self.src,
            target,
            self.probe.as_ref(),
            region,
            frame,
            shell.as_ref(),
        )?;
        self.listed = listed;
        self.last_target = Some(target);
        Ok(roots)
    }

    fn act(&mut self, target: TargetBinding, element: &AxElement, action: &AxAction) -> Result<&'static str, String> {
        if self.last_target != Some(target) || self.probe.start_time(target.pid) != Some(target.start_time) {
            return Err("stale_target".into());
        }
        let rect = [element.x, element.y, element.w, element.h];
        let found = atspi::find(
            &self.listed,
            &element.role,
            element.title.as_ref(),
            element.label.as_ref(),
            rect,
        )
        .ok_or("stale_target")?
        .obj
        .clone();
        if element.role == SECURE_ROLE {
            // A password field: focus only. Its text is never read or set
            // through AT-SPI; the session types keys after the user's yes.
            return match action {
                AxAction::Press | AxAction::Focus => self.src.grab_focus(&found).map(|_| "ax-focus"),
                AxAction::Insert(_) => Err("bad_command: a password field is never typed into by element".into()),
            };
        }
        match action {
            AxAction::Press => self.src.do_action(&found, &PRESS_ACTIONS).map(|_| "ax-press"),
            AxAction::Focus => self.src.grab_focus(&found).map(|_| "ax-focus"),
            AxAction::Insert(text) => self.src.insert_text(&found, text).map(|_| "ax-insert"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atspi::tests::{Alive, FakeBus, obj};
    use freefall_client_core::privacy::element_table;
    use std::collections::HashMap;

    #[test]
    fn on_wayland_the_desktop_says_which_app_is_in_front_and_where_it_is() {
        let probe = || Box::new(Alive(HashMap::from([(10, 7), (20, 9)])));
        let target = TargetBinding { pid: 10, start_time: 7 };
        let (region, frame) = ([0.0, 0.0, 800.0, 600.0], [800, 600]);
        // The fixture says its window is at 100,100; the desktop has it at 130,150.
        let at = |shell: u32| {
            (
                shell,
                vec![(10, "Freefall Fixture".into(), (130, 150, 400, 300), (0, 0, 0, 0), true)],
            )
        };
        let mut ax = AtspiAx::new(FakeBus::fixture(), probe()).with_places(Box::new(move || Some(at(0))));
        assert_eq!(ax.front().unwrap().0, target);
        let roots = ax.tree(target, region, frame).unwrap();
        let (table, _) = element_table(&roots, target, frame);
        let go = table.iter().find(|e| e.title.as_deref() == Some("Go")).unwrap();
        assert_eq!([go.x, go.y], [140, 220]);
        // The keyboard goes to another process (GNOME Shell's overview).
        let mut ax = AtspiAx::new(FakeBus::fixture(), probe()).with_places(Box::new(move || Some(at(20))));
        assert_eq!(ax.front().unwrap().0.pid, 20);
        // Without the add-on nothing is listed at a wrong place, and a
        // focused password field is still found.
        let mut bus = FakeBus::fixture();
        bus.nodes.get_mut(&obj(":1.5", "/pw")).unwrap().0.states[0] |= 1 << atspi::state::FOCUSED;
        let mut ax = AtspiAx::new(bus, probe()).with_places(Box::new(|| None));
        let roots = ax.tree(target, region, frame).unwrap();
        assert!(element_table(&roots, target, frame).0.is_empty());
        assert!(freefall_client_core::privacy::types_into_secure(&roots, target, None));
    }

    #[test]
    fn acts_on_the_listed_object_and_refuses_stale_ones() {
        let target = TargetBinding { pid: 10, start_time: 7 };
        let mut ax = AtspiAx::new(FakeBus::fixture(), Box::new(Alive(HashMap::from([(10, 7)]))));
        let region = [100.0, 100.0, 400.0, 300.0];
        let roots = ax.tree(target, region, [400, 300]).unwrap();
        let (table, _) = element_table(&roots, target, [400, 300]);
        let go = table.iter().find(|e| e.title.as_deref() == Some("Go")).unwrap().clone();
        let name = table
            .iter()
            .find(|e| e.title.as_deref() == Some("Name"))
            .unwrap()
            .clone();
        assert_eq!(ax.act(target, &go, &AxAction::Press), Ok("ax-press"));
        assert_eq!(ax.act(target, &name, &AxAction::Focus), Ok("ax-focus"));
        assert_eq!(ax.act(target, &name, &AxAction::Insert("hi".into())), Ok("ax-insert"));
        assert_eq!(
            ax.src.acted,
            vec![
                ("press".into(), obj(":1.5", "/go")),
                ("focus".into(), obj(":1.5", "/name")),
                ("insert hi".into(), obj(":1.5", "/name"))
            ]
        );
        let mut moved = go.clone();
        moved.x += 5;
        assert_eq!(ax.act(target, &moved, &AxAction::Press), Err("stale_target".into()));
        let other = TargetBinding { pid: 20, start_time: 9 };
        assert_eq!(ax.act(other, &go, &AxAction::Press), Err("stale_target".into()));
        // A password field is listed by role and frame only: focus and
        // press only focus it; it is never typed into through AT-SPI (the
        // session posts keys after the user's yes).
        let pw = table.iter().find(|e| e.role == "password").unwrap().clone();
        assert_eq!((pw.title.as_ref(), pw.value.as_ref()), (None, None));
        ax.src.acted.clear();
        assert_eq!(ax.act(target, &pw, &AxAction::Focus), Ok("ax-focus"));
        assert_eq!(ax.act(target, &pw, &AxAction::Press), Ok("ax-focus"));
        assert!(ax.act(target, &pw, &AxAction::Insert("x".into())).is_err());
        assert_eq!(
            ax.src.acted,
            vec![
                ("focus".into(), obj(":1.5", "/pw")),
                ("focus".into(), obj(":1.5", "/pw"))
            ]
        );
        // The old named row is not there.
        let named = AxElement {
            role: "field".into(),
            title: Some("Password".into()),
            ..pw
        };
        assert_eq!(
            ax.act(target, &named, &AxAction::Insert("x".into())),
            Err("stale_target".into())
        );
    }
}
