//! The user's yes to one line in Drive, asked with a desktop notification:
//! answering in the terminal would move the keyboard there, and the line
//! would then act on the terminal.

use std::collections::HashMap;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use zbus::blocking::Connection;
use zbus::zvariant::Value;

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The brain stops waiting after 60 s (`countdown_s`).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(58);
const ALLOW: &str = "allow";

/// Ask about `summary`; false on "Don't allow", a dismissed notification, no
/// answer, a stop (`go_on` returned false) or no notification service.
pub fn ask(summary: &str, go_on: &mut dyn FnMut() -> bool) -> bool {
    match try_ask(summary, go_on) {
        Ok(yes) => yes,
        Err(err) => {
            eprintln!("could not ask you to confirm, so it was refused: {err}");
            false
        }
    }
}

fn try_ask(summary: &str, go_on: &mut dyn FnMut() -> bool) -> zbus::Result<bool> {
    let conn = Connection::session()?;
    let proxy = zbus::blocking::Proxy::new(&conn, NAME, PATH, NAME)?;
    // Subscribed before Notify, so a quick answer is not missed.
    let signals = proxy.receive_all_signals()?;
    let id: u32 = proxy.call(
        "Notify",
        &(
            "Freefall",
            0u32,
            "",
            "Freefall asks: allow this?",
            escaped(summary),
            [ALLOW, "Allow", "deny", "Don't allow"].as_slice(),
            // Critical: stays on screen until it is answered.
            HashMap::from([("urgency", Value::from(2u8))]),
            0i32,
        ),
    )?;
    let (tx, answered) = channel();
    std::thread::spawn(move || {
        for msg in signals {
            let body = msg.body();
            let yes = match msg.header().member().map(|m| m.as_str()) {
                Some("ActionInvoked") => match body.deserialize::<(u32, String)>() {
                    Ok((n, action)) if n == id => action == ALLOW,
                    _ => continue,
                },
                Some("NotificationClosed") => match body.deserialize::<(u32, u32)>() {
                    Ok((n, _)) if n == id => false,
                    _ => continue,
                },
                _ => continue,
            };
            let _ = tx.send(yes);
            return;
        }
    });
    let end = Instant::now() + ANSWER_TIMEOUT;
    let answer = loop {
        match answered.recv_timeout(Duration::from_millis(50)) {
            Ok(yes) => break yes,
            Err(RecvTimeoutError::Timeout) if Instant::now() < end && go_on() => {}
            Err(_) => break false,
        }
    };
    let _: zbus::Result<()> = proxy.call("CloseNotification", &(id,));
    Ok(answer)
}

/// The body is markup: the line is text from a model, never tags.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_line_is_shown_as_text() {
        assert_eq!(super::escaped("type \"<b>&\""), "type \"&lt;b&gt;&amp;\"");
    }
}
