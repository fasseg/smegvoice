//! creature effects: growl / vocal fry, helmet tube, vowel filter.

use crate::effect::{Category, EffectControl, EffectInfo, Processor, Scale};
use crate::effects::{Factory, info, lin, log, mix, p};
use crate::util::*;

pub(crate) fn growl() -> (EffectInfo, Factory) {
    (
        info("growl", "Growl / Vocal Fry", Category::Voice,
            "Adds a gravelly rasp and a rumbling sub-octave to your voice: zombies, orcs, \
             demons and anyone who gargles gravel for breakfast.",
            vec![lin("amount", "Amount", 0.0, 100.0, 50.0, "%"),
                 log("roughness", "Roughness", 15.0, 120.0, 40.0, "Hz"),
                 lin("sub", "Sub-octave", 0.0, 100.0, 30.0, "%"),
                 mix(100.0)], 0),
        |sr| Box::new(Growl::new(sr)),
    )
}

pub(crate) fn tube() -> (EffectInfo, Factory) {
    (
        info("tube", "Helmet / Tube", Category::Character,
            "Puts your head inside something hollow: metal masks, space helmets, suits of \
             armour, or shouting down a pipe and into a barrel.",
            vec![p("size", "Size", 1.0, 20.0, 5.0, "ms", Scale::Log, 1),
                 lin("resonance", "Resonance", 0.0, 90.0, 60.0, "%"),
                 log("tone", "Tone", 300.0, 5000.0, 1500.0, "Hz"),
                 mix(80.0)], 0),
        |sr| Box::new(Tube::new(sr)),
    )
}

pub(crate) fn vowel() -> (EffectInfo, Factory) {
    (
        info("vowel", "Vowel Filter / Talk Box", Category::Character,
            "Forces your mouth into a vowel shape (A-E-I-O-U). Sweep it for wah-wah talk-box \
             robots, yawning giants or a creature that can only say 'ooo'.",
            vec![p("vowel", "Vowel", 0.0, 4.0, 0.0, "", Scale::Linear, 1),
                 p("rate", "Sweep rate", 0.05, 5.0, 0.5, "Hz", Scale::Log, 2),
                 lin("depth", "Sweep depth", 0.0, 100.0, 0.0, "%"),
                 p("q", "Resonance", 2.0, 20.0, 8.0, "Q", Scale::Linear, 1),
                 mix(100.0)], 0),
        |sr| Box::new(Vowel::new(sr)),
    )
}

/// Slow RMS followers on input/output; returns the level-matching gain.
#[derive(Default)]
struct LevelMatch {
    a: f32,
    i: f32,
    o: f32,
}
impl LevelMatch {
    fn init(&mut self, sr: f64, ms: f64) {
        self.a = (-1.0 / (sr * ms * 0.001)).exp() as f32;
        self.i = 0.0;
        self.o = 0.0;
    }
    #[inline]
    fn gain(&mut self, x: f32, y: f32, lo: f32, hi: f32) -> f32 {
        self.i = x * x + (self.i - x * x) * self.a;
        self.o = y * y + (self.o - y * y) * self.a;
        clampf(((self.i + 1e-9) / (self.o + 1e-9)).sqrt(), lo, hi)
    }
}

// -------------------------------------------------------------- Growl / vocal fry
struct Growl {
    sr: f64,
    hp: Biquad,
    lp: [Biquad; 2],
    tone: Biquad,
    env_att: f32,
    env_rel: f32,
    env: f32,
    lenv: f32,
    armed: bool,
    sq: f32,
    sq_s: OnePoleLp,
    sub_lp: OnePoleLp,
    noise_lp: OnePoleLp,
    rng: Rng,
    phase: f32,
    rate_mul: f32,
    depth_j: f32,
    lm: LevelMatch,
    amount: Smoother,
    rough: Smoother,
    sub: Smoother,
    mix: Smoother,
}
impl Growl {
    fn new(sr: f64) -> Self {
        let mut g = Self {
            sr,
            hp: Biquad::default(),
            lp: [Biquad::default(); 2],
            tone: Biquad::default(),
            env_att: (-1.0 / (sr * 0.003)).exp() as f32,
            env_rel: (-1.0 / (sr * 0.06)).exp() as f32,
            env: 0.0,
            lenv: 0.0,
            armed: false,
            sq: 1.0,
            sq_s: OnePoleLp::default(),
            sub_lp: OnePoleLp::default(),
            noise_lp: OnePoleLp::default(),
            rng: Rng::new(0x0BAD_F00D),
            phase: 0.0,
            rate_mul: 1.0,
            depth_j: 1.0,
            lm: LevelMatch::default(),
            amount: Smoother::default(),
            rough: Smoother::default(),
            sub: Smoother::default(),
            mix: Smoother::default(),
        };
        g.hp.set(BiquadType::HighPass, sr, 70.0, 0.7, 0.0);
        for l in &mut g.lp {
            l.set(BiquadType::LowPass, sr, 320.0, 0.7, 0.0);
        }
        g.tone.set(BiquadType::LowPass, sr, 5500.0, 0.7, 0.0);
        g.sq_s.set(sr, 1500.0);
        g.sub_lp.set(sr, 220.0);
        g.noise_lp.set(sr, 180.0);
        g
    }
    #[inline]
    fn follow(env: &mut f32, x: f32, att: f32, rel: f32) -> f32 {
        let a = x.abs();
        let k = if a > *env { att } else { rel };
        *env = a + (*env - a) * k;
        *env
    }
}
impl Processor for Growl {
    fn reset(&mut self, c: &EffectControl) {
        self.hp.reset();
        self.lp.iter_mut().for_each(Biquad::reset);
        self.tone.reset();
        self.env = 0.0;
        self.lenv = 0.0;
        self.armed = false;
        self.sq = 1.0;
        self.sq_s.reset();
        self.sub_lp.reset();
        self.noise_lp.reset();
        self.phase = 0.0;
        self.rate_mul = 1.0;
        self.depth_j = 1.0;
        self.lm.init(self.sr, 80.0);
        self.amount.init(self.sr, 30.0, c.get(0) * 0.01);
        self.rough.init(self.sr, 50.0, c.get(1));
        self.sub.init(self.sr, 30.0, c.get(2) * 0.01);
        self.mix.init(self.sr, 20.0, c.get(3) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let (amt_t, rough_t, sub_t, mix_t) = (c.get(0) * 0.01, c.get(1), c.get(2) * 0.01, c.get(3) * 0.01);
        let inv_sr = 1.0 / self.sr as f32;
        for s in b.iter_mut() {
            let x = self.hp.process(*s);
            let env = Self::follow(&mut self.env, x, self.env_att, self.env_rel);
            // sub-octave flip-flop: toggles on each (hysteretic) upward zero crossing of the low band
            let l0 = self.lp[0].process(x);
            let l = self.lp[1].process(l0);
            let h = 0.15 * Self::follow(&mut self.lenv, l, self.env_att, self.env_rel);
            if l < -h {
                self.armed = true;
            } else if self.armed && l > h {
                self.armed = false;
                self.sq = -self.sq;
            }
            let q = self.sq_s.process(self.sq);
            let sub = self.sub.next(sub_t);
            let v = x * (1.0 - sub + sub * q) + sub * 0.8 * self.sub_lp.process(q * env);

            // jittered low-frequency AM (fry pulses) plus a little noisy flutter
            let a = self.amount.next(amt_t);
            self.phase += self.rough.next(rough_t) * self.rate_mul * inv_sr;
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.rate_mul = 0.7 + 0.6 * self.rng.uni();
                self.depth_j = 0.6 + 0.4 * self.rng.uni();
            }
            let pulse = 0.5 + 0.5 * (TWO_PI * self.phase).cos();
            let noise = self.noise_lp.process(self.rng.bi()) * 4.0;
            let am = 1.0 - a * (0.85 * self.depth_j * (1.0 - pulse) - 0.4 * noise);

            let drive = 1.0 + a * 8.0;
            let mut y = self.tone.process((v * drive).tanh() * am);
            y *= self.lm.gain(x, y, 0.05, 2.0);
            let m = self.mix.next(mix_t);
            *s = *s * (1.0 - m) + y * m;
        }
    }
}

// -------------------------------------------------------------- Helmet / tube
struct Tube {
    sr: f64,
    dl: DelayLine,
    damp: OnePoleLp,
    hp: Biquad,
    peak: Biquad,
    last_tone: f32,
    size: Smoother,
    fb: Smoother,
    mix: Smoother,
}
impl Tube {
    fn new(sr: f64) -> Self {
        let mut t = Self {
            sr,
            dl: DelayLine::new((sr * 0.021) as usize + 8),
            damp: OnePoleLp::default(),
            hp: Biquad::default(),
            peak: Biquad::default(),
            last_tone: -1.0,
            size: Smoother::default(),
            fb: Smoother::default(),
            mix: Smoother::default(),
        };
        t.damp.set(sr, 7000.0);
        t.hp.set(BiquadType::HighPass, sr, 140.0, 0.7, 0.0);
        t
    }
    #[inline]
    fn samples(&self, ms: f32) -> f32 {
        ms * 0.001 * self.sr as f32
    }
}
impl Processor for Tube {
    fn reset(&mut self, c: &EffectControl) {
        self.dl.reset();
        self.damp.reset();
        self.hp.reset();
        self.peak.reset();
        self.last_tone = -1.0;
        self.size.init(self.sr, 60.0, self.samples(c.get(0)));
        self.fb.init(self.sr, 30.0, c.get(1) * 0.01);
        self.mix.init(self.sr, 20.0, c.get(3) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        if c.get(2) != self.last_tone {
            self.last_tone = c.get(2);
            self.peak.set(BiquadType::Peak, self.sr, self.last_tone, 1.4, 8.0);
        }
        let (d_t, fb_t, mix_t) = (self.samples(c.get(0)), clampf(c.get(1) * 0.01, 0.0, 0.9), c.get(3) * 0.01);
        for s in b.iter_mut() {
            let d = self.size.next(d_t);
            let fb = self.fb.next(fb_t);
            // input scaled so average comb power gain stays ~unity; tanh keeps the loop bounded
            let y = (*s * (1.0 - fb * fb).sqrt() + fb * self.damp.process(self.dl.read(d))).tanh();
            self.dl.push(y);
            let wet = self.peak.process(self.hp.process(y)) * 1.2;
            let m = self.mix.next(mix_t);
            *s = *s * (1.0 - m) + wet * m;
        }
    }
}

// -------------------------------------------------------------- Vowel filter / talk box
/// Formant frequencies (Hz) and relative gains for A, E, I, O, U.
const VOWELS: [([f32; 3], [f32; 3]); 5] = [
    ([730.0, 1090.0, 2440.0], [1.0, 0.50, 0.30]),
    ([530.0, 1840.0, 2480.0], [1.0, 0.50, 0.35]),
    ([270.0, 2290.0, 3010.0], [1.0, 0.35, 0.30]),
    ([570.0, 840.0, 2410.0], [1.0, 0.45, 0.20]),
    ([300.0, 870.0, 2240.0], [1.0, 0.30, 0.15]),
];
/// Filter coefficients are updated every CTRL samples.
const CTRL: usize = 32;

struct Vowel {
    sr: f64,
    bp: [Biquad; 3],
    gain: [f32; 3],
    lfo: Lfo,
    pos: Smoother,
    ctr: usize,
    lm: LevelMatch,
    mix: Smoother,
}
impl Vowel {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            bp: [Biquad::default(); 3],
            gain: [0.0; 3],
            lfo: Lfo::default(),
            pos: Smoother::default(),
            ctr: 0,
            lm: LevelMatch::default(),
            mix: Smoother::default(),
        }
    }
    fn update(&mut self, c: &EffectControl) {
        let ctrl_sr = self.sr / CTRL as f64;
        let sweep = c.get(2) * 0.02 * self.lfo.next(ctrl_sr, c.get(1));
        let pos = clampf(self.pos.next(c.get(0)) + sweep, 0.0, 4.0);
        let i = (pos.floor() as usize).min(3);
        let f = pos - i as f32;
        let (fa, ga) = VOWELS[i];
        let (fb, gb) = VOWELS[i + 1];
        let q = clampf(c.get(3), 0.5, 40.0);
        for k in 0..3 {
            // interpolate frequency geometrically, gain linearly
            let hz = fa[k] * (fb[k] / fa[k]).powf(f);
            self.bp[k].set(BiquadType::BandPass, self.sr, hz, q, 0.0);
            self.gain[k] = ga[k] + (gb[k] - ga[k]) * f;
        }
    }
}
impl Processor for Vowel {
    fn reset(&mut self, c: &EffectControl) {
        self.bp.iter_mut().for_each(Biquad::reset);
        self.lfo.phase = 0.0;
        self.pos.init(self.sr / CTRL as f64, 40.0, c.get(0));
        self.ctr = 0;
        self.lm.init(self.sr, 150.0);
        self.mix.init(self.sr, 20.0, c.get(4) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let mix_t = c.get(4) * 0.01;
        let makeup = clampf(c.get(3), 0.5, 40.0).sqrt();
        for s in b.iter_mut() {
            if self.ctr == 0 {
                self.update(c);
            }
            self.ctr = (self.ctr + 1) % CTRL;
            let x = *s;
            let mut y = 0.0;
            for (bq, g) in self.bp.iter_mut().zip(self.gain) {
                y += bq.process(x) * g;
            }
            y *= makeup;
            y *= self.lm.gain(x, y, 0.25, 4.0);
            let m = self.mix.next(mix_t);
            *s = x * (1.0 - m) + y * m;
        }
    }
}
