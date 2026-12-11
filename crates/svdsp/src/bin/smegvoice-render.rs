//! smegvoice-render: apply SmegVoice presets/effects to a WAV file offline.

use std::path::Path;
use std::process::ExitCode;

use svdsp::presets::{apply_preset, builtin_presets, find_builtin};
use svdsp::wav::{read_wav, write_wav};
use svdsp::{Chain, ChainControl};

const USAGE: &str = "usage: smegvoice-render [options] <in.wav> <out.wav>
  -p, --preset NAME          apply a built-in preset
  -e, --effect ID            enable an effect
  -s, --set ID.PARAM=VALUE   set a parameter (also enables the effect)
  -g, --gain DB              output gain
  -l, --list                 list presets, effects and parameters
";

fn list(c: &ChainControl) {
    println!("Presets:");
    for p in builtin_presets() {
        println!("  {:<22} {}", p.name, p.description);
    }
    println!("\nEffects (in processing order):");
    for e in &c.effects {
        println!("  {:<11} {}", e.info().id, e.info().name);
        for p in &e.info().params {
            println!("      {:<10} {}..{} (default {}) {}", p.id, p.min, p.max, p.def, p.unit);
        }
    }
}

fn fail(msg: String) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let control = ChainControl::new();
    let mut pos = Vec::new();
    let mut preset = None;
    let (mut enables, mut sets) = (Vec::new(), Vec::new());
    let mut gain = 0.0f32;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut next = || {
            args.next().unwrap_or_else(|| {
                print!("{USAGE}");
                std::process::exit(2)
            })
        };
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-l" | "--list" => {
                list(&control);
                return ExitCode::SUCCESS;
            }
            "-p" | "--preset" => preset = Some(next()),
            "-e" | "--effect" => enables.push(next()),
            "-s" | "--set" => sets.push(next()),
            "-g" | "--gain" => gain = next().parse().unwrap_or(0.0),
            _ => pos.push(a),
        }
    }
    if pos.len() != 2 {
        print!("{USAGE}");
        return ExitCode::from(2);
    }

    let (mut audio, rate) = match read_wav(Path::new(&pos[0])) {
        Ok(v) => v,
        Err(e) => return fail(format!("error reading {}: {e}", pos[0])),
    };
    if let Some(name) = preset {
        match find_builtin(&name) {
            Some(p) => apply_preset(&control, p),
            None => return fail(format!("unknown preset '{name}' (see --list)")),
        }
    }
    for id in &enables {
        match control.find(id) {
            Some(e) => e.set_enabled(true),
            None => return fail(format!("unknown effect '{id}'")),
        }
    }
    for s in &sets {
        let (Some(dot), Some(eq)) = (s.find('.'), s.find('=')) else {
            return fail(format!("bad --set '{s}', expected ID.PARAM=VALUE"));
        };
        if eq < dot {
            return fail(format!("bad --set '{s}', expected ID.PARAM=VALUE"));
        }
        let v: f32 = s[eq + 1..].trim().parse().unwrap_or(f32::NAN);
        match control.find(&s[..dot]) {
            Some(e) if v.is_finite() && e.set_by_id(&s[dot + 1..eq], v) => e.set_enabled(true),
            _ => return fail(format!("unknown effect/parameter or bad value in '{s}'")),
        }
    }
    control.set_gain_db(gain);

    // Render, compensating for processing latency and letting tails ring out.
    let mut chain = Chain::new(control.clone(), rate as f64);
    let lat = control.latency();
    audio.resize(audio.len() + lat + rate as usize * 2, 0.0);
    chain.process(&mut audio);
    audio.drain(..lat);
    if let Err(e) = write_wav(Path::new(&pos[1]), &audio, rate) {
        return fail(format!("error writing {}: {e}", pos[1]));
    }
    println!(
        "wrote {} ({:.2} s, {} Hz, latency {:.1} ms)",
        pos[1],
        audio.len() as f64 / rate as f64,
        rate,
        1000.0 * lat as f64 / rate as f64
    );
    ExitCode::SUCCESS
}
