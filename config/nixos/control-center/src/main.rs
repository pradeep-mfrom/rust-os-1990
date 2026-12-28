//! The control center: one panel, opened from the top bar, with the switches and
//! sliders that people reach for every day.

mod system;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use cosmic::app::{Core, Task};
use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit, Wrapping};
use cosmic::iced::platform_specific::shell::wayland::commands::popup::destroy_popup;
use cosmic::iced::widget::{column, row};
use cosmic::iced::{Alignment, Background, Border, Color, Length, Subscription, window};
use cosmic::widget::{button, container, icon, slider, space, text};
use cosmic::{Element, Theme, theme};

use system::{Media, Slider, Status, Switch, System};

fn main() -> cosmic::iced::Result {
    cosmic::applet::run::<ControlCenter>(())
}

#[derive(Default)]
struct ControlCenter {
    core: Core,
    popup: Option<window::Id>,
    system: Option<System>,
    status: Status,
    /// Where a slider was moved to, until that has been carried out.
    wanted: HashMap<Slider, u32>,
    moving: HashSet<Slider>,
}

#[derive(Clone, Debug)]
enum Message {
    Toggle,
    Closed(window::Id),
    Connected(Option<System>),
    Refresh,
    Status(Box<Status>),
    Switch(Switch, bool),
    Slide(Slider, u32),
    Slid(Slider, u32),
    Mute(bool),
    Media(Media),
    Open(&'static [&'static str]),
}

impl cosmic::Application for ControlCenter {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = "org.a1990.ControlCenter";

    fn init(core: Core, _: ()) -> (Self, Task<Message>) {
        (
            Self {
                core,
                ..Self::default()
            },
            connect(),
        )
    }

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        Some(Message::Closed(id))
    }

    fn style(&self) -> Option<cosmic::iced::theme::Style> {
        Some(cosmic::applet::style())
    }

    /// Nothing is watched while the panel is closed, so that costs no battery.
    fn subscription(&self) -> Subscription<Message> {
        if self.popup.is_none() {
            return Subscription::none();
        }
        cosmic::iced::time::every(Duration::from_secs(2)).map(|_| Message::Refresh)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Toggle => {
                if let Some(popup) = self.popup.take() {
                    return destroy_popup(popup);
                }
                return Task::batch([self.refresh(), self.open_popup()]);
            }
            Message::Closed(id) => {
                if self.popup == Some(id) {
                    self.popup = None;
                }
            }
            Message::Connected(system) => {
                self.system = system;
                return self.refresh();
            }
            Message::Refresh => return self.refresh(),
            Message::Status(status) => self.status = *status,
            Message::Switch(switch, on) => {
                self.status.show(switch, on);
                return self.act(move |system| system.switch(switch, on));
            }
            Message::Slide(slider, level) => {
                self.status.levels.insert(slider, level);
                if slider == Slider::Sound {
                    self.status.muted = false;
                }
                self.wanted.insert(slider, level);
                if self.moving.insert(slider) {
                    return self.move_to(slider, level);
                }
            }
            Message::Slid(slider, level) => match self.wanted.get(&slider) {
                // It was moved on in the meantime.
                Some(&wanted) if wanted != level => return self.move_to(slider, wanted),
                _ => {
                    self.wanted.remove(&slider);
                    self.moving.remove(&slider);
                }
            },
            Message::Mute(muted) => {
                self.status.muted = muted;
                return self.act(move |_| system::mute(muted));
            }
            Message::Media(what) => {
                if let Some(playing) = self.status.playing.clone() {
                    return self.act(move |system| system.control(playing, what));
                }
            }
            Message::Open(command) => {
                // Its own unit, so that it outlives the bar.
                let started = std::process::Command::new("systemd-run")
                    .args(["--user", "--quiet", "--collect"])
                    .args(command)
                    .status();
                if let Err(error) = started {
                    eprintln!("{}: {error}", command[0]);
                }
                if let Some(popup) = self.popup.take() {
                    return destroy_popup(popup);
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let button = self
            .core
            .applet
            .icon_button("org.a1990.ControlCenter-symbolic");
        self.core
            .applet
            .autosize_window(button.on_press_down(Message::Toggle))
            .into()
    }

    fn view_window(&self, _: window::Id) -> Element<'_, Message> {
        let gap = theme::active().cosmic().spacing.space_xxs;
        let status = &self.status;

        let radio = |radio: &system::Radio| match (&radio.connected, radio.on) {
            (_, false) => "Off".to_string(),
            (Some(name), true) => name.clone(),
            (None, true) => "Not connected".to_string(),
        };
        let mut tiles = Vec::new();
        if let Some(wifi) = &status.wifi {
            tiles.push(tile(
                Switch::Wifi,
                "Wi-Fi",
                radio(wifi),
                "network-wireless-symbolic",
                wifi.on,
            ));
        }
        if let Some(bluetooth) = &status.bluetooth {
            tiles.push(tile(
                Switch::Bluetooth,
                "Bluetooth",
                radio(bluetooth),
                "bluetooth-symbolic",
                bluetooth.on,
            ));
        }
        let plain = |on| if on { "On" } else { "Off" }.to_string();
        tiles.push(tile(
            Switch::Quiet,
            "Do not disturb",
            plain(status.quiet),
            "notification-disabled-symbolic",
            status.quiet,
        ));
        tiles.push(tile(
            Switch::Dark,
            "Dark mode",
            plain(status.dark),
            "weather-clear-night-symbolic",
            status.dark,
        ));
        if let Some(saver) = status.saver {
            tiles.push(tile(
                Switch::Saver,
                "Save power",
                plain(saver),
                "preferences-power-and-battery-symbolic",
                saver,
            ));
        }
        tiles.push(tile(
            Switch::Tiling,
            "Tile windows",
            plain(status.tiling),
            "preferences-window-management-symbolic",
            status.tiling,
        ));

        let mut content = column![].spacing(gap);
        let mut tiles = tiles.into_iter();
        while let Some(first) = tiles.next() {
            let second = tiles
                .next()
                .unwrap_or_else(|| space::horizontal().width(Length::Fill).into());
            content = content.push(row![first, second].spacing(gap));
        }

        let sound = if status.muted {
            "audio-volume-muted-symbolic"
        } else {
            "audio-volume-high-symbolic"
        };
        let sliders = [
            (Slider::Screen, "display-brightness-symbolic", None),
            (Slider::Keyboard, "keyboard-brightness-symbolic", None),
            (Slider::Sound, sound, Some(Message::Mute(!status.muted))),
        ];
        let mut levels = column![].spacing(gap);
        let mut any = false;
        for (which, symbol, press) in sliders {
            let Some(&level) = status.levels.get(&which) else {
                continue;
            };
            any = true;
            let symbol = match press {
                Some(press) => round_button(symbol, press),
                None => container(icon::from_name(symbol).size(16).symbolic(true))
                    .padding(8)
                    .into(),
            };
            levels = levels.push(
                row![
                    symbol,
                    slider(0..=100, level.min(100), move |level| Message::Slide(
                        which, level
                    )),
                    text::caption(format!("{level}%"))
                        .width(Length::Fixed(36.0))
                        .align_x(Alignment::End),
                ]
                .spacing(gap)
                .align_y(Alignment::Center),
            );
        }
        if any {
            content = content.push(card(levels));
        }

        if let Some(playing) = &status.playing {
            let press = |symbol, what| round_button(symbol, Message::Media(what));
            let toggle = if playing.running {
                "media-playback-pause-symbolic"
            } else {
                "media-playback-start-symbolic"
            };
            content = content.push(card(
                row![
                    column![
                        one_line(text::body(&playing.title)),
                        one_line(text::caption(&playing.artist))
                    ]
                    .width(Length::Fill),
                    press("media-skip-backward-symbolic", Media::Previous),
                    press(toggle, Media::PlayPause),
                    press("media-skip-forward-symbolic", Media::Next),
                ]
                .align_y(Alignment::Center),
            ));
        }

        let battery = status.battery.as_ref().map_or(String::new(), |battery| {
            format!(
                "Battery {}%{}",
                battery.percent,
                if battery.charging { ", charging" } else { "" }
            )
        });
        content = content.push(
            row![
                text::caption(battery).width(Length::Fill),
                round_button(
                    "accessories-screenshot-symbolic",
                    Message::Open(&["cosmic-screenshot"])
                ),
                round_button(
                    "system-lock-screen-symbolic",
                    Message::Open(&["loginctl", "lock-session"])
                ),
                round_button(
                    "preferences-system-symbolic",
                    Message::Open(&["cosmic-settings"])
                ),
            ]
            .spacing(gap)
            .align_y(Alignment::Center),
        );

        self.core
            .applet
            .popup_container(container(content).padding(gap * 2))
            .into()
    }
}

fn connect() -> Task<Message> {
    cosmic::task::future(async { Message::Connected(System::connect().await.ok()) })
}

impl ControlCenter {
    fn refresh(&self) -> Task<Message> {
        // A slider that is being moved would jump back.
        match &self.system {
            Some(system) if self.moving.is_empty() => {
                let system = system.clone();
                cosmic::task::future(
                    async move { Message::Status(Box::new(system.status().await)) },
                )
            }
            Some(_) => Task::none(),
            None => connect(),
        }
    }

    /// Does something, says what went wrong in the log, and shows the new state.
    fn act<F, E>(&self, action: impl FnOnce(System) -> F + Send + 'static) -> Task<Message>
    where
        F: Future<Output = Result<(), E>> + Send + 'static,
        E: std::fmt::Display,
    {
        let Some(system) = self.system.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move {
            if let Err(error) = action(system).await {
                eprintln!("control center: {error}");
            }
            Message::Refresh
        })
    }

    fn move_to(&self, slider: Slider, level: u32) -> Task<Message> {
        let Some(system) = self.system.clone() else {
            return Task::none();
        };
        cosmic::task::future(async move {
            if let Err(error) = system.slide(slider, level).await {
                eprintln!("control center: {error}");
            }
            Message::Slid(slider, level)
        })
    }

    fn open_popup(&self) -> Task<Message> {
        cosmic::surface::surface_task(cosmic::surface::action::app_popup(
            |_| Default::default(),
            |app: &mut Self| {
                let id = window::Id::unique();
                app.popup = Some(id);
                let bar = app.core.main_window_id().expect("an applet has a window");
                app.core
                    .applet
                    .get_popup_settings(bar, id, Some((1, 1)), None, None)
            },
            None,
        ))
    }
}

impl Status {
    /// Shows a switch in its new place before the system has carried it out.
    fn show(&mut self, switch: Switch, on: bool) {
        match switch {
            Switch::Wifi => self.wifi.iter_mut().for_each(|wifi| wifi.on = on),
            Switch::Bluetooth => self
                .bluetooth
                .iter_mut()
                .for_each(|bluetooth| bluetooth.on = on),
            Switch::Quiet => self.quiet = on,
            Switch::Dark => self.dark = on,
            Switch::Saver => self.saver = Some(on),
            Switch::Tiling => self.tiling = on,
        }
    }
}

/// Words that stay on one line, cut off with "…" where the room ends.
fn one_line<'a>(words: text::Text<'a, Theme>) -> Element<'a, Message> {
    words
        .wrapping(Wrapping::None)
        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)))
        .into()
}

/// A switch: the whole tile can be pressed, and its symbol lights up when it is on.
/// Wi-Fi and Bluetooth have an arrow to the list of networks or devices.
fn tile<'a>(
    switch: Switch,
    name: &'a str,
    state: String,
    symbol: &'static str,
    on: bool,
) -> Element<'a, Message> {
    let list: Option<&[&str]> = match switch {
        Switch::Wifi => Some(&["cosmic-settings", "wireless"]),
        Switch::Bluetooth => Some(&["cosmic-settings", "bluetooth"]),
        _ => None,
    };
    let badge = container(icon::from_name(symbol).size(16).symbolic(true))
        .center(Length::Fixed(32.0))
        .class(theme::Container::custom(move |theme| {
            let cosmic = theme.cosmic();
            if on {
                return surface(
                    cosmic.accent_color().into(),
                    cosmic.on_accent_color().into(),
                    16.0,
                );
            }
            let front = Color::from(cosmic.background(theme.transparent).component.on);
            surface(front.scale_alpha(0.12), front, 16.0)
        }));
    let words =
        column![one_line(text::body(name)), one_line(text::caption(state))].width(Length::Fill);
    let content = row![badge, words]
        .push_maybe(list.map(|command| small_button("go-next-symbolic", 4, Message::Open(command))))
        .spacing(8)
        .align_y(Alignment::Center);
    button::custom(content)
        .width(Length::Fill)
        .padding(12)
        .class(theme::Button::Custom {
            active: Box::new(|_, theme| tile_style(theme, |part| part.base)),
            disabled: Box::new(|theme| tile_style(theme, |part| part.base)),
            hovered: Box::new(|_, theme| tile_style(theme, |part| part.hover)),
            pressed: Box::new(|_, theme| tile_style(theme, |part| part.pressed)),
        })
        .on_press(Message::Switch(switch, !on))
        .into()
}

fn tile_style(
    theme: &Theme,
    shade: impl Fn(&cosmic::cosmic_theme::Component) -> cosmic::cosmic_theme::palette::Srgba,
) -> button::Style {
    let cosmic = theme.cosmic();
    let part = &cosmic.background(theme.transparent).component;
    button::Style {
        background: Some(Background::Color(shade(part).into())),
        border_radius: cosmic.corner_radii.radius_s.into(),
        icon_color: Some(part.on.into()),
        text_color: Some(part.on.into()),
        ..button::Style::default()
    }
}

fn card<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .width(Length::Fill)
        .padding(12)
        .class(theme::Container::custom(|theme| {
            let cosmic = theme.cosmic();
            let part = &cosmic.background(theme.transparent).component;
            surface(
                part.base.into(),
                part.on.into(),
                cosmic.corner_radii.radius_s[0],
            )
        }))
        .into()
}

fn surface(back: Color, front: Color, radius: f32) -> cosmic::iced::widget::container::Style {
    cosmic::iced::widget::container::Style {
        icon_color: Some(front),
        text_color: Some(front),
        background: Some(Background::Color(back)),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..Default::default()
    }
}

fn round_button<'a>(symbol: &'static str, press: Message) -> Element<'a, Message> {
    small_button(symbol, 8, press)
}

fn small_button<'a>(symbol: &'static str, padding: u16, press: Message) -> Element<'a, Message> {
    button::custom(icon::from_name(symbol).size(16).symbolic(true))
        .class(theme::Button::Icon)
        .padding(padding)
        .on_press(press)
        .into()
}
