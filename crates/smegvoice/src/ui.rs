//! The iced user interface.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use iced::alignment::Horizontal;
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{
    Column, Row, button, checkbox, column, container, pick_list, progress_bar, responsive, row, scrollable, slider,
    space, stack, text, text_input,
};
use iced::{Border, Color, Element, Fill, Length, Subscription, Task, Theme, window};
use svdsp::presets::{self, Preset};
use svdsp::{Category, ChainControl, EffectControl, Scale};

use crate::engine::{Engine, EngineState, RATE};
use crate::events::{self, AppEvent, TrayAction};
use crate::store::{self, Settings, UserPresets};
use crate::theme::{Themes, quiet_button};

pub struct Init {
    pub control: Arc<ChainControl>,
    pub engine: Engine,
    pub settings: Settings,
    pub user: UserPresets,
    pub tray: Option<std::sync::mpsc::Sender<TrayState>>,
    pub hidden: bool,
    pub headless: bool,
    pub startup_commands: Vec<String>,
}

/// Runs without a window: engine + remote control only, until SIGTERM/SIGINT or `quit`.
pub fn run_headless(init: Init) {
    let mut rx = events::take_receiver().expect("event bus");
    let (mut app, _) = App::new(init);
    loop {
        while let Ok(ev) = rx.try_recv() {
            let quit = matches!(&ev, AppEvent::Tray(TrayAction::Quit));
            let _ = app.update(Message::Bus(ev));
            if quit {
                return;
            }
        }
        app.tick();
        if app.quitting {
            return;
        }
        std::thread::sleep(Duration::from_millis(33));
    }
}

/// What the tray icon shows.
#[derive(Clone, Debug)]
pub struct TrayState {
    /// (group, voice name), in display order.
    pub voices: Vec<(String, String)>,
    pub current: Option<String>,
    pub bypass: bool,
    pub mute: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputChoice {
    pub name: Option<String>,
    pub label: String,
}

impl std::fmt::Display for InputChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    Bus(AppEvent),
    Key(keyboard::Event),
    WindowOpened,
    CloseRequested(window::Id),
    WindowClosed(window::Id),
    Input(InputChoice),
    Output(InputChoice),
    Monitor(bool),
    AutoLevel(bool),
    Gain(f32),
    Bypass(bool),
    Mute(bool),
    Tab(Category),
    Filter(String),
    ToggleGroup(String),
    Preset(String),
    EffectToggled(usize, bool),
    Param(usize, usize, f32),
    ResetEffect(usize),
    SaveStart,
    SaveName(String),
    SaveConfirm,
    SaveCancel,
    Delete,
    AllOff,
    SettingsOpen,
    SettingsClose,
    SetTheme(String),
    UiScale(f32),
    CloseToTray(bool),
    StartHidden(bool),
    SystemTheme(iced::theme::Mode),
}

#[derive(Default)]
struct Meter {
    db: f32,
    hold: f32,
    hold_ticks: u32,
}

impl Meter {
    fn push(&mut self, peak: f32) {
        let db = 20.0 * peak.max(1e-5).log10();
        self.db = if db > self.db { db } else { db.max(self.db - 1.5) };
        if db >= self.hold {
            self.hold = db;
            self.hold_ticks = 45;
        } else if self.hold_ticks > 0 {
            self.hold_ticks -= 1;
        } else {
            self.hold = self.db.max(self.hold - 1.0);
        }
    }
}

pub struct App {
    control: Arc<ChainControl>,
    engine: Engine,
    engine_state: EngineState,
    settings: Settings,
    user: UserPresets,
    tray: Option<std::sync::mpsc::Sender<TrayState>>,
    window: Option<window::Id>,
    tab: Category,
    filter: String,
    current: Option<String>,
    modified: bool,
    save_name: Option<String>,
    confirm_delete: bool,
    meter_in: Meter,
    meter_out: Meter,
    silent_for: Duration,
    last_tick: Instant,
    dirty_since: Option<Instant>,
    notice: Option<(String, Instant)>,
    quitting: bool,
    /// Collapsed voice groups in the sidebar.
    collapsed: HashSet<String>,
    themes: Themes,
    /// The active theme, resolved from `settings.theme`.
    theme: Theme,
    /// The desktop's last known light/dark preference.
    system_theme: iced::theme::Mode,
    settings_open: bool,
}

fn open_window() -> (window::Id, Task<Message>) {
    let (id, task) = window::open(window::Settings {
        size: iced::Size::new(1180.0, 800.0),
        min_size: Some(iced::Size::new(860.0, 560.0)),
        icon: crate::icon::window_icon(),
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific {
            application_id: "smegvoice".into(),
            ..Default::default()
        },
        ..Default::default()
    });
    (id, task.map(|_| Message::WindowOpened))
}

impl App {
    pub fn new(init: Init) -> (App, Task<Message>) {
        let current = init.settings.preset.clone();
        let modified = init.settings.modified;
        let themes = Themes::load();
        let system_theme = iced::theme::Mode::None;
        let mut app = App {
            control: init.control,
            engine_state: init.engine.shared.state(),
            engine: init.engine,
            theme: themes.resolve(&init.settings.theme, system_theme),
            themes,
            system_theme,
            settings_open: false,
            settings: init.settings,
            user: init.user,
            tray: init.tray,
            window: None,
            tab: Category::Voice,
            filter: String::new(),
            current,
            modified,
            save_name: None,
            confirm_delete: false,
            meter_in: Meter::default(),
            meter_out: Meter::default(),
            silent_for: Duration::ZERO,
            last_tick: Instant::now(),
            dirty_since: None,
            notice: None,
            quitting: false,
            collapsed: presets::GROUPS.iter().map(|g| g.to_string()).collect(),
        };
        app.reveal_current();
        for c in &init.startup_commands {
            let _ = app.command(c);
        }
        app.update_tray();
        let task = if init.hidden && (app.tray.is_some() || init.headless) {
            Task::none()
        } else {
            let (id, task) = open_window();
            app.window = Some(id);
            task
        };
        // Ask before the window opens: iced forgets the desktop's preference when it does.
        (app, iced::system::theme().map(Message::SystemTheme).chain(task))
    }

    pub fn title(&self, _id: window::Id) -> String {
        match &self.current {
            Some(p) => format!("SmegVoice — {p}{}", if self.modified { " (modified)" } else { "" }),
            None => "SmegVoice".into(),
        }
    }

    pub fn theme(&self, _id: window::Id) -> Theme {
        self.theme.clone()
    }

    pub fn scale_factor(&self, _id: window::Id) -> f32 {
        self.settings.ui_scale.clamp(0.5, 2.0)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            iced::time::every(Duration::from_millis(33)).map(|_| Message::Tick),
            events::subscription().map(Message::Bus),
            keyboard::listen().map(Message::Key),
            window::close_requests().map(Message::CloseRequested),
            window::close_events().map(Message::WindowClosed),
            iced::system::theme_changes().map(Message::SystemTheme),
        ])
    }

    // ------------------------------------------------------------------ update

    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Tick => self.tick(),
            Message::Bus(AppEvent::Engine) => {
                self.engine_state = self.engine.shared.state();
                if let Some(err) = self.engine_state.error.clone() {
                    self.notice = Some((err, Instant::now()));
                }
            }
            Message::Bus(AppEvent::Remote(cmd, reply)) => return self.remote(&cmd, reply),
            Message::Bus(AppEvent::Tray(a)) => return self.tray_action(a),
            Message::Key(ev) => return self.key(ev),
            Message::WindowOpened => {}
            Message::CloseRequested(id) => {
                if self.tray.is_some() && self.settings.close_to_tray {
                    self.window = None;
                    if !self.settings.tray_hint_shown {
                        self.settings.tray_hint_shown = true;
                        self.mark_dirty();
                    }
                    self.save_now();
                    return window::close(id);
                }
                return self.quit();
            }
            Message::WindowClosed(id) => {
                if self.window == Some(id) {
                    self.window = None;
                }
            }
            Message::Input(choice) => {
                self.engine.set_input(choice.name.clone());
                self.settings.input = choice.name;
                self.engine_state = self.engine.shared.state();
                self.silent_for = Duration::ZERO;
                self.mark_dirty();
            }
            Message::Output(choice) => {
                self.engine.set_output(choice.name.clone());
                self.settings.output = choice.name;
                self.engine_state = self.engine.shared.state();
                self.mark_dirty();
            }
            Message::Monitor(on) => {
                self.engine.set_monitor(on);
                self.settings.monitor = on;
                self.mark_dirty();
            }
            Message::AutoLevel(on) => {
                self.control.set_auto_level(on);
                self.mark_dirty();
            }
            Message::Gain(db) => {
                self.control.set_gain_db((db * 10.0).round() / 10.0);
                self.mark_dirty();
            }
            Message::Bypass(on) => self.set_bypass(on),
            Message::Mute(on) => self.set_mute(on),
            Message::Tab(c) => self.tab = c,
            Message::Filter(f) => self.filter = f,
            Message::ToggleGroup(g) => {
                if !self.collapsed.remove(&g) {
                    self.collapsed.insert(g);
                }
            }
            Message::Preset(name) => {
                self.apply_preset(&name);
            }
            Message::EffectToggled(i, on) => {
                self.control.effects[i].set_enabled(on);
                self.edited();
            }
            Message::Param(e, p, v) => {
                self.control.effects[e].set(p, v);
                self.edited();
            }
            Message::ResetEffect(e) => {
                self.control.effects[e].reset_defaults();
                self.edited();
            }
            Message::SaveStart => {
                let mut name = self.current.clone().unwrap_or_else(|| "My Voice".into());
                if presets::find_builtin(&name).is_some() {
                    name.push_str(" (mine)");
                }
                self.save_name = Some(name);
                return iced::widget::operation::focus("save-name");
            }
            Message::SaveName(n) => self.save_name = Some(n),
            Message::SaveCancel => self.save_name = None,
            Message::SaveConfirm => self.save_preset(),
            Message::Delete => self.delete_preset(),
            Message::AllOff => {
                self.apply_preset("Clean");
            }
            Message::SettingsOpen => {
                self.themes = Themes::load(); // pick up new and edited theme files
                self.update_theme();
                self.settings_open = true;
                // Nothing has this id: takes the keyboard focus off the text fields behind the dialog.
                return iced::widget::operation::focus("settings");
            }
            Message::SettingsClose => self.settings_open = false,
            Message::SetTheme(name) => {
                self.settings.theme = name;
                self.update_theme();
                self.mark_dirty();
            }
            Message::UiScale(scale) => {
                self.settings.ui_scale = scale;
                self.mark_dirty();
            }
            Message::CloseToTray(on) => {
                self.settings.close_to_tray = on;
                self.mark_dirty();
            }
            Message::StartHidden(on) => {
                self.settings.start_hidden = on;
                self.mark_dirty();
            }
            Message::SystemTheme(mode) => {
                // iced also reports `None` whenever a window opens; keep what we know.
                if mode != iced::theme::Mode::None {
                    self.system_theme = mode;
                    self.update_theme();
                }
            }
        }
        Task::none()
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now - self.last_tick;
        self.last_tick = now;
        let pin = self.control.take_in_peak();
        self.meter_in.push(pin);
        self.meter_out.push(self.control.take_out_peak());
        if pin > 1e-4 || self.engine_state.active_input.is_none() {
            self.silent_for = Duration::ZERO;
        } else {
            self.silent_for += dt;
        }
        if let Some(t) = self.dirty_since
            && now - t > Duration::from_millis(800) {
                self.save_now();
            }
        if let Some((_, t)) = &self.notice
            && now - *t > Duration::from_secs(12) {
                self.notice = None;
            }
    }

    fn key(&mut self, ev: keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = ev else { return Task::none() };
        if self.window.is_none() {
            return Task::none();
        }
        match key.as_ref() {
            Key::Character("b") if modifiers.command() => self.set_bypass(!self.control.bypass()),
            Key::Character("m") if modifiers.command() => self.set_mute(!self.control.mute()),
            Key::Character("q") if modifiers.command() => return self.quit(),
            Key::Character(",") if modifiers.command() => return self.update(Message::SettingsOpen),
            Key::Named(Named::Escape) => self.settings_open = false,
            Key::Named(Named::ArrowDown) if modifiers.alt() => self.step_preset(1),
            Key::Named(Named::ArrowUp) if modifiers.alt() => self.step_preset(-1),
            _ => {}
        }
        Task::none()
    }

    fn tray_action(&mut self, a: TrayAction) -> Task<Message> {
        match a {
            TrayAction::ShowHide => match self.window {
                Some(id) => {
                    self.window = None;
                    return window::close(id);
                }
                None => return self.show(),
            },
            TrayAction::Voice(v) => {
                self.apply_preset(&v);
            }
            TrayAction::Bypass(on) => self.set_bypass(on),
            TrayAction::Mute(on) => self.set_mute(on),
            TrayAction::Quit => return self.quit(),
        }
        Task::none()
    }

    fn show(&mut self) -> Task<Message> {
        match self.window {
            Some(id) => window::gain_focus(id),
            None => {
                let (id, task) = open_window();
                self.window = Some(id);
                self.settings_open = false;
                task
            }
        }
    }

    fn quit(&mut self) -> Task<Message> {
        self.quitting = true;
        self.save_now();
        self.engine.stop();
        crate::ipc::cleanup();
        iced::exit()
    }

    fn mark_dirty(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    fn update_theme(&mut self) {
        self.theme = self.themes.resolve(&self.settings.theme, self.system_theme);
    }

    fn edited(&mut self) {
        self.modified = true;
        self.mark_dirty();
    }

    fn save_now(&mut self) {
        self.dirty_since = None;
        self.settings.effects = store::chain_to_json(&self.control);
        self.settings.preset = self.current.clone();
        self.settings.modified = self.modified;
        self.settings.gain_db = self.control.gain_db();
        self.settings.auto_level = self.control.auto_level();
        self.settings.monitor = self.engine.monitor();
        if let Err(e) = self.settings.save() {
            self.notice = Some((format!("Could not save settings: {e}"), Instant::now()));
        }
    }

    fn set_bypass(&mut self, on: bool) {
        self.control.set_bypass(on);
        self.update_tray();
    }

    fn set_mute(&mut self, on: bool) {
        self.control.set_mute(on);
        self.update_tray();
    }

    /// Expands the sidebar group of the current voice.
    fn reveal_current(&mut self) {
        if let Some(p) = self.current.as_deref().and_then(presets::find_builtin) {
            self.collapsed.remove(&p.group);
        }
    }

    /// (group, name) of all voices: user voices first, then built-ins by group.
    fn voice_groups(&self) -> Vec<(String, String)> {
        self.user
            .list
            .iter()
            .map(|p| (MY_VOICES.to_string(), p.name.clone()))
            .chain(presets::builtin_presets().iter().map(|p| (p.group.clone(), p.name.clone())))
            .collect()
    }

    fn all_voice_names(&self) -> Vec<String> {
        self.user
            .list
            .iter()
            .map(|p| p.name.clone())
            .chain(presets::builtin_presets().iter().map(|p| p.name.clone()))
            .collect()
    }

    fn find_preset(&self, name: &str) -> Option<Preset> {
        self.user.find(name).cloned().or_else(|| presets::find_builtin(name).cloned())
    }

    fn apply_preset(&mut self, name: &str) -> bool {
        let Some(p) = self.find_preset(name) else { return false };
        presets::apply_preset(&self.control, &p);
        self.current = Some(p.name);
        self.reveal_current();
        self.modified = false;
        self.confirm_delete = false;
        self.mark_dirty();
        self.update_tray();
        true
    }

    fn step_preset(&mut self, delta: i32) {
        let names = self.all_voice_names();
        if names.is_empty() {
            return;
        }
        let n = names.len() as i32;
        let i = self.current.as_ref().and_then(|c| names.iter().position(|x| x == c)).map_or(0, |i| (i as i32 + delta).rem_euclid(n));
        let name = names[i as usize].clone();
        self.apply_preset(&name);
    }

    fn save_preset(&mut self) {
        let Some(name) = self.save_name.clone().map(|n| n.trim().to_string()) else { return };
        if name.is_empty() {
            return;
        }
        if presets::find_builtin(&name).is_some() {
            self.notice = Some((format!("\"{name}\" is a built-in voice; pick another name."), Instant::now()));
            return;
        }
        let mut p = presets::capture_preset(&self.control, &name);
        p.description = "Custom voice".into();
        self.user.put(p);
        if let Err(e) = self.user.save() {
            self.notice = Some((format!("Could not save voices: {e}"), Instant::now()));
        }
        self.save_name = None;
        self.current = Some(name);
        self.modified = false;
        self.mark_dirty();
        self.update_tray();
    }

    fn delete_preset(&mut self) {
        let Some(cur) = self.current.clone() else { return };
        if self.user.find(&cur).is_none() {
            return;
        }
        if !self.confirm_delete {
            self.confirm_delete = true;
            return;
        }
        self.confirm_delete = false;
        self.user.remove(&cur);
        if let Err(e) = self.user.save() {
            self.notice = Some((format!("Could not save voices: {e}"), Instant::now()));
        }
        self.modified = true;
        self.update_tray();
    }

    fn update_tray(&self) {
        if let Some(tx) = &self.tray {
            let _ = tx.send(TrayState {
                voices: self.voice_groups(),
                current: self.current.clone(),
                bypass: self.control.bypass(),
                mute: self.control.mute(),
            });
        }
    }

    // ------------------------------------------------------------------ remote control

    fn remote(&mut self, line: &str, reply: Sender<String>) -> Task<Message> {
        let (task, text) = self.command(line);
        let _ = reply.send(text);
        task
    }

    /// Executes a remote-control command; returns a reply.
    fn command(&mut self, line: &str) -> (Task<Message>, String) {
        let line = line.trim();
        let (cmd, arg) = line.split_once(' ').map_or((line, ""), |(c, a)| (c, a.trim()));
        let onoff = |cur: bool| match arg.to_ascii_lowercase().as_str() {
            "on" | "1" | "true" => true,
            "off" | "0" | "false" => false,
            _ => !cur,
        };
        let none = Task::none();
        match cmd.to_ascii_lowercase().as_str() {
            "preset" | "voice" => {
                if self.apply_preset(arg) {
                    (none, "ok".into())
                } else {
                    (none, format!("error: unknown voice '{arg}'"))
                }
            }
            "next" | "prev" | "previous" => {
                self.step_preset(if cmd == "next" { 1 } else { -1 });
                (none, format!("ok {}", self.current.clone().unwrap_or_default()))
            }
            "bypass" => {
                self.set_bypass(onoff(self.control.bypass()));
                (none, format!("bypass {}", if self.control.bypass() { "on" } else { "off" }))
            }
            "mute" => {
                self.set_mute(onoff(self.control.mute()));
                (none, format!("mute {}", if self.control.mute() { "on" } else { "off" }))
            }
            "monitor" => {
                let on = onoff(self.engine.monitor());
                let _ = self.update(Message::Monitor(on));
                (none, format!("monitor {}", if on { "on" } else { "off" }))
            }
            "input" => {
                let name = (!arg.is_empty() && arg != "default").then(|| arg.to_string());
                let _ = self.update(Message::Input(InputChoice { name: name.clone(), label: String::new() }));
                (none, format!("input {}", name.as_deref().unwrap_or("default")))
            }
            "output" => {
                let name = (!arg.is_empty() && arg != "default").then(|| arg.to_string());
                let _ = self.update(Message::Output(InputChoice { name: name.clone(), label: String::new() }));
                (none, format!("output {}", name.as_deref().unwrap_or("default")))
            }
            "show" => (self.show(), "ok".into()),
            "quit" => (self.quit(), "ok".into()),
            "list" => (none, self.all_voice_names().join("\n")),
            "status" => (none, self.status_text()),
            "set" => {
                // set <effect>.<param>=<value>
                let parsed = arg.split_once('=').and_then(|(lhs, v)| {
                    let (e, p) = lhs.trim().split_once('.')?;
                    Some((e.to_string(), p.to_string(), v.trim().parse::<f32>().ok()?))
                });
                match parsed {
                    Some((e, p, v)) if self.control.find(&e).is_some_and(|fx| fx.set_by_id(&p, v)) => {
                        self.edited();
                        (none, "ok".into())
                    }
                    _ => (none, "error: usage: set <effect>.<param>=<value>".into()),
                }
            }
            "effect" => {
                let (id, mode) = arg.split_once(' ').unwrap_or((arg, ""));
                match self.control.find(id) {
                    Some(fx) => {
                        let on = match mode {
                            "on" => true,
                            "off" => false,
                            _ => !fx.enabled(),
                        };
                        fx.set_enabled(on);
                        self.edited();
                        (none, if on { "on".into() } else { "off".into() })
                    }
                    None => (none, "error: unknown effect".into()),
                }
            }
            _ => (none, format!("error: unknown command '{cmd}'")),
        }
    }

    fn latency_ms(&self) -> f64 {
        let q = self.engine.shared.quantum.load(std::sync::atomic::Ordering::Relaxed) as f64;
        1000.0 * (self.control.latency() as f64 + 2.0 * q) / RATE as f64
    }

    fn status_text(&self) -> String {
        let st = &self.engine_state;
        format!(
            "voice: {}{}\nbypass: {}\nmute: {}\nmonitor: {}\nconnected: {}\ninput: {}\noutput: {}\nlatency: {:.1} ms\ndropouts: {}",
            self.current.as_deref().unwrap_or("custom"),
            if self.modified { " (modified)" } else { "" },
            onoff(self.control.bypass()),
            onoff(self.control.mute()),
            onoff(self.engine.monitor()),
            if st.connected { "yes" } else { "no" },
            st.active_input.as_ref().map_or("none".into(), |d| format!("{} ({})", d.description, d.name)),
            match (&st.active_output, &st.requested_output) {
                (Some(d), _) => format!("{} ({})", d.description, d.name),
                (None, Some(r)) => format!("{r} (not connected)"),
                (None, None) => "default".into(),
            },
            self.latency_ms(),
            self.engine.shared.underruns.load(std::sync::atomic::Ordering::Relaxed),
        ) + &st.error.as_ref().map(|e| format!("\nerror: {e}")).unwrap_or_default()
    }

    // ------------------------------------------------------------------ view

    pub fn view(&self, _id: window::Id) -> Element<'_, Message> {
        let mut body = column![self.top_bar()].spacing(10).padding(12);
        if let Some(w) = self.warning() {
            body = body.push(banner(w, true));
        }
        if let Some((n, _)) = &self.notice {
            body = body.push(banner(n.clone(), false));
        }
        body = body
            .push(row![self.preset_panel(), self.effects_panel()].spacing(12).height(Fill))
            .push(text(self.status_line()).size(13));
        let dialog = self.settings_open.then(|| {
            crate::settings_dialog::view(&self.settings, &self.themes, self.system_theme, self.tray.is_some())
        });
        stack![body, dialog].width(Fill).height(Fill).into()
    }

    fn input_choices(&self) -> (Vec<InputChoice>, InputChoice) {
        let st = &self.engine_state;
        choices(&st.devices, st.default_source.as_ref(), self.engine.shared.state().requested_input)
    }

    fn output_choices(&self) -> (Vec<InputChoice>, InputChoice) {
        let st = &self.engine_state;
        choices(&st.outputs, st.default_sink.as_ref(), self.engine.shared.state().requested_output)
    }

    fn top_bar(&self) -> Element<'_, Message> {
        let (choices, selected) = self.input_choices();
        let (outputs, output) = self.output_choices();
        let gain = self.control.gain_db();
        let bypass = self.control.bypass();
        let mute = self.control.mute();
        let controls = row![
            text("Microphone"),
            pick_list(choices, Some(selected), Message::Input).width(Fill),
            checkbox(self.engine.monitor()).label("Hear myself on").on_toggle(Message::Monitor),
            pick_list(outputs, Some(output), Message::Output).width(Fill),
            button(text(if bypass { "BYPASSED" } else { "Bypass" }).align_x(Horizontal::Center))
                .width(110)
                .style(if bypass { button::danger } else { quiet_button })
                .on_press(Message::Bypass(!bypass)),
            button(text(if mute { "MUTED" } else { "Mute" }).align_x(Horizontal::Center))
                .width(90)
                .style(if mute { button::danger } else { quiet_button })
                .on_press(Message::Mute(!mute)),
            button("Settings").style(quiet_button).on_press(Message::SettingsOpen),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        let levels = row![
            checkbox(self.control.auto_level()).label("Auto level").on_toggle(Message::AutoLevel),
            text("Output gain"),
            slider(-24.0..=24.0, gain, Message::Gain).step(0.1f32).width(Fill),
            text(format!("{gain:+.1} dB")).width(70),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);

        let listening = match &self.engine_state.active_input {
            Some(d) => format!("Listening to: {}", d.description),
            None => "No microphone".into(),
        };
        let meters = row![
            text("In").width(24),
            meter(&self.meter_in),
            text("Out").width(30),
            meter(&self.meter_out),
            text(listening).size(13).width(Length::FillPortion(1)),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        column![controls, levels, meters].spacing(8).into()
    }

    fn warning(&self) -> Option<String> {
        let st = &self.engine_state;
        if !st.connected {
            return Some(format!(
                "Not connected to PipeWire{}. Retrying…",
                st.error.as_ref().map(|e| format!(": {e}")).unwrap_or_default()
            ));
        }
        let Some(dev) = &st.active_input else {
            return Some(match &st.requested_input {
                Some(r) => format!("\"{r}\" is not connected. Waiting for it to appear… (or pick another microphone)"),
                None => "No microphone found. Plug one in or connect your headset.".into(),
            });
        };
        if self.silent_for < Duration::from_secs(4) {
            return None;
        }
        Some(if dev.bluetooth {
            format!(
                "No sound from \"{}\". Bluetooth headsets only send microphone audio in headset (HSP/HFP) mode. \
                 SmegVoice asks WirePlumber to switch automatically; if it doesn't, choose the headset profile \
                 (\"Headset Head Unit\") for this device in your sound settings.",
                dev.description
            )
        } else {
            format!("No sound from \"{}\". Is it muted or turned down in your sound settings?", dev.description)
        })
    }

    fn status_line(&self) -> String {
        let st = &self.engine_state;
        let mut s = if st.connected {
            format!("● Running: apps can use \"SmegVoice Microphone\" · latency ≈ {:.0} ms", self.latency_ms())
        } else {
            "⚠ Not connected to PipeWire".into()
        };
        let u = self.engine.shared.underruns.load(std::sync::atomic::Ordering::Relaxed);
        if u > 50 {
            s += &format!(" · {u} dropouts");
        }
        s += &format!(
            " · voice: {}{}",
            self.current.as_deref().unwrap_or("custom"),
            if self.modified && self.current.is_some() { " (modified)" } else { "" }
        );
        s += "  ·  Ctrl+B bypass · Ctrl+M mute · Alt+↑/↓ switch voice · Ctrl+, settings";
        s
    }

    fn preset_panel(&self) -> Element<'_, Message> {
        let filter = self.filter.to_lowercase();
        let matches = |p: &Preset| {
            filter.is_empty() || p.name.to_lowercase().contains(&filter) || p.description.to_lowercase().contains(&filter)
        };
        let item = |p: &Preset| -> Element<'_, Message> {
            let selected = self.current.as_deref() == Some(p.name.as_str());
            button(text(p.name.clone()).size(14))
                .width(Fill)
                .padding([4, 10])
                .style(if selected { button::primary } else { button::text })
                .on_press(Message::Preset(p.name.clone()))
                .into()
        };
        let searching = !filter.is_empty();
        let mut list = Column::new().spacing(2);
        let groups = std::iter::once((MY_VOICES, self.user.list.iter().filter(|p| matches(p)).collect::<Vec<_>>()))
            .chain(presets::GROUPS.iter().map(|g| {
                (*g, presets::builtin_presets().iter().filter(|p| p.group == *g && matches(p)).collect())
            }));
        for (g, voices) in groups {
            if voices.is_empty() {
                continue;
            }
            let open = searching || !self.collapsed.contains(g);
            let has_current = voices.iter().any(|p| self.current.as_deref() == Some(p.name.as_str()));
            let label = format!("{} {}  ({}){}", if open { "▾" } else { "▸" }, g, voices.len(), if has_current && !open { "  •" } else { "" });
            list = list.push(
                button(text(label).size(13))
                    .width(Fill)
                    .padding([4, 4])
                    .style(button::text)
                    .on_press(Message::ToggleGroup(g.to_string())),
            );
            if open {
                for p in voices {
                    list = list.push(item(p));
                }
            }
        }

        let is_user = self.current.as_ref().is_some_and(|c| self.user.find(c).is_some());
        let actions: Element<'_, Message> = match &self.save_name {
            Some(name) => column![
                text_input("Name for this voice", name)
                    .id("save-name")
                    .on_input(Message::SaveName)
                    .on_submit(Message::SaveConfirm),
                row![
                    button("Save").style(button::primary).on_press(Message::SaveConfirm),
                    button("Cancel").style(quiet_button).on_press(Message::SaveCancel)
                ]
                .spacing(6)
            ]
            .spacing(6)
            .into(),
            None => column![
                row![
                    button(text("Save as…").align_x(Horizontal::Center)).width(Fill).on_press(Message::SaveStart),
                    button(text(if self.confirm_delete { "Really?" } else { "Delete" }).align_x(Horizontal::Center))
                        .width(Fill)
                        .style(button::danger)
                        .on_press_maybe(is_user.then_some(Message::Delete)),
                ]
                .spacing(6),
                button(text("All effects off").align_x(Horizontal::Center))
                    .width(Fill)
                    .style(quiet_button)
                    .on_press(Message::AllOff),
            ]
            .spacing(6)
            .into(),
        };

        column![
            text("Voices").size(18),
            text_input("Search…", &self.filter).on_input(Message::Filter),
            scrollable(list).height(Fill),
            actions,
        ]
        .spacing(8)
        .width(240)
        .into()
    }

    fn effects_panel(&self) -> Element<'_, Message> {
        let active: Vec<&str> = self.control.effects.iter().filter(|e| e.enabled()).map(|e| e.info().name).collect();
        let chain = if active.is_empty() {
            "No effects active: your voice passes through unchanged.".to_string()
        } else {
            format!("Signal chain: mic → {} → SmegVoice Microphone", active.join(" → "))
        };

        let tabs = Row::with_children(Category::UI_ORDER.iter().map(|&c| {
            let n = self.control.effects.iter().filter(|e| e.info().category == c && e.enabled()).count();
            let label = if n > 0 { format!("{} ({n})", c.name()) } else { c.name().to_string() };
            button(text(label))
                .style(if self.tab == c { button::primary } else { quiet_button })
                .on_press(Message::Tab(c))
                .into()
        }))
        .spacing(6)
        .wrap();

        // Small windows and large interface sizes leave no room for sliders in two columns.
        let grid = responsive(|size| self.effect_grid(if size.width < 640.0 { 1 } else { 2 }));

        column![text(chain).size(14), tabs, grid].spacing(10).width(Fill).into()
    }

    /// The effect cards of the current tab.
    fn effect_grid(&self, columns: usize) -> Element<'_, Message> {
        let effects: Vec<_> =
            self.control.effects.iter().enumerate().filter(|(_, e)| e.info().category == self.tab).collect();
        let mut grid = Column::new().spacing(10);
        for effects in effects.chunks(columns) {
            let mut line = Row::with_children(effects.iter().map(|(i, e)| effect_card(*i, e))).spacing(10);
            for _ in effects.len()..columns {
                line = line.push(space().width(Fill));
            }
            grid = grid.push(line);
        }
        scrollable(grid.padding(iced::Padding::ZERO.right(12))).height(Fill).into()
    }
}

fn onoff(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

const MY_VOICES: &str = "My voices";

fn banner(msg: String, warn: bool) -> Element<'static, Message> {
    container(text(msg).size(14))
        .padding([8, 12])
        .width(Fill)
        .style(move |theme: &Theme| {
            let p = theme.extended_palette();
            let c = if warn { p.warning.weak.color } else { p.primary.weak.color };
            container::Style {
                background: Some(Color { a: 0.25, ..c }.into()),
                border: Border { radius: 6.0.into(), width: 1.0, color: c },
                ..Default::default()
            }
        })
        .into()
}

fn meter(m: &Meter) -> Element<'static, Message> {
    let db = m.db.clamp(-60.0, 0.0);
    let hot = m.hold > -1.0;
    progress_bar(-60.0..=0.0, db)
        .girth(10)
        .length(Fill)
        .style(move |theme: &Theme| {
            let p = theme.extended_palette();
            let bar = if db > -6.0 || hot { p.danger.base.color } else if db > -18.0 { p.warning.base.color } else { p.success.base.color };
            progress_bar::Style {
                background: p.background.strong.color.into(),
                bar: bar.into(),
                border: Border { radius: 3.0.into(), ..Default::default() },
            }
        })
        .into()
}

fn format_value(info: &svdsp::ParamInfo, v: f32) -> String {
    if info.scale == Scale::Toggle {
        return onoff(v > 0.5).into();
    }
    let num = format!("{:.*}", info.decimals as usize, v);
    let num = if info.unit == "st" && v > 0.0 { format!("+{num}") } else { num };
    if info.unit.is_empty() { num } else { format!("{num} {}", info.unit) }
}

fn to_pos(info: &svdsp::ParamInfo, v: f32) -> f32 {
    if info.scale == Scale::Log && info.min > 0.0 {
        ((v / info.min).ln() / (info.max / info.min).ln()).clamp(0.0, 1.0)
    } else {
        ((v - info.min) / (info.max - info.min)).clamp(0.0, 1.0)
    }
}

fn from_pos(info: &svdsp::ParamInfo, t: f32) -> f32 {
    let v = if info.scale == Scale::Log && info.min > 0.0 {
        info.min * (info.max / info.min).powf(t)
    } else {
        info.min + t * (info.max - info.min)
    };
    let q = 10f32.powi(-(info.decimals as i32));
    (v / q).round() * q
}

fn effect_card(index: usize, fx: &Arc<EffectControl>) -> Element<'_, Message> {
    let info = fx.info();
    let enabled = fx.enabled();
    let header = row![
        checkbox(enabled).label(info.name).on_toggle(move |on| Message::EffectToggled(index, on)).size(18).text_size(17),
        space().width(Fill),
        button(text("Reset").size(12)).style(button::text).on_press(Message::ResetEffect(index)),
    ]
    .align_y(iced::Alignment::Center);

    let mut params = Column::new().spacing(4);
    for (pi, p) in info.params.iter().enumerate() {
        let v = fx.get(pi);
        let control: Element<'_, Message> = match p.scale {
            Scale::Toggle => checkbox(v > 0.5).on_toggle(move |on| Message::Param(index, pi, if on { 1.0 } else { 0.0 })).into(),
            Scale::Int => slider(p.min..=p.max, v, move |x| Message::Param(index, pi, x)).step(1.0f32).into(),
            _ => {
                let pc = p.clone();
                slider(0.0..=1.0, to_pos(p, v), move |t| Message::Param(index, pi, from_pos(&pc, t))).step(0.001f32).into()
            }
        };
        params = params.push(
            row![
                text(p.name).size(14).width(120),
                container(control).width(Fill),
                text(format_value(p, v)).size(14).width(80).align_x(Horizontal::Right),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }

    container(column![header, text(info.description).size(13).style(crate::theme::muted), params].spacing(6))
        .padding(12)
        .width(Fill)
        .style(move |theme: &Theme| {
            let p = theme.extended_palette();
            container::Style {
                background: Some(if enabled { p.background.weak.color } else { p.background.base.color }.into()),
                border: Border {
                    radius: 8.0.into(),
                    width: 1.0,
                    color: if enabled { p.primary.base.color } else { p.background.strong.color },
                },
                ..Default::default()
            }
        })
        .into()
}

/// Device picker entries: "System default (…)" first, then all devices. A requested but
/// unplugged device is kept as "(not connected)".
fn choices(
    devices: &[crate::engine::Device],
    default: Option<&String>,
    req: Option<String>,
) -> (Vec<InputChoice>, InputChoice) {
    let default_label = match devices.iter().find(|d| Some(&d.name) == default) {
        Some(d) => format!("System default ({})", d.description),
        None => "System default".to_string(),
    };
    let mut v = vec![InputChoice { name: None, label: default_label }];
    for d in devices {
        v.push(InputChoice { name: Some(d.name.clone()), label: d.description.clone() });
    }
    let selected = match &req {
        None => v[0].clone(),
        Some(r) => v.iter().find(|c| c.name.as_ref() == Some(r)).cloned().unwrap_or_else(|| {
            let c = InputChoice { name: Some(r.clone()), label: format!("{r} (not connected)") };
            v.push(c.clone());
            c
        }),
    };
    (v, selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: iced::Size = iced::Size::new(1180.0, 800.0);

    fn app(voice: &str) -> App {
        let control = ChainControl::new();
        let engine = Engine::start(control.clone(), None, None, false, Arc::new(|| {}));
        std::thread::sleep(Duration::from_millis(1500)); // let the engine connect
        let (mut app, _) = App::new(Init {
            control,
            engine,
            settings: Settings::default(),
            user: UserPresets::default(),
            tray: None,
            hidden: true,
            headless: true,
            startup_commands: vec![format!("voice {voice}")],
        });
        app.engine_state = app.engine.shared.state();
        for _ in 0..10 {
            app.meter_in.push(0.3);
            app.meter_out.push(0.25);
        }
        app
    }

    /// Renders the window to $SV_SHOT_DIR/<name>.png.
    fn shoot(app: &App, size: iced::Size, name: &str) {
        let dir = std::env::var("SV_SHOT_DIR").unwrap_or_else(|_| "/tmp".into());
        let path = format!("{dir}/{name}");
        let _ = std::fs::remove_file(format!("{path}.png"));
        let id = window::Id::unique();
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, app.view(id));
        sim.snapshot(&app.theme(id)).unwrap().matches_image(&path).unwrap();
    }

    /// The README screenshots (run with --ignored).
    #[test]
    #[ignore]
    fn screenshot() {
        for (voice, tab, name) in [("Demon", Category::Voice, "ui-demon"), ("Ghost", Category::Space, "ui-ghost"), ("Haunted Radio", Category::Character, "ui-radio")] {
            let mut app = app(voice);
            app.tab = tab;
            shoot(&app, SIZE, name);
        }
    }

    /// Every theme, with and without the settings dialog (run with --ignored).
    #[test]
    #[ignore]
    fn screenshot_themes() {
        let mut app = app("Demon");
        let names: Vec<String> = app.themes.list.iter().map(|t| t.name.clone()).collect();
        for name in names {
            let file = name.to_lowercase().replace(' ', "-");
            let _ = app.update(Message::SetTheme(name));
            shoot(&app, SIZE, &format!("theme-{file}"));
            let _ = app.update(Message::SettingsOpen);
            shoot(&app, SIZE, &format!("settings-{file}"));
            let _ = app.update(Message::SettingsClose);
        }
        // The default and the smallest window at the largest interface size.
        let small = iced::Size::new(860.0 / 1.5, 560.0 / 1.5);
        shoot(&app, iced::Size::new(SIZE.width / 1.5, SIZE.height / 1.5), "scaled");
        shoot(&app, small, "scaled-small");
        let _ = app.update(Message::SettingsOpen);
        shoot(&app, small, "settings-small");
    }

    #[test]
    fn slider_mapping_roundtrips() {
        let c = ChainControl::new();
        for e in &c.effects {
            for p in &e.info().params {
                if matches!(p.scale, Scale::Linear | Scale::Log) {
                    let back = from_pos(p, to_pos(p, p.def));
                    assert!((back - p.def).abs() <= 10f32.powi(-(p.decimals as i32)) * 0.51 + p.def.abs() * 1e-4,
                        "{}.{} {} -> {}", e.info().id, p.id, p.def, back);
                }
            }
        }
    }
}
