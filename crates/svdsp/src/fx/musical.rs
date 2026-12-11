//! musical effects: auto-tune and harmonizer.

use std::f32::consts::PI;

use crate::effect::{Category, EffectControl, EffectInfo, Processor, Scale};
use crate::effects::{info, lin, mix, p, Factory};
use crate::util::*;

// -------------------------------------------------------------- Pitch tracker (YIN via FFT)

/// YIN pitch detector over a sliding (1 kHz low-passed) history buffer, analysed every
/// N/8 samples. The difference function is built from an FFT cross-correlation plus
/// prefix-summed energies, so one analysis is O(N log N).
struct Yin {
    lp: Biquad,
    hop: usize,
    count: usize,
    n: usize,
    min_lag: usize,
    max_lag: usize,
    ring: Vec<f32>,
    w: usize,
    frame: Vec<f32>,
    prefix: Vec<f64>,
    z: Vec<Complex>,
    cc: Vec<Complex>,
    cmnd: Vec<f32>,
    fft: Fft,
}

impl Yin {
    fn new(sr: f64, fmin: f64, fmax: f64) -> Self {
        let max_lag = (sr / fmin).ceil() as usize;
        // window must hold max_lag plus an integration window of similar length
        let n = (max_lag * 2 + max_lag / 2).next_power_of_two();
        let mut lp = Biquad::default();
        lp.set(BiquadType::LowPass, sr, 1000.0, 0.707, 0.0);
        Self {
            lp,
            hop: n / 8,
            count: 0,
            n,
            min_lag: ((sr / fmax).floor() as usize).max(2),
            max_lag,
            ring: vec![0.0; n],
            w: 0,
            frame: vec![0.0; n],
            prefix: vec![0.0; n + 1],
            z: vec![Complex::default(); n],
            cc: vec![Complex::default(); n],
            cmnd: vec![1.0; max_lag + 2],
            fft: Fft::new(n),
        }
    }

    fn reset(&mut self) {
        self.lp.reset();
        self.count = 0;
        self.ring.fill(0.0);
        self.w = 0;
    }

    /// Feeds one sample; true when an analysis is due.
    #[inline]
    fn push(&mut self, x: f32) -> bool {
        self.ring[self.w] = self.lp.process(x);
        self.w = (self.w + 1) & (self.n - 1);
        self.count += 1;
        if self.count >= self.hop {
            self.count = 0;
            return true;
        }
        false
    }

    /// Returns (period in samples, aperiodicity 0..1) of the latest window, or None if silent.
    fn analyse(&mut self) -> Option<(f32, f32)> {
        let n = self.n;
        let lmax = self.max_lag;
        let iw = n - lmax - 1; // integration window
        for (j, f) in self.frame.iter_mut().enumerate() {
            *f = self.ring[(self.w + j) & (n - 1)];
        }
        let mut acc = 0.0f64;
        self.prefix[0] = 0.0;
        for (j, &x) in self.frame.iter().enumerate() {
            acc += x as f64 * x as f64;
            self.prefix[j + 1] = acc;
        }
        if acc / (n as f64) < 1e-6 {
            return None; // below -60 dBFS
        }
        // pack a = frame[..iw] (real) and b = frame (imag) into one complex FFT
        for (j, z) in self.z.iter_mut().enumerate() {
            let x = self.frame[j];
            *z = Complex::new(if j < iw { x } else { 0.0 }, x);
        }
        self.fft.transform(&mut self.z, false);
        for k in 0..n {
            let zk = self.z[k];
            let zn = self.z[(n - k) & (n - 1)].conj();
            let a = (zk + zn) * 0.5;
            let d = zk - zn; // B = -i/2 * d
            let b = Complex::new(0.5 * d.im, -0.5 * d.re);
            self.cc[k] = a.conj() * b;
        }
        self.fft.transform(&mut self.cc, true);
        let inv = 1.0 / n as f64;
        let e1 = self.prefix[iw];
        self.cmnd[0] = 1.0;
        let mut run = 0.0f64;
        for tau in 1..=lmax + 1 {
            let e2 = self.prefix[tau + iw] - self.prefix[tau];
            let r = self.cc[tau].re as f64 * inv;
            let d = (e1 + e2 - 2.0 * r).max(0.0);
            run += d;
            self.cmnd[tau] = if run > 1e-12 { (d * tau as f64 / run) as f32 } else { 1.0 };
        }
        // first dip under threshold, else global minimum
        let c = &self.cmnd;
        let mut best = None;
        let mut tau = self.min_lag;
        while tau <= lmax {
            if c[tau] < 0.2 {
                while tau < lmax && c[tau + 1] < c[tau] {
                    tau += 1;
                }
                best = Some(tau);
                break;
            }
            tau += 1;
        }
        let best = best.unwrap_or_else(|| {
            (self.min_lag..=lmax).fold(self.min_lag, |b, t| if c[t] < c[b] { t } else { b })
        });
        let (a, b, cn) = (c[best - 1], c[best], c[best + 1]);
        let den = a - 2.0 * b + cn;
        let off = if den.abs() > 1e-9 { clampf(0.5 * (a - cn) / den, -0.5, 0.5) } else { 0.0 };
        Some((best as f32 + off, b))
    }
}

// -------------------------------------------------------------- Period-locked grain shifter

/// Two-tap crossfading shifter (like `GrainShifter`), but each tap latches a new window
/// only while silent, so the window can follow the pitch period without clicks.
struct SyncShifter {
    dl: DelayLine,
    max_win: f32,
    target: f32,
    win: [f32; 2],
    phase: f32,
    ratio: f32,
}

impl SyncShifter {
    fn new(sr: f64, max_ms: f32, def_ms: f32) -> Self {
        let max_win = (sr * max_ms as f64 * 0.001) as f32;
        let def = (sr * def_ms as f64 * 0.001) as f32;
        Self {
            dl: DelayLine::new(max_win as usize + 16),
            max_win,
            target: def,
            win: [def; 2],
            phase: 0.0,
            ratio: 1.0,
        }
    }

    fn reset(&mut self, win: f32) {
        self.dl.reset();
        self.phase = 0.0;
        self.target = win;
        self.win = [win; 2];
    }

    fn set_window(&mut self, w: f32) {
        self.target = clampf(w, 64.0, self.max_win);
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        self.dl.push(x);
        let old = self.phase;
        let mut ph = old + (1.0 - self.ratio) / self.target;
        let wrapped = !(0.0..1.0).contains(&ph);
        if wrapped {
            ph -= ph.floor();
            self.win[0] = self.target;
        } else if (old < 0.5) != (ph < 0.5) {
            self.win[1] = self.target;
        }
        self.phase = ph;
        let p2 = if ph >= 0.5 { ph - 0.5 } else { ph + 0.5 };
        let s = (PI * ph).sin();
        let g1 = s * s;
        self.dl.read(2.0 + ph * self.win[0]) * g1 + self.dl.read(2.0 + p2 * self.win[1]) * (1.0 - g1)
    }
}

// -------------------------------------------------------------- Auto-Tune

/// Scale masks (bit = semitone above the key): chromatic, major, natural minor, major pentatonic.
const SCALES: [u16; 4] = [0xFFF, 0b1010_1011_0101, 0b0101_1010_1101, 0b0010_1001_0101];

/// Nearest allowed MIDI note to `midi`, sticking to `last` unless clearly closer to another.
fn snap(midi: f32, key: i32, mask: u16, last: Option<i32>) -> i32 {
    let base = midi.floor() as i32;
    let allowed = |n: i32| mask & (1 << (n - key).rem_euclid(12)) != 0;
    let mut best = base;
    let mut bd = f32::MAX;
    for n in base - 6..=base + 7 {
        let d = (n as f32 - midi).abs();
        if allowed(n) && d < bd {
            bd = d;
            best = n;
        }
    }
    match last {
        Some(l) if l != best && allowed(l) && (l as f32 - midi).abs() < bd + 0.15 => l,
        _ => best,
    }
}

struct AutoTune {
    sr: f64,
    yin: Yin,
    shifter: SyncShifter,
    cur: f32,
    target: f32,
    voiced: bool,
    hold: u32,
    last_note: Option<i32>,
    mix: Smoother,
}

impl AutoTune {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            yin: Yin::new(sr, 60.0, 1000.0),
            shifter: SyncShifter::new(sr, 60.0, 30.0),
            cur: 0.0,
            target: 0.0,
            voiced: false,
            hold: 0,
            last_note: None,
            mix: Smoother::default(),
        }
    }

    fn default_win(&self) -> f32 {
        (self.sr * 0.03) as f32
    }

    fn detect(&mut self, key: i32, mask: u16) {
        let sr = self.sr as f32;
        match self.yin.analyse() {
            Some((period, ap)) if ap < 0.3 => {
                let midi = 69.0 + 12.0 * (sr / period / 440.0).log2();
                let note = snap(midi, key, mask, self.last_note);
                self.last_note = Some(note);
                self.target = clampf((note as f32 - midi) / 12.0, -1.0, 1.0);
                self.voiced = true;
                self.hold = 2;
                // window = even number of periods (~25 ms) so the two taps stay in phase
                let k = (0.0125 * sr / period).round().max(1.0);
                self.shifter.set_window(2.0 * k * period);
            }
            _ => {
                if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    self.target = 0.0;
                    self.voiced = false;
                    self.last_note = None;
                }
            }
        }
    }
}

impl Processor for AutoTune {
    fn reset(&mut self, c: &EffectControl) {
        self.yin.reset();
        let w = self.default_win();
        self.shifter.reset(w);
        self.shifter.ratio = 1.0;
        self.cur = 0.0;
        self.target = 0.0;
        self.voiced = false;
        self.hold = 0;
        self.last_note = None;
        self.mix.init(self.sr, 20.0, c.get(3) * 0.01);
    }

    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let key = c.get(0).round() as i32;
        let mask = SCALES[(c.get(1).round() as usize).min(3)];
        let ms = c.get(2);
        let sr = self.sr as f32;
        let a_retune = if ms <= 0.0 { 0.0 } else { (-1.0 / (sr * ms * 0.001)).exp() };
        let a_release = (-1.0 / (sr * 0.08)).exp();
        let m_t = c.get(3) * 0.01;
        for x in b.iter_mut() {
            let xin = *x;
            if self.yin.push(xin) {
                self.detect(key, mask);
            }
            let a = if self.voiced { a_retune } else { a_release.max(a_retune) };
            self.cur = self.target + (self.cur - self.target) * a;
            self.shifter.ratio = self.cur.exp2();
            let y = self.shifter.process(xin);
            let m = self.mix.next(m_t);
            *x = xin + (y - xin) * m;
        }
    }
}

pub(crate) fn autotune() -> (EffectInfo, Factory) {
    (
        info("autotune", "Auto-Tune", Category::Voice,
            "Snaps your voice to the nearest note of a key: retune 0 is the hard robotic pop-star \
             warble, slower retune is subtle correction. Key 0-11 = C..B; scale 0 chromatic, \
             1 major, 2 minor, 3 pentatonic.",
            vec![p("key", "Key", 0.0, 11.0, 0.0, "", Scale::Int, 0),
                 p("scale", "Scale", 0.0, 3.0, 0.0, "", Scale::Int, 0),
                 lin("retune", "Retune", 0.0, 400.0, 0.0, "ms"),
                 mix(100.0)], 0),
        |sr| Box::new(AutoTune::new(sr)),
    )
}

// -------------------------------------------------------------- Harmonizer

/// Voice windows (ms) for the two harmony voices; different sizes and phases keep their
/// grain cycles apart.
const HARM_WIN_MS: [f32; 2] = [38.0, 47.0];

struct Harmonizer {
    sr: f64,
    yin: Yin,
    sh: [SyncShifter; 2],
    lv: [Smoother; 3],
}

impl Harmonizer {
    fn new(sr: f64) -> Self {
        let sh = HARM_WIN_MS.map(|ms| SyncShifter::new(sr, 90.0, ms));
        Self { sr, yin: Yin::new(sr, 60.0, 1000.0), sh, lv: [Smoother::default(); 3] }
    }

    /// Level targets (voice1, voice2, original), normalised to keep total power sane.
    fn targets(c: &EffectControl) -> [f32; 3] {
        let l = [c.get(1) * 0.01, c.get(3) * 0.01, c.get(4) * 0.01];
        let norm = 1.0 / (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt().max(1.0);
        [l[0] * norm, l[1] * norm, l[2] * norm]
    }
}

impl Processor for Harmonizer {
    fn reset(&mut self, c: &EffectControl) {
        self.yin.reset();
        for (i, s) in self.sh.iter_mut().enumerate() {
            s.reset((self.sr * HARM_WIN_MS[i] as f64 * 0.001) as f32);
            s.phase = 0.31 * i as f32;
        }
        for (s, t) in self.lv.iter_mut().zip(Self::targets(c)) {
            s.init(self.sr, 20.0, t);
        }
    }

    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        self.sh[0].ratio = semitones_to_ratio(c.get(0).round());
        self.sh[1].ratio = semitones_to_ratio(c.get(2).round());
        let t = Self::targets(c);
        for x in b.iter_mut() {
            let xin = *x;
            if self.yin.push(xin) {
                // lock windows to whole pitch periods when voiced; keep the last ones otherwise
                if let Some((period, ap)) = self.yin.analyse()
                    && ap < 0.3
                {
                    for (s, ms) in self.sh.iter_mut().zip(HARM_WIN_MS) {
                        let k = (ms * 0.0005 * self.sr as f32 / period).round().max(1.0);
                        s.set_window(2.0 * k * period);
                    }
                }
            }
            let v1 = self.sh[0].process(xin) * self.lv[0].next(t[0]);
            let v2 = self.sh[1].process(xin) * self.lv[1].next(t[1]);
            *x = xin * self.lv[2].next(t[2]) + v1 + v2;
        }
    }
}

pub(crate) fn harmonizer() -> (EffectInfo, Factory) {
    (
        info("harmonizer", "Harmonizer", Category::Voice,
            "Sings along with you: two extra voices at fixed intervals. +4/+7 is a major chord \
             for barbershop bards, +3/+7 minor for brooding villains, -12 for a bass sidekick.",
            vec![p("int1", "Voice 1 interval", -12.0, 12.0, 4.0, "st", Scale::Int, 0),
                 lin("lvl1", "Voice 1 level", 0.0, 100.0, 50.0, "%"),
                 p("int2", "Voice 2 interval", -12.0, 12.0, 7.0, "st", Scale::Int, 0),
                 lin("lvl2", "Voice 2 level", 0.0, 100.0, 50.0, "%"),
                 lin("dry", "Original", 0.0, 100.0, 100.0, "%")], 0),
        |sr| Box::new(Harmonizer::new(sr)),
    )
}
