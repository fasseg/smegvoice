//! The full processing chain: shared control surface + audio-thread processor.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::effect::{EffectControl, Slot};
use crate::effects::{Factory, catalogue};
use crate::util::{clampf, db_to_gain};

const BLOCK: usize = 256;

#[derive(Debug)]
struct AtomicF32(AtomicU32);
impl AtomicF32 {
    fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
    fn swap(&self, v: f32) -> f32 {
        f32::from_bits(self.0.swap(v.to_bits(), Ordering::Relaxed))
    }
    fn fetch_max(&self, v: f32) {
        // single writer (audio thread) + resetting reader: a CAS loop keeps it exact
        let mut cur = self.0.load(Ordering::Relaxed);
        while v > f32::from_bits(cur) {
            match self.0.compare_exchange_weak(cur, v.to_bits(), Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(c) => cur = c,
            }
        }
    }
}

/// Shared control surface of the whole chain (UI thread <-> audio thread).
#[derive(Debug)]
pub struct ChainControl {
    pub effects: Vec<Arc<EffectControl>>,
    gain_db: AtomicF32,
    bypass: AtomicBool,
    mute: AtomicBool,
    auto_level: AtomicBool,
    in_peak: AtomicF32,
    out_peak: AtomicF32,
}

impl ChainControl {
    /// All effects in processing order, default parameters, all disabled.
    pub fn new() -> Arc<ChainControl> {
        Arc::new(ChainControl {
            effects: catalogue().into_iter().map(|(info, _)| Arc::new(EffectControl::new(info))).collect(),
            gain_db: AtomicF32::new(0.0),
            bypass: AtomicBool::new(false),
            mute: AtomicBool::new(false),
            auto_level: AtomicBool::new(true),
            in_peak: AtomicF32::new(0.0),
            out_peak: AtomicF32::new(0.0),
        })
    }

    pub fn find(&self, id: &str) -> Option<&Arc<EffectControl>> {
        self.effects.iter().find(|e| e.info().id == id)
    }

    pub fn gain_db(&self) -> f32 {
        self.gain_db.load()
    }
    pub fn set_gain_db(&self, db: f32) {
        if db.is_finite() {
            self.gain_db.store(db);
        }
    }
    pub fn bypass(&self) -> bool {
        self.bypass.load(Ordering::Relaxed)
    }
    pub fn set_bypass(&self, on: bool) {
        self.bypass.store(on, Ordering::Relaxed)
    }
    pub fn mute(&self) -> bool {
        self.mute.load(Ordering::Relaxed)
    }
    pub fn set_mute(&self, on: bool) {
        self.mute.store(on, Ordering::Relaxed)
    }
    /// Matches output loudness to input loudness (slowly), so presets don't jump in volume.
    pub fn auto_level(&self) -> bool {
        self.auto_level.load(Ordering::Relaxed)
    }
    pub fn set_auto_level(&self, on: bool) {
        self.auto_level.store(on, Ordering::Relaxed)
    }
    /// Peak input level (linear) since the last call.
    pub fn take_in_peak(&self) -> f32 {
        self.in_peak.swap(0.0)
    }
    /// Peak output level (linear) since the last call.
    pub fn take_out_peak(&self) -> f32 {
        self.out_peak.swap(0.0)
    }
    /// Total latency of enabled effects, in samples.
    pub fn latency(&self) -> usize {
        self.effects.iter().filter(|e| e.enabled()).map(|e| e.info().latency).sum()
    }
}

/// Audio-thread side of the chain. Allocates only in `new`.
pub struct Chain {
    control: Arc<ChainControl>,
    sr: f64,
    slots: Vec<Slot>,
    dry: Vec<f32>,
    scratch: Vec<f32>,
    bypass_mix: f32,
    gain: f32,
    mute_gain: f32,
    lim_env: f32,
    al_in: f32,
    al_out: f32,
    al_gain: f32,
}

impl Chain {
    pub fn new(control: Arc<ChainControl>, sample_rate: f64) -> Chain {
        let factories: Vec<(&'static str, Factory)> =
            catalogue().into_iter().map(|(i, f)| (i.id, f)).collect();
        let slots = control
            .effects
            .iter()
            .map(|c| {
                let f = factories.iter().find(|(id, _)| *id == c.info().id).expect("unknown effect").1;
                Slot::new(c.clone(), f(sample_rate), sample_rate)
            })
            .collect();
        Chain {
            control,
            sr: sample_rate,
            slots,
            dry: vec![0.0; BLOCK],
            scratch: vec![0.0; BLOCK],
            bypass_mix: 0.0,
            gain: 1.0,
            mute_gain: 1.0,
            lim_env: 0.0,
            al_in: 0.0,
            al_out: 0.0,
            al_gain: 1.0,
        }
    }

    pub fn control(&self) -> &Arc<ChainControl> {
        &self.control
    }

    pub fn sample_rate(&self) -> f64 {
        self.sr
    }

    /// Process mono audio in place, any length.
    pub fn process(&mut self, buf: &mut [f32]) {
        let _ftz = FtzGuard::new();
        for block in buf.chunks_mut(BLOCK) {
            self.process_block(block);
        }
    }

    fn process_block(&mut self, b: &mut [f32]) {
        let n = b.len();
        let c = &*self.control;
        let mut pin = 0.0f32;
        for x in b.iter_mut() {
            if !x.is_finite() {
                *x = 0.0;
            }
            pin = pin.max(x.abs());
        }
        c.in_peak.fetch_max(pin);

        self.dry[..n].copy_from_slice(b);
        for s in &mut self.slots {
            s.run(b, &mut self.scratch);
        }

        let sr = self.sr;
        let ramp = 1.0 / (0.03 * sr) as f32;
        let byp_target = if c.bypass() { 1.0 } else { 0.0 };
        let gain_target = db_to_gain(c.gain_db());
        let al = c.auto_level();
        let al_env_a = (-1.0 / (0.4 * sr) as f32).exp();
        let al_gain_a = (-1.0 / (0.5 * sr) as f32).exp();
        let al_gate = 1e-5f32; // -50 dBFS (power): don't adapt on silence or reverb tails
        let mute_target = if c.mute() { 0.0 } else { 1.0 };
        let gain_a = (-1.0 / (0.02 * sr) as f32).exp();
        // Limiter: instant attack, ~150 ms release, ceiling -1 dBFS.
        let ceiling = 0.891f32;
        let rel = (-1.0 / (0.15 * sr) as f32).exp();
        let mut pout = 0.0f32;
        for (i, out) in b.iter_mut().enumerate() {
            let dry = self.dry[i];
            self.gain = gain_target + (self.gain - gain_target) * gain_a;
            let mut y = *out;
            self.al_in = dry * dry + (self.al_in - dry * dry) * al_env_a;
            self.al_out = y * y + (self.al_out - y * y) * al_env_a;
            let mut al_t = 1.0;
            if al {
                al_t = if self.al_in > al_gate {
                    clampf((self.al_in / (self.al_out + 1e-12)).sqrt(), 0.35, 2.8)
                } else {
                    self.al_gain
                };
            }
            self.al_gain = al_t + (self.al_gain - al_t) * al_gain_a;
            y *= self.al_gain * self.gain;
            if !y.is_finite() {
                y = 0.0;
            }
            let a = y.abs();
            self.lim_env = if a > self.lim_env { a } else { a + (self.lim_env - a) * rel };
            if self.lim_env > ceiling {
                y *= ceiling / self.lim_env;
            }
            self.bypass_mix = if byp_target > self.bypass_mix {
                (self.bypass_mix + ramp).min(byp_target)
            } else {
                (self.bypass_mix - ramp).max(byp_target)
            };
            y += (dry - y) * self.bypass_mix;
            self.mute_gain = if mute_target > self.mute_gain {
                (self.mute_gain + ramp).min(mute_target)
            } else {
                (self.mute_gain - ramp).max(mute_target)
            };
            y = clampf(y * self.mute_gain, -1.0, 1.0);
            *out = y;
            pout = pout.max(y.abs());
        }
        c.out_peak.fetch_max(pout);
    }
}

/// Enables flush-to-zero / denormals-are-zero for the scope (x86_64 only):
/// feedback filters decaying to silence are otherwise very slow.
struct FtzGuard {
    #[cfg(target_arch = "x86_64")]
    saved: u32,
}

impl FtzGuard {
    #[inline]
    fn new() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            let saved = read_mxcsr();
            write_mxcsr(saved | 0x8040);
            FtzGuard { saved }
        }
        #[cfg(not(target_arch = "x86_64"))]
        FtzGuard {}
    }
}

impl Drop for FtzGuard {
    #[inline]
    fn drop(&mut self) {
        #[cfg(target_arch = "x86_64")]
        write_mxcsr(self.saved);
    }
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn read_mxcsr() -> u32 {
    let mut v: u32 = 0;
    // SAFETY: stmxcsr stores the 32-bit MXCSR register to the given memory location.
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut v, options(nostack, preserves_flags)) };
    v
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn write_mxcsr(v: u32) {
    // SAFETY: ldmxcsr loads MXCSR from memory; we only set/restore the FTZ and DAZ bits.
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &v, options(nostack, preserves_flags)) };
}
