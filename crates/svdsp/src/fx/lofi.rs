//! lofi effects: compressor, wow & flutter, vinyl / static, shimmer reverb.

use crate::effect::{Category, EffectControl, EffectInfo, Processor, Scale};
use crate::effects::{Factory, info, lin, log, mix, p};
use crate::util::*;

#[inline]
fn coef(sr: f64, ms: f32) -> f32 {
    (-1.0 / (sr as f32 * ms.max(0.01) * 0.001)).exp()
}

/// Cheap tanh-like soft clip, linear near zero.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

// -------------------------------------------------------------- Compressor
pub(crate) fn comp() -> (EffectInfo, Factory) {
    (
        info("comp", "Compressor", Category::Utility,
            "Evens out loud and quiet speech: shouts get tamed, mumbles come forward. \
             The radio-host / announcer secret sauce.",
            vec![lin("threshold", "Threshold", -60.0, 0.0, -24.0, "dB"),
                 p("ratio", "Ratio", 1.0, 20.0, 4.0, ":1", Scale::Log, 1),
                 p("attack", "Attack", 0.1, 100.0, 5.0, "ms", Scale::Log, 1),
                 log("release", "Release", 10.0, 1000.0, 120.0, "ms"),
                 p("makeup", "Makeup", 0.0, 24.0, 3.0, "dB", Scale::Linear, 1)], 0),
        |sr| Box::new(Comp::new(sr)),
    )
}

struct Comp {
    sr: f64,
    env: f32,
    gr: f32,
    makeup: Smoother,
}
impl Comp {
    fn new(sr: f64) -> Self {
        Self { sr, env: 0.0, gr: 0.0, makeup: Smoother::default() }
    }
}
impl Processor for Comp {
    fn reset(&mut self, c: &EffectControl) {
        self.env = 0.0;
        self.gr = 0.0;
        self.makeup.init(self.sr, 30.0, c.get(4));
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        const KNEE: f32 = 6.0;
        let thr = c.get(0);
        let slope = 1.0 / c.get(1).max(1.0) - 1.0; // dB of reduction per dB over (<= 0)
        let att = coef(self.sr, c.get(2));
        let rel = coef(self.sr, c.get(3));
        let det = coef(self.sr, 5.0); // RMS-ish detector window
        let makeup = c.get(4);
        for x in b.iter_mut() {
            let x2 = *x * *x;
            self.env = x2 + (self.env - x2) * det;
            let over = 10.0 * (self.env + 1e-12).log10() - thr;
            let target = if 2.0 * over < -KNEE {
                0.0
            } else if 2.0 * over <= KNEE {
                let o = over + KNEE * 0.5;
                slope * o * o / (2.0 * KNEE)
            } else {
                slope * over
            };
            let a = if target < self.gr { att } else { rel };
            self.gr = target + (self.gr - target) * a;
            let g = self.gr + self.makeup.next(makeup);
            *x *= db_to_gain(g);
        }
    }
}

// -------------------------------------------------------------- Wow & flutter
const WOW_BASE_MS: f32 = 12.0;

pub(crate) fn wow() -> (EffectInfo, Factory) {
    (
        info("wow", "Wow & Flutter", Category::Character,
            "A worn cassette or chewed-up VHS: your pitch warbles and drifts like a tape \
             left in a hot car. Found footage, old answering machines, haunted mixtapes.",
            vec![lin("wow", "Wow", 0.0, 100.0, 30.0, "%"),
                 lin("flutter", "Flutter", 0.0, 100.0, 20.0, "%"),
                 lin("drift", "Drift", 0.0, 100.0, 20.0, "%"),
                 mix(100.0)], 0),
        |sr| Box::new(Wow::new(sr)),
    )
}

struct Wow {
    sr: f64,
    dl: DelayLine,
    wow_lfo: Lfo,
    flut_lfo: Lfo,
    flut_lfo2: Lfo,
    rng: Rng,
    hold: f32,
    hold_n: usize,
    drift_lp: [OnePoleLp; 2],
    sm: [Smoother; 4],
}
impl Wow {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            dl: DelayLine::new((sr * 0.03) as usize),
            wow_lfo: Lfo::default(),
            flut_lfo: Lfo::default(),
            flut_lfo2: Lfo::default(),
            rng: Rng::new(0x7A9E_5EED),
            hold: 0.0,
            hold_n: 0,
            drift_lp: [OnePoleLp::default(); 2],
            sm: [Smoother::default(); 4],
        }
    }
}
impl Processor for Wow {
    fn reset(&mut self, c: &EffectControl) {
        self.dl.reset();
        self.wow_lfo.phase = 0.0;
        self.flut_lfo.phase = 0.0;
        self.flut_lfo2.phase = 0.3;
        self.hold = 0.0;
        self.hold_n = 0;
        for lp in &mut self.drift_lp {
            lp.set(self.sr, 0.8);
            lp.reset();
        }
        for (i, s) in self.sm.iter_mut().enumerate() {
            s.init(self.sr, 50.0, c.get(i) * 0.01);
        }
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let ms = self.sr as f32 * 0.001;
        let hold_len = (self.sr * 0.3) as usize;
        for x in b.iter_mut() {
            let w = self.sm[0].next(c.get(0) * 0.01);
            let f = self.sm[1].next(c.get(1) * 0.01);
            let d = self.sm[2].next(c.get(2) * 0.01);
            let m = self.sm[3].next(c.get(3) * 0.01);
            // drift: smoothed sample-and-hold noise
            if self.hold_n == 0 {
                self.hold = self.rng.bi();
                self.hold_n = hold_len;
            }
            self.hold_n -= 1;
            let d0 = self.drift_lp[0].process(self.hold);
            let dr = self.drift_lp[1].process(d0);
            // depths (ms) at 100%: wow +-6 (~2 % pitch), flutter +-0.3 (~1.3 %), drift +-4
            let mod_ms = 6.0 * w * self.wow_lfo.next(self.sr, 0.5)
                + f * (0.25 * self.flut_lfo.next(self.sr, 7.0) + 0.05 * self.flut_lfo2.next(self.sr, 11.3))
                + 4.0 * d * dr;
            self.dl.push(*x);
            let wet = self.dl.read((WOW_BASE_MS + mod_ms) * ms);
            *x += (wet - *x) * m;
        }
    }
}

// -------------------------------------------------------------- Vinyl / static
pub(crate) fn vinyl() -> (EffectInfo, Factory) {
    (
        info("vinyl", "Vinyl / Static", Category::Character,
            "Dusty record crackle, tape hiss and mains hum layered under your voice. \
             Gramophone ghosts, 1940s newsreels, old radio broadcasts.",
            vec![lin("crackle", "Crackle", 0.0, 100.0, 25.0, "%"),
                 lin("hiss", "Hiss", 0.0, 100.0, 20.0, "%"),
                 lin("hum", "Hum", 0.0, 100.0, 10.0, "%"),
                 p("talk", "Only while talking", 0.0, 1.0, 1.0, "", Scale::Toggle, 0)], 0),
        |sr| Box::new(Vinyl::new(sr)),
    )
}

struct Vinyl {
    sr: f64,
    rng: Rng,
    click: f32,
    click_decay: f32,
    click_hp: Biquad,
    hiss_hp: Biquad,
    hiss_lp: OnePoleLp,
    hum_phase: f32,
    env: f32,
    gate: f32,
    sm: [Smoother; 3],
}
impl Vinyl {
    fn new(sr: f64) -> Self {
        let mut s = Self {
            sr,
            rng: Rng::new(0x51A7_1C00),
            click: 0.0,
            click_decay: 0.0,
            click_hp: Biquad::default(),
            hiss_hp: Biquad::default(),
            hiss_lp: OnePoleLp::default(),
            hum_phase: 0.0,
            env: 0.0,
            gate: 0.0,
            sm: [Smoother::default(); 3],
        };
        s.click_hp.set(BiquadType::HighPass, sr, 700.0, 0.7, 0.0);
        s.hiss_hp.set(BiquadType::HighPass, sr, 1200.0, 0.7, 0.0);
        s.hiss_lp.set(sr, 7000.0);
        s
    }
}
impl Processor for Vinyl {
    fn reset(&mut self, c: &EffectControl) {
        self.click = 0.0;
        self.click_decay = 0.0;
        self.click_hp.reset();
        self.hiss_hp.reset();
        self.hiss_lp.reset();
        self.hum_phase = 0.0;
        self.env = 0.0;
        self.gate = 0.0;
        for (i, s) in self.sm.iter_mut().enumerate() {
            s.init(self.sr, 30.0, c.get(i) * 0.01);
        }
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let srf = self.sr as f32;
        let talk = c.get(3) >= 0.5;
        let env_att = coef(self.sr, 2.0);
        let env_rel = coef(self.sr, 150.0);
        let gate_a = coef(self.sr, 20.0);
        let hum_inc = 50.0 / srf;
        let crackle_p = c.get(0) * 0.01;
        // clicks per second: 0 .. ~35
        let click_prob = if crackle_p > 0.0 { (2.0 + 33.0 * crackle_p) / srf } else { 0.0 };
        for x in b.iter_mut() {
            let cr = self.sm[0].next(crackle_p);
            let hs = self.sm[1].next(c.get(1) * 0.01);
            let hm = self.sm[2].next(c.get(2) * 0.01);

            // crackle: decaying impulses with random size and length, a few bigger pops
            if self.rng.uni() < click_prob {
                let u = self.rng.uni();
                let pop = self.rng.uni() < 0.1;
                let amp = (0.02 + 0.3 * u * u * u * u) * if pop { 2.0 } else { 1.0 };
                let sign = if self.rng.uni() < 0.5 { -1.0 } else { 1.0 };
                self.click += sign * amp;
                let tau_ms = if pop { 1.5 } else { 0.1 + 0.5 * self.rng.uni() };
                self.click_decay = coef(self.sr, tau_ms);
            }
            let crackle = self.click_hp.process(self.click) * cr.sqrt() * 0.5;
            self.click *= self.click_decay;

            let hiss = self.hiss_lp.process(self.hiss_hp.process(self.rng.bi())) * hs * 0.035;

            self.hum_phase += hum_inc;
            self.hum_phase -= self.hum_phase.floor();
            let ph = TWO_PI * self.hum_phase;
            let hum = (ph.sin() + 0.5 * (2.0 * ph).sin() + 0.35 * (3.0 * ph).sin() + 0.15 * (5.0 * ph).sin())
                * hm
                * 0.02;

            let target = if talk {
                let a = x.abs();
                self.env = a + (self.env - a) * if a > self.env { env_att } else { env_rel };
                clampf((self.env - 0.002) / 0.008, 0.0, 1.0)
            } else {
                1.0
            };
            self.gate = target + (self.gate - target) * gate_a;
            if self.gate < 1e-6 {
                self.gate = 0.0;
            }
            *x += (crackle + hiss + hum) * self.gate;
        }
    }
}

// -------------------------------------------------------------- Shimmer reverb
/// FDN line lengths in samples at 48 kHz (mutually prime-ish).
const FDN_LEN: [f32; 4] = [1427.0, 1871.0, 2311.0, 2797.0];
const DIFF_LEN: [usize; 2] = [229, 557];
/// Octave-up re-injection gain at 100 % shimmer, before tank-gain normalisation.
const SHIMMER_FB: f32 = 1.3;

pub(crate) fn shimmer() -> (EffectInfo, Factory) {
    (
        info("shimmer", "Shimmer Reverb", Category::Space,
            "A reverb whose tail keeps rising in octaves: angels, heavenly choirs, \
             sirens and divine beings speaking from the clouds.",
            vec![lin("size", "Size", 0.0, 100.0, 70.0, "%"),
                 lin("shimmer", "Shimmer", 0.0, 100.0, 50.0, "%"),
                 lin("damping", "Damping", 0.0, 100.0, 40.0, "%"),
                 mix(30.0)], 0),
        |sr| Box::new(Shimmer::new(sr)),
    )
}

struct Shimmer {
    sr: f64,
    lines: [DelayLine; 4],
    lp: [OnePoleLp; 4],
    diff: [Vec<f32>; 2],
    diff_idx: [usize; 2],
    shift: GrainShifter,
    shift_hp: Biquad,
    fb: f32,
    last_damp: f32,
    sm: [Smoother; 4],
}
impl Shimmer {
    fn new(sr: f64) -> Self {
        let s = sr / 48000.0;
        let line = |n: f32| DelayLine::new((n as f64 * s) as usize + 8);
        let mut shift = GrainShifter::new(sr, 80.0);
        shift.set_ratio(2.0);
        let mut shift_hp = Biquad::default();
        shift_hp.set(BiquadType::HighPass, sr, 200.0, 0.7, 0.0);
        Self {
            sr,
            lines: [line(FDN_LEN[0]), line(FDN_LEN[1]), line(FDN_LEN[2]), line(FDN_LEN[3])],
            lp: [OnePoleLp::default(); 4],
            diff: [
                vec![0.0; (DIFF_LEN[0] as f64 * s) as usize + 1],
                vec![0.0; (DIFF_LEN[1] as f64 * s) as usize + 1],
            ],
            diff_idx: [0; 2],
            shift,
            shift_hp,
            fb: 0.0,
            last_damp: -1.0,
            sm: [Smoother::default(); 4],
        }
    }
}
impl Processor for Shimmer {
    fn reset(&mut self, c: &EffectControl) {
        for l in &mut self.lines {
            l.reset();
        }
        for f in &mut self.lp {
            f.reset();
        }
        for d in &mut self.diff {
            d.fill(0.0);
        }
        self.diff_idx = [0; 2];
        self.shift.reset();
        self.shift_hp.reset();
        self.fb = 0.0;
        self.last_damp = -1.0;
        for (i, s) in self.sm.iter_mut().enumerate() {
            s.init(self.sr, if i == 0 { 200.0 } else { 30.0 }, c.get(i) * 0.01);
        }
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let damp = c.get(2);
        if damp != self.last_damp {
            self.last_damp = damp;
            // 0 % -> 14 kHz, 100 % -> 1.5 kHz
            let fc = 14000.0 * (1.5f32 / 14.0).powf(damp * 0.01);
            for f in &mut self.lp {
                f.set(self.sr, fc);
            }
        }
        let scale = self.sr as f32 / 48000.0;
        for x in b.iter_mut() {
            let size = self.sm[0].next(c.get(0) * 0.01);
            let sh = self.sm[1].next(c.get(1) * 0.01);
            let m = self.sm[3].next(c.get(3) * 0.01);
            let g = 0.55 + 0.42 * size; // per-pass loop gain, < 1
            let len_s = (0.55 + 0.45 * size) * scale;

            // outer shimmer loop: tank output, an octave up, back into the tank input.
            // Every round trip climbs another octave until damping eats it, so it can't
            // build up at one frequency; soft clip in the tank bounds the rest.
            let up = self.shift_hp.process(self.shift.process(self.fb));
            // input diffusion
            // tank RMS gain grows ~1/sqrt(1-g^2): normalise so the outer loop stays < 1
            let k = sh * SHIMMER_FB * (1.0 - g * g).sqrt();
            let mut inp = *x * 0.25 + up * k; // input low for soft-clip headroom
            for (buf, idx) in self.diff.iter_mut().zip(self.diff_idx.iter_mut()) {
                let bo = buf[*idx];
                buf[*idx] = inp + bo * 0.6;
                inp = bo - inp * 0.6;
                *idx += 1;
                if *idx >= buf.len() {
                    *idx = 0;
                }
            }

            let mut y = [0.0f32; 4];
            for i in 0..4 {
                y[i] = self.lp[i].process(self.lines[i].read(FDN_LEN[i] * len_s));
            }
            // 4x4 Hadamard, normalised
            let h = [
                0.5 * (y[0] + y[1] + y[2] + y[3]),
                0.5 * (y[0] - y[1] + y[2] - y[3]),
                0.5 * (y[0] + y[1] - y[2] - y[3]),
                0.5 * (y[0] - y[1] - y[2] + y[3]),
            ];
            const IN_SIGN: [f32; 4] = [1.0, -1.0, -1.0, 1.0];
            for i in 0..4 {
                self.lines[i].push(soft_clip(g * h[i] + inp * IN_SIGN[i]));
            }
            let tank = 0.6 * (y[0] - y[1] + y[2] - y[3]);
            self.fb = tank;
            // make up input scaling; tame the octave pile-up while input is present
            let wet = tank * 2.0 / (1.0 + 2.0 * k);
            *x = *x * (1.0 - m * 0.5) + wet * m;
        }
    }
}
