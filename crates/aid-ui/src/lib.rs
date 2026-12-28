//! aid-ui — Lets the assistant see and use the controls of open apps through the
//! accessibility bus (AT-SPI), the way a screen reader does. No screenshots.
//!
//! The assistant can look by itself, but it can only suggest an action. Pressing
//! or filling in anything takes the person's click, and by then the control must
//! still be the one they were shown.

use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

use zbus::blocking::{connection, Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT: &str = "/org/a11y/atspi/accessible/root";
/// Enough for one window, and short enough for the model to read.
const MAX_CONTROLS: usize = 80;
const MAX_VISITED: usize = 1500;
const MAX_TIME: Duration = Duration::from_secs(8);

/// Bits of an AT-SPI state set.
const STATE_SENSITIVE: u32 = 24;
const STATE_SHOWING: u32 = 25;

/// Apps and windows that are never read or used: password prompts, terminals
/// (typing there would be running commands), banking, private browsing, and the
/// assistant's own window, where the person approves things.
const BLOCKED: &[&str] = &[
    "bitwarden", "keepass", "1password", "pinentry", "seahorse", "keyring", "authenticat", "password", "passphrase",
    "polkit", "ssh", "term", "alacritty", "console", "bank", "paypal", "private browsing", "private window", "incognito",
    "assistant", "greeter",
];

pub fn is_app_blocked(app_name: &str, window_title: &str) -> bool {
    let names = [app_name.to_lowercase(), window_title.to_lowercase()];
    BLOCKED.iter().any(|blocked| names.iter().any(|name| name.contains(blocked)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiOp {
    Press,
    Focus,
    TypeText,
}

impl UiOp {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "press" => Some(Self::Press),
            "focus" => Some(Self::Focus),
            "type_text" => Some(Self::TypeText),
            _ => None,
        }
    }
}

/// One thing on the accessibility bus.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    app: String,
    path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    place: Place,
    pub role: String,
    pub label: String,
    /// The text in it, for a field.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    place: Place,
    pub app: String,
    pub title: String,
}

/// An action the person can approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    window: Window,
    control: Control,
    op: UiOp,
    text: String,
}

impl Action {
    /// What the person is asked.
    pub fn describe(&self) -> String {
        let name = if self.control.label.is_empty() { self.control.role.clone() } else { format!("“{}”", self.control.label) };
        let window = if self.window.title.is_empty() { &self.window.app } else { &self.window.title };
        match self.op {
            UiOp::Press => format!("Press {name} in {window}"),
            UiOp::Focus => format!("Go to {name} in {window}"),
            UiOp::TypeText => format!("Write in {name} in {window}:\n{}", self.text),
        }
    }
}

/// What the assistant saw last. Its refs only mean something until it looks again.
#[derive(Debug, Default)]
pub struct Sight {
    window: Option<Window>,
    controls: HashMap<String, Control>,
}

impl Sight {
    /// Turns the model's request into something the person can approve.
    pub fn suggest(&self, reference: &str, op: UiOp, text: &str) -> Result<Action, &'static str> {
        let window = self.window.clone().ok_or("Look at a window first.")?;
        let control = self.controls.get(reference).cloned().ok_or("There is no control with this ref. Look again.")?;
        if op == UiOp::TypeText && !is_field(&control.role) {
            return Err("This is not a text field.");
        }
        Ok(Action { window, control, op, text: text.to_string() })
    }
}

fn is_field(role: &str) -> bool {
    matches!(role, "text" | "entry" | "text box" | "search box" | "document text" | "editable text")
}

/// Roles worth telling the model about even without a name.
fn can_be_used(role: &str) -> bool {
    is_field(role)
        || matches!(
            role,
            "push button" | "button" | "toggle button" | "check box" | "radio button" | "switch" | "combo box" | "link"
                | "menu item" | "check menu item" | "radio menu item" | "page tab" | "list item" | "slider" | "spin button"
                | "menu"
        )
}

pub struct Desktop {
    bus: Connection,
}

fn failed(error: zbus::Error) -> io::Error {
    io::Error::other(format!("the open apps cannot be read: {error}"))
}

type Child = (String, OwnedObjectPath);

impl Desktop {
    pub fn connect() -> io::Result<Self> {
        let connect = || {
            let session = Connection::session()?;
            let bus = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?;
            let address: String = bus.call("GetAddress", &())?;
            connection::Builder::address(address.as_str())?.method_timeout(Duration::from_secs(2)).build()
        };
        connect().map(|bus| Self { bus }).map_err(failed)
    }

    fn proxy<'a>(&'a self, place: &'a Place, interface: &'static str) -> zbus::Result<Proxy<'a>> {
        // Without a cache: every question is asked once, and signals would pile up.
        zbus::blocking::proxy::Builder::new(&self.bus)
            .destination(place.app.as_str())?
            .path(place.path.as_str())?
            .interface(interface)?
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
    }

    fn children(&self, place: &Place) -> zbus::Result<Vec<Place>> {
        let children: Vec<Child> = self.proxy(place, "org.a11y.atspi.Accessible")?.call("GetChildren", &())?;
        Ok(children
            .into_iter()
            .filter(|(_, path)| !path.as_str().ends_with("/null"))
            .map(|(app, path)| Place { app, path: path.to_string() })
            .collect())
    }

    fn name(&self, place: &Place) -> zbus::Result<String> {
        self.proxy(place, "org.a11y.atspi.Accessible")?.get_property("Name")
    }

    fn role(&self, place: &Place) -> zbus::Result<String> {
        self.proxy(place, "org.a11y.atspi.Accessible")?.call("GetRoleName", &())
    }

    fn has_state(&self, place: &Place, state: u32) -> zbus::Result<bool> {
        let states: Vec<u32> = self.proxy(place, "org.a11y.atspi.Accessible")?.call("GetState", &())?;
        Ok(states.first().is_some_and(|states| states & (1 << state) != 0))
    }

    fn text(&self, place: &Place) -> zbus::Result<String> {
        self.proxy(place, "org.a11y.atspi.Text")?.call("GetText", &(0i32, 500i32))
    }

    /// The open windows the assistant may see.
    pub fn windows(&self) -> io::Result<Vec<Window>> {
        let root = Place { app: REGISTRY.into(), path: ROOT.into() };
        let mut windows = Vec::new();
        for app in self.children(&root).map_err(failed)? {
            // An app that does not answer is left out.
            let Ok(app_name) = self.name(&app) else { continue };
            for place in self.children(&app).unwrap_or_default() {
                let title = self.name(&place).unwrap_or_default();
                if !is_app_blocked(&app_name, &title) {
                    windows.push(Window { place, app: app_name.clone(), title });
                }
            }
        }
        Ok(windows)
    }

    /// Reads one window, found by a part of its title or app name. Returns the text
    /// for the model.
    pub fn look(&self, wanted: &str, sight: &mut Sight) -> io::Result<String> {
        *sight = Sight::default();
        let windows = self.windows()?;
        let wanted = wanted.trim().to_lowercase();
        let found = windows.iter().find(|window| {
            !wanted.is_empty() && (window.title.to_lowercase().contains(&wanted) || window.app.to_lowercase().contains(&wanted))
        });
        let Some(window) = found else {
            let list: Vec<String> = windows.iter().map(|window| format!("- {} ({})", window.title, window.app)).collect();
            return Ok(if list.is_empty() {
                "No window is open that you may see.".into()
            } else {
                format!("These windows are open. Look at one of them by its name:\n{}", list.join("\n"))
            });
        };
        let controls = self.controls(window);
        let mut text = format!("Window: {} ({})\n", window.title, window.app);
        for (number, control) in controls.into_iter().enumerate() {
            let reference = format!("r{}", number + 1);
            text.push_str(&format!("{reference} {}: {}", control.role, control.label));
            if !control.text.is_empty() {
                text.push_str(&format!(" [contains: {}]", control.text));
            }
            text.push('\n');
            sight.controls.insert(reference, control);
        }
        sight.window = Some(window.clone());
        Ok(text)
    }

    fn controls(&self, window: &Window) -> Vec<Control> {
        let started = Instant::now();
        let mut controls = Vec::new();
        let mut visited = 0;
        // Depth first, in the order the window shows things.
        let mut waiting = vec![window.place.clone()];
        while let Some(place) = waiting.pop() {
            visited += 1;
            if controls.len() >= MAX_CONTROLS || visited > MAX_VISITED || started.elapsed() > MAX_TIME {
                break;
            }
            let Ok(role) = self.role(&place) else { continue };
            // Never what is typed into a password field, not even its length.
            if role.contains("password") || !self.has_state(&place, STATE_SHOWING).unwrap_or(false) {
                continue;
            }
            let label = self.name(&place).unwrap_or_default();
            if visited > 1 && (can_be_used(&role) || !label.trim().is_empty()) {
                let text = if is_field(&role) { self.text(&place).unwrap_or_default() } else { String::new() };
                controls.push(Control { place: place.clone(), role, label: shorten(&label), text: shorten(&text) });
            }
            let mut children = self.children(&place).unwrap_or_default();
            children.reverse();
            waiting.extend(children);
        }
        controls
    }

    /// Does what the person approved, if the control is still the same.
    pub fn carry_out(&self, action: &Action) -> io::Result<()> {
        let changed = || io::Error::other("The window has changed. Ask the assistant to look again.");
        let title = self.name(&action.window.place).map_err(|_| changed())?;
        if title != action.window.title || is_app_blocked(&action.window.app, &title) {
            return Err(changed());
        }
        let place = &action.control.place;
        let same = self.role(place).is_ok_and(|role| role == action.control.role)
            && self.name(place).is_ok_and(|label| shorten(&label) == action.control.label)
            && self.has_state(place, STATE_SHOWING).unwrap_or(false);
        if !same {
            return Err(changed());
        }
        if !self.has_state(place, STATE_SENSITIVE).unwrap_or(false) {
            return Err(io::Error::other("This control is greyed out."));
        }
        let done: zbus::Result<bool> = match action.op {
            UiOp::Press => self.proxy(place, "org.a11y.atspi.Action").and_then(|p| p.call("DoAction", &(0i32,))),
            UiOp::Focus => self.proxy(place, "org.a11y.atspi.Component").and_then(|p| p.call("GrabFocus", &())),
            UiOp::TypeText => {
                self.proxy(place, "org.a11y.atspi.EditableText").and_then(|p| p.call("SetTextContents", &(&action.text,)))
            }
        };
        match done {
            Ok(true) => Ok(()),
            _ => Err(io::Error::other("The app did not accept this.")),
        }
    }
}

/// Labels and texts of up to 200 characters, on one line.
fn shorten(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_sees_passwords_terminals_or_its_own_window() {
        for (app, title) in [
            ("KeePassXC", "Vault"),
            ("LibreWolf", "LibreWolf — Private Browsing"),
            ("pinentry-gtk", "Enter passphrase"),
            ("com.system76.CosmicTerm", ""),
            ("gjs", "Assistant"),
            ("Firefox", "HDFC Bank – NetBanking"),
        ] {
            assert!(is_app_blocked(app, title), "{app} {title}");
        }
        assert!(!is_app_blocked("org.gnome.Calculator", "Calculator"));
    }

    #[test]
    fn suggests_only_what_it_saw() {
        let place = Place { app: ":1.5".into(), path: "/a".into() };
        let control = |role: &str| Control { place: place.clone(), role: role.into(), label: "Save".into(), text: String::new() };
        let sight = Sight {
            window: Some(Window { place: place.clone(), app: "Notes".into(), title: "Daily".into() }),
            controls: HashMap::from([("r1".into(), control("push button")), ("r2".into(), control("entry"))]),
        };
        assert_eq!(sight.suggest("r1", UiOp::Press, "").unwrap().describe(), "Press “Save” in Daily");
        assert!(sight.suggest("r9", UiOp::Press, "").is_err());
        assert!(sight.suggest("r1", UiOp::TypeText, "x").is_err());
        assert_eq!(sight.suggest("r2", UiOp::TypeText, "x").unwrap().describe(), "Write in “Save” in Daily:\nx");
        assert!(Sight::default().suggest("r1", UiOp::Press, "").is_err());
    }
}
