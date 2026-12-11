//! PipeWire audio engine.
//!
//! ```text
//! [your mic] --> smegvoice_capture --DSP--> ring --> smegvoice_mic (Audio/Source) --> apps
//!                                       \-> ring --> smegvoice_monitor (playback) --> speakers (optional)
//! ```
//!
//! The monitor ("hear myself") is stereo and always targets an explicit sink: the one the
//! user picked, else the system default sink. It is recreated when that target changes.
//!
//! "SmegVoice Microphone" is a virtual source node that any application can record from,
//! or that can be wired by hand in qpwgraph/Helvum.
//!
//! The capture stream is a *plain* capture stream (no `node.link-group`). That matters
//! for Bluetooth headsets: WirePlumber only switches a headset from A2DP (no mic) to
//! HSP/HFP (mic) when a normal capture stream records from it, and it ignores streams
//! that belong to a link-group. To still never record our own virtual mic (e.g. when it
//! is the system default), we resolve "system default" ourselves from the `default`
//! metadata and always set an explicit `target.object` (by `object.serial`). If the
//! session manager ever falls back to linking our own mic into our input anyway (e.g.
//! for a moment while a device disappears), the link guard removes that link.
//! (We do not use `node.dont-fallback`: WirePlumber destroys such a stream whenever its
//! target is briefly unavailable, which happens e.g. while a Bluetooth node wakes up.)

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use pipewire as pw;
use pw::spa;
use pw::spa::pod::Pod;
use pw::types::ObjectType;
use svdsp::{Chain, ChainControl};

pub const RATE: u32 = 48_000;
pub const MIC_NODE_NAME: &str = "smegvoice_mic";
const CAPTURE_NODE_NAME: &str = "smegvoice_capture";
const MONITOR_NODE_NAME: &str = "smegvoice_monitor";
const GROUP: &str = "smegvoice";
const MAX_FRAMES: usize = 16_384;

// ------------------------------------------------------------------ ring buffer

/// Lock-free single-producer / single-consumer ring of f32 samples.
pub struct Ring {
    buf: Box<[AtomicU32]>,
    mask: usize,
    w: AtomicUsize,
    r: AtomicUsize,
}

impl Ring {
    pub fn new(capacity_pow2: usize) -> Self {
        assert!(capacity_pow2.is_power_of_two());
        Ring {
            buf: (0..capacity_pow2).map(|_| AtomicU32::new(0)).collect(),
            mask: capacity_pow2 - 1,
            w: AtomicUsize::new(0),
            r: AtomicUsize::new(0),
        }
    }
    pub fn available(&self) -> usize {
        self.w.load(Ordering::Acquire).wrapping_sub(self.r.load(Ordering::Acquire))
    }
    /// Producer side.
    pub fn write(&self, data: &[f32]) -> usize {
        let w = self.w.load(Ordering::Relaxed);
        let r = self.r.load(Ordering::Acquire);
        let n = data.len().min(self.buf.len() - w.wrapping_sub(r));
        for (i, v) in data[..n].iter().enumerate() {
            self.buf[(w.wrapping_add(i)) & self.mask].store(v.to_bits(), Ordering::Relaxed);
        }
        self.w.store(w.wrapping_add(n), Ordering::Release);
        n
    }
    /// Consumer side.
    pub fn read(&self, out: &mut [f32]) -> usize {
        let r = self.r.load(Ordering::Relaxed);
        let w = self.w.load(Ordering::Acquire);
        let n = out.len().min(w.wrapping_sub(r));
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = f32::from_bits(self.buf[(r.wrapping_add(i)) & self.mask].load(Ordering::Relaxed));
        }
        self.r.store(r.wrapping_add(n), Ordering::Release);
        n
    }
    /// Consumer side: drop up to `n` samples.
    pub fn skip(&self, n: usize) {
        let r = self.r.load(Ordering::Relaxed);
        let w = self.w.load(Ordering::Acquire);
        self.r.store(r.wrapping_add(n.min(w.wrapping_sub(r))), Ordering::Release);
    }
}

// ------------------------------------------------------------------ public types

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: u32,
    /// `node.name`, used as stream target.
    pub name: String,
    pub description: String,
    pub bluetooth: bool,
    pub priority: i32,
    /// `object.serial`: unique for the lifetime of the daemon; used as the link target.
    pub serial: Option<String>,
}

/// Snapshot of the engine state, for the UI.
#[derive(Clone, Debug, Default)]
pub struct EngineState {
    pub connected: bool,
    pub devices: Vec<Device>,
    /// Node name of the system default source (from WirePlumber).
    pub default_source: Option<String>,
    /// The input the user asked for (None = system default).
    pub requested_input: Option<String>,
    /// The node we are actually recording from.
    pub active_input: Option<Device>,
    /// Playback devices (sinks) for the monitor.
    pub outputs: Vec<Device>,
    pub default_sink: Option<String>,
    /// The monitor output the user asked for (None = system default).
    pub requested_output: Option<String>,
    /// The sink the monitor actually plays on (only while the monitor is on).
    pub active_output: Option<Device>,
    pub monitor: bool,
    pub error: Option<String>,
}

pub struct Shared {
    pub quantum: AtomicU32,
    pub underruns: AtomicU32,
    monitor: AtomicBool,
    quit: AtomicBool,
    state: Mutex<EngineState>,
}

impl Shared {
    pub fn state(&self) -> EngineState {
        self.state.lock().unwrap().clone()
    }
}

enum Cmd {
    SetInput(Option<String>),
    SetMonitor,
    SetOutput(Option<String>),
    Quit,
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Engine {
    tx: pw::channel::Sender<Cmd>,
    pub shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts the engine thread. It keeps (re)connecting to PipeWire until stopped.
    pub fn start(
        control: Arc<ChainControl>,
        input: Option<String>,
        output: Option<String>,
        monitor: bool,
        notify: Notify,
    ) -> Engine {
        let shared = Arc::new(Shared {
            quantum: AtomicU32::new(0),
            underruns: AtomicU32::new(0),
            monitor: AtomicBool::new(monitor),
            quit: AtomicBool::new(false),
            state: Mutex::new(EngineState {
                requested_input: input.clone(),
                requested_output: output.clone(),
                monitor,
                ..Default::default()
            }),
        });
        let (tx, rx) = pw::channel::channel();
        let chain = Arc::new(Mutex::new(Chain::new(control, RATE as f64)));
        let sh = shared.clone();
        let thread = std::thread::Builder::new()
            .name("smegvoice-pw".into())
            .spawn(move || engine_thread(rx, sh, chain, (input, output), notify))
            .expect("spawn engine thread");
        Engine { tx, shared, thread: Some(thread) }
    }

    pub fn set_input(&self, node_name: Option<String>) {
        self.shared.state.lock().unwrap().requested_input = node_name.clone();
        let _ = self.tx.send(Cmd::SetInput(node_name));
    }

    pub fn set_monitor(&self, on: bool) {
        self.shared.monitor.store(on, Ordering::Relaxed);
        self.shared.state.lock().unwrap().monitor = on;
        let _ = self.tx.send(Cmd::SetMonitor);
    }

    /// Sink for "hear myself" (a node.name); None = system default.
    pub fn set_output(&self, node_name: Option<String>) {
        self.shared.state.lock().unwrap().requested_output = node_name.clone();
        let _ = self.tx.send(Cmd::SetOutput(node_name));
    }

    pub fn monitor(&self) -> bool {
        self.shared.monitor.load(Ordering::Relaxed)
    }

    pub fn stop(&mut self) {
        self.shared.quit.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------ engine thread

fn engine_thread(
    rx: pw::channel::Receiver<Cmd>,
    shared: Arc<Shared>,
    chain: Arc<Mutex<Chain>>,
    targets: (Option<String>, Option<String>),
    notify: Notify,
) {
    pw::init();
    let mut rx = rx;
    let mut targets = targets;
    let mut reported_failure = false;
    loop {
        let (r, outcome) = session(rx, &shared, &chain, &mut targets, &notify);
        rx = r;
        if shared.quit.load(Ordering::Relaxed) {
            break;
        }
        {
            let mut st = shared.state.lock().unwrap();
            st.connected = false;
            st.devices.clear();
            st.outputs.clear();
            st.active_input = None;
            st.active_output = None;
            if let Err(e) = &outcome
                && !reported_failure {
                    st.error = Some(e.clone());
                }
        }
        if !reported_failure {
            notify();
            reported_failure = true;
        }
        // Wait a bit, then try to reconnect (e.g. PipeWire was restarted).
        for _ in 0..20 {
            if shared.quit.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if outcome.is_ok() {
            reported_failure = false;
        }
    }
}

struct Inner {
    core: pw::core::CoreRc,
    shared: Arc<Shared>,
    chain: Arc<Mutex<Chain>>,
    notify: Notify,
    mic_ring: Arc<Ring>,
    mon_ring: Arc<Ring>,
    devices: BTreeMap<u32, Device>,
    sinks: BTreeMap<u32, Device>,
    default_source: Option<String>,
    default_sink: Option<String>,
    requested: Option<String>,
    requested_output: Option<String>,
    ready: bool,
    capture: Option<(pw::stream::StreamRc, pw::stream::StreamListener<Vec<f32>>)>,
    capture_target: Option<String>,
    /// Set from the stream's state callback when PipeWire/WirePlumber killed the stream.
    capture_dead: Arc<AtomicBool>,
    mic: Option<(pw::stream::StreamRc, pw::stream::StreamListener<Vec<f32>>)>,
    monitor: Option<(pw::stream::StreamRc, pw::stream::StreamListener<Vec<f32>>)>,
    /// Target key the monitor stream was created for (None = no explicit target).
    monitor_target: Option<String>,
    monitor_dead: Arc<AtomicBool>,
    metadata: Vec<(pw::metadata::Metadata, pw::metadata::MetadataListener)>,
}

/// One connection to the PipeWire daemon. Returns the command receiver for reuse.
fn session(
    rx: pw::channel::Receiver<Cmd>,
    shared: &Arc<Shared>,
    chain: &Arc<Mutex<Chain>>,
    targets: &mut (Option<String>, Option<String>),
    notify: &Notify,
) -> (pw::channel::Receiver<Cmd>, Result<(), String>) {
    let mainloop = match pw::main_loop::MainLoopRc::new(None) {
        Ok(m) => m,
        Err(e) => return (rx, Err(format!("Could not create PipeWire main loop: {e}"))),
    };
    let context = match pw::context::ContextRc::new(&mainloop, None) {
        Ok(c) => c,
        Err(e) => return (rx, Err(format!("Could not create PipeWire context: {e}"))),
    };
    let core = match context.connect_rc(None) {
        Ok(c) => c,
        Err(e) => return (rx, Err(format!("Could not connect to PipeWire ({e}). Is PipeWire running?"))),
    };

    let inner = Rc::new(RefCell::new(Inner {
        core: core.clone(),
        shared: shared.clone(),
        chain: chain.clone(),
        notify: notify.clone(),
        mic_ring: Arc::new(Ring::new(1 << 15)),
        mon_ring: Arc::new(Ring::new(1 << 15)),
        devices: BTreeMap::new(),
        sinks: BTreeMap::new(),
        default_source: None,
        default_sink: None,
        requested: targets.0.clone(),
        requested_output: targets.1.clone(),
        ready: false,
        capture: None,
        capture_target: None,
        capture_dead: Arc::new(AtomicBool::new(false)),
        mic: None,
        monitor: None,
        monitor_target: None,
        monitor_dead: Arc::new(AtomicBool::new(false)),
        metadata: Vec::new(),
    }));

    // Core: errors and initial-sync tracking.
    let sync_seq = Rc::new(RefCell::new(None::<pw::spa::utils::result::AsyncSeq>));
    let syncs_done = Rc::new(RefCell::new(0u32));
    let failure = Rc::new(RefCell::new(None::<String>));
    let _core_listener = {
        let ml = mainloop.downgrade();
        let failure = failure.clone();
        let inner_w = Rc::downgrade(&inner);
        let inner_e = inner_w.clone();
        let sync_seq = sync_seq.clone();
        let syncs_done = syncs_done.clone();
        core.add_listener_local()
            .done(move |id, seq| {
                if id != pw::core::PW_ID_CORE || *sync_seq.borrow() != Some(seq) {
                    return;
                }
                let Some(inner) = inner_w.upgrade() else { return };
                let n = {
                    let mut d = syncs_done.borrow_mut();
                    *d += 1;
                    *d
                };
                if n == 1 {
                    // Registry is enumerated and metadata is bound; one more round-trip so
                    // the metadata properties (default source) have arrived too.
                    let core = inner.borrow().core.clone();
                    *sync_seq.borrow_mut() = core.sync(0).ok();
                } else if n == 2 {
                    inner.borrow_mut().ready = true;
                    evaluate(&inner);
                }
            })
            .error(move |id, _seq, res, message| {
                if id == pw::core::PW_ID_CORE {
                    if res == -libc_epipe() {
                        *failure.borrow_mut() = Some("Lost connection to PipeWire".into());
                        if let Some(ml) = ml.upgrade() {
                            ml.quit();
                        }
                    } else {
                        set_error(&inner_e, format!("PipeWire error: {message}"));
                    }
                }
            })
            .register()
    };

    // Registry: devices and the "default" metadata.
    let registry = match core.get_registry_rc() {
        Ok(r) => r,
        Err(e) => return (rx, Err(format!("PipeWire registry unavailable: {e}"))),
    };
    let _registry_listener = {
        let inner_g = Rc::downgrade(&inner);
        let inner_r = Rc::downgrade(&inner);
        let reg_w = registry.downgrade();
        registry
            .add_listener_local()
            .global(move |obj| {
                let Some(inner) = inner_g.upgrade() else { return };
                let Some(props) = obj.props else { return };
                match obj.type_ {
                    ObjectType::Node => {
                        let class = props.get("media.class").unwrap_or("");
                        let name = props.get("node.name").unwrap_or("");
                        let is_source = matches!(class, "Audio/Source" | "Audio/Source/Virtual" | "Audio/Duplex");
                        let is_sink = matches!(class, "Audio/Sink" | "Audio/Duplex");
                        if !(is_source || is_sink) || name.is_empty() || name.starts_with("smegvoice") {
                            return;
                        }
                        let description = props
                            .get("node.description")
                            .or_else(|| props.get("node.nick"))
                            .unwrap_or(name)
                            .to_string();
                        let bluetooth = props.get("device.api") == Some("bluez5")
                            || props.get("bluez5.loopback") == Some("true")
                            || name.starts_with("bluez_");
                        let priority = props.get("priority.session").and_then(|p| p.parse().ok()).unwrap_or(0);
                        let serial = props.get("object.serial").map(str::to_string);
                        let dev = Device { id: obj.id, name: name.to_string(), description, bluetooth, priority, serial };
                        {
                            let mut i = inner.borrow_mut();
                            if is_sink {
                                i.sinks.insert(obj.id, dev.clone());
                            }
                            if is_source {
                                i.devices.insert(obj.id, dev);
                            }
                        }
                        evaluate(&inner);
                    }
                    ObjectType::Link => {
                        let out = props.get("link.output.node").and_then(|v| v.parse::<u32>().ok());
                        let inp = props.get("link.input.node").and_then(|v| v.parse::<u32>().ok());
                        let (mic_id, cap_id) = {
                            let i = inner.borrow();
                            (
                                i.mic.as_ref().map(|(s, _)| s.node_id()),
                                i.capture.as_ref().map(|(s, _)| s.node_id()),
                            )
                        };
                        if out.is_some() && out == mic_id && inp == cap_id {
                            // Our own output wired into our own input: feedback loop. Remove it.
                            if let Some(reg) = reg_w.upgrade() {
                                reg.destroy_global(obj.id);
                            }
                            set_error(&Rc::downgrade(&inner), "Prevented a feedback loop (SmegVoice Microphone → SmegVoice Input)".into());
                        }
                    }
                    ObjectType::Metadata => {
                        if props.get("metadata.name") != Some("default") {
                            return;
                        }
                        let Some(reg) = reg_w.upgrade() else { return };
                        let Ok(md) = reg.bind::<pw::metadata::Metadata, _>(obj) else { return };
                        let inner_m = Rc::downgrade(&inner);
                        let listener = md
                            .add_listener_local()
                            .property(move |subject, key, _type, value| {
                                if subject != 0 {
                                    return 0;
                                }
                                let Some(inner) = inner_m.upgrade() else { return 0 };
                                // key None = all properties cleared; value None = key removed
                                let v = value.and_then(parse_name_json);
                                match key {
                                    None => {
                                        let mut i = inner.borrow_mut();
                                        i.default_source = None;
                                        i.default_sink = None;
                                    }
                                    Some("default.audio.source") => inner.borrow_mut().default_source = v,
                                    Some("default.audio.sink") => inner.borrow_mut().default_sink = v,
                                    _ => return 0,
                                }
                                evaluate(&inner);
                                0
                            })
                            .register();
                        inner.borrow_mut().metadata.push((md, listener));
                    }
                    _ => {}
                }
            })
            .global_remove(move |id| {
                let Some(inner) = inner_r.upgrade() else { return };
                let removed = {
                    let mut i = inner.borrow_mut();
                    let a = i.devices.remove(&id).is_some();
                    let b = i.sinks.remove(&id).is_some();
                    a || b
                };
                if removed {
                    evaluate(&inner);
                }
            })
            .register()
    };
    *sync_seq.borrow_mut() = core.sync(0).ok();

    // The virtual microphone exists for the whole session.
    {
        let mut i = inner.borrow_mut();
        let ring = i.mic_ring.clone();
        match make_playback(&i.core, &i.shared, ring, PlaybackTarget::Mic) {
            Ok(s) => i.mic = Some(s),
            Err(e) => {
                shared.state.lock().unwrap().error = Some(format!("Could not create the virtual microphone: {e}"));
            }
        }
        // The monitor is created by evaluate() once the sinks are known.
        let mut st = shared.state.lock().unwrap();
        st.connected = true;
        if i.mic.is_some() {
            st.error = None;
        }
    }
    notify();

    // Commands from the UI.
    let attached = {
        let inner_c = Rc::downgrade(&inner);
        let ml = mainloop.downgrade();
        rx.attach(mainloop.loop_(), move |cmd| {
            let Some(inner) = inner_c.upgrade() else { return };
            match cmd {
                Cmd::SetInput(target) => {
                    inner.borrow_mut().requested = target;
                    evaluate(&inner);
                }
                Cmd::SetMonitor => evaluate(&inner),
                Cmd::SetOutput(target) => {
                    inner.borrow_mut().requested_output = target;
                    evaluate(&inner);
                }
                Cmd::Quit => {
                    if let Some(ml) = ml.upgrade() {
                        ml.quit();
                    }
                }
            }
        })
    };

    mainloop.run();

    // Tear down streams before the core goes away.
    {
        let mut i = inner.borrow_mut();
        *targets = (i.requested.clone(), i.requested_output.clone());
        i.capture = None;
        i.mic = None;
        i.monitor = None;
        i.metadata.clear();
    }
    let rx = attached.deattach();
    let outcome = match failure.borrow_mut().take() {
        Some(f) => Err(f),
        None => Ok(()),
    };
    (rx, outcome)
}

fn libc_epipe() -> i32 {
    32 // EPIPE on Linux
}

fn set_error(inner: &std::rc::Weak<RefCell<Inner>>, msg: String) {
    if let Some(inner) = inner.upgrade() {
        let i = inner.borrow();
        i.shared.state.lock().unwrap().error = Some(msg);
        (i.notify)();
    }
}

/// Extracts `name` from metadata JSON like `{ "name": "alsa_input.foo" }`.
fn parse_name_json(v: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(v)
        .ok()?
        .get("name")?
        .as_str()
        .map(str::to_string)
}

/// Picks the node to record from. Never returns our own virtual microphone.
fn resolve_target(i: &Inner) -> Option<Device> {
    let find = |name: &str| i.devices.values().find(|d| d.name == name).cloned();
    if let Some(req) = &i.requested {
        // An explicit choice. If it is unplugged we wait for it to come back.
        return find(req);
    }
    if let Some(def) = i.default_source.as_deref().filter(|d| *d != MIC_NODE_NAME)
        && let Some(d) = find(def) {
            return Some(d);
        }
    // Default is our own mic (or unknown): use the best real source instead.
    i.devices
        .values()
        .filter(|d| !d.name.starts_with("smegvoice"))
        .max_by_key(|d| d.priority)
        .cloned()
}

/// Picks the sink for the monitor: the requested one (None while it is unplugged, so we
/// never surprise-play on the speakers), else the system default.
fn resolve_output(i: &Inner) -> Option<Device> {
    let find = |name: &str| i.sinks.values().find(|d| d.name == name).cloned();
    match &i.requested_output {
        Some(req) => find(req),
        None => i.default_sink.as_deref().and_then(find),
    }
}

/// Creates, retargets or removes the monitor stream.
fn evaluate_monitor(i: &mut Inner) -> Option<Device> {
    if !i.shared.monitor.load(Ordering::Relaxed) {
        i.monitor = None;
        i.monitor_target = None;
        return None;
    }
    let target = resolve_output(i);
    if target.is_none() && i.requested_output.is_some() {
        // The chosen output is unplugged: stay silent until it comes back.
        i.monitor = None;
        i.monitor_target = None;
        return None;
    }
    let key = target.as_ref().map(|d| d.serial.clone().unwrap_or_else(|| d.name.clone()));
    let dead = i.monitor_dead.load(Ordering::Relaxed);
    if i.monitor.is_none() || key != i.monitor_target || dead {
        i.monitor = None;
        i.monitor_target = key.clone();
        i.monitor_dead = Arc::new(AtomicBool::new(false));
        let ring = i.mon_ring.clone();
        let target = PlaybackTarget::Monitor { target: key, dead: i.monitor_dead.clone() };
        match make_playback(&i.core, &i.shared, ring, target) {
            Ok(s) => i.monitor = Some(s),
            Err(e) => i.shared.state.lock().unwrap().error = Some(format!("Could not open the monitor output: {e}")),
        }
    }
    target
}

/// Re-evaluates which input to record from, (re)creates the capture stream if needed,
/// and publishes the state to the UI.
fn evaluate(inner: &Rc<RefCell<Inner>>) {
    let mut i = inner.borrow_mut();
    if !i.ready {
        return;
    }
    let target = resolve_target(&i);
    // Link target: the unique serial if known, else the node name.
    let target_key = target.as_ref().map(|d| d.serial.clone().unwrap_or_else(|| d.name.clone()));
    let dead = i.capture_dead.load(Ordering::Relaxed);
    if target_key != i.capture_target || dead || (i.capture.is_none() && target_key.is_some()) {
        i.capture = None; // destroys the old stream
        i.capture_target = target_key.clone();
        i.capture_dead = Arc::new(AtomicBool::new(false));
        if let Some(key) = &target_key {
            let (core, shared, chain, mic, mon, dead, notify) = (
                i.core.clone(),
                i.shared.clone(),
                i.chain.clone(),
                i.mic_ring.clone(),
                i.mon_ring.clone(),
                i.capture_dead.clone(),
                i.notify.clone(),
            );
            match make_capture(&core, key, shared, chain, mic, mon, dead, notify) {
                Ok(s) => {
                    i.capture = Some(s);
                    let mut st = i.shared.state.lock().unwrap();
                    if st.error.as_deref().is_some_and(|e| e.starts_with("Microphone") || e.starts_with("Could not open")) {
                        st.error = None;
                    }
                }
                Err(e) => i.shared.state.lock().unwrap().error = Some(format!("Could not open microphone: {e}")),
            }
        }
    }
    let output = evaluate_monitor(&mut i);
    {
        let mut st = i.shared.state.lock().unwrap();
        let mut devices: Vec<Device> = i.devices.values().cloned().collect();
        devices.sort_by_key(|a| a.description.to_lowercase());
        st.devices = devices;
        let mut outputs: Vec<Device> = i.sinks.values().cloned().collect();
        outputs.sort_by_key(|a| a.description.to_lowercase());
        st.outputs = outputs;
        st.default_source = i.default_source.clone();
        st.default_sink = i.default_sink.clone();
        st.requested_input = i.requested.clone();
        st.requested_output = i.requested_output.clone();
        st.active_input = target;
        st.active_output = output;
        st.connected = true;
    }
    (i.notify)();
}

fn format_pod(channels: u32) -> Vec<u8> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(RATE);
    info.set_channels(channels);
    let mut pos = [0u32; spa::param::audio::MAX_CHANNELS];
    if channels == 2 {
        pos[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        pos[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
    } else {
        pos[0] = spa::sys::SPA_AUDIO_CHANNEL_MONO;
    }
    info.set_position(pos);
    let obj = spa::pod::Object {
        type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(),
        id: spa::param::ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    };
    spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(obj))
        .expect("serialize format")
        .0
        .into_inner()
}

fn common_props(props: &mut pw::properties::PropertiesBox) {
    props.insert("application.name", "SmegVoice");
    props.insert("application.icon-name", "smegvoice");
    // Same scheduling group so capture and output run in the same graph cycle.
    props.insert("node.group", GROUP);
    props.insert("node.latency", format!("256/{RATE}"));
}

type StreamPair = (pw::stream::StreamRc, pw::stream::StreamListener<Vec<f32>>);

#[allow(clippy::too_many_arguments)]
fn make_capture(
    core: &pw::core::CoreRc,
    target: &str,
    shared: Arc<Shared>,
    chain: Arc<Mutex<Chain>>,
    mic_ring: Arc<Ring>,
    mon_ring: Arc<Ring>,
    dead: Arc<AtomicBool>,
    notify: Notify,
) -> Result<StreamPair, pw::Error> {
    let mut props = pw::properties::properties! {
        "media.type" => "Audio",
        "media.category" => "Capture",
        "media.role" => "Communication",
        "node.name" => CAPTURE_NODE_NAME,
        "node.description" => "SmegVoice Input",
        "target.object" => target,
    };
    common_props(&mut props);
    let stream = pw::stream::StreamRc::new(core.clone(), "SmegVoice Input", props)?;
    let shared_st = shared.clone();
    let listener = stream
        .add_local_listener_with_user_data(vec![0.0f32; MAX_FRAMES])
        .state_changed(move |_stream, _data, old, new| {
            use pw::stream::StreamState;
            let failed = match &new {
                StreamState::Error(e) => Some(e.clone()),
                // Unconnected after having been connected: the node was destroyed under us
                // (e.g. WirePlumber could not find the target).
                StreamState::Unconnected if !matches!(old, StreamState::Unconnected) => {
                    Some("the microphone could not be opened".into())
                }
                _ => None,
            };
            if let Some(e) = failed {
                dead.store(true, Ordering::Relaxed);
                shared_st.state.lock().unwrap().error = Some(format!("Microphone stream stopped: {e}"));
                notify();
            }
        })
        .process(move |stream, work| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let datas = buffer.datas_mut();
            let Some(d) = datas.first_mut() else { return };
            let (off, size) = (d.chunk().offset() as usize, d.chunk().size() as usize);
            let Some(bytes) = d.data() else { return };
            let off = off.min(bytes.len());
            let size = size.min(bytes.len() - off);
            let n = (size / 4).min(work.len());
            for (o, b) in work[..n].iter_mut().zip(bytes[off..off + n * 4].as_chunks::<4>().0) {
                *o = f32::from_ne_bytes(*b);
            }
            let buf = &mut work[..n];
            match chain.try_lock() {
                Ok(mut c) => c.process(buf),
                Err(_) => buf.fill(0.0),
            }
            mic_ring.write(buf);
            if shared.monitor.load(Ordering::Relaxed) {
                mon_ring.write(buf);
            }
        })
        .register()?;
    connect(&stream, spa::utils::Direction::Input, 1, true)?;
    Ok((stream, listener))
}

enum PlaybackTarget {
    Mic,
    /// target: link target key (None = let the session manager pick);
    /// dead: set when the stream is destroyed under us.
    Monitor { target: Option<String>, dead: Arc<AtomicBool> },
}

fn make_playback(
    core: &pw::core::CoreRc,
    shared: &Arc<Shared>,
    ring: Arc<Ring>,
    kind: PlaybackTarget,
) -> Result<StreamPair, pw::Error> {
    let is_mic = matches!(kind, PlaybackTarget::Mic);
    let mut props = if is_mic {
        pw::properties::properties! {
            "media.class" => "Audio/Source",
            "node.name" => MIC_NODE_NAME,
            "node.description" => "SmegVoice Microphone",
            "node.nick" => "SmegVoice",
            "media.role" => "Communication",
            "device.icon-name" => "audio-input-microphone",
        }
    } else {
        pw::properties::properties! {
            "media.type" => "Audio",
            "media.category" => "Playback",
            "node.name" => MONITOR_NODE_NAME,
            "node.description" => "SmegVoice Monitor",
        }
    };
    common_props(&mut props);
    let dead = match kind {
        PlaybackTarget::Monitor { target, dead } => {
            if let Some(t) = target {
                props.insert("target.object", t);
            }
            Some(dead)
        }
        PlaybackTarget::Mic => None,
    };
    let channels: usize = if is_mic { 1 } else { 2 };
    let name = if is_mic { "SmegVoice Microphone" } else { "SmegVoice Monitor" };
    let stream = pw::stream::StreamRc::new(core.clone(), name, props)?;
    let shared = shared.clone();
    let shared_st = shared.clone();
    let listener = stream
        .add_local_listener_with_user_data(vec![0.0f32; MAX_FRAMES])
        .state_changed(move |_stream, _data, old, new| {
            use pw::stream::StreamState;
            let Some(dead) = &dead else { return };
            let failed = matches!(new, StreamState::Error(_))
                || (matches!(new, StreamState::Unconnected) && !matches!(old, StreamState::Unconnected));
            if failed {
                dead.store(true, Ordering::Relaxed);
                if let StreamState::Error(e) = new {
                    shared_st.state.lock().unwrap().error = Some(format!("Monitor output stopped: {e}"));
                }
            }
        })
        .process(move |stream, work| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let requested = buffer.requested() as usize;
            let datas = buffer.datas_mut();
            let Some(d) = datas.first_mut() else { return };
            let Some(bytes) = d.data() else { return };
            let frame_bytes = 4 * channels;
            let max = (bytes.len() / frame_bytes).min(work.len());
            let n = if requested > 0 { requested.min(max) } else { max.min(1024) };
            if is_mic {
                shared.quantum.store(n as u32, Ordering::Relaxed);
            }
            // Keep latency bounded if the producer got ahead (nobody reading, drift...).
            let avail = ring.available();
            if avail > 3 * n + 512 {
                ring.skip(avail - n);
            }
            let got = ring.read(&mut work[..n]);
            if got < n {
                work[got..n].fill(0.0);
                if is_mic {
                    shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
            }
            for (frame, v) in bytes[..n * frame_bytes].chunks_exact_mut(frame_bytes).zip(&work[..n]) {
                for b in frame.as_chunks_mut::<4>().0 {
                    b.copy_from_slice(&v.to_ne_bytes());
                }
            }
            let chunk = d.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = frame_bytes as i32;
            *chunk.size_mut() = (n * frame_bytes) as u32;
        })
        .register()?;
    connect(&stream, spa::utils::Direction::Output, channels as u32, !is_mic)?;
    Ok((stream, listener))
}

fn connect(
    stream: &pw::stream::StreamRc,
    dir: spa::utils::Direction,
    channels: u32,
    autoconnect: bool,
) -> Result<(), pw::Error> {
    let bytes = format_pod(channels);
    let mut params = [Pod::from_bytes(&bytes).expect("format pod")];
    let mut flags = pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS;
    if autoconnect {
        flags |= pw::stream::StreamFlags::AUTOCONNECT;
    }
    stream.connect(dir, None, flags, &mut params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_roundtrip_and_skip() {
        let r = Ring::new(8);
        assert_eq!(r.write(&[1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 2];
        assert_eq!(r.read(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        assert_eq!(r.write(&[4.0; 10]), 7); // capacity 8, one still queued
        r.skip(5);
        assert_eq!(r.available(), 3);
    }

    #[test]
    fn parses_default_metadata() {
        assert_eq!(parse_name_json(r#"{"name":"bluez_input.AA"}"#).as_deref(), Some("bluez_input.AA"));
        assert_eq!(parse_name_json("garbage"), None);
    }
}
