//! Effect metadata, the shared (lock-free) control surface and the audio-side runner.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Linear,
    Log,
    Int,
    Toggle,
}

#[derive(Clone, Debug)]
pub struct ParamInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub unit: &'static str,
    pub scale: Scale,
    pub decimals: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Utility,
    Voice,
    Character,
    Modulation,
    Space,
}

impl Category {
    pub const UI_ORDER: [Category; 5] =
        [Category::Voice, Category::Character, Category::Modulation, Category::Space, Category::Utility];

    pub fn name(self) -> &'static str {
        match self {
            Category::Utility => "Utility",
            Category::Voice => "Pitch & Voice",
            Category::Character => "Character",
            Category::Modulation => "Modulation",
            Category::Space => "Space & Time",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EffectInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub params: Vec<ParamInfo>,
    /// Processing latency in samples.
    pub latency: usize,
}

/// Shared, lock-free control surface of one effect (UI thread <-> audio thread).
#[derive(Debug)]
pub struct EffectControl {
    info: EffectInfo,
    values: Vec<AtomicU32>,
    enabled: AtomicBool,
}

impl EffectControl {
    pub(crate) fn new(info: EffectInfo) -> Self {
        let values = info.params.iter().map(|p| AtomicU32::new(p.def.to_bits())).collect();
        Self { info, values, enabled: AtomicBool::new(false) }
    }

    pub fn info(&self) -> &EffectInfo {
        &self.info
    }

    #[inline]
    pub fn get(&self, i: usize) -> f32 {
        self.values.get(i).map_or(0.0, |v| f32::from_bits(v.load(Ordering::Relaxed)))
    }

    pub fn set(&self, i: usize, v: f32) {
        let Some(pi) = self.info.params.get(i) else { return };
        if !v.is_finite() {
            return;
        }
        let mut v = v.clamp(pi.min, pi.max);
        if matches!(pi.scale, Scale::Int | Scale::Toggle) {
            v = v.round();
        }
        self.values[i].store(v.to_bits(), Ordering::Relaxed);
    }

    pub fn set_by_id(&self, pid: &str, v: f32) -> bool {
        match self.param_index(pid) {
            Some(i) => {
                self.set(i, v);
                true
            }
            None => false,
        }
    }

    pub fn param_index(&self, pid: &str) -> Option<usize> {
        self.info.params.iter().position(|p| p.id == pid)
    }

    #[inline]
    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    pub fn reset_defaults(&self) {
        for (v, p) in self.values.iter().zip(&self.info.params) {
            v.store(p.def.to_bits(), Ordering::Relaxed);
        }
    }
}

/// Audio-thread implementation of an effect. Constructed (and allocated) with the
/// sample rate; `reset` and `process` must not allocate.
pub(crate) trait Processor: Send {
    fn reset(&mut self, p: &EffectControl);
    fn process(&mut self, buf: &mut [f32], p: &EffectControl);
}

/// Audio-side wrapper handling click-free enable/disable crossfades.
pub(crate) struct Slot {
    pub control: std::sync::Arc<EffectControl>,
    proc_: Box<dyn Processor>,
    sr: f64,
    fade: f32,
    active: bool,
}

impl Slot {
    pub fn new(control: std::sync::Arc<EffectControl>, mut proc_: Box<dyn Processor>, sr: f64) -> Self {
        proc_.reset(&control);
        Self { control, proc_, sr, fade: 0.0, active: false }
    }

    /// `scratch` must be at least `buf.len()` long.
    pub fn run(&mut self, buf: &mut [f32], scratch: &mut [f32]) {
        let en = self.control.enabled();
        if !en && self.fade <= 0.0 {
            self.active = false;
            return;
        }
        if !self.active {
            self.proc_.reset(&self.control);
            self.active = true;
            self.fade = 0.0;
        }
        if en && self.fade >= 1.0 {
            self.proc_.process(buf, &self.control);
            return;
        }
        let scratch = &mut scratch[..buf.len()];
        scratch.copy_from_slice(buf);
        self.proc_.process(buf, &self.control);
        let step = 1.0 / (0.03 * self.sr) as f32; // 30 ms crossfade
        for (y, &dry) in buf.iter_mut().zip(scratch.iter()) {
            self.fade = if en { (self.fade + step).min(1.0) } else { (self.fade - step).max(0.0) };
            *y = dry + (*y - dry) * self.fade;
        }
    }
}
