use std::io::Write;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use miop_http::Timeouts;
use miop_system::pad::{Family, PadButton};
use miop_system::routed;
use slint::ComponentHandle;

use super::{App, post};
use crate::overlays::{Kind, Modal, Toast};
use crate::padmap::PadMap;
use crate::portal::{Change, Portal, Reading, command, judge, names, next_check};
use crate::screen::Action;

const KEY: &str = "portal";
const SETTLE: Duration = Duration::from_millis(700);
const TIMEOUTS: Timeouts = Timeouts::new(5, 5, 10);
const MOST: u64 = 64 * 1024;

/// Plain HTTP on purpose: a captive portal can only answer in place of a page that is not encrypted.
static PAGE: LazyLock<String> = LazyLock::new(|| {
    std::env::var("MIOP_PORTAL_URL")
        .unwrap_or_else(|_| "http://detectportal.firefox.com/success.txt".into())
});

pub(super) enum Nudge {
    Network,
    Window(bool),
}

#[derive(Default)]
pub(super) struct PortalUi {
    state: Portal,
    window: Option<Window>,
    nudge: Option<Sender<Nudge>>,
}

struct Window {
    pad: ChildStdin,
    names: String,
}

impl Window {
    fn send(&mut self, line: &str) {
        if let Err(e) = writeln!(self.pad, "{line}") {
            eprintln!("miop: the login window does not listen: {e}");
        }
    }
}

fn ask() -> Reading {
    let agent = miop_http::agent(TIMEOUTS);
    let answer = agent
        .get(PAGE.as_str())
        .config()
        .max_redirects(0)
        .build()
        .header("cache-control", "no-cache")
        .call();
    let Ok(mut response) = answer else {
        return Reading::Silent;
    };
    let status = response.status().as_u16();
    match response
        .body_mut()
        .with_config()
        .limit(MOST)
        .lossy_utf8(true)
        .read_to_string()
    {
        Ok(body) => judge(status, &body),
        // A login page can be longer than the limit. The expected answer never is.
        Err(miop_http::ureq::Error::BodyExceedsLimit(_)) => Reading::Portal,
        Err(_) => judge(status, ""),
    }
}

fn watch(nudges: &Receiver<Nudge>) {
    let mut told = None;
    let mut window = false;
    loop {
        let reading = if routed() { ask() } else { Reading::Offline };
        if told != Some(reading) {
            told = Some(reading);
            post(move |app| app.portal_heard(reading));
        }
        let Ok(nudge) = nudges.recv_timeout(next_check(reading, window)) else {
            continue;
        };
        let mut heard = Some(nudge);
        while let Some(nudge) = heard {
            match nudge {
                Nudge::Network => {}
                Nudge::Window(open) => {
                    window = open;
                    told = None;
                }
            }
            heard = nudges.recv_timeout(SETTLE).ok();
        }
    }
}

impl App {
    pub(super) fn watch_portals(&mut self) -> Sender<Nudge> {
        let (nudge, nudges) = channel();
        self.portal.nudge = Some(nudge.clone());
        if cfg!(target_os = "linux")
            && let Err(e) = std::thread::Builder::new()
                .name("portal".into())
                .spawn(move || watch(&nudges))
        {
            eprintln!("miop: cannot look for captive portals: {e}");
        }
        nudge
    }

    pub(super) fn portal_found(&self) -> bool {
        self.portal.state.found()
    }

    pub(super) fn portal_window(&self) -> bool {
        self.portal.window.is_some()
    }

    fn portal_heard(&mut self, reading: Reading) {
        // Some portals drop the connection for a moment while they let the PC in.
        if reading == Reading::Offline && self.portal_window() {
            return;
        }
        let Some(change) = self.portal.state.heard(reading) else {
            return;
        };
        match change {
            Change::Found => self.overlays.push_modal(
                Modal::new(
                    Kind::Info,
                    "wifi",
                    "Captive portal detected",
                    "Login",
                    Some(Action::PortalLogin),
                )
                .body("This network needs a login before it lets you online.")
                .secondary("Close", None)
                .back_closes()
                .key(KEY),
            ),
            Change::Passed | Change::Gone => {
                self.overlays.close_modal(KEY);
                // The window closes itself when nobody holds its input any more.
                self.portal.window = None;
            }
        }
        self.sync_overlays();
        self.sync_sheet();
        if change == Change::Passed {
            self.push_toast(Toast::new(Kind::Ok, "wifi", "You are online").key(KEY));
            self.network_up();
        }
    }

    pub(super) fn portal_login(&mut self) {
        if self.portal_window() {
            return;
        }
        self.close_sheet();
        self.overlays.close_modal(KEY);
        self.sync_overlays();
        let scale = self.ui().map_or(1.0, |ui| ui.window().scale_factor());
        let tokens = self.prefs.theme.tokens();
        let colour = |rgba: u32| format!("#{:06x}", rgba >> 8);
        let started = Command::new("miop-portal")
            .args(["--scale", &scale.to_string()])
            .args(["--surface", &colour(tokens.surface)])
            .args(["--text", &colour(tokens.text)])
            .args(["--accent", &colour(tokens.accent)])
            .args(["--on-accent", &colour(tokens.on_accent)])
            .arg(PAGE.as_str())
            .stdin(Stdio::piped())
            .spawn();
        let mut child = match started {
            Ok(child) => child,
            Err(e) => {
                eprintln!("miop: cannot open the login window: {e}");
                self.portal_failed();
                return;
            }
        };
        self.portal.window = child.stdin.take().map(|pad| Window {
            pad,
            names: String::new(),
        });
        self.portal_nudge(true);
        std::thread::spawn(move || {
            let ok = child.wait().is_ok_and(|status| status.success());
            post(move |app| app.portal_closed(ok));
        });
    }

    fn portal_closed(&mut self, ok: bool) {
        self.portal.window = None;
        self.portal_nudge(false);
        self.user_active();
        if !ok {
            self.portal_failed();
        }
    }

    fn portal_failed(&mut self) {
        self.push_toast(Toast::new(Kind::Danger, "wifi", "The login page could not open").key(KEY));
    }

    fn portal_nudge(&self, open: bool) {
        if let Some(nudge) = &self.portal.nudge {
            let _ = nudge.send(Nudge::Window(open));
        }
    }

    pub(super) fn portal_pad(&mut self, family: Family, map: PadMap, button: PadButton) -> bool {
        let Some(window) = &mut self.portal.window else {
            return false;
        };
        let names = names(family, map);
        if window.names != names {
            window.send(&names);
            window.names = names;
        }
        if let Some(command) = command(button) {
            window.send(command);
        }
        self.user_active();
        true
    }
}
