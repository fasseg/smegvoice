//! SmegVoice: real-time voice changer for PipeWire.

mod engine;
mod events;
mod icon;
mod ipc;
mod settings_dialog;
mod store;
mod theme;
mod tray;
mod ui;

use std::sync::{Arc, Mutex};

use clap::Parser;

#[derive(Parser, Debug)]
#[command(
    version,
    about = "Real-time voice changer for PipeWire.",
    long_about = "Real-time voice changer for PipeWire.\n\n\
        Creates a virtual microphone called \"SmegVoice Microphone\". If SmegVoice is already running,\n\
        the options below remote-control it (bind them to global hotkeys in your desktop)."
)]
struct Cli {
    /// Switch to voice preset <NAME>
    #[arg(short = 'p', long = "voice", alias = "preset", value_name = "NAME")]
    voice: Option<String>,
    /// Switch to the next voice
    #[arg(long)]
    next: bool,
    /// Switch to the previous voice
    #[arg(long)]
    prev: bool,
    /// Bypass effects: on, off or toggle
    #[arg(long, value_name = "MODE")]
    bypass: Option<String>,
    /// Mute the virtual microphone: on, off or toggle
    #[arg(long, value_name = "MODE")]
    mute: Option<String>,
    /// Hear yourself: on, off or toggle
    #[arg(long, value_name = "MODE")]
    monitor: Option<String>,
    /// Record from microphone <NODE> (a PipeWire node.name), or 'default'
    #[arg(long, value_name = "NODE")]
    input: Option<String>,
    /// Play "hear myself" on sink <NODE> (a PipeWire node.name), or 'default'
    #[arg(long, value_name = "NODE")]
    output: Option<String>,
    /// Set a parameter, e.g. --set pitch.pitch=-5
    #[arg(long, value_name = "EFFECT.PARAM=VALUE")]
    set: Vec<String>,
    /// List voices (of the running instance)
    #[arg(long)]
    list: bool,
    /// Show the state of the running instance
    #[arg(long)]
    status: bool,
    /// Start hidden in the system tray
    #[arg(long)]
    hidden: bool,
    /// Run without any window or tray icon; control it with the options above
    #[arg(long)]
    headless: bool,
}

impl Cli {
    fn commands(&self) -> Vec<String> {
        let mut c = Vec::new();
        if let Some(v) = &self.voice {
            c.push(format!("voice {v}"));
        }
        if self.next {
            c.push("next".into());
        }
        if self.prev {
            c.push("prev".into());
        }
        if let Some(m) = &self.bypass {
            c.push(format!("bypass {m}"));
        }
        if let Some(m) = &self.mute {
            c.push(format!("mute {m}"));
        }
        if let Some(m) = &self.monitor {
            c.push(format!("monitor {m}"));
        }
        if let Some(i) = &self.input {
            c.push(format!("input {i}"));
        }
        if let Some(o) = &self.output {
            c.push(format!("output {o}"));
        }
        c.extend(self.set.iter().map(|s| format!("set {s}")));
        if self.list {
            c.push("list".into());
        }
        if self.status {
            c.push("status".into());
        }
        c
    }
}

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    let cmds = cli.commands();

    // An instance still running the previous version (the package was upgraded under it):
    // replace it, otherwise the user would keep seeing the old app.
    let outdated = ipc::outdated_instances();
    if !outdated.is_empty() {
        eprintln!("SmegVoice was updated; restarting the running instance.");
        ipc::replace_running(&outdated);
    }

    // Single instance: forward to the running one.
    let forward = if cmds.is_empty() { vec!["show".to_string()] } else { cmds.clone() };
    if let Some(replies) = ipc::send_to_running(&forward) {
        let mut failed = false;
        if !cmds.is_empty() {
            for r in replies {
                failed |= r.starts_with("error");
                println!("{r}");
            }
        }
        return if failed { std::process::ExitCode::FAILURE } else { std::process::ExitCode::SUCCESS };
    }
    if cli.list || cli.status {
        eprintln!("SmegVoice is not running.");
        return std::process::ExitCode::FAILURE;
    }

    // Restore state.
    let settings = store::Settings::load();
    let start_hidden = settings.start_hidden;
    let control = svdsp::ChainControl::new();
    if settings.effects.is_empty() {
        if let Some(p) = svdsp::presets::find_builtin("Clean") {
            svdsp::presets::apply_preset(&control, p);
        }
    } else {
        store::chain_from_json(&control, &settings.effects);
    }
    control.set_gain_db(settings.gain_db);
    control.set_auto_level(settings.auto_level);

    let engine = engine::Engine::start(
        control.clone(),
        settings.input.clone(),
        settings.output.clone(),
        settings.monitor,
        Arc::new(|| events::send(events::AppEvent::Engine)),
    );
    if let Err(e) = ipc::serve() {
        eprintln!("warning: remote control unavailable: {e}");
    }
    let tray = if cli.headless { None } else { spawn_tray() };

    let init = Mutex::new(Some(ui::Init {
        control,
        engine,
        settings,
        user: store::UserPresets::load(),
        tray,
        hidden: cli.hidden || cli.headless || start_hidden,
        headless: cli.headless,
        startup_commands: cmds,
    }));
    if cli.headless {
        let init = init.into_inner().unwrap().expect("init");
        ui::run_headless(init);
        ipc::cleanup();
        return std::process::ExitCode::SUCCESS;
    }
    let result = iced::daemon(
        move || ui::App::new(init.lock().unwrap().take().expect("boot runs once")),
        ui::App::update,
        ui::App::view,
    )
    .title(ui::App::title)
    .theme(ui::App::theme)
    .scale_factor(ui::App::scale_factor)
    .subscription(ui::App::subscription)
    .run();
    ipc::cleanup();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Runs the tray icon on its own thread; returns a channel for state updates,
/// or None if there is no system tray (then closing the window quits).
fn spawn_tray() -> Option<std::sync::mpsc::Sender<ui::TrayState>> {
    let (tx, rx) = std::sync::mpsc::channel::<ui::TrayState>();
    let (ok_tx, ok_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("smegvoice-tray".into())
        .spawn(move || {
            let handle = tray::spawn(tray::Tray { voices: Vec::new(), current: None, bypass: false, mute: false });
            let _ = ok_tx.send(handle.is_some());
            let Some(handle) = handle else { return };
            for st in rx {
                handle.update(|t| {
                    t.voices = st.voices;
                    t.current = st.current;
                    t.bypass = st.bypass;
                    t.mute = st.mute;
                });
            }
        })
        .ok()?;
    match ok_rx.recv_timeout(std::time::Duration::from_secs(3)) {
        Ok(true) => Some(tx),
        _ => None,
    }
}
