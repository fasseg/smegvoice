//! Behaviour tests for the creature pack: growl, tube, vowel.

use std::sync::Arc;

use svdsp::util::{gain_to_db, Biquad, BiquadType, Complex, Fft, Rng, TWO_PI};
use svdsp::{Chain, ChainControl};

const SR: usize = 48000;
const PI: f32 = std::f32::consts::PI;

/// Chain with only `id` enabled and auto-level off, so the effect's own level is measured.
fn solo_chain(id: &str, params: &[(&str, f32)]) -> (Arc<ChainControl>, Chain) {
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

fn synth_voice(f0: f32, seconds: f32, syllables: bool) -> Vec<f32> {
    let (f1, f2, f3) = (700.0, 1200.0, 2600.0);
    let mut out = vec![0.0f32; (seconds * SR as f32) as usize];
    let (mut r1, mut r2, mut r3) = (Biquad::default(), Biquad::default(), Biquad::default());
    r1.set(BiquadType::BandPass, SR as f64, f1, 8.0, 0.0);
    r2.set(BiquadType::BandPass, SR as f64, f2, 10.0, 0.0);
    r3.set(BiquadType::BandPass, SR as f64, f3, 12.0, 0.0);
    let mut rng = Rng::new(99);
    let mut ph = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        let f = f0 * (1.0 + 0.01 * (TWO_PI * 5.0 * t).sin());
        ph += f / SR as f32;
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

fn harmonic_tone(f0: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * SR as f32) as usize)
        .map(|i| {
            let t = i as f32 / SR as f32;
            0.25 * (1..=6).map(|h| (TWO_PI * f0 * h as f32 * t).sin() / h as f32).sum::<f32>()
        })
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    let s: f64 = x.iter().map(|&v| v as f64 * v as f64).sum();
    (s / x.len().max(1) as f64).sqrt() as f32
}

/// Normalised magnitude at `hz` (Goertzel).
fn tone_mag(x: &[f32], hz: f32) -> f32 {
    let w = TWO_PI * hz / SR as f32;
    let k = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s0 = v as f64 + k as f64 * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let p = s1 * s1 + s2 * s2 - k as f64 * s1 * s2;
    (p.max(0.0).sqrt() / x.len() as f64) as f32
}

/// Averaged magnitude spectrum (4096-pt Hann frames), bins 0..=N/2.
fn avg_spectrum(x: &[f32]) -> Vec<f32> {
    let n = 4096;
    let fft = Fft::new(n);
    let mut acc = vec![0.0f32; n / 2 + 1];
    let mut off = 0;
    while off + n <= x.len() {
        let mut s: Vec<Complex> = (0..n)
            .map(|i| Complex::new(x[off + i] * (0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos()), 0.0))
            .collect();
        fft.transform(&mut s, false);
        for (a, v) in acc.iter_mut().zip(&s) {
            *a += v.abs();
        }
        off += n / 2;
    }
    acc
}

/// Centroid of the 0..4 kHz band (where the formants live).
fn spectral_centroid(x: &[f32]) -> f32 {
    let s = avg_spectrum(x);
    let s = &s[..=(4000 * 4096 / SR)];
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for (k, &m) in s.iter().enumerate().skip(1) {
        num += m as f64 * k as f64 * SR as f64 / 4096.0;
        den += m as f64;
    }
    (num / (den + 1e-12)) as f32
}

fn run(c: &mut Chain, mut x: Vec<f32>, block: usize) -> Vec<f32> {
    for ch in x.chunks_mut(block) {
        c.process(ch);
    }
    x
}

fn all_finite(x: &[f32]) -> bool {
    x.iter().all(|v| v.is_finite() && v.abs() <= 1.0001)
}

#[test]
fn creature_raw_default_levels() {
    let voice = synth_voice(140.0, 3.0, true);
    let in_r = rms(&voice[SR / 2..]);
    for id in ["growl", "tube", "vowel"] {
        let (c, mut ch) = solo_chain(id, &[]);
        assert_eq!(c.find(id).unwrap().info().latency, 0);
        let out = run(&mut ch, voice.clone(), 128);
        assert!(all_finite(&out));
        let db = gain_to_db(rms(&out[SR / 2..]) / in_r);
        println!("  {id:<6} raw level (auto-level off) {db:+5.1} dB");
        assert!(db.abs() < 4.0, "{id} default level {db:.1} dB");
    }
}

#[test]
fn creature_silence_stays_silent() {
    for id in ["growl", "tube", "vowel"] {
        let (c, mut ch) = solo_chain(id, &[]);
        let e = c.find(id).unwrap();
        for (i, p) in e.info().params.iter().enumerate() {
            e.set(i, p.max);
        }
        // voice burst then silence: the tail must die out, no self-oscillation or buzz
        let mut x = synth_voice(120.0, 0.5, false);
        x.resize(SR * 2, 0.0);
        let out = run(&mut ch, x, 256);
        let tail = rms(&out[SR + SR / 2..]);
        println!("  {id:<6} tail after 1 s of silence: {tail:.2e}");
        assert!(tail < 1e-4, "{id} not silent after input stops (rms {tail})");
    }
}

#[test]
fn growl_adds_sub_octave() {
    let x = harmonic_tone(200.0, 2.0);
    let sub_at = |sub: f32| {
        let (_c, mut ch) = solo_chain("growl", &[("amount", 0.0), ("sub", sub)]);
        let out = run(&mut ch, x.clone(), 256);
        let seg = &out[SR / 2..];
        tone_mag(seg, 100.0) / tone_mag(seg, 200.0)
    };
    let (off, on) = (sub_at(0.0), sub_at(100.0));
    println!("  growl 100 Hz / 200 Hz ratio: sub 0 -> {off:.4}, sub 100 -> {on:.4}");
    assert!(on > 0.3 && on > 20.0 * off, "sub-octave missing ({off:.4} -> {on:.4})");
}

#[test]
fn growl_adds_roughness() {
    let x = harmonic_tone(150.0, 2.0);
    // spread of one-period (320 samples) frame RMS values = amplitude roughness
    let rough = |amount: f32| {
        let (_c, mut ch) = solo_chain("growl", &[("amount", amount), ("roughness", 35.0), ("sub", 0.0)]);
        let out = run(&mut ch, x.clone(), 64);
        let f: Vec<f32> = out[SR / 2..].chunks(320).map(rms).collect();
        let mean = f.iter().sum::<f32>() / f.len() as f32;
        (f.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / f.len() as f32).sqrt() / mean
    };
    let (clean, gritty) = (rough(0.0), rough(80.0));
    println!("  growl frame-RMS variation: amount 0 -> {clean:.3}, amount 80 -> {gritty:.3}");
    assert!(gritty > 0.15 && gritty > 3.0 * clean, "no roughness ({clean:.3} -> {gritty:.3})");
}

#[test]
fn tube_resonates_at_one_over_size() {
    let mut r = Rng::new(7);
    let noise: Vec<f32> = (0..SR * 3).map(|_| r.bi() * 0.1).collect();
    let (_c, mut ch) = solo_chain("tube", &[("size", 4.0), ("resonance", 85.0), ("mix", 100.0), ("tone", 4000.0)]);
    let out = run(&mut ch, noise, 333);
    let spec = avg_spectrum(&out[SR / 2..]);
    let bin = |hz: f32| spec[(hz * 4096.0 / SR as f32).round() as usize];
    // comb peaks at k/size = 250, 500, 750 Hz; troughs halfway between
    let (mut pk, mut tr) = (0.0, 0.0);
    for k in 2..6 {
        pk += bin(250.0 * k as f32);
        tr += bin(250.0 * (k as f32 + 0.5));
    }
    let db = gain_to_db(pk / tr);
    println!("  tube 4 ms: comb peaks vs troughs {db:+.1} dB");
    assert!(db > 10.0, "no comb resonance ({db:.1} dB)");
}

#[test]
fn vowel_shapes_spectrum() {
    let mut r = Rng::new(11);
    // buzzy source (saw at 110 Hz + breath)
    let src: Vec<f32> = (0..SR * 2)
        .map(|i| 0.2 * ((i as f32 * 110.0 / SR as f32).fract() * 2.0 - 1.0) + 0.02 * r.bi())
        .collect();
    let shaped = |v: f32| {
        let (_c, mut ch) = solo_chain("vowel", &[("vowel", v)]);
        let out = run(&mut ch, src.clone(), 7);
        let seg = &out[SR / 2..];
        (spectral_centroid(seg), tone_mag(seg, 770.0), tone_mag(seg, 2310.0))
    };
    let (a, i, u) = (shaped(0.0), shaped(2.0), shaped(4.0));
    for (n, v) in [("A", a), ("I", i), ("U", u)] {
        println!("  vowel {n}: centroid {:.0} Hz, 770/2310 Hz {:.4}/{:.4}", v.0, v.1, v.2);
    }
    assert!(a.1 > 3.0 * i.1, "A should have a strong F1 around 730 Hz");
    assert!(i.2 > 1.5 * a.2, "I should have a strong F2 around 2290 Hz");
    assert!(i.0 > u.0 * 1.2, "I should be brighter than U");
    assert!(a.0 > u.0 * 1.1, "A should be brighter than U");
}

#[test]
fn creature_random_params_and_blocks() {
    let voice = synth_voice(180.0, 1.0, true);
    let mut rng = Rng::new(4242);
    let blocks = [1usize, 7, 64, 256, 333, 1024, 4096];
    for trial in 0..42 {
        let id = ["growl", "tube", "vowel"][trial % 3];
        let (c, mut ch) = solo_chain(id, &[]);
        let e = c.find(id).unwrap();
        for (i, p) in e.info().params.iter().enumerate() {
            e.set(i, p.min + (p.max - p.min) * rng.uni());
        }
        let out = run(&mut ch, voice.clone(), blocks[trial % 7]);
        assert!(all_finite(&out), "{id} trial {trial} produced bad output");
    }
}
