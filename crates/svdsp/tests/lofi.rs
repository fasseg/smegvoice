//! Behaviour tests for the lofi pack: comp, wow, vinyl, shimmer.

use std::sync::Arc;

use svdsp::util::{gain_to_db, Biquad, BiquadType, Rng, TWO_PI};
use svdsp::{Chain, ChainControl};

const SR: usize = 48000;
const PI: f32 = std::f32::consts::PI;

/// Chain with only `id` enabled at defaults, auto-level off.
fn solo_chain(id: &str) -> (Arc<ChainControl>, Chain) {
    let c = ChainControl::new();
    c.set_auto_level(false);
    for e in &c.effects {
        e.set_enabled(e.info().id == id);
    }
    let ch = Chain::new(c.clone(), SR as f64);
    (c, ch)
}

fn synth_voice(f0: f32, seconds: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * SR as f32) as usize];
    let (mut r1, mut r2, mut r3) = (Biquad::default(), Biquad::default(), Biquad::default());
    r1.set(BiquadType::BandPass, SR as f64, 700.0, 8.0, 0.0);
    r2.set(BiquadType::BandPass, SR as f64, 1200.0, 10.0, 0.0);
    r3.set(BiquadType::BandPass, SR as f64, 2600.0, 12.0, 0.0);
    let mut rng = Rng::new(99);
    let mut ph = 0.0f32;
    for o in out.iter_mut() {
        ph += f0 / SR as f32;
        if ph >= 1.0 {
            ph -= 1.0;
        }
        let g = if ph < 0.4 { (PI * ph / 0.4).sin() } else { 0.0 };
        let x = g + 0.01 * rng.bi();
        *o = (r1.process(x) + r2.process(x) * 0.6 + r3.process(x) * 0.3) * 0.5;
    }
    out
}

fn sine(f: f32, seconds: f32, amp: f32) -> Vec<f32> {
    (0..(seconds * SR as f32) as usize).map(|i| amp * (TWO_PI * f * i as f32 / SR as f32).sin()).collect()
}

fn rms(x: &[f32]) -> f32 {
    let s: f64 = x.iter().map(|&v| v as f64 * v as f64).sum();
    (s / x.len().max(1) as f64).sqrt() as f32
}

fn run(c: &mut Chain, mut x: Vec<f32>, block: usize) -> Vec<f32> {
    for ch in x.chunks_mut(block) {
        c.process(ch);
    }
    x
}

/// Hann-windowed single-bin DFT magnitude at `f`.
fn dft_mag(x: &[f32], f: f32) -> f32 {
    let n = x.len() as f32;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (TWO_PI * i as f32 / n).cos();
        let ph = TWO_PI * f * i as f32 / SR as f32;
        re += (v * w * ph.cos()) as f64;
        im += (v * w * ph.sin()) as f64;
    }
    (re.hypot(im) / n as f64) as f32
}

/// Zero-crossing period estimate (Hz) of a near-sinusoid.
fn zc_freq(x: &[f32]) -> f32 {
    let mut first = None;
    let mut last = 0.0f32;
    let mut count = 0;
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            let t = (i - 1) as f32 + x[i - 1] / (x[i - 1] - x[i]);
            if first.is_none() {
                first = Some(t);
            } else {
                count += 1;
            }
            last = t;
        }
    }
    count as f32 * SR as f32 / (last - first.unwrap_or(0.0))
}

#[test]
fn comp_reduces_dynamic_range() {
    // alternating loud / quiet (20 dB apart) speech, 0.5 s each
    let v = synth_voice(150.0, 4.0);
    let seg = SR / 2;
    let x: Vec<f32> = v.iter().enumerate().map(|(i, &s)| if (i / seg).is_multiple_of(2) { s * 4.0 } else { s * 0.4 }).collect();
    let ratio_db = |y: &[f32]| {
        // last loud and last quiet segment, skipping the first 100 ms of each
        let l = rms(&y[4 * seg + SR / 10..5 * seg]);
        let q = rms(&y[5 * seg + SR / 10..6 * seg]);
        gain_to_db(l / q)
    };
    let in_db = ratio_db(&x);
    let (c, mut ch) = solo_chain("comp");
    let e = c.find("comp").unwrap();
    e.set_by_id("threshold", -40.0);
    e.set_by_id("ratio", 8.0);
    let out = run(&mut ch, x, 128);
    let out_db = ratio_db(&out);
    println!("  comp loud/quiet: in {in_db:.1} dB -> out {out_db:.1} dB");
    assert!(out.iter().all(|v| v.is_finite()));
    assert!(out_db < in_db - 8.0, "compressor didn't reduce dynamic range");
}

#[test]
fn wow_modulates_pitch() {
    let measure = |wow: f32| {
        let (c, mut ch) = solo_chain("wow");
        let e = c.find("wow").unwrap();
        e.set_by_id("wow", wow);
        e.set_by_id("flutter", 0.0);
        e.set_by_id("drift", 0.0);
        let out = run(&mut ch, sine(440.0, 4.0, 0.3), 256);
        let fs: Vec<f32> = out[SR..].chunks(SR / 20).map(zc_freq).collect();
        let lo = fs.iter().copied().fold(f32::MAX, f32::min);
        let hi = fs.iter().copied().fold(f32::MIN, f32::max);
        100.0 * (hi - lo) / 440.0
    };
    let (off, on) = (measure(0.0), measure(100.0));
    println!("  wow pitch spread: off {off:.2} %, on {on:.2} %");
    assert!(off < 0.3, "steady tone wobbles without wow ({off:.2} %)");
    assert!(on > 2.0, "wow didn't modulate pitch ({on:.2} %)");
}

#[test]
fn vinyl_only_while_talking() {
    let silent = vec![0.0f32; SR * 2];
    let (_, mut ch) = solo_chain("vinyl");
    let out = run(&mut ch, silent.clone(), 128);
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert_eq!(peak, 0.0, "silence in should be silence out when gated");

    let (c, mut ch) = solo_chain("vinyl");
    c.find("vinyl").unwrap().set_by_id("talk", 0.0);
    let out = run(&mut ch, silent, 128);
    let r = rms(&out[SR / 2..]);
    println!("  vinyl ungated noise floor: {:.1} dBFS", gain_to_db(r));
    assert!(r > 1e-4, "vinyl noise missing with gating off");
    assert!(out.iter().all(|v| v.is_finite()));

    // voice passes unchanged apart from the added noise
    let v = synth_voice(150.0, 2.0);
    let (_, mut ch) = solo_chain("vinyl");
    let out = run(&mut ch, v.clone(), 128);
    let diff: Vec<f32> = out.iter().zip(&v).map(|(a, b)| a - b).collect();
    let snr = gain_to_db(rms(&v[SR..]) / rms(&diff[SR..]));
    println!("  vinyl default voice-to-noise: {snr:.1} dB");
    assert!(snr > 12.0 && snr < 60.0, "vinyl default noise level unexpected ({snr:.1} dB)");
}

#[test]
fn shimmer_tail_rises_an_octave() {
    let f = 300.0;
    let tail = |sh: f32| {
        let (c, mut ch) = solo_chain("shimmer");
        let e = c.find("shimmer").unwrap();
        e.set_by_id("shimmer", sh);
        e.set_by_id("size", 80.0);
        e.set_by_id("mix", 100.0);
        let mut x = sine(f, 1.0, 0.1);
        x.extend(std::iter::repeat_n(0.0, SR * 2));
        let out = run(&mut ch, x, 256);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let t = &out[SR + SR / 5..SR + SR / 5 + SR / 2];
        (dft_mag(t, f), dft_mag(t, 2.0 * f))
    };
    let (f0_off, oct_off) = tail(0.0);
    let (f0_on, oct_on) = tail(70.0);
    println!(
        "  shimmer tail: off {:.1}/{:.1} dB, on {:.1}/{:.1} dB (f / 2f)",
        gain_to_db(f0_off), gain_to_db(oct_off), gain_to_db(f0_on), gain_to_db(oct_on)
    );
    assert!(oct_on > 10.0 * oct_off.max(1e-7), "no octave-up energy in tail");
    assert!(oct_on > 0.25 * f0_on, "octave component too weak vs fundamental");
}

#[test]
fn lofi_extremes_stay_stable() {
    let mut r = Rng::new(7);
    let loud: Vec<f32> = (0..SR * 3).map(|_| r.bi()).collect();
    for id in ["comp", "wow", "vinyl", "shimmer"] {
        for pick_max in [true, false] {
            let (c, mut ch) = solo_chain(id);
            let e = c.find(id).unwrap();
            for (i, p) in e.info().params.iter().enumerate() {
                e.set(i, if pick_max { p.max } else { p.min });
            }
            let out = run(&mut ch, loud.clone(), 333);
            assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "{id} unstable");
        }
    }
}
