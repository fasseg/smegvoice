//! DSP building blocks: delay lines, filters, FFT, STFT, cepstral envelope, grain pitch shifter.

use std::f32::consts::PI;
use std::ops::{Add, AddAssign, Mul, MulAssign, Sub};

pub const TWO_PI: f32 = 2.0 * PI;

#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}
#[inline]
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}
#[inline]
pub fn semitones_to_ratio(st: f32) -> f32 {
    2f32.powf(st / 12.0)
}
#[inline]
pub fn clampf(x: f32, lo: f32, hi: f32) -> f32 {
    x.max(lo).min(hi)
}

/// Minimal complex number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    #[inline]
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }
    #[inline]
    pub fn polar(mag: f32, ph: f32) -> Self {
        Self { re: mag * ph.cos(), im: mag * ph.sin() }
    }
    #[inline]
    pub fn abs(self) -> f32 {
        self.re.hypot(self.im)
    }
    #[inline]
    pub fn arg(self) -> f32 {
        self.im.atan2(self.re)
    }
    #[inline]
    pub fn norm(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
    #[inline]
    pub fn conj(self) -> Self {
        Self { re: self.re, im: -self.im }
    }
}
impl Add for Complex {
    type Output = Self;
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.re + o.re, self.im + o.im)
    }
}
impl Sub for Complex {
    type Output = Self;
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.re - o.re, self.im - o.im)
    }
}
impl Mul for Complex {
    type Output = Self;
    #[inline]
    fn mul(self, o: Self) -> Self {
        Self::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}
impl Mul<f32> for Complex {
    type Output = Self;
    #[inline]
    fn mul(self, s: f32) -> Self {
        Self::new(self.re * s, self.im * s)
    }
}
impl MulAssign<f32> for Complex {
    #[inline]
    fn mul_assign(&mut self, s: f32) {
        self.re *= s;
        self.im *= s;
    }
}
impl AddAssign for Complex {
    #[inline]
    fn add_assign(&mut self, o: Self) {
        self.re += o.re;
        self.im += o.im;
    }
}

/// Small fast PRNG (xorshift32), audio-thread safe.
#[derive(Clone, Debug)]
pub struct Rng {
    s: u32,
}
impl Rng {
    pub fn new(seed: u32) -> Self {
        Self { s: if seed == 0 { 1 } else { seed } }
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        self.s ^= self.s << 13;
        self.s ^= self.s >> 17;
        self.s ^= self.s << 5;
        self.s
    }
    /// [0, 1)
    #[inline]
    pub fn uni(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
    /// [-1, 1)
    #[inline]
    pub fn bi(&mut self) -> f32 {
        self.uni() * 2.0 - 1.0
    }
}
impl Default for Rng {
    fn default() -> Self {
        Self::new(0x9E37_79B9)
    }
}

/// One-pole parameter smoother.
#[derive(Clone, Copy, Debug, Default)]
pub struct Smoother {
    y: f32,
    a: f32,
}
impl Smoother {
    pub fn init(&mut self, sr: f64, ms: f32, start: f32) {
        self.a = (-1.0 / (sr as f32 * ms * 0.001)).exp();
        self.y = start;
    }
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        self.y = target + (self.y - target) * self.a;
        self.y
    }
}

/// Power-of-two circular delay line with cubic (Hermite) fractional read.
#[derive(Clone, Debug, Default)]
pub struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}
impl DelayLine {
    pub fn new(max_delay: usize) -> Self {
        let n = (max_delay + 4).next_power_of_two();
        Self { buf: vec![0.0; n], mask: n - 1, w: 0 }
    }
    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.w = 0;
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) & self.mask;
    }
    /// Delay in samples since last push (1 = most recent sample).
    #[inline]
    pub fn tap(&self, d: usize) -> f32 {
        self.buf[self.w.wrapping_sub(d) & self.mask]
    }
    #[inline]
    pub fn read(&self, d: f32) -> f32 {
        let d = d.max(1.0);
        let fl = d.floor();
        let i = fl as usize;
        let f = d - fl;
        let xm1 = self.tap(if i - 1 == 0 { 1 } else { i - 1 });
        let x0 = self.tap(i);
        let x1 = self.tap(i + 1);
        let x2 = self.tap(i + 2);
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * f + c2) * f + c1) * f + x0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiquadType {
    LowPass,
    HighPass,
    BandPass,
    Peak,
    LowShelf,
    HighShelf,
}

/// RBJ biquad, transposed direct form II.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}
impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }
}
impl Biquad {
    pub fn set(&mut self, t: BiquadType, sr: f64, freq: f32, q: f32, gain_db: f32) {
        let freq = clampf(freq, 10.0, sr as f32 * 0.49) as f64;
        let q = q.max(0.05) as f64;
        let w0 = 2.0 * std::f64::consts::PI * freq / sr;
        let (cw, sw) = (w0.cos(), w0.sin());
        let alpha = sw / (2.0 * q);
        let a = 10f64.powf(gain_db as f64 / 40.0);
        let (b0, b1, b2, a0, a1, a2);
        match t {
            BiquadType::LowPass => {
                b0 = (1.0 - cw) / 2.0;
                b1 = 1.0 - cw;
                b2 = (1.0 - cw) / 2.0;
                a0 = 1.0 + alpha;
                a1 = -2.0 * cw;
                a2 = 1.0 - alpha;
            }
            BiquadType::HighPass => {
                b0 = (1.0 + cw) / 2.0;
                b1 = -(1.0 + cw);
                b2 = (1.0 + cw) / 2.0;
                a0 = 1.0 + alpha;
                a1 = -2.0 * cw;
                a2 = 1.0 - alpha;
            }
            BiquadType::BandPass => {
                b0 = alpha;
                b1 = 0.0;
                b2 = -alpha;
                a0 = 1.0 + alpha;
                a1 = -2.0 * cw;
                a2 = 1.0 - alpha;
            }
            BiquadType::Peak => {
                b0 = 1.0 + alpha * a;
                b1 = -2.0 * cw;
                b2 = 1.0 - alpha * a;
                a0 = 1.0 + alpha / a;
                a1 = -2.0 * cw;
                a2 = 1.0 - alpha / a;
            }
            BiquadType::LowShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                b0 = a * ((a + 1.0) - (a - 1.0) * cw + sq);
                b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cw);
                b2 = a * ((a + 1.0) - (a - 1.0) * cw - sq);
                a0 = (a + 1.0) + (a - 1.0) * cw + sq;
                a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cw);
                a2 = (a + 1.0) + (a - 1.0) * cw - sq;
            }
            BiquadType::HighShelf => {
                let sq = 2.0 * a.sqrt() * alpha;
                b0 = a * ((a + 1.0) + (a - 1.0) * cw + sq);
                b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cw);
                b2 = a * ((a + 1.0) + (a - 1.0) * cw - sq);
                a0 = (a + 1.0) - (a - 1.0) * cw + sq;
                a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cw);
                a2 = (a + 1.0) - (a - 1.0) * cw - sq;
            }
        }
        self.b0 = (b0 / a0) as f32;
        self.b1 = (b1 / a0) as f32;
        self.b2 = (b2 / a0) as f32;
        self.a1 = (a1 / a0) as f32;
        self.a2 = (a2 / a0) as f32;
    }
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Simple one-pole lowpass.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePoleLp {
    a: f32,
    y: f32,
}
impl OnePoleLp {
    pub fn set(&mut self, sr: f64, freq: f32) {
        self.a = (-TWO_PI * clampf(freq, 1.0, sr as f32 * 0.49) / sr as f32).exp();
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.y = x + (self.y - x) * self.a;
        self.y
    }
    pub fn reset(&mut self) {
        self.y = 0.0;
    }
}

/// In-place iterative radix-2 complex FFT. Unscaled in both directions.
#[derive(Clone, Debug, Default)]
pub struct Fft {
    n: usize,
    rev: Vec<usize>,
    tw: Vec<Complex>,
}
impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let rev = (0..n)
            .map(|i| if bits == 0 { 0 } else { i.reverse_bits() >> (usize::BITS - bits) })
            .collect();
        let tw = (0..n / 2).map(|i| Complex::polar(1.0, -TWO_PI * i as f32 / n as f32)).collect();
        Self { n, rev, tw }
    }
    pub fn size(&self) -> usize {
        self.n
    }
    pub fn transform(&self, x: &mut [Complex], inverse: bool) {
        let n = self.n;
        for (i, &r) in self.rev.iter().enumerate() {
            if i < r {
                x.swap(i, r);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len >> 1;
            let step = n / len;
            let mut i = 0;
            while i < n {
                for j in 0..half {
                    let mut w = self.tw[j * step];
                    if inverse {
                        w = w.conj();
                    }
                    let u = x[i + j];
                    let v = x[i + j + half] * w;
                    x[i + j] = u + v;
                    x[i + j + half] = u - v;
                }
                i += len;
            }
            len <<= 1;
        }
    }
}

/// Overlap-add STFT engine. The frame callback receives the full complex spectrum
/// (size N); only bins 0..=N/2 need to be written, the rest is mirrored.
/// Latency: N samples.
#[derive(Clone, Debug, Default)]
pub struct Stft {
    n: usize,
    hop: usize,
    rover: usize,
    norm: f32,
    fft: Fft,
    win: Vec<f32>,
    in_fifo: Vec<f32>,
    aux_fifo: Vec<f32>,
    out_fifo: Vec<f32>,
    accum: Vec<f32>,
    spec: Vec<Complex>,
    aux_spec: Vec<Complex>,
}
impl Stft {
    pub fn new(n: usize, hop: usize) -> Self {
        let win = (0..n).map(|i| 0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos()).collect();
        // Hann analysis * Hann synthesis overlap-add gain = 3/8 * N/hop
        let norm = 1.0 / (n as f32 * 0.375 * n as f32 / hop as f32);
        let mut s = Self {
            n,
            hop,
            rover: 0,
            norm,
            fft: Fft::new(n),
            win,
            in_fifo: vec![0.0; n],
            aux_fifo: vec![0.0; n],
            out_fifo: vec![0.0; n],
            accum: vec![0.0; 2 * n],
            spec: vec![Complex::default(); n],
            aux_spec: vec![Complex::default(); n],
        };
        s.reset();
        s
    }
    pub fn reset(&mut self) {
        self.in_fifo.fill(0.0);
        self.aux_fifo.fill(0.0);
        self.out_fifo.fill(0.0);
        self.accum.fill(0.0);
        self.rover = self.n - self.hop;
    }
    pub fn size(&self) -> usize {
        self.n
    }
    pub fn hop(&self) -> usize {
        self.hop
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32, frame: &mut impl FnMut(&mut [Complex])) -> f32 {
        self.step::<false>(x, 0.0, &mut |s, _| frame(s))
    }
    /// Same, with a second (auxiliary) signal analysed in lockstep.
    #[inline]
    pub fn process_sample2(
        &mut self,
        x: f32,
        aux: f32,
        frame: &mut impl FnMut(&mut [Complex], &mut [Complex]),
    ) -> f32 {
        self.step::<true>(x, aux, frame)
    }

    fn step<const AUX: bool>(
        &mut self,
        x: f32,
        aux: f32,
        frame: &mut impl FnMut(&mut [Complex], &mut [Complex]),
    ) -> f32 {
        let n = self.n;
        let hop = self.hop;
        let lat = n - hop;
        self.in_fifo[self.rover] = x;
        if AUX {
            self.aux_fifo[self.rover] = aux;
        }
        let y = self.out_fifo[self.rover - lat];
        self.rover += 1;
        if self.rover >= n {
            self.rover = lat;
            for i in 0..n {
                self.spec[i] = Complex::new(self.in_fifo[i] * self.win[i], 0.0);
            }
            self.fft.transform(&mut self.spec, false);
            if AUX {
                for i in 0..n {
                    self.aux_spec[i] = Complex::new(self.aux_fifo[i] * self.win[i], 0.0);
                }
                self.fft.transform(&mut self.aux_spec, false);
                self.aux_fifo.copy_within(hop..n, 0);
            }
            frame(&mut self.spec, &mut self.aux_spec);
            let half = n / 2;
            self.spec[0].im = 0.0;
            self.spec[half].im = 0.0;
            for k in 1..half {
                self.spec[n - k] = self.spec[k].conj();
            }
            self.fft.transform(&mut self.spec, true);
            for i in 0..n {
                self.accum[i] += self.spec[i].re * self.win[i] * self.norm;
            }
            self.out_fifo[..hop].copy_from_slice(&self.accum[..hop]);
            self.accum.copy_within(hop..2 * n, 0);
            self.accum[2 * n - hop..].fill(0.0);
            self.in_fifo.copy_within(hop..n, 0);
        }
        y
    }
}

/// Cepstral spectral envelope: smoothed log-magnitude envelope of mag[0..=N/2].
#[derive(Clone, Debug, Default)]
pub struct CepstralEnvelope {
    n: usize,
    fft: Fft,
    buf: Vec<Complex>,
}
impl CepstralEnvelope {
    pub fn new(n: usize) -> Self {
        Self { n, fft: Fft::new(n), buf: vec![Complex::default(); n] }
    }
    /// `lifter`: number of cepstral coefficients kept (quefrency cutoff in samples).
    pub fn compute(&mut self, mag: &[f32], log_env: &mut [f32], lifter: usize) {
        let n = self.n;
        let half = n / 2;
        for k in 0..=half {
            self.buf[k] = Complex::new((mag[k] + 1e-7).ln(), 0.0);
        }
        for k in 1..half {
            self.buf[n - k] = self.buf[k];
        }
        self.fft.transform(&mut self.buf, true);
        let lifter = lifter.clamp(1, half - 1);
        let inv = 1.0 / n as f32;
        for (i, v) in self.buf.iter_mut().enumerate() {
            let keep = i < lifter || i > n - lifter;
            *v = if keep { Complex::new(v.re * inv, 0.0) } else { Complex::default() };
        }
        self.buf[lifter - 1] *= 0.5;
        self.buf[n - lifter + 1] *= 0.5;
        self.fft.transform(&mut self.buf, false);
        for k in 0..=half {
            log_env[k] = self.buf[k].re;
        }
    }
}

/// Two-tap crossfading delay-line pitch shifter ("tape speed" style).
/// Ratio > 1 raises pitch, < 1 lowers it, -1 plays audio backwards in grains.
/// Formants move together with pitch.
#[derive(Clone, Debug, Default)]
pub struct GrainShifter {
    sr: f64,
    dl: DelayLine,
    max_win: f32,
    win: f32,
    ratio: f32,
    phase: f32,
}
impl GrainShifter {
    pub fn new(sr: f64, max_window_ms: f32) -> Self {
        let max_win = (sr * max_window_ms as f64 * 0.001) as f32;
        let mut g = Self {
            sr,
            dl: DelayLine::new(max_win as usize + 16),
            max_win,
            win: max_win,
            ratio: 1.0,
            phase: 0.0,
        };
        g.set_window_ms(max_window_ms);
        g
    }
    pub fn reset(&mut self) {
        self.dl.reset();
        self.phase = 0.0;
    }
    pub fn set_window_ms(&mut self, ms: f32) {
        self.win = clampf((self.sr * ms as f64 * 0.001) as f32, 64.0, self.max_win);
    }
    pub fn set_ratio(&mut self, r: f32) {
        self.ratio = r;
    }
    pub fn set_phase(&mut self, p: f32) {
        self.phase = p - p.floor();
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        self.dl.push(x);
        self.phase += (1.0 - self.ratio) / self.win;
        self.phase -= self.phase.floor();
        let mut p2 = self.phase + 0.5;
        if p2 >= 1.0 {
            p2 -= 1.0;
        }
        let g1 = (PI * self.phase).sin().powi(2);
        let g2 = (PI * p2).sin().powi(2);
        self.dl.read(2.0 + self.phase * self.win) * g1 + self.dl.read(2.0 + p2 * self.win) * g2
    }
}

/// Sine LFO.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lfo {
    pub phase: f32,
}
impl Lfo {
    #[inline]
    pub fn next(&mut self, sr: f64, hz: f32) -> f32 {
        let v = (TWO_PI * self.phase).sin();
        self.phase += hz / sr as f32;
        self.phase -= self.phase.floor();
        v
    }
}
