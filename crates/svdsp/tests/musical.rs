//! Behaviour tests for the musical pack (auto-tune, harmonizer).

use std::sync::Arc;

use svdsp::util::{semitones_to_ratio, Biquad, BiquadType, Rng, TWO_PI};
use svdsp::{Chain, ChainControl};

const SR: usize = 48000;
const PI: f32 = std::f32::consts::PI;

fn new_chain() -> (Arc<ChainControl>, Chain) {
    let c = ChainControl::new();
    let ch = Chain::new(c.clone(), SR as f64);
    (c, ch)
}

fn harmonic_tone(f0: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * SR as f32) as usize)
        .map(|i| {
            let t = i as f32 / SR as f32;
            0.25 * (1..=6).map(|h| (TWO_PI * f0 * h as f32 * t).sin() / h as f32).sum::<f32>()
        })
        .collect()
}

fn synth_voice(f0: f32, seconds: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * SR as f32) as usize];
    let (mut r1, mut r2) = (Biquad::default(), Biquad::default());
    r1.set(BiquadType::BandPass, SR as f64, 700.0, 8.0, 0.0);
    r2.set(BiquadType::BandPass, SR as f64, 1200.0, 10.0, 0.0);
    let mut rng = Rng::new(99);
    let mut ph = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        ph += f0 * (1.0 + 0.01 * (TWO_PI * 5.0 * t).sin()) / SR as f32;
        ph -= ph.floor();
        let g = if ph < 0.4 { (PI * ph / 0.4).sin() } else { 0.0 };
        let x = g + 0.01 * rng.bi();
        *o = (r1.process(x) + r2.process(x) * 0.6) * 0.5;
    }
    out
}

fn run(c: &mut Chain, mut x: Vec<f32>, block: usize) -> Vec<f32> {
    for ch in x.chunks_mut(block) {
        c.process(ch);
    }
    x
}

/// Fundamental via YIN-style cumulative mean normalised difference.
fn estimate_pitch(x: &[f32]) -> f32 {
    let (fmin, fmax) = (50.0, 1000.0);
    let lmin = (SR as f32 / fmax) as usize;
    let lmax = (SR as f32 / fmin) as usize;
    let w = x.len() - lmax - 2;
    let mut d = vec![0.0f64; lmax + 2];
    for (l, dl) in d.iter_mut().enumerate().skip(1) {
        *dl = (0..w)
            .map(|i| {
                let e = x[i] as f64 - x[i + l] as f64;
                e * e
            })
            .sum();
    }
    let mut c = vec![1.0f64; d.len()];
    let mut run = 0.0;
    for l in 1..d.len() {
        run += d[l];
        c[l] = d[l] * l as f64 / (run + 1e-12);
    }
    let mut best = None;
    for l in lmin..=lmax {
        if c[l] < 0.15 && c[l] < c[l - 1] && c[l] <= c[l + 1] {
            best = Some(l);
            break;
        }
    }
    let best = best.unwrap_or_else(|| (lmin..=lmax).min_by(|&a, &b| c[a].partial_cmp(&c[b]).unwrap()).unwrap());
    let (a, b, cc) = (c[best - 1], c[best], c[best + 1]);
    let den = a - 2.0 * b + cc;
    let off = if den.abs() > 1e-12 { 0.5 * (a - cc) / den } else { 0.0 };
    (SR as f64 / (best as f64 + off)) as f32
}

/// Magnitude of a single DFT bin (Hann windowed) at `f` Hz.
fn tone_mag(x: &[f32], f: f32) -> f32 {
    let n = x.len();
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos();
        let ph = (TWO_PI as f64) * f as f64 * i as f64 / SR as f64;
        re += (v * w) as f64 * ph.cos();
        im -= (v * w) as f64 * ph.sin();
    }
    (re.hypot(im) / n as f64) as f32
}

fn autotune_out(f_in: f32, key: f32, scale: f32, block: usize) -> f32 {
    let (c, mut ch) = new_chain();
    let e = c.find("autotune").unwrap();
    e.set_by_id("key", key);
    e.set_by_id("scale", scale);
    e.set_by_id("retune", 0.0);
    e.set_by_id("mix", 100.0);
    e.set_enabled(true);
    let out = run(&mut ch, harmonic_tone(f_in, 2.0), block);
    let f = estimate_pitch(&out[SR..SR + SR / 2]);
    println!("  autotune key {key} scale {scale}: {f_in:.1} Hz -> {f:.2} Hz");
    f
}

fn near(f: f32, expect: f32, pct: f32) -> bool {
    100.0 * (f - expect).abs() / expect < pct
}

#[test]
fn autotune_snaps_chromatic() {
    let f = autotune_out(226.0, 0.0, 0.0, 256);
    assert!(near(f, 220.0, 1.5), "226 Hz should snap to A3 220 Hz, got {f}");
    let f = autotune_out(233.0, 0.0, 0.0, 64);
    assert!(near(f, 233.08, 1.5), "233 Hz should stay on A#3, got {f}");
    let f = autotune_out(150.0, 0.0, 0.0, 333);
    assert!(near(f, 146.83, 1.5), "150 Hz should snap to D3 146.8 Hz, got {f}");
}

#[test]
fn autotune_snaps_to_scale() {
    let f = autotune_out(233.0, 0.0, 1.0, 256);
    assert!(near(f, 220.0, 1.5) || near(f, 246.94, 1.5), "C major: 233 Hz should go to A or B, got {f}");
    // C minor contains Bb, so 233 Hz stays
    let f = autotune_out(233.0, 0.0, 2.0, 256);
    assert!(near(f, 233.08, 1.5), "C minor contains Bb, got {f}");
    // C pentatonic (C D E G A): 233 Hz -> A 220
    let f = autotune_out(233.0, 0.0, 3.0, 256);
    assert!(near(f, 220.0, 1.5), "C pentatonic: 233 Hz should go to A, got {f}");
}

#[test]
fn autotune_on_voice_is_sane() {
    let (c, mut ch) = new_chain();
    c.find("autotune").unwrap().set_enabled(true);
    let out = run(&mut ch, synth_voice(140.0, 2.0), 128);
    let f = estimate_pitch(&out[SR..SR + SR / 2]);
    println!("  autotune voice 140 Hz -> {f:.2} Hz");
    // nearest notes: C#3 138.6
    assert!(near(f, 138.59, 2.0), "voice 140 Hz should land on C#3, got {f}");
}

#[test]
fn harmonizer_adds_fifth() {
    let f0 = 200.0;
    let fifth = f0 * semitones_to_ratio(7.0);
    let x = harmonic_tone(f0, 2.0);
    let dry_mag = tone_mag(&x[SR..SR + SR / 2], fifth);
    let (c, mut ch) = new_chain();
    let e = c.find("harmonizer").unwrap();
    e.set_by_id("lvl1", 0.0);
    e.set_enabled(true);
    let out = run(&mut ch, x, 256);
    let wet_mag = tone_mag(&out[SR..SR + SR / 2], fifth);
    let fund = tone_mag(&out[SR..SR + SR / 2], f0);
    println!("  harmonizer +7 partial: dry {dry_mag:.5}, wet {wet_mag:.5}, fundamental {fund:.5}");
    assert!(wet_mag > 0.02, "harmonizer did not add the +7 voice");
    assert!(wet_mag > 20.0 * dry_mag.max(1e-5), "harmonizer +7 partial too weak vs dry");
    assert!(fund > 0.03, "harmonizer lost the original");
}

