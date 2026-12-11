//! scifi effects: frequency shifter, auto-wah, rotary speaker.

use crate::effect::{Category, EffectControl, EffectInfo, Processor, Scale};
use crate::effects::{Factory, info, lin, log, mix, p};
use crate::util::*;

pub(crate) fn freqshift() -> (EffectInfo, Factory) {
    (
        info("freqshift", "Frequency Shifter", Category::Character,
            "Slides every frequency of your voice by the same amount, breaking its harmonics. \
             A few Hz = uneasy hologram, tens of Hz = alien broadcast, hundreds = malfunctioning robot.",
            vec![lin("shift", "Shift", -500.0, 500.0, 60.0, "Hz"), mix(100.0)], 0),
        |sr| Box::new(FreqShift::new(sr)),
    )
}

pub(crate) fn autowah() -> (EffectInfo, Factory) {
    (
        info("autowah", "Auto-Wah", Category::Modulation,
            "A filter that opens up the louder you speak: quacking funk-bot, talking trumpet, \
             or a cartoon duck with attitude.",
            vec![lin("sensitivity", "Sensitivity", 0.0, 100.0, 60.0, "%"),
                 log("low", "Low", 100.0, 1000.0, 350.0, "Hz"),
                 log("high", "High", 800.0, 6000.0, 2500.0, "Hz"),
                 p("q", "Resonance", 0.5, 10.0, 4.0, "", Scale::Log, 1),
                 mix(100.0)], 0),
        |sr| Box::new(AutoWah::new(sr)),
    )
}

pub(crate) fn rotary() -> (EffectInfo, Factory) {
    (
        info("rotary", "Rotary Speaker", Category::Modulation,
            "Your voice through a spinning organ speaker: slow for a woozy lounge-bar swirl, \
             fast for a warbling spaceship intercom.",
            vec![p("speed", "Speed", 0.5, 8.0, 1.0, "Hz", Scale::Log, 2),
                 lin("depth", "Depth", 0.0, 100.0, 70.0, "%"),
                 mix(100.0)], 0),
        |sr| Box::new(Rotary::new(sr)),
    )
}

// -------------------------------------------------------------- Frequency shifter

/// Olli Niemitalo's 4+4 allpass Hilbert pair (~90 degrees from ~15 Hz to ~0.45 sr).
const HILBERT_A: [f64; 4] = [0.692_387_8, 0.936_065_432_295_9, 0.988_229_522_686, 0.998_748_845_273_7];
const HILBERT_B: [f64; 4] = [0.402_192_116_242_6, 0.856_171_088_242, 0.972_290_954_565_1, 0.995_288_479_127_8];

/// Chain of four `y = a^2 (x + y[n-2]) - x[n-2]` allpass sections.
#[derive(Clone, Copy, Default)]
struct AllpassChain {
    c: [f64; 4],
    x1: [f64; 4],
    x2: [f64; 4],
    y1: [f64; 4],
    y2: [f64; 4],
}
impl AllpassChain {
    fn new(a: [f64; 4]) -> Self {
        Self { c: a.map(|v| v * v), ..Self::default() }
    }
    fn reset(&mut self) {
        *self = Self::new(self.c.map(f64::sqrt));
    }
    #[inline]
    fn process(&mut self, mut x: f64) -> f64 {
        for i in 0..4 {
            let y = self.c[i] * (x + self.y2[i]) - self.x2[i];
            self.x2[i] = self.x1[i];
            self.x1[i] = x;
            self.y2[i] = self.y1[i];
            self.y1[i] = y;
            x = y;
        }
        x
    }
}

struct FreqShift {
    sr: f64,
    re: AllpassChain,
    im: AllpassChain,
    re_z: f64,
    phase: f64,
    shift: Smoother,
    mix: Smoother,
}
impl FreqShift {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            re: AllpassChain::new(HILBERT_A),
            im: AllpassChain::new(HILBERT_B),
            re_z: 0.0,
            phase: 0.0,
            shift: Smoother::default(),
            mix: Smoother::default(),
        }
    }
}
impl Processor for FreqShift {
    fn reset(&mut self, c: &EffectControl) {
        self.re.reset();
        self.im.reset();
        self.re_z = 0.0;
        self.phase = 0.0;
        self.shift.init(self.sr, 50.0, c.get(0));
        self.mix.init(self.sr, 20.0, c.get(1) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let (shift, target) = (c.get(0), c.get(1) * 0.01);
        let inv_sr = 1.0 / self.sr;
        for x in b.iter_mut() {
            let xin = *x as f64;
            // path A is delayed one sample to land in quadrature with path B
            let i = self.re_z;
            self.re_z = self.re.process(xin);
            let q = self.im.process(xin);
            let (s, co) = (std::f64::consts::TAU * self.phase).sin_cos();
            let y = (i * co + q * s) as f32;
            self.phase += self.shift.next(shift) as f64 * inv_sr;
            self.phase -= self.phase.floor();
            let m = self.mix.next(target);
            *x = *x * (1.0 - m) + y * m;
        }
    }
}

// -------------------------------------------------------------- Auto-wah

struct AutoWah {
    sr: f64,
    env: f32,
    ic1: f32,
    ic2: f32,
    low: Smoother,
    high: Smoother,
    q: Smoother,
    mix: Smoother,
}
impl AutoWah {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            env: 0.0,
            ic1: 0.0,
            ic2: 0.0,
            low: Smoother::default(),
            high: Smoother::default(),
            q: Smoother::default(),
            mix: Smoother::default(),
        }
    }
}
impl Processor for AutoWah {
    fn reset(&mut self, c: &EffectControl) {
        self.env = 0.0;
        self.ic1 = 0.0;
        self.ic2 = 0.0;
        self.low.init(self.sr, 30.0, c.get(1).ln());
        self.high.init(self.sr, 30.0, c.get(2).ln());
        self.q.init(self.sr, 30.0, c.get(3));
        self.mix.init(self.sr, 20.0, c.get(4) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let srf = self.sr as f32;
        // sensitivity: 0..100 % -> -10..+40 dB envelope drive
        let drive = db_to_gain(c.get(0) * 0.5 - 10.0);
        let (lo_t, hi_t, q_t, mix_t) = (c.get(1).ln(), c.get(2).ln(), c.get(3), c.get(4) * 0.01);
        let att = (-1.0 / (0.004 * srf)).exp();
        let rel = (-1.0 / (0.12 * srf)).exp();
        let fmax = (0.45 * srf).ln();
        for x in b.iter_mut() {
            let a = x.abs();
            let k = if a > self.env { att } else { rel };
            self.env = a + (self.env - a) * k;
            let sweep = 1.0 - (-self.env * drive).exp();
            let (lo, hi) = (self.low.next(lo_t), self.high.next(hi_t));
            let fc = (lo + (hi - lo) * sweep).min(fmax).exp();
            let q = self.q.next(q_t);
            // TPT state-variable filter (Simper), normalised bandpass
            let g = (std::f32::consts::PI * fc / srf).tan();
            let kd = 1.0 / q;
            let a1 = 1.0 / (1.0 + g * (g + kd));
            let a2 = g * a1;
            let a3 = g * a2;
            let v3 = *x - self.ic2;
            let v1 = a1 * self.ic1 + a2 * v3;
            let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
            self.ic1 = 2.0 * v1 - self.ic1;
            self.ic2 = 2.0 * v2 - self.ic2;
            // narrow band loses energy: make up roughly by sqrt(Q)
            let wet = kd * v1 * (1.6 * q.sqrt());
            let m = self.mix.next(mix_t);
            *x = *x * (1.0 - m) + wet * m;
        }
    }
}

// -------------------------------------------------------------- Rotary speaker

const ROT_XOVER: f32 = 800.0;
const HORN_EXC: f32 = 0.0005; // s, Doppler excursion at full depth
const DRUM_EXC: f32 = 0.0003;
const DRUM_RATIO: f32 = 0.86; // drum spins a bit slower than the horn

struct Rotary {
    sr: f64,
    lp: [Biquad; 2],
    hp: [Biquad; 2],
    horn: DelayLine,
    drum: DelayLine,
    ph_h: f32,
    ph_d: f32,
    spd_h: Smoother,
    spd_d: Smoother,
    depth: Smoother,
    mix: Smoother,
}
impl Rotary {
    fn new(sr: f64) -> Self {
        let mut lp = [Biquad::default(); 2];
        let mut hp = [Biquad::default(); 2];
        for f in &mut lp {
            f.set(BiquadType::LowPass, sr, ROT_XOVER, std::f32::consts::FRAC_1_SQRT_2, 0.0);
        }
        for f in &mut hp {
            f.set(BiquadType::HighPass, sr, ROT_XOVER, std::f32::consts::FRAC_1_SQRT_2, 0.0);
        }
        let maxd = (sr * 0.004) as usize;
        Self {
            sr,
            lp,
            hp,
            horn: DelayLine::new(maxd),
            drum: DelayLine::new(maxd),
            ph_h: 0.0,
            ph_d: 0.0,
            spd_h: Smoother::default(),
            spd_d: Smoother::default(),
            depth: Smoother::default(),
            mix: Smoother::default(),
        }
    }
}
impl Processor for Rotary {
    fn reset(&mut self, c: &EffectControl) {
        for f in self.lp.iter_mut().chain(self.hp.iter_mut()) {
            f.reset();
        }
        self.horn.reset();
        self.drum.reset();
        self.ph_h = 0.0;
        self.ph_d = 0.37;
        // light horn spins up fast, heavy drum slowly
        self.spd_h.init(self.sr, 700.0, c.get(0));
        self.spd_d.init(self.sr, 2500.0, c.get(0) * DRUM_RATIO);
        self.depth.init(self.sr, 30.0, c.get(1) * 0.01);
        self.mix.init(self.sr, 20.0, c.get(2) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let srf = self.sr as f32;
        let inv_sr = 1.0 / srf;
        let (spd, dep_t, mix_t) = (c.get(0), c.get(1) * 0.01, c.get(2) * 0.01);
        let (exc_h, exc_d) = (HORN_EXC * srf, DRUM_EXC * srf);
        let base = 0.001 * srf;
        for x in b.iter_mut() {
            let lo = self.lp[0].process(*x);
            let lo = self.lp[1].process(lo);
            let hi = self.hp[0].process(*x);
            let hi = self.hp[1].process(hi);
            self.horn.push(hi);
            self.drum.push(lo);
            let d = self.depth.next(dep_t);
            let (sh, ch) = (TWO_PI * self.ph_h).sin_cos();
            let (sd, cd) = (TWO_PI * self.ph_d).sin_cos();
            // Doppler from the delay, loudest when the rotor faces the listener
            let h = self.horn.read(base + exc_h * (1.0 + d * sh)) * (1.0 + 0.4 * d * ch);
            let l = self.drum.read(base + exc_d * (1.0 + d * sd)) * (1.0 + 0.18 * d * cd);
            self.ph_h += self.spd_h.next(spd) * inv_sr;
            self.ph_h -= self.ph_h.floor();
            self.ph_d += self.spd_d.next(spd * DRUM_RATIO) * inv_sr;
            self.ph_d -= self.ph_d.floor();
            let m = self.mix.next(mix_t);
            *x = *x * (1.0 - m) + (h + l) * m;
        }
    }
}
