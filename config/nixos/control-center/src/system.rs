//! Reads and changes the switches and sliders. Everything goes through the services
//! that COSMIC's own applets and Settings use, so all of them always agree.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use cosmic::cosmic_config::{Config, ConfigGet, ConfigSet};
use tokio::process::Command;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Properties = HashMap<String, OwnedVariant>;

const NETWORK: Object = Object {
    service: "org.freedesktop.NetworkManager",
    path: "/org/freedesktop/NetworkManager",
    interface: "org.freedesktop.NetworkManager",
};
const POWER_MODE: Object = Object {
    service: "net.hadess.PowerProfiles",
    path: "/net/hadess/PowerProfiles",
    interface: "net.hadess.PowerProfiles",
};
const BATTERY: Object = Object {
    service: "org.freedesktop.UPower",
    path: "/org/freedesktop/UPower/devices/DisplayDevice",
    interface: "org.freedesktop.UPower.Device",
};
const KEYBOARD_LIGHT: Object = Object {
    service: "org.freedesktop.UPower",
    path: "/org/freedesktop/UPower/KbdBacklight",
    interface: "org.freedesktop.UPower.KbdBacklight",
};
const SETTINGS: Object = Object {
    service: "com.system76.CosmicSettingsDaemon",
    path: "/com/system76/CosmicSettingsDaemon",
    interface: "com.system76.CosmicSettingsDaemon",
};
const BLUEZ: &str = "org.bluez";
const PLAYERS: &str = "org.mpris.MediaPlayer2.";

/// What the panel shows. A part is `None` where this computer does not have it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub wifi: Option<Radio>,
    pub bluetooth: Option<Radio>,
    pub quiet: bool,
    pub dark: bool,
    pub tiling: bool,
    pub saver: Option<bool>,
    /// In percent, by slider.
    pub levels: HashMap<Slider, u32>,
    pub muted: bool,
    pub battery: Option<Battery>,
    pub playing: Option<Playing>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Radio {
    pub on: bool,
    /// The network or the device it is connected to.
    pub connected: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battery {
    pub percent: u32,
    pub charging: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    player: String,
    pub title: String,
    pub artist: String,
    pub running: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slider {
    Screen,
    Keyboard,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Wifi,
    Bluetooth,
    Quiet,
    Dark,
    Saver,
    Tiling,
}

#[derive(Clone, Copy, Debug)]
pub enum Media {
    Previous,
    PlayPause,
    Next,
}

struct Object {
    service: &'static str,
    path: &'static str,
    interface: &'static str,
}

impl Object {
    async fn get<T: TryFrom<OwnedVariant>>(&self, bus: &Connection, name: &str) -> Option<T> {
        get(bus, self.service, self.path, self.interface, name).await
    }

    async fn set(&self, bus: &Connection, name: &str, value: Variant<'_>) -> Result<(), Error> {
        set(bus, self.service, self.path, self.interface, name, value).await
    }
}

async fn get<T: TryFrom<OwnedVariant>>(
    bus: &Connection,
    service: &str,
    path: &str,
    interface: &str,
    name: &str,
) -> Option<T> {
    let properties = Some("org.freedesktop.DBus.Properties");
    let reply = bus
        .call_method(Some(service), path, properties, "Get", &(interface, name))
        .await
        .ok()?;
    reply
        .body()
        .deserialize::<OwnedVariant>()
        .ok()?
        .try_into()
        .ok()
}

async fn set(
    bus: &Connection,
    service: &str,
    path: &str,
    interface: &str,
    name: &str,
    value: Variant<'_>,
) -> Result<(), Error> {
    let properties = Some("org.freedesktop.DBus.Properties");
    bus.call_method(
        Some(service),
        path,
        properties,
        "Set",
        &(interface, name, value),
    )
    .await?;
    Ok(())
}

/// The two message buses, opened once.
#[derive(Clone, Debug)]
pub struct System {
    system: Connection,
    session: Connection,
}

impl System {
    pub async fn connect() -> zbus::Result<Self> {
        Ok(Self {
            system: Connection::system().await?,
            session: Connection::session().await?,
        })
    }

    pub async fn status(self) -> Status {
        let (wifi, bluetooth, saver, battery, playing, screen, keyboard, sound) = tokio::join!(
            soon(self.wifi()),
            soon(self.bluetooth()),
            soon(self.saver()),
            soon(self.battery()),
            soon(self.playing()),
            soon(self.screen()),
            soon(self.keyboard()),
            soon(sound()),
        );
        let levels = [
            (Slider::Screen, screen),
            (Slider::Keyboard, keyboard),
            (Slider::Sound, sound.map(|(level, _)| level)),
        ];
        Status {
            wifi,
            bluetooth,
            quiet: read_setting(Switch::Quiet),
            dark: read_setting(Switch::Dark),
            tiling: read_setting(Switch::Tiling),
            saver,
            levels: levels
                .into_iter()
                .filter_map(|(slider, level)| Some((slider, level?)))
                .collect(),
            muted: sound.is_some_and(|(_, muted)| muted),
            battery,
            playing,
        }
    }

    async fn wifi(&self) -> Option<Radio> {
        const WIFI_DEVICE: u32 = 2;
        let bus = &self.system;
        let devices: Vec<OwnedObjectPath> = NETWORK.get(bus, "Devices").await?;
        let mut found = false;
        for device in devices {
            let interface = "org.freedesktop.NetworkManager.Device";
            found |= get(bus, NETWORK.service, &device, interface, "DeviceType").await
                == Some(WIFI_DEVICE);
        }
        if !found {
            return None;
        }
        let on = NETWORK.get(bus, "WirelessEnabled").await?;
        let mut connected = None;
        for connection in NETWORK
            .get::<Vec<OwnedObjectPath>>(bus, "ActiveConnections")
            .await
            .unwrap_or_default()
        {
            let interface = "org.freedesktop.NetworkManager.Connection.Active";
            let kind: Option<String> =
                get(bus, NETWORK.service, &connection, interface, "Type").await;
            if kind.as_deref() == Some("802-11-wireless") {
                connected = get(bus, NETWORK.service, &connection, interface, "Id").await;
            }
        }
        Some(Radio { on, connected })
    }

    /// Every Bluetooth adapter and device that is known, with its properties.
    async fn bluetooth_objects(
        &self,
    ) -> Option<Vec<(OwnedObjectPath, HashMap<String, Properties>)>> {
        let manager = Some("org.freedesktop.DBus.ObjectManager");
        let reply = self
            .system
            .call_method(Some(BLUEZ), "/", manager, "GetManagedObjects", &())
            .await
            .ok()?;
        let objects: HashMap<OwnedObjectPath, HashMap<String, Properties>> =
            reply.body().deserialize().ok()?;
        Some(objects.into_iter().collect())
    }

    async fn bluetooth(&self) -> Option<Radio> {
        let mut on = None;
        let mut connected = None;
        for (_, interfaces) in self.bluetooth_objects().await? {
            if let Some(adapter) = interfaces.get("org.bluez.Adapter1") {
                on = Some(on == Some(true) || flag(adapter, "Powered"));
            }
            if let Some(device) = interfaces
                .get("org.bluez.Device1")
                .filter(|device| flag(device, "Connected"))
            {
                connected = words(device, "Alias");
            }
        }
        Some(Radio { on: on?, connected })
    }

    async fn saver(&self) -> Option<bool> {
        let mode: String = POWER_MODE.get(&self.system, "ActiveProfile").await?;
        Some(mode == "power-saver")
    }

    async fn battery(&self) -> Option<Battery> {
        const CHARGING: u32 = 1;
        const FULL: u32 = 4;
        if !BATTERY.get::<bool>(&self.system, "IsPresent").await? {
            return None;
        }
        let percent: f64 = BATTERY.get(&self.system, "Percentage").await?;
        let state: u32 = BATTERY.get(&self.system, "State").await?;
        Some(Battery {
            percent: percent.round() as u32,
            charging: state == CHARGING || state == FULL,
        })
    }

    async fn screen(&self) -> Option<u32> {
        let most: i32 = SETTINGS.get(&self.session, "MaxDisplayBrightness").await?;
        let now: i32 = SETTINGS.get(&self.session, "DisplayBrightness").await?;
        percent(now, most)
    }

    async fn keyboard(&self) -> Option<u32> {
        percent(
            self.keyboard_light("GetBrightness").await?,
            self.keyboard_light("GetMaxBrightness").await?,
        )
    }

    async fn keyboard_light(&self, question: &str) -> Option<i32> {
        let Object {
            service,
            path,
            interface,
        } = KEYBOARD_LIGHT;
        let reply = self
            .system
            .call_method(Some(service), path, Some(interface), question, &())
            .await
            .ok()?;
        reply.body().deserialize().ok()
    }

    /// The player that is running, or else one that is paused.
    async fn playing(&self) -> Option<Playing> {
        let bus = Some("org.freedesktop.DBus");
        let reply = self
            .session
            .call_method(bus, "/org/freedesktop/DBus", bus, "ListNames", &())
            .await
            .ok()?;
        let names: Vec<String> = reply.body().deserialize().ok()?;
        let mut paused = None;
        for player in names.into_iter().filter(|name| name.starts_with(PLAYERS)) {
            let state: Option<String> = self.player(&player, "PlaybackStatus").await;
            let running = match state.as_deref() {
                Some("Playing") => true,
                Some("Paused") => false,
                _ => continue,
            };
            let about: Properties = self.player(&player, "Metadata").await.unwrap_or_default();
            let artists = about
                .get("xesam:artist")
                .and_then(|value| Vec::<String>::try_from(value.try_clone().ok()?).ok());
            let playing = Playing {
                title: words(&about, "xesam:title").unwrap_or_else(|| "Unknown title".into()),
                artist: artists.unwrap_or_default().join(", "),
                player,
                running,
            };
            if running {
                return Some(playing);
            }
            paused = Some(playing);
        }
        paused
    }

    async fn player<T: TryFrom<OwnedVariant>>(&self, player: &str, name: &str) -> Option<T> {
        get(
            &self.session,
            player,
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
            name,
        )
        .await
    }

    pub async fn control(self, playing: Playing, what: Media) -> Result<(), Error> {
        let method = match what {
            Media::Previous => "Previous",
            Media::PlayPause => "PlayPause",
            Media::Next => "Next",
        };
        let interface = Some("org.mpris.MediaPlayer2.Player");
        self.session
            .call_method(
                Some(playing.player.as_str()),
                "/org/mpris/MediaPlayer2",
                interface,
                method,
                &(),
            )
            .await?;
        Ok(())
    }

    pub async fn switch(self, switch: Switch, on: bool) -> Result<(), Error> {
        match switch {
            Switch::Wifi => {
                NETWORK
                    .set(&self.system, "WirelessEnabled", on.into())
                    .await
            }
            Switch::Bluetooth => {
                for (path, interfaces) in self.bluetooth_objects().await.unwrap_or_default() {
                    if interfaces.contains_key("org.bluez.Adapter1") {
                        set(
                            &self.system,
                            BLUEZ,
                            &path,
                            "org.bluez.Adapter1",
                            "Powered",
                            on.into(),
                        )
                        .await?;
                    }
                }
                Ok(())
            }
            Switch::Saver => {
                let mode = if on { "power-saver" } else { "balanced" };
                POWER_MODE
                    .set(&self.system, "ActiveProfile", mode.into())
                    .await
            }
            Switch::Quiet | Switch::Dark | Switch::Tiling => {
                let (config, key) = setting(switch).ok_or("no such setting")?;
                Ok(config.set(key, on)?)
            }
        }
    }

    pub async fn slide(self, slider: Slider, level: u32) -> Result<(), Error> {
        match slider {
            Slider::Screen => {
                let most: i32 = SETTINGS
                    .get(&self.session, "MaxDisplayBrightness")
                    .await
                    .ok_or("no screen light")?;
                // Never quite off, or the way back could not be seen.
                SETTINGS
                    .set(
                        &self.session,
                        "DisplayBrightness",
                        share(level, most).max(1).into(),
                    )
                    .await
            }
            Slider::Keyboard => {
                let most = self
                    .keyboard_light("GetMaxBrightness")
                    .await
                    .ok_or("no keyboard light")?;
                let Object {
                    service,
                    path,
                    interface,
                } = KEYBOARD_LIGHT;
                let light = &(share(level, most),);
                self.system
                    .call_method(Some(service), path, Some(interface), "SetBrightness", light)
                    .await?;
                Ok(())
            }
            Slider::Sound => {
                run(
                    "wpctl",
                    &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{level}%")],
                )
                .await?;
                run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]).await
            }
        }
    }
}

/// A service that does not answer must not hold up the others.
async fn soon<T>(answer: impl Future<Output = Option<T>>) -> Option<T> {
    tokio::time::timeout(Duration::from_millis(800), answer)
        .await
        .ok()?
}

pub async fn mute(muted: bool) -> Result<(), Error> {
    run(
        "wpctl",
        &[
            "set-mute",
            "@DEFAULT_AUDIO_SINK@",
            if muted { "1" } else { "0" },
        ],
    )
    .await
}

async fn run(program: &str, arguments: &[&str]) -> Result<(), Error> {
    let status = Command::new(program).args(arguments).status().await?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program}: {status}").into())
    }
}

async fn sound() -> Option<(u32, bool)> {
    let output = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
        .await
        .ok()?;
    volume(&String::from_utf8_lossy(&output.stdout))
}

/// Reads "Volume: 0.40 [MUTED]".
fn volume(answer: &str) -> Option<(u32, bool)> {
    let level: f32 = answer
        .strip_prefix("Volume:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    Some(((level * 100.0).round() as u32, answer.contains("MUTED")))
}

fn percent(now: i32, most: i32) -> Option<u32> {
    (most > 0 && now >= 0).then(|| (f64::from(now) / f64::from(most) * 100.0).round() as u32)
}

fn share(level: u32, most: i32) -> i32 {
    (f64::from(level) / 100.0 * f64::from(most)).round() as i32
}

fn flag(properties: &Properties, name: &str) -> bool {
    properties
        .get(name)
        .is_some_and(|value| bool::try_from(value).unwrap_or(false))
}

fn words(properties: &Properties, name: &str) -> Option<String> {
    <&str>::try_from(properties.get(name)?)
        .ok()
        .map(str::to_string)
        .filter(|text| !text.is_empty())
}

/// Where COSMIC keeps the switches that are plain settings.
fn setting(switch: Switch) -> Option<(Config, &'static str)> {
    let (name, key) = match switch {
        Switch::Quiet => ("com.system76.CosmicNotifications", "do_not_disturb"),
        Switch::Dark => ("com.system76.CosmicTheme.Mode", "is_dark"),
        Switch::Tiling => ("com.system76.CosmicComp", "autotile"),
        _ => return None,
    };
    Some((Config::new(name, 1).ok()?, key))
}

fn read_setting(switch: Switch) -> bool {
    setting(switch).is_some_and(|(config, key)| config.get(key).unwrap_or(switch == Switch::Dark))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_wpctl_says() {
        assert_eq!(volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(volume(""), None);
    }

    #[test]
    fn turns_levels_into_percent_and_back() {
        assert_eq!(percent(512, 1024), Some(50));
        assert_eq!(share(50, 1024), 512);
        // The settings service answers -1 where there is no light to control.
        assert_eq!(percent(-1, 0), None);
    }
}
