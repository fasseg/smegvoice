//! SmegVoice DSP test-suite (port of the C++ suite, same thresholds).

use std::sync::Arc;

use svdsp::presets::{apply_preset, builtin_presets};
use svdsp::util::{gain_to_db, semitones_to_ratio, Biquad, BiquadType, Complex, Fft, Rng, TWO_PI};
use svdsp::{Chain, ChainControl};

const SR: usize = 48000;
const PI: f32 = std::f32::consts::PI;

fn new_chain() -> (Arc<ChainControl>, Chain) {
    let c = ChainControl::new();
    let ch = Chain::new(c.clone(), SR as f64);
    (c, ch)
}

/// Synthetic vowel-ish voice: glottal pulse train through formant resonators,
/// with syllable-like amplitude envelope.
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
        let g = if ph < 0.4 { (PI * ph / 0.4).sin() } else { 0.0 }; // glottal pulse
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

/// Fundamental via YIN-style cumulative mean normalised difference.
fn estimate_pitch(x: &[f32]) -> f32 {
    let (fmin, fmax) = (50.0, 1000.0);
    let lmin = (SR as f32 / fmax) as usize;
    let lmax = (SR as f32 / fmin) as usize;
    let w = x.len() - lmax - 2;
    let mut d = vec![0.0f64; lmax + 2];
    for (l, dl) in d.iter_mut().enumerate().skip(1) {
        *dl = (0..w).map(|i| {
            let e = x[i] as f64 - x[i + l] as f64;
            e * e
        }).sum();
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
    let best = best.unwrap_or_else(|| {
        (lmin..=lmax).min_by(|&a, &b| c[a].partial_cmp(&c[b]).unwrap()).unwrap()
    });
    let (a, b, cc) = (c[best - 1], c[best], c[best + 1]);
    let den = a - 2.0 * b + cc;
    let off = if den.abs() > 1e-12 { 0.5 * (a - cc) / den } else { 0.0 };
    (SR as f64 / (best as f64 + off)) as f32
}

fn spectral_centroid(x: &[f32], start: usize, len: usize) -> f32 {
    let n = 4096;
    let fft = Fft::new(n);
    let (mut num, mut den) = (0.0f64, 0.0f64);
    let mut off = start;
    while off + n <= start + len {
        let mut s: Vec<Complex> = (0..n)
            .map(|i| Complex::new(x[off + i] * (0.5 - 0.5 * (TWO_PI * i as f32 / n as f32).cos()), 0.0))
            .collect();
        fft.transform(&mut s, false);
        for (k, v) in s.iter().enumerate().take(n / 2).skip(1) {
            let m = v.abs() as f64;
            num += m * k as f64 * SR as f64 / n as f64;
            den += m;
        }
        off += n;
    }
    (num / (den + 1e-12)) as f32
}

fn run(c: &mut Chain, mut x: Vec<f32>, block: usize) -> Vec<f32> {
    for ch in x.chunks_mut(block) {
        c.process(ch);
    }
    x
}

fn solo(c: &ChainControl, id: &str) {
    for e in &c.effects {
        e.set_enabled(e.info().id == id);
        e.reset_defaults();
    }
}

fn all_finite(x: &[f32]) -> bool {
    x.iter().all(|v| v.is_finite() && v.abs() <= 1.0001)
}

#[test]
fn each_effect_defaults() {
    let voice = synth_voice(140.0, 3.0, true);
    let in_r = rms(&voice);
    let n = ChainControl::new().effects.len();
    for idx in 0..n {
        let (c, mut ch) = new_chain();
        let id = c.effects[idx].info().id;
        solo(&c, id);
        let out = run(&mut ch, voice.clone(), 128);
        assert!(all_finite(&out), "effect {id} produced non-finite/out-of-range output");
        let db = gain_to_db(rms(&out[SR / 2..]) / in_r);
        println!("  {:<11} level {:+5.1} dB, latency {:4} samples", id, db, c.effects[idx].info().latency);
        assert!(db > -14.0 && db < 9.0, "effect {id} level change {db:.1} dB out of sane range");
    }
}

#[test]
fn random_params_and_block_sizes() {
    let voice = synth_voice(180.0, 1.5, true);
    let mut rng = Rng::new(31337);
    let blocks = [1usize, 7, 64, 256, 333, 1024, 4096];
    for trial in 0..40 {
        let (c, mut ch) = new_chain();
        for e in &c.effects {
            e.set_enabled(rng.uni() < 0.35);
            for (i, p) in e.info().params.iter().enumerate() {
                e.set(i, p.min + (p.max - p.min) * rng.uni());
            }
        }
        c.set_gain_db(rng.uni() * 24.0 - 12.0);
        let out = run(&mut ch, voice.clone(), blocks[trial % 7]);
        assert!(all_finite(&out), "random trial {trial} produced bad output");
    }
    // extreme: everything on, max values, loud input
    let (c, mut ch) = new_chain();
    for e in &c.effects {
        e.set_enabled(true);
        for (i, p) in e.info().params.iter().enumerate() {
            e.set(i, p.max);
        }
    }
    let mut r2 = Rng::new(5);
    let loud: Vec<f32> = (0..SR * 2).map(|_| r2.bi()).collect();
    let out = run(&mut ch, loud, 512);
    assert!(all_finite(&out), "all-effects-max produced bad output");
}

#[test]
fn presets() {
    let voice = synth_voice(150.0, 2.0, true);
    let in_r = rms(&voice[SR / 2..]);
    let all = builtin_presets();
    assert!(all.len() >= 90, "{} voices", all.len());
    let mut names: Vec<String> = all.iter().map(|p| p.name.to_lowercase()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all.len(), "duplicate voice names");
    for g in svdsp::presets::GROUPS {
        assert!(all.iter().any(|p| p.group == g), "empty group {g}");
    }
    assert!(all.iter().all(|p| svdsp::presets::GROUPS.contains(&p.group.as_str())), "voice in unknown group");
    for p in builtin_presets() {
        let (c, mut ch) = new_chain();
        apply_preset(&c, p);
        for pe in &p.effects {
            let e = c.find(&pe.id).unwrap_or_else(|| panic!("preset {} references unknown effect {}", p.name, pe.id));
            for (k, _) in &pe.params {
                assert!(e.param_index(k).is_some(), "preset {}: unknown param {}.{}", p.name, pe.id, k);
            }
        }
        let out = run(&mut ch, voice.clone(), 256);
        assert!(all_finite(&out), "preset {} bad output", p.name);
        let db = gain_to_db(rms(&out[SR / 2..]) / in_r);
        println!("  {:<22} level {:+5.1} dB", p.name, db);
        assert!(db > -14.0 && db < 9.0, "preset {} level {:+.1} dB out of range", p.name, db);
    }
}

fn pitch_case(label: &str, setup: impl Fn(&ChainControl), in_f: f32, expect: f32, tol_pct: f32) {
    let (c, mut ch) = new_chain();
    setup(&c);
    let out = run(&mut ch, harmonic_tone(in_f, 2.0), 256);
    let f = estimate_pitch(&out[SR..SR + SR / 2]);
    let err = 100.0 * (f - expect).abs() / expect;
    println!("  {label:<28} in {in_f:6.1} Hz -> {f:6.1} Hz (expected {expect:6.1}, err {err:.2}%)");
    assert!(err < tol_pct, "{label}: got {f:.1} Hz expected {expect:.1}");
}

#[test]
fn pitch_accuracy() {
    let pitch = |st: f32, keep: f32| {
        move |c: &ChainControl| {
            let e = c.find("pitch").unwrap();
            e.set_by_id("pitch", st);
            e.set_by_id("keep", keep);
            e.set_enabled(true);
        }
    };
    pitch_case("pitch +12", pitch(12.0, 1.0), 200.0, 400.0, 3.0);
    pitch_case("pitch -12", pitch(-12.0, 1.0), 200.0, 100.0, 3.0);
    pitch_case("pitch +7", pitch(7.0, 1.0), 200.0, 200.0 * semitones_to_ratio(7.0), 3.0);
    pitch_case("pitch -5 (no formant keep)", pitch(-5.0, 0.0), 220.0, 220.0 * semitones_to_ratio(-5.0), 3.0);
    pitch_case("pitch 0", pitch(0.0, 1.0), 150.0, 150.0, 3.0);
    let tape = |s: f32| {
        move |c: &ChainControl| {
            let e = c.find("tape").unwrap();
            e.set_by_id("speed", s);
            e.set_enabled(true);
        }
    };
    pitch_case("tape 0.5x", tape(0.5), 200.0, 100.0, 3.0);
    pitch_case("tape 1.5x", tape(1.5), 200.0, 300.0, 3.0);
    pitch_case(
        "octaver -1 only",
        |c: &ChainControl| {
            let e = c.find("octaver").unwrap();
            e.set_by_id("dry", 0.0);
            e.set_by_id("down1", 100.0);
            e.set_enabled(true);
        },
        220.0,
        110.0,
        3.0,
    );
    pitch_case("robot note 110", |c: &ChainControl| c.find("robot").unwrap().set_enabled(true), 230.0, 110.0, 3.0);
}

#[test]
fn formants() {
    let voice = synth_voice(130.0, 3.0, false);
    let base = spectral_centroid(&voice, SR, SR);
    let shifted = |formant: f32| {
        let (c, mut ch) = new_chain();
        let e = c.find("pitch").unwrap();
        e.set_by_id("formant", formant);
        e.set_enabled(true);
        let out = run(&mut ch, voice.clone(), 128);
        let f0 = estimate_pitch(&out[SR..SR + SR / 2]);
        (spectral_centroid(&out, SR, SR), f0)
    };
    let (up, down, none) = (shifted(6.0), shifted(-6.0), shifted(0.0));
    println!(
        "  centroid: in {:.0} Hz, formant 0 -> {:.0}, +6 -> {:.0}, -6 -> {:.0}; f0 stays {:.1}/{:.1}/{:.1}",
        base, none.0, up.0, down.0, none.1, up.1, down.1
    );
    assert!((none.0 - base).abs() / base < 0.1, "formant 0 changed centroid");
    assert!(up.0 > none.0 * 1.2, "formant +6 should raise centroid");
    assert!(down.0 < none.0 * 0.85, "formant -6 should lower centroid");
    assert!((up.1 - 130.0).abs() < 4.0 && (down.1 - 130.0).abs() < 4.0, "formant shift changed pitch");
}

#[test]
fn identity_and_bypass() {
    let voice = synth_voice(160.0, 2.0, false);
    {
        let (c, mut ch) = new_chain();
        c.set_bypass(true);
        c.find("distortion").unwrap().set_enabled(true);
        let out = run(&mut ch, voice.clone(), 128);
        let maxd = (SR / 10..voice.len()).map(|i| (out[i] - voice[i]).abs()).fold(0.0f32, f32::max);
        assert!(maxd < 1e-6, "bypass is not transparent: max diff {maxd}");
    }
    {
        // pitch shifter at 0 st reproduces the input, delayed by its latency
        let (c, mut ch) = new_chain();
        let e = c.find("pitch").unwrap();
        e.set_enabled(true);
        let lat = e.info().latency;
        let out = run(&mut ch, voice.clone(), 128);
        let (mut num, mut d1, mut d2) = (0.0f64, 0.0f64, 0.0f64);
        for i in SR..voice.len() - lat {
            let (a, b) = (voice[i] as f64, out[i + lat] as f64);
            num += a * b;
            d1 += a * a;
            d2 += b * b;
        }
        let corr = num / (d1 * d2).sqrt();
        println!("  pitch@0st correlation with delayed input: {corr:.4}");
        assert!(corr > 0.95, "pitch shifter at unity is not transparent (corr {corr:.3})");
    }
}

#[test]
fn gate_silences_noise() {
    let mut r = Rng::new(3);
    let noise: Vec<f32> = (0..SR * 2).map(|_| r.bi() * 0.001).collect(); // -60 dBFS hiss
    let (c, mut ch) = new_chain();
    c.find("gate").unwrap().set_enabled(true);
    let out = run(&mut ch, noise, 128);
    let ro = rms(&out[SR..2 * SR]);
    assert!(ro < 1e-5, "gate did not close on low noise (rms {ro})");
    let voice = synth_voice(150.0, 2.0, false);
    let (c2, mut ch2) = new_chain();
    c2.find("gate").unwrap().set_enabled(true);
    let out2 = run(&mut ch2, voice.clone(), 128);
    assert!(rms(&out2[SR..2 * SR]) > 0.5 * rms(&voice[SR..2 * SR]), "gate closed on voice");
}

#[test]
fn meters_and_controls() {
    let (c, mut ch) = new_chain();
    let mut x = harmonic_tone(200.0, 0.1);
    ch.process(&mut x);
    assert!(c.take_in_peak() > 0.1);
    assert!(c.take_out_peak() > 0.05);
    assert_eq!(c.take_in_peak(), 0.0);
    let e = c.find("choir").unwrap();
    e.set_by_id("voices", 3.4);
    assert_eq!(e.get(e.param_index("voices").unwrap()), 3.0);
    e.set(0, f32::NAN);
    assert_eq!(e.get(0), 3.0);
    e.set_by_id("detune", 1e9);
    assert_eq!(e.get(1), 80.0);
    assert!(!e.set_by_id("nope", 1.0));
    assert!(c.auto_level());
    assert_eq!(c.latency(), 0);
    c.find("pitch").unwrap().set_enabled(true);
    c.find("robot").unwrap().set_enabled(true);
    assert_eq!(c.latency(), 2048 + 1024);
}

#[test]
fn cpu() {
    let voice = synth_voice(150.0, 10.0, true);
    let (c, mut ch) = new_chain();
    for e in &c.effects {
        e.set_enabled(true);
    }
    let t0 = std::time::Instant::now();
    run(&mut ch, voice, 256);
    let s = t0.elapsed().as_secs_f64();
    println!(
        "  all {} effects at once: 10 s of audio in {:.3} s ({:.1}x realtime, {:.1}% of one core)",
        c.effects.len(),
        s,
        10.0 / s,
        s * 10.0
    );
    if !cfg!(debug_assertions) {
        assert!(s < 5.0, "too slow for realtime: {s:.2} s for 10 s");
    }
}
