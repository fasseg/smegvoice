//! Behaviour tests for the scifi pack: freqshift, autowah, rotary.

use std::sync::Arc;

use svdsp::util::{gain_to_db, Biquad, BiquadType, Complex, Fft, Rng, TWO_PI};
use svdsp::{Chain, ChainControl};

const SR: usize = 48000;
const PI: f32 = std::f32::consts::PI;

/// Chain with only `id` enabled (defaults + overrides) and auto-level off.
fn solo(id: &str, params: &[(&str, f32)]) -> (Arc<ChainControl>, Chain) {
    let c = ChainControl::new();
    c.set_auto_level(false);
    let e = c.find(id).unwrap();
    for (k, v) in params {
        assert!(e.set_by_id(k, *v), "unknown param {id}.{k}");
    }
    e.set_enabled(true);
    let ch = Chain::new(c.clone(), SR as f64);
    (c, ch)
}

fn run(c: &mut Chain, mut x: Vec<f32>, block: usize) -> Vec<f32> {
    for ch in x.chunks_mut(block) {
        c.process(ch);
    }
    x
}

fn synth_voice(f0: f32, seconds: f32, syllables: bool) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * SR as f32) as usize];
    let (mut r1, mut r2, mut r3) = (Biquad::default(), Biquad::default(), Biquad::default());
    r1.set(BiquadType::BandPass, SR as f64, 700.0, 8.0, 0.0);
    r2.set(BiquadType::BandPass, SR as f64, 1200.0, 10.0, 0.0);
    r3.set(BiquadType::BandPass, SR as f64, 2600.0, 12.0, 0.0);
    let mut rng = Rng::new(99);
    let mut ph = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        ph += f0 * (1.0 + 0.01 * (TWO_PI * 5.0 * t).sin()) / SR as f32;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        let g = if ph < 0.4 { (PI * ph / 0.4).sin() } else { 0.0 };
        let x = g + 0.01 * rng.bi();
        let y = r1.process(x) + r2.process(x) * 0.6 + r3.process(x) * 0.3;
        let mut env = 1.0;
        if syllables {
            let s = t % 0.5;
            env = if s < 0.35 { (PI * s / 0.35).sin() } else { 0.0 };
        }
        *o = y * env * 0.5;
    }
    out
}

fn sine(f: f32, amp: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * SR as f32) as usize).map(|i| amp * (TWO_PI * f * i as f32 / SR as f32).sin()).collect()
}

fn rms(x: &[f32]) -> f32 {
    let s: f64 = x.iter().map(|&v| v as f64 * v as f64).sum();
    (s / x.len().max(1) as f64).sqrt() as f32
}

/// Hann-windowed DFT magnitude at frequency `f`.
fn tone_mag(x: &[f32], f: f32) -> f64 {
    let n = x.len();
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
        let ph = std::f64::consts::TAU * f as f64 * i as f64 / SR as f64;
        re += v as f64 * w * ph.cos();
        im -= v as f64 * w * ph.sin();
    }
    (re * re + im * im).sqrt()
}

fn peak_freq(x: &[f32]) -> f32 {
    let n = 8192;
    let fft = Fft::new(n);
    let mut s: Vec<Complex> = (0..n)
        .map(|i| Complex::new(x[i] * (0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos()), 0.0))
        .collect();
    fft.transform(&mut s, false);
    let k = (1..n / 2).max_by(|&a, &b| s[a].abs().partial_cmp(&s[b].abs()).unwrap()).unwrap();
    // parabolic interpolation on log magnitude
    let (a, b, c) = (s[k - 1].abs().ln(), s[k].abs().ln(), s[k + 1].abs().ln());
    let off = 0.5 * (a - c) / (a - 2.0 * b + c);
    (k as f32 + off) * SR as f32 / n as f32
}

fn spectral_centroid(x: &[f32]) -> f32 {
    let n = 4096;
    let fft = Fft::new(n);
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for frame in x.chunks_exact(n) {
        let mut s: Vec<Complex> = frame
            .iter()
            .enumerate()
            .map(|(i, &v)| Complex::new(v * (0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos()), 0.0))
            .collect();
        fft.transform(&mut s, false);
        for (k, v) in s.iter().enumerate().take(n / 2).skip(1) {
            let m = v.abs() as f64;
            num += m * k as f64 * SR as f64 / n as f64;
            den += m;
        }
    }
    (num / (den + 1e-12)) as f32
}

/// Peak of the frame-averaged, bin-smoothed power spectrum (finds a filter's centre on noise).
fn smoothed_peak(x: &[f32]) -> f32 {
    let n = 4096;
    let fft = Fft::new(n);
    let mut pow = vec![0.0f64; n / 2];
    for frame in x.chunks_exact(n) {
        let mut s: Vec<Complex> = frame
            .iter()
            .enumerate()
            .map(|(i, &v)| Complex::new(v * (0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos()), 0.0))
            .collect();
        fft.transform(&mut s, false);
        for (p, v) in pow.iter_mut().zip(&s) {
            *p += v.norm() as f64;
        }
    }
    let bin = |f: f32| (f * n as f32 / SR as f32) as usize;
    let k = (bin(100.0)..bin(8000.0))
        .max_by(|&a, &b| {
            let sm = |k: usize| pow[k - 8..=k + 8].iter().sum::<f64>();
            sm(a).partial_cmp(&sm(b)).unwrap()
        })
        .unwrap();
    k as f32 * SR as f32 / n as f32
}

#[test]
fn raw_default_levels() {
    let voice = synth_voice(140.0, 3.0, true);
    let in_r = rms(&voice[SR / 2..]);
    for id in ["freqshift", "autowah", "rotary"] {
        let (c, mut ch) = solo(id, &[]);
        assert_eq!(c.find(id).unwrap().info().latency, 0);
        let out = run(&mut ch, voice.clone(), 128);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let db = gain_to_db(rms(&out[SR / 2..]) / in_r);
        println!("  {id:<10} raw level (auto-level off) {db:+5.1} dB");
        assert!(db.abs() < 4.0, "{id}: raw default level {db:+.1} dB");
    }
}

#[test]
fn freqshift_shifts_and_suppresses_image() {
    for (shift, expect, image) in [(100.0, 400.0, 200.0), (-100.0, 200.0, 400.0), (37.0, 337.0, 263.0)] {
        let (_c, mut ch) = solo("freqshift", &[("shift", shift), ("mix", 100.0)]);
        let out = run(&mut ch, sine(300.0, 0.3, 1.5), 256);
        let seg = &out[SR / 2..SR / 2 + 8192];
        let f = peak_freq(seg);
        let (want, img, orig) = (tone_mag(seg, expect), tone_mag(seg, image), tone_mag(seg, 300.0));
        let img_db = 20.0 * (img / want).log10();
        let orig_db = 20.0 * (orig / want).log10();
        println!("  shift {shift:+6.1}: 300 Hz -> {f:6.1} Hz, image {img_db:6.1} dB, carrier {orig_db:6.1} dB");
        assert!((f - expect).abs() < 2.0, "shift {shift}: peak at {f:.1} Hz, expected {expect}");
        assert!(img_db < -30.0, "shift {shift}: image only {img_db:.1} dB down");
        assert!(orig_db < -30.0, "shift {shift}: original only {orig_db:.1} dB down");
        // single sideband keeps the level
        let lvl = gain_to_db(rms(seg) / rms(&sine(300.0, 0.3, 0.2)));
        assert!(lvl.abs() < 1.0, "shift {shift}: level {lvl:+.1} dB");
    }
}

#[test]
fn autowah_opens_with_louder_input() {
    // white noise: centroid follows the filter's centre frequency
    let mut rng = Rng::new(7);
    let noise: Vec<f32> = (0..2 * SR).map(|_| rng.bi()).collect();
    let centroid = |gain: f32| {
        let (_c, mut ch) = solo("autowah", &[]);
        let x: Vec<f32> = noise.iter().map(|v| v * gain).collect();
        let out = run(&mut ch, x, 128);
        smoothed_peak(&out[SR / 2..])
    };
    let (quiet, loud) = (centroid(0.01), centroid(0.3));
    println!("  autowah centre: quiet {quiet:.0} Hz, loud {loud:.0} Hz");
    assert!(loud > quiet * 2.0, "louder input should open the filter ({quiet:.0} -> {loud:.0} Hz)");
    // more sensitivity -> brighter voice at the same level
    let voice = synth_voice(130.0, 2.0, false);
    let sens = |s: f32| {
        let (_c, mut ch) = solo("autowah", &[("sensitivity", s)]);
        spectral_centroid(&run(&mut ch, voice.iter().map(|v| v * 0.2).collect(), 128)[SR / 2..])
    };
    let (s0, s100) = (sens(0.0), sens(100.0));
    println!("  autowah centroid: sensitivity 0 -> {s0:.0} Hz, 100 -> {s100:.0} Hz");
    assert!(s100 > s0 * 1.4);
}

#[test]
fn rotary_modulates_amplitude_and_pitch() {
    let speed = 4.0;
    let (_c, mut ch) = solo("rotary", &[("speed", speed), ("depth", 100.0), ("mix", 100.0)]);
    let out = run(&mut ch, sine(2000.0, 0.3, 3.0), 256);
    let seg = &out[SR / 2..];
    // amplitude envelope in 5 ms windows
    let win = SR / 200;
    let env: Vec<f32> = seg.chunks_exact(win).map(rms).collect();
    let mean = env.iter().sum::<f32>() / env.len() as f32;
    let dev: Vec<f32> = env.iter().map(|v| v - mean).collect();
    let ac = |lag: usize| {
        let n = dev.len() - lag;
        let num: f32 = (0..n).map(|i| dev[i] * dev[i + lag]).sum();
        let den: f32 = dev.iter().map(|v| v * v).sum::<f32>() * n as f32 / dev.len() as f32;
        num / den
    };
    let period = (200.0 / speed) as usize; // in envelope frames
    let (full, half) = (ac(period), ac(period / 2));
    let (mn, mx) = env.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
    let am_db = gain_to_db(mx / mn);
    println!("  rotary AM: {am_db:.1} dB swing, autocorr @period {full:.2}, @half {half:.2}");
    assert!(am_db > 3.0, "too little amplitude modulation");
    assert!(full > 0.7 && half < 0.0, "amplitude modulation is not periodic at the rotor speed");
    // Doppler: instantaneous frequency from zero crossings in 20 ms windows
    let zc: Vec<f32> = seg
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f32 + w[0] / (w[0] - w[1]))
        .collect();
    let freqs: Vec<f32> = zc.windows(41).step_by(10).map(|w| 40.0 * SR as f32 / (w[40] - w[0])).collect();
    let (fmin, fmax) = freqs.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
    let cents = 1200.0 * (fmax / fmin).log2();
    println!("  rotary Doppler: {fmin:.1}..{fmax:.1} Hz ({cents:.1} cents swing)");
    assert!(cents > 10.0 && cents < 200.0, "Doppler swing {cents:.1} cents");
}

#[test]
fn silence_in_silence_out() {
    for id in ["freqshift", "autowah", "rotary"] {
        let (_c, mut ch) = solo(id, &[]);
        let out = run(&mut ch, vec![0.0; SR], 64);
        let peak = out.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(peak < 1e-9, "{id}: silence produced {peak}");
    }
}

#[test]
fn block_size_invariant() {
    let voice = synth_voice(170.0, 1.0, true);
    for id in ["freqshift", "autowah", "rotary"] {
        let outs: Vec<Vec<f32>> = [1usize, 333, 4096]
            .iter()
            .map(|&b| {
                let (_c, mut ch) = solo(id, &[]);
                run(&mut ch, voice.clone(), b)
            })
            .collect();
        for o in &outs[1..] {
            let d = o.iter().zip(&outs[0]).fold(0.0f32, |a, (x, y)| a.max((x - y).abs()));
            assert!(d < 1e-6, "{id}: output depends on block size (max diff {d})");
        }
    }
}
