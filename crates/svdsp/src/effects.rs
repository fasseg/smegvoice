//! Effect implementations (the catalogue, in processing order).

use std::f32::consts::PI;

use crate::effect::{Category, EffectControl, EffectInfo, ParamInfo, Processor, Scale};
use crate::util::*;

pub(crate) type Factory = fn(f64) -> Box<dyn Processor>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn p(id: &'static str, name: &'static str, min: f32, max: f32, def: f32, unit: &'static str, scale: Scale, decimals: u8) -> ParamInfo {
    ParamInfo { id, name, min, max, def, unit, scale, decimals }
}
pub(crate) fn lin(id: &'static str, name: &'static str, min: f32, max: f32, def: f32, unit: &'static str) -> ParamInfo {
    p(id, name, min, max, def, unit, Scale::Linear, 0)
}
pub(crate) fn log(id: &'static str, name: &'static str, min: f32, max: f32, def: f32, unit: &'static str) -> ParamInfo {
    p(id, name, min, max, def, unit, Scale::Log, 0)
}
pub(crate) fn mix(def: f32) -> ParamInfo {
    lin("mix", "Mix", 0.0, 100.0, def, "%")
}
pub(crate) fn info(
    id: &'static str,
    name: &'static str,
    category: Category,
    description: &'static str,
    params: Vec<ParamInfo>,
    latency: usize,
) -> EffectInfo {
    EffectInfo { id, name, description, category, params, latency }
}

const PITCH_N: usize = 2048;
const PITCH_HOP: usize = 256;
const XS_N: usize = 1024;
const XS_HOP: usize = 256;

/// All effects, in processing order: metadata plus a constructor for the audio side.
pub(crate) fn catalogue() -> Vec<(EffectInfo, Factory)> {
    vec![
        (
            info("gate", "Noise Gate", Category::Utility,
                "Silences background noise between words so effects like reverb, robot or \
                 whisper don't amplify your room hum or keyboard.",
                vec![lin("threshold", "Threshold", -80.0, -10.0, -50.0, "dB"),
                     log("release", "Release", 20.0, 1000.0, 150.0, "ms")], 0),
            |sr| Box::new(Gate::new(sr)),
        ),
        crate::fx::lofi::comp(),
        crate::fx::musical::autotune(),
        (
            info("pitch", "Pitch & Formant", Category::Voice,
                "High quality pitch shifter. Formants (the 'size' of the throat) can be kept, \
                 or shifted independently: lower formants = bigger creature, higher = smaller.",
                vec![p("pitch", "Pitch", -24.0, 24.0, 0.0, "st", Scale::Linear, 1),
                     p("formant", "Formant", -12.0, 12.0, 0.0, "st", Scale::Linear, 1),
                     p("keep", "Preserve formants", 0.0, 1.0, 1.0, "", Scale::Toggle, 0),
                     mix(100.0)], PITCH_N),
            |sr| Box::new(PitchFormant::new(sr)),
        ),
        (
            info("tape", "Tape Speed", Category::Voice,
                "Classic slowed-down / sped-up tape sound: pitch and formants move together. \
                 Below 1x sounds slow and huge, above 1x sounds fast and tiny. Very low latency.",
                vec![p("speed", "Speed", 0.5, 2.0, 0.75, "x", Scale::Log, 2),
                     lin("grain", "Grain", 20.0, 100.0, 50.0, "ms")], 0),
            |sr| Box::new(TapeSpeed::new(sr)),
        ),
        crate::fx::musical::harmonizer(),
        (
            info("octaver", "Octaver", Category::Voice,
                "Layers your voice with copies one or two octaves below and one octave above.",
                vec![lin("down2", "-2 octaves", 0.0, 100.0, 0.0, "%"),
                     lin("down1", "-1 octave", 0.0, 100.0, 70.0, "%"),
                     lin("up1", "+1 octave", 0.0, 100.0, 0.0, "%"),
                     lin("dry", "Original", 0.0, 100.0, 80.0, "%")], 0),
            |sr| Box::new(Octaver::new(sr)),
        ),
        (
            info("choir", "Choir / Legion", Category::Voice,
                "Turns you into a crowd: several slightly detuned copies of your voice. \
                 Great for hive minds, ghosts and 'we are legion' demons.",
                vec![p("voices", "Voices", 2.0, CHOIR_MAX as f32, 4.0, "", Scale::Int, 0),
                     lin("detune", "Detune", 0.0, 80.0, 20.0, "cents"),
                     mix(70.0)], 0),
            |sr| Box::new(Choir::new(sr)),
        ),
        crate::fx::creature::growl(),
        (
            info("robot", "Robot", Category::Voice,
                "Vocoder robot: your words are re-synthesised on a single buzzing note. \
                 Low notes = big mech, high notes = tiny droid.",
                vec![log("note", "Note", 40.0, 400.0, 110.0, "Hz"), mix(100.0)], XS_N),
            |sr| Box::new(CrossSynth::new(sr, Carrier::Robot { phase: 0.0 }, 1)),
        ),
        (
            info("whisper", "Whisper", Category::Voice,
                "Replaces your vocal cords with breath noise: a creepy whisper. \
                 Mix it partially for a raspy, breathy voice.",
                vec![mix(100.0)], XS_N),
            |sr| Box::new(CrossSynth::new(sr, Carrier::Noise(Rng::new(1_234_567)), 0)),
        ),
        (
            info("ringmod", "Ring Modulator", Category::Character,
                "Multiplies your voice with a tone. Around 30-50 Hz gives the classic metallic \
                 sci-fi alien/cyborg voice; higher values get bell-like and inhuman.",
                vec![log("freq", "Frequency", 10.0, 2000.0, 40.0, "Hz"), mix(100.0)], 0),
            |sr| Box::new(RingMod::new(sr)),
        ),
        crate::fx::scifi::freqshift(),
        crate::fx::creature::tube(),
        crate::fx::creature::vowel(),
        (
            info("distortion", "Distortion", Category::Character,
                "Grit and growl. Low drive adds raspiness, high drive turns you into a monster.",
                vec![lin("drive", "Drive", 0.0, 40.0, 15.0, "dB"),
                     log("tone", "Tone", 500.0, 12000.0, 4000.0, "Hz"),
                     mix(100.0)], 0),
            |sr| Box::new(Distortion::new(sr)),
        ),
        (
            info("bitcrush", "Bitcrusher", Category::Character,
                "Lo-fi digital destruction: fewer bits and a lower sample rate. 8-bit game \
                 characters, broken AIs, cursed radios.",
                vec![p("bits", "Bits", 2.0, 16.0, 6.0, "", Scale::Int, 0),
                     log("rate", "Sample rate", 1000.0, 48000.0, 8000.0, "Hz"),
                     mix(100.0)], 0),
            |sr| Box::new(Bitcrusher::new(sr)),
        ),
        (
            info("radio", "Radio / Phone", Category::Character,
                "Squeezes your voice through a tiny speaker: walkie-talkies, old phones, \
                 cockpit comms, megaphones. Add noise for static.",
                vec![log("low", "Low cut", 100.0, 1500.0, 400.0, "Hz"),
                     log("high", "High cut", 1500.0, 8000.0, 3200.0, "Hz"),
                     lin("drive", "Drive", 0.0, 30.0, 8.0, "dB"),
                     lin("noise", "Static", 0.0, 100.0, 15.0, "%")], 0),
            |sr| Box::new(Radio::new(sr)),
        ),
        crate::fx::lofi::wow(),
        crate::fx::lofi::vinyl(),
        (
            info("eq", "Equalizer", Category::Character,
                "Shape the tone: cut rumble, add bass for a radio-host voice, or cut highs \
                 to sound muffled, distant or underwater.",
                vec![log("lowcut", "Low cut", 20.0, 1000.0, 20.0, "Hz"),
                     p("bass", "Bass", -18.0, 18.0, 0.0, "dB", Scale::Linear, 1),
                     p("mid", "Mid", -18.0, 18.0, 0.0, "dB", Scale::Linear, 1),
                     log("midfreq", "Mid freq", 200.0, 5000.0, 1000.0, "Hz"),
                     p("treble", "Treble", -18.0, 18.0, 0.0, "dB", Scale::Linear, 1),
                     log("highcut", "High cut", 500.0, 20000.0, 20000.0, "Hz")], 0),
            |sr| Box::new(Equalizer::new(sr)),
        ),
        (
            info("chorus", "Chorus", Category::Modulation,
                "Thickens and shimmers the voice, like several people speaking in unison.",
                vec![p("rate", "Rate", 0.05, 5.0, 0.8, "Hz", Scale::Log, 2),
                     p("depth", "Depth", 0.0, 10.0, 3.0, "ms", Scale::Linear, 1),
                     mix(50.0)], 0),
            |sr| Box::new(Chorus::new(sr)),
        ),
        (
            info("flanger", "Flanger", Category::Modulation,
                "Jet-plane whoosh. With high feedback it becomes a metallic, robotic sweep.",
                vec![p("rate", "Rate", 0.05, 5.0, 0.25, "Hz", Scale::Log, 2),
                     lin("depth", "Depth", 0.0, 100.0, 70.0, "%"),
                     lin("feedback", "Feedback", -95.0, 95.0, 60.0, "%"),
                     mix(50.0)], 0),
            |sr| Box::new(Flanger::new(sr)),
        ),
        (
            info("phaser", "Phaser", Category::Modulation,
                "Swirling, sweeping notches. Subtle = dreamy, strong = otherworldly.",
                vec![p("rate", "Rate", 0.05, 5.0, 0.4, "Hz", Scale::Log, 2),
                     lin("depth", "Depth", 0.0, 100.0, 80.0, "%"),
                     lin("feedback", "Feedback", 0.0, 90.0, 50.0, "%"),
                     mix(50.0)], 0),
            |sr| Box::new(Phaser::new(sr)),
        ),
        crate::fx::scifi::autowah(),
        crate::fx::scifi::rotary(),
        (
            info("vibrato", "Vibrato", Category::Modulation,
                "Wobbles the pitch. Slow and deep = drunk or seasick, fast and shallow = \
                 nervous, elderly or a quavering ghost.",
                vec![p("rate", "Rate", 0.5, 12.0, 5.5, "Hz", Scale::Log, 1),
                     lin("depth", "Depth", 0.0, 100.0, 30.0, "cents")], 0),
            |sr| Box::new(Vibrato::new(sr)),
        ),
        (
            info("tremolo", "Tremolo", Category::Modulation,
                "Pulses the volume. Fast tremolo makes a fluttering insect or a broken \
                 transmission.",
                vec![p("rate", "Rate", 0.5, 30.0, 6.0, "Hz", Scale::Log, 1),
                     lin("depth", "Depth", 0.0, 100.0, 60.0, "%")], 0),
            |sr| Box::new(Tremolo::new(sr)),
        ),
        (
            info("stutter", "Glitch Stutter", Category::Modulation,
                "Randomly repeats tiny slices of your speech like a malfunctioning android \
                 or a corrupted hologram.",
                vec![lin("chance", "Chance", 0.0, 100.0, 25.0, "%"),
                     lin("slice", "Slice", 20.0, 250.0, 80.0, "ms"),
                     p("repeats", "Max repeats", 1.0, 8.0, 3.0, "", Scale::Int, 0)], 0),
            |sr| Box::new(Stutter::new(sr)),
        ),
        (
            info("reverse", "Reverse Speech", Category::Space,
                "Plays small chunks of your voice backwards. Demonic incantations, \
                 time-travellers and ghosts speaking from the other side.",
                vec![lin("chunk", "Chunk", 100.0, 800.0, 300.0, "ms"), mix(60.0)], 0),
            |sr| Box::new(Reverse::new(sr)),
        ),
        (
            info("echo", "Echo", Category::Space,
                "Repeating echoes: canyons, stadium announcers, voices in your head.",
                vec![log("time", "Time", 20.0, 1500.0, 300.0, "ms"),
                     lin("feedback", "Feedback", 0.0, 95.0, 40.0, "%"),
                     log("tone", "Tone", 500.0, 12000.0, 4000.0, "Hz"),
                     mix(35.0)], 0),
            |sr| Box::new(Echo::new(sr)),
        ),
        crate::fx::lofi::shimmer(),
        (
            info("reverb", "Reverb", Category::Space,
                "Puts you in a room: small for a cupboard, large for caves, cathedrals and \
                 throne rooms.",
                vec![lin("size", "Room size", 0.0, 100.0, 70.0, "%"),
                     lin("damping", "Damping", 0.0, 100.0, 40.0, "%"),
                     lin("predelay", "Pre-delay", 0.0, 200.0, 20.0, "ms"),
                     mix(30.0)], 0),
            |sr| Box::new(Reverb::new(sr)),
        ),
    ]
}

// ---------------------------------------------------------------- Noise gate
struct Gate {
    sr: f64,
    env: f32,
    gain: f32,
    hold: i32,
}
impl Gate {
    fn new(sr: f64) -> Self {
        Self { sr, env: 0.0, gain: 0.0, hold: 0 }
    }
}
impl Processor for Gate {
    fn reset(&mut self, _: &EffectControl) {
        self.env = 0.0;
        self.gain = 0.0;
        self.hold = 0;
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let thr = db_to_gain(c.get(0));
        let thr2 = thr * thr;
        let close2 = thr2 * 0.5; // 3 dB hysteresis
        let env_a = (-1.0 / (self.sr * 0.005) as f32).exp();
        let att = (-1.0 / (self.sr * 0.002) as f32).exp();
        let rel = (-1.0 / (self.sr * c.get(1) as f64 * 0.001) as f32).exp();
        let hold_samples = (self.sr * 0.06) as i32;
        for x in b.iter_mut() {
            let x2 = *x * *x;
            self.env = x2 + (self.env - x2) * env_a;
            if self.env > thr2 {
                self.hold = hold_samples;
            } else if self.env < close2 && self.hold > 0 {
                self.hold -= 1;
            }
            let target = if self.hold > 0 { 1.0 } else { 0.0 };
            let a = if target > self.gain { att } else { rel };
            self.gain = target + (self.gain - target) * a;
            *x *= self.gain;
        }
    }
}

// ------------------------------------------- Phase vocoder pitch + formant shifter
struct PvState {
    cep: CepstralEnvelope,
    lifter: usize,
    first: bool,
    last_phase: Vec<f32>,
    sum_phase: Vec<f32>,
    ana_mag: Vec<f32>,
    ana_freq: Vec<f32>,
    syn_mag: Vec<f32>,
    syn_freq: Vec<f32>,
    syn_max: Vec<f32>,
    log_env: Vec<f32>,
}

impl PvState {
    fn frame(&mut self, x: &mut [Complex], ratio: f32, fratio: f32) {
        const HALF: usize = PITCH_N / 2;
        let expct = TWO_PI * PITCH_HOP as f32 / PITCH_N as f32;
        let osamp = PITCH_N as f32 / PITCH_HOP as f32;
        for k in 0..=HALF {
            let mag = x[k].abs();
            let ph = x[k].arg();
            let mut d = ph - self.last_phase[k];
            self.last_phase[k] = ph;
            d -= k as f32 * expct;
            d -= TWO_PI * (d / TWO_PI).round();
            self.ana_freq[k] = k as f32 + d * osamp / TWO_PI;
            self.ana_mag[k] = mag;
            // Start synthesis phases at the analysis phases (minus this hop's advance)
            // so that at unity ratio the output is phase-coherent with the input.
            if self.first {
                self.sum_phase[k] = ph - self.ana_freq[k] * expct;
            }
        }
        self.first = false;
        self.cep.compute(&self.ana_mag, &mut self.log_env, self.lifter);
        self.syn_mag.fill(0.0);
        self.syn_freq.fill(0.0);
        self.syn_max.fill(0.0);
        for k in 0..=HALF {
            let j = (k as f32 * ratio + 0.5) as usize;
            if j > HALF {
                break;
            }
            let fine = self.ana_mag[k] / self.log_env[k].exp();
            self.syn_mag[j] += fine;
            if fine > self.syn_max[j] {
                self.syn_max[j] = fine;
                self.syn_freq[j] = self.ana_freq[k] * ratio;
            }
        }
        let inv_f = 1.0 / fratio;
        let ein: f32 = self.ana_mag.iter().map(|m| m * m).sum();
        let mut eout = 0.0f32;
        for j in 0..=HALF {
            let src = j as f32 * inv_f;
            let le = if src >= HALF as f32 {
                self.log_env[HALF] - 4.0 // beyond Nyquist of the source: fade out
            } else {
                let i0 = src as usize;
                let f = src - i0 as f32;
                self.log_env[i0] + (self.log_env[i0 + 1] - self.log_env[i0]) * f
            };
            let mag = self.syn_mag[j] * le.exp();
            eout += mag * mag;
            let sp = &mut self.sum_phase[j];
            *sp += self.syn_freq[j] * expct;
            *sp -= TWO_PI * (*sp / TWO_PI).floor();
            x[j] = Complex::polar(mag, *sp);
        }
        // Keep loudness constant regardless of shift amount.
        let g = clampf(((ein + 1e-12) / (eout + 1e-12)).sqrt(), 0.25, 4.0);
        for v in x.iter_mut().take(HALF + 1) {
            *v *= g;
        }
    }
}

struct PitchFormant {
    sr: f64,
    stft: Stft,
    pv: PvState,
    dry: DelayLine,
    mix: Smoother,
}
impl PitchFormant {
    fn new(sr: f64) -> Self {
        let h = PITCH_N / 2 + 1;
        Self {
            sr,
            stft: Stft::new(PITCH_N, PITCH_HOP),
            pv: PvState {
                cep: CepstralEnvelope::new(PITCH_N),
                lifter: 16.max((sr / 650.0) as usize),
                first: true,
                last_phase: vec![0.0; h],
                sum_phase: vec![0.0; h],
                ana_mag: vec![0.0; h],
                ana_freq: vec![0.0; h],
                syn_mag: vec![0.0; h],
                syn_freq: vec![0.0; h],
                syn_max: vec![0.0; h],
                log_env: vec![0.0; h],
            },
            dry: DelayLine::new(PITCH_N + 8),
            mix: Smoother::default(),
        }
    }
}
impl Processor for PitchFormant {
    fn reset(&mut self, c: &EffectControl) {
        self.stft.reset();
        self.dry.reset();
        self.pv.last_phase.fill(0.0);
        self.pv.sum_phase.fill(0.0);
        self.pv.first = true;
        self.mix.init(self.sr, 20.0, c.get(3) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let ratio = semitones_to_ratio(c.get(0));
        let fshift = semitones_to_ratio(c.get(1));
        let fratio = (if c.get(2) > 0.5 { 1.0 } else { ratio }) * fshift;
        let target = c.get(3) * 0.01;
        for x in b.iter_mut() {
            let xin = *x;
            self.dry.push(xin);
            let pv = &mut self.pv;
            let wet = self.stft.process_sample(xin, &mut |s| pv.frame(s, ratio, fratio));
            let m = self.mix.next(target);
            *x = wet * m + self.dry.tap(PITCH_N + 1) * (1.0 - m);
        }
    }
}

// -------------------------------------------------------------- Tape speed
struct TapeSpeed {
    gs: GrainShifter,
}
impl TapeSpeed {
    fn new(sr: f64) -> Self {
        Self { gs: GrainShifter::new(sr, 100.0) }
    }
}
impl Processor for TapeSpeed {
    fn reset(&mut self, _: &EffectControl) {
        self.gs.reset();
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        self.gs.set_ratio(c.get(0));
        self.gs.set_window_ms(c.get(1));
        for x in b.iter_mut() {
            *x = self.gs.process(*x);
        }
    }
}

// -------------------------------------------------------------- Octaver
struct Octaver {
    sr: f64,
    gs: [GrainShifter; 3],
    lv: [Smoother; 4],
}
impl Octaver {
    fn new(sr: f64) -> Self {
        let mut gs = [GrainShifter::new(sr, 70.0), GrainShifter::new(sr, 70.0), GrainShifter::new(sr, 70.0)];
        gs[0].set_ratio(0.25);
        gs[0].set_window_ms(70.0);
        gs[1].set_ratio(0.5);
        gs[1].set_window_ms(55.0);
        gs[2].set_ratio(2.0);
        gs[2].set_window_ms(30.0);
        Self { sr, gs, lv: [Smoother::default(); 4] }
    }
}
impl Processor for Octaver {
    fn reset(&mut self, c: &EffectControl) {
        for g in &mut self.gs {
            g.reset();
        }
        for (i, l) in self.lv.iter_mut().enumerate() {
            l.init(self.sr, 20.0, c.get(i) * 0.01);
        }
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let t = [c.get(0) * 0.01, c.get(1) * 0.01, c.get(2) * 0.01, c.get(3) * 0.01];
        for x in b.iter_mut() {
            let xin = *x;
            let mut y = 0.0;
            for v in 0..3 {
                let g = self.lv[v].next(t[v]);
                y += self.gs[v].process(xin) * g;
            }
            *x = y + xin * self.lv[3].next(t[3]);
        }
    }
}

// -------------------------------------------------------------- Choir / legion
const CHOIR_MAX: usize = 8;
struct Choir {
    sr: f64,
    gs: Vec<GrainShifter>,
    lfo: [Lfo; CHOIR_MAX],
    mix: Smoother,
}
impl Choir {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            gs: (0..CHOIR_MAX).map(|_| GrainShifter::new(sr, 60.0)).collect(),
            lfo: [Lfo::default(); CHOIR_MAX],
            mix: Smoother::default(),
        }
    }
}
impl Processor for Choir {
    fn reset(&mut self, c: &EffectControl) {
        for v in 0..CHOIR_MAX {
            self.gs[v].reset();
            self.gs[v].set_window_ms(32.0 + 4.0 * v as f32);
            self.gs[v].set_phase(v as f32 * 0.37);
            self.lfo[v].phase = v as f32 * 0.29;
        }
        self.mix.init(self.sr, 20.0, c.get(2) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let voices = (c.get(0) as usize).clamp(1, CHOIR_MAX);
        let det = c.get(1);
        let block_rate = self.sr / b.len().max(1) as f64;
        for v in 0..voices {
            let spread = if voices > 1 { (v as f32 / (voices - 1) as f32) * 2.0 - 1.0 } else { 0.0 };
            let wob = self.lfo[v].next(block_rate, 0.11 + 0.07 * v as f32);
            let cents = det * (spread + 0.35 * wob);
            self.gs[v].set_ratio(2f32.powf(cents / 1200.0));
        }
        let norm = 1.0 / (voices as f32).sqrt();
        let target = c.get(2) * 0.01;
        for x in b.iter_mut() {
            let mut y = 0.0;
            for g in &mut self.gs[..voices] {
                y += g.process(*x);
            }
            let m = self.mix.next(target);
            *x = *x * (1.0 - m) + y * norm * m;
        }
    }
}

// --------------------------------------- Cross-synthesis vocoder (robot / whisper)
enum Carrier {
    Robot { phase: f32 },
    Noise(Rng),
}

struct XsState {
    cep: CepstralEnvelope,
    lifter: usize,
    mag: Vec<f32>,
    log_env: Vec<f32>,
}
impl XsState {
    fn frame(&mut self, x: &mut [Complex], c: &mut [Complex]) {
        const HALF: usize = XS_N / 2;
        let mut ev = 0.0f32;
        for k in 0..=HALF {
            self.mag[k] = x[k].abs();
            ev += self.mag[k] * self.mag[k];
        }
        self.cep.compute(&self.mag, &mut self.log_env, self.lifter);
        let mut eo = 0.0f32;
        for k in 0..=HALF {
            x[k] = c[k] * self.log_env[k].exp();
            eo += x[k].norm();
        }
        let g = (ev / (eo + 1e-12)).sqrt();
        for v in x.iter_mut().take(HALF + 1) {
            *v *= g;
        }
    }
}

struct CrossSynth {
    sr: f64,
    stft: Stft,
    st: XsState,
    dry: DelayLine,
    mix: Smoother,
    carrier: Carrier,
    mix_idx: usize,
}
impl CrossSynth {
    fn new(sr: f64, carrier: Carrier, mix_idx: usize) -> Self {
        let h = XS_N / 2 + 1;
        Self {
            sr,
            stft: Stft::new(XS_N, XS_HOP),
            st: XsState {
                cep: CepstralEnvelope::new(XS_N),
                lifter: 12.max((sr / 800.0) as usize),
                mag: vec![0.0; h],
                log_env: vec![0.0; h],
            },
            dry: DelayLine::new(XS_N + 8),
            mix: Smoother::default(),
            carrier,
            mix_idx,
        }
    }
    #[inline]
    fn carrier_sample(&mut self, c: &EffectControl) -> f32 {
        match &mut self.carrier {
            Carrier::Robot { phase } => {
                // Band-limited impulse train (flat harmonic spectrum).
                let f0 = c.get(0);
                let m = 2 * (self.sr as f32 * 0.45 / f0) as i32 + 1;
                let s = (PI * *phase).sin();
                let y = if s.abs() < 1e-5 { 1.0 } else { (PI * m as f32 * *phase).sin() / (m as f32 * s) };
                *phase += f0 / self.sr as f32;
                if *phase >= 1.0 {
                    *phase -= 1.0;
                }
                y
            }
            Carrier::Noise(rng) => rng.bi(),
        }
    }
}
impl Processor for CrossSynth {
    fn reset(&mut self, c: &EffectControl) {
        self.stft.reset();
        self.dry.reset();
        if let Carrier::Robot { phase } = &mut self.carrier {
            *phase = 0.0;
        }
        self.mix.init(self.sr, 20.0, c.get(self.mix_idx) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let target = c.get(self.mix_idx) * 0.01;
        for x in b.iter_mut() {
            let xin = *x;
            self.dry.push(xin);
            let car = self.carrier_sample(c);
            let st = &mut self.st;
            let wet = self.stft.process_sample2(xin, car, &mut |s, cs| st.frame(s, cs));
            let m = self.mix.next(target);
            *x = wet * m + self.dry.tap(XS_N + 1) * (1.0 - m);
        }
    }
}

// -------------------------------------------------------------- Ring modulator
struct RingMod {
    sr: f64,
    lfo: Lfo,
    mix: Smoother,
}
impl RingMod {
    fn new(sr: f64) -> Self {
        Self { sr, lfo: Lfo::default(), mix: Smoother::default() }
    }
}
impl Processor for RingMod {
    fn reset(&mut self, c: &EffectControl) {
        self.mix.init(self.sr, 20.0, c.get(1) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let (f, target) = (c.get(0), c.get(1) * 0.01);
        for x in b.iter_mut() {
            let car = self.lfo.next(self.sr, f);
            let m = self.mix.next(target);
            *x = *x * (1.0 - m) + *x * car * m * 1.4;
        }
    }
}

// -------------------------------------------------------------- Distortion
struct Distortion {
    sr: f64,
    hp: Biquad,
    lp: Biquad,
    last_tone: f32,
    in_env: f32,
    out_env: f32,
    mix: Smoother,
    drive: Smoother,
}
impl Distortion {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            hp: Biquad::default(),
            lp: Biquad::default(),
            last_tone: -1.0,
            in_env: 0.0,
            out_env: 0.0,
            mix: Smoother::default(),
            drive: Smoother::default(),
        }
    }
}
impl Processor for Distortion {
    fn reset(&mut self, c: &EffectControl) {
        self.hp.set(BiquadType::HighPass, self.sr, 90.0, 0.7, 0.0);
        self.hp.reset();
        self.lp.reset();
        self.last_tone = -1.0;
        self.in_env = 0.0;
        self.out_env = 0.0;
        self.mix.init(self.sr, 20.0, c.get(2) * 0.01);
        self.drive.init(self.sr, 30.0, db_to_gain(c.get(0)));
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        if c.get(1) != self.last_tone {
            self.last_tone = c.get(1);
            self.lp.set(BiquadType::LowPass, self.sr, self.last_tone, 0.7, 0.0);
        }
        let env_a = (-1.0 / (self.sr * 0.08) as f32).exp();
        let drive_t = db_to_gain(c.get(0));
        let mix_t = c.get(2) * 0.01;
        const BIAS: f32 = 0.15;
        for s in b.iter_mut() {
            let g = self.drive.next(drive_t);
            let x = self.hp.process(*s);
            let mut y = (x * g + BIAS).tanh() - BIAS.tanh();
            y = self.lp.process(y);
            // automatic loudness matching (slow RMS followers on input and output)
            self.in_env = x * x + (self.in_env - x * x) * env_a;
            self.out_env = y * y + (self.out_env - y * y) * env_a;
            y *= clampf(((self.in_env + 1e-9) / (self.out_env + 1e-9)).sqrt(), 0.05, 2.0);
            let m = self.mix.next(mix_t);
            *s = *s * (1.0 - m) + y * m;
        }
    }
}

// -------------------------------------------------------------- Bitcrusher
struct Bitcrusher {
    sr: f64,
    acc: f32,
    hold: f32,
    env: f32,
}
impl Bitcrusher {
    fn new(sr: f64) -> Self {
        Self { sr, acc: 1.0, hold: 0.0, env: 0.05 }
    }
}
impl Processor for Bitcrusher {
    fn reset(&mut self, _: &EffectControl) {
        self.acc = 1.0;
        self.hold = 0.0;
        self.env = 0.05;
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let levels = 2f32.powf(c.get(0) - 1.0);
        let step = (c.get(1) / self.sr as f32).min(1.0);
        let m = c.get(2) * 0.01;
        let rel = (-1.0 / (self.sr * 0.3) as f32).exp();
        for x in b.iter_mut() {
            // Quantise relative to the recent peak level so the effect is audible on
            // quiet microphones too (a fixed-scale crusher would just output silence).
            let a = x.abs();
            self.env = if a > self.env { a } else { a + (self.env - a) * rel };
            self.acc += step;
            if self.acc >= 1.0 {
                self.acc -= 1.0;
                let sc = self.env.max(0.01);
                self.hold = (clampf(*x / sc, -1.0, 1.0) * levels).round() / levels * sc;
            }
            *x = *x * (1.0 - m) + self.hold * m;
        }
    }
}

// -------------------------------------------------------------- Radio / telephone
struct Radio {
    sr: f64,
    f: [Biquad; 5],
    last_low: f32,
    last_high: f32,
    env: f32,
    noise_lp: OnePoleLp,
    rng: Rng,
}
impl Radio {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            f: [Biquad::default(); 5],
            last_low: -1.0,
            last_high: -1.0,
            env: 0.0,
            noise_lp: OnePoleLp::default(),
            rng: Rng::new(777),
        }
    }
}
impl Processor for Radio {
    fn reset(&mut self, _: &EffectControl) {
        for f in &mut self.f {
            f.reset();
        }
        self.last_low = -1.0;
        self.last_high = -1.0;
        self.noise_lp.set(self.sr, 5000.0);
        self.noise_lp.reset();
        self.env = 0.0;
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        if c.get(0) != self.last_low || c.get(1) != self.last_high {
            self.last_low = c.get(0);
            self.last_high = c.get(1);
            let (lo, hi, sr) = (self.last_low, self.last_high, self.sr);
            self.f[0].set(BiquadType::HighPass, sr, lo, 0.8, 0.0);
            self.f[1].set(BiquadType::HighPass, sr, lo, 1.2, 0.0);
            self.f[2].set(BiquadType::LowPass, sr, hi, 0.8, 0.0);
            self.f[3].set(BiquadType::LowPass, sr, hi, 1.2, 0.0);
            self.f[4].set(BiquadType::Peak, sr, (lo * hi).sqrt(), 1.0, 3.0);
        }
        let g = db_to_gain(c.get(2));
        let noise = c.get(3) * 0.01;
        let env_a = (-1.0 / (self.sr * 0.05) as f32).exp();
        for s in b.iter_mut() {
            let mut x = *s;
            self.env = x.abs() + (self.env - x.abs()) * env_a;
            x = self.f[0].process(x);
            x = self.f[1].process(x);
            x = self.f[4].process(x);
            x = (x * g).tanh() / g.sqrt().max(1.0);
            // static: steady hiss plus crackle, slightly louder while talking (squelch)
            let mut hiss = self.noise_lp.process(self.rng.bi()) * (0.004 + 0.05 * (self.env * 4.0).min(1.0));
            if self.rng.uni() < 0.0004 {
                hiss += self.rng.bi() * 0.25;
            }
            x += hiss * noise;
            x = self.f[2].process(x);
            x = self.f[3].process(x);
            *s = x * 0.7;
        }
    }
}

// -------------------------------------------------------------- Equalizer
struct Equalizer {
    sr: f64,
    f: [Biquad; 5],
    cache: [f32; 6],
}
impl Equalizer {
    fn new(sr: f64) -> Self {
        Self { sr, f: [Biquad::default(); 5], cache: [-12345.0; 6] }
    }
}
impl Processor for Equalizer {
    fn reset(&mut self, _: &EffectControl) {
        for f in &mut self.f {
            f.reset();
        }
        self.cache = [-12345.0; 6];
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let mut dirty = false;
        for (i, k) in self.cache.iter_mut().enumerate() {
            if *k != c.get(i) {
                *k = c.get(i);
                dirty = true;
            }
        }
        let (sr, k) = (self.sr, self.cache);
        if dirty {
            self.f[0].set(BiquadType::HighPass, sr, k[0], 0.707, 0.0);
            self.f[1].set(BiquadType::LowShelf, sr, 150.0, 0.707, k[1]);
            self.f[2].set(BiquadType::Peak, sr, k[3], 0.9, k[2]);
            self.f[3].set(BiquadType::HighShelf, sr, 4000.0, 0.707, k[4]);
            self.f[4].set(BiquadType::LowPass, sr, k[5].min(sr as f32 * 0.45), 0.707, 0.0);
        }
        let lc = k[0] > 21.0;
        let hc = k[5] < 19900.0;
        for s in b.iter_mut() {
            let mut x = *s;
            if lc {
                x = self.f[0].process(x);
            }
            x = self.f[1].process(x);
            x = self.f[2].process(x);
            x = self.f[3].process(x);
            if hc {
                x = self.f[4].process(x);
            }
            *s = x;
        }
    }
}

// -------------------------------------------------------------- Chorus
struct Chorus {
    sr: f64,
    dl: DelayLine,
    lfo: Lfo,
    mix: Smoother,
}
impl Chorus {
    fn new(sr: f64) -> Self {
        Self { sr, dl: DelayLine::new((sr * 0.05) as usize), lfo: Lfo::default(), mix: Smoother::default() }
    }
}
impl Processor for Chorus {
    fn reset(&mut self, c: &EffectControl) {
        self.dl.reset();
        self.mix.init(self.sr, 20.0, c.get(2) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        const BASE: [f32; 3] = [0.012, 0.017, 0.022];
        let srf = self.sr as f32;
        let depth = c.get(1) * 0.001 * srf;
        let (rate, target) = (c.get(0), c.get(2) * 0.01);
        for x in b.iter_mut() {
            self.dl.push(*x);
            let l0 = self.lfo.next(self.sr, rate);
            let ph = self.lfo.phase;
            let mut y = 0.0;
            for (v, base) in BASE.iter().enumerate() {
                let l = if v == 0 { l0 } else { (TWO_PI * (ph + v as f32 / 3.0)).sin() };
                y += self.dl.read(base * srf + depth * 0.5 * (1.0 + l));
            }
            let m = self.mix.next(target);
            *x = *x * (1.0 - m * 0.5) + y * (m / 3.0) * 1.5;
        }
    }
}

// -------------------------------------------------------------- Flanger
struct Flanger {
    sr: f64,
    dl: DelayLine,
    lfo: Lfo,
    fb: f32,
}
impl Flanger {
    fn new(sr: f64) -> Self {
        Self { sr, dl: DelayLine::new((sr * 0.02) as usize), lfo: Lfo::default(), fb: 0.0 }
    }
}
impl Processor for Flanger {
    fn reset(&mut self, _: &EffectControl) {
        self.dl.reset();
        self.fb = 0.0;
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let srf = self.sr as f32;
        let base = 0.0005 * srf;
        let depth = c.get(1) * 0.01 * 0.005 * srf;
        let fbk = c.get(2) * 0.01;
        let m = c.get(3) * 0.01;
        let rate = c.get(0);
        for x in b.iter_mut() {
            let l = self.lfo.next(self.sr, rate);
            self.dl.push(*x + self.fb * fbk);
            let y = self.dl.read(base + depth * 0.5 * (1.0 + l));
            self.fb = y;
            *x = *x * (1.0 - m * 0.5) + y * m * 0.5;
        }
    }
}

// -------------------------------------------------------------- Phaser
struct Phaser {
    sr: f64,
    z: [f32; 6],
    fb: f32,
    lfo: Lfo,
}
impl Phaser {
    fn new(sr: f64) -> Self {
        Self { sr, z: [0.0; 6], fb: 0.0, lfo: Lfo::default() }
    }
}
impl Processor for Phaser {
    fn reset(&mut self, _: &EffectControl) {
        self.z = [0.0; 6];
        self.fb = 0.0;
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let depth = c.get(1) * 0.01;
        let fbk = c.get(2) * 0.01;
        let m = c.get(3) * 0.01;
        let rate = c.get(0);
        for s in b.iter_mut() {
            let l = 0.5 * (1.0 + self.lfo.next(self.sr, rate));
            let f = 200.0 * 12f32.powf(l * depth); // 200 Hz .. 2.4 kHz
            let t = (PI * f / self.sr as f32).tan();
            let a = (t - 1.0) / (t + 1.0);
            let mut x = *s + self.fb * fbk;
            for z in &mut self.z {
                let y = a * x + *z;
                *z = x - a * y;
                x = y;
            }
            self.fb = x;
            *s = *s * (1.0 - m * 0.5) + x * m * 0.5;
        }
    }
}

// -------------------------------------------------------------- Vibrato
struct Vibrato {
    sr: f64,
    dl: DelayLine,
    lfo: Lfo,
    amp: Smoother,
}
impl Vibrato {
    fn new(sr: f64) -> Self {
        Self { sr, dl: DelayLine::new((sr * 0.06) as usize), lfo: Lfo::default(), amp: Smoother::default() }
    }
}
impl Processor for Vibrato {
    fn reset(&mut self, _: &EffectControl) {
        self.dl.reset();
        self.amp.init(self.sr, 50.0, 0.0);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let rate = c.get(0);
        let dev = 2f32.powf(c.get(1) / 1200.0) - 1.0;
        let srf = self.sr as f32;
        let target = (dev * srf / (TWO_PI * rate)).min(srf * 0.025);
        for x in b.iter_mut() {
            self.dl.push(*x);
            let a = self.amp.next(target);
            *x = self.dl.read(2.0 + a + a * self.lfo.next(self.sr, rate));
        }
    }
}

// -------------------------------------------------------------- Tremolo
struct Tremolo {
    sr: f64,
    lfo: Lfo,
}
impl Tremolo {
    fn new(sr: f64) -> Self {
        Self { sr, lfo: Lfo::default() }
    }
}
impl Processor for Tremolo {
    fn reset(&mut self, _: &EffectControl) {}
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let d = c.get(1) * 0.01;
        let rate = c.get(0);
        for x in b.iter_mut() {
            let l = 0.5 * (1.0 + self.lfo.next(self.sr, rate));
            *x *= 1.0 - d * l;
        }
    }
}

// -------------------------------------------------------------- Stutter / glitch
struct Stutter {
    sr: f64,
    hist: DelayLine,
    slice: Vec<f32>,
    pos: usize,
    slice_len: usize,
    repeats_left: u32,
    rng: Rng,
}
impl Stutter {
    fn new(sr: f64) -> Self {
        Self {
            sr,
            hist: DelayLine::new((sr * 0.3) as usize),
            slice: vec![0.0; (sr * 0.26) as usize],
            pos: 0,
            slice_len: 0,
            repeats_left: 0,
            rng: Rng::new(4242),
        }
    }
}
impl Processor for Stutter {
    fn reset(&mut self, _: &EffectControl) {
        self.hist.reset();
        self.pos = 0;
        self.repeats_left = 0;
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let len = 64.max((c.get(1) * 0.001 * self.sr as f32) as usize).min(self.slice.len());
        let fade = (len / 4).min((self.sr * 0.003) as usize).max(1);
        let chance = c.get(0) * 0.01;
        let max_rep = c.get(2);
        for x in b.iter_mut() {
            self.hist.push(*x);
            if self.pos >= self.slice_len {
                self.pos = 0;
                if self.repeats_left > 0 {
                    self.repeats_left -= 1;
                }
                if self.repeats_left == 0 && self.rng.uni() < chance {
                    self.slice_len = len;
                    for k in 0..len {
                        self.slice[k] = self.hist.tap(len - k);
                    }
                    self.repeats_left = 1 + (self.rng.uni() * max_rep) as u32;
                } else if self.repeats_left == 0 {
                    self.slice_len = len;
                }
            }
            if self.repeats_left > 0 {
                let mut g = 1.0;
                if self.pos < fade {
                    g = self.pos as f32 / fade as f32;
                } else if self.pos > self.slice_len - fade {
                    g = (self.slice_len - self.pos) as f32 / fade as f32;
                }
                *x = self.slice[self.pos] * g;
            }
            self.pos += 1;
        }
    }
}

// -------------------------------------------------------------- Reverse
struct Reverse {
    sr: f64,
    gs: GrainShifter,
    mix: Smoother,
}
impl Reverse {
    fn new(sr: f64) -> Self {
        Self { sr, gs: GrainShifter::new(sr, 820.0), mix: Smoother::default() }
    }
}
impl Processor for Reverse {
    fn reset(&mut self, c: &EffectControl) {
        self.gs.reset();
        self.gs.set_ratio(-1.0);
        self.mix.init(self.sr, 20.0, c.get(1) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        self.gs.set_window_ms(c.get(0));
        let target = c.get(1) * 0.01;
        for x in b.iter_mut() {
            let y = self.gs.process(*x);
            let m = self.mix.next(target);
            *x = *x * (1.0 - m) + y * m;
        }
    }
}

// -------------------------------------------------------------- Echo
struct Echo {
    sr: f64,
    dl: DelayLine,
    lp: OnePoleLp,
    time: Smoother,
}
impl Echo {
    fn new(sr: f64) -> Self {
        Self { sr, dl: DelayLine::new((sr * 1.6) as usize), lp: OnePoleLp::default(), time: Smoother::default() }
    }
}
impl Processor for Echo {
    fn reset(&mut self, c: &EffectControl) {
        self.dl.reset();
        self.lp.reset();
        self.time.init(self.sr, 120.0, c.get(0) * 0.001 * self.sr as f32);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        self.lp.set(self.sr, c.get(2));
        let fb = c.get(1) * 0.01;
        let m = c.get(3) * 0.01;
        let target = c.get(0) * 0.001 * self.sr as f32;
        for x in b.iter_mut() {
            let d = self.time.next(target);
            let y = self.dl.read(d);
            let f = self.lp.process(y);
            self.dl.push(*x + f * fb);
            *x += y * m;
        }
    }
}

// -------------------------------------------------------------- Reverb (Freeverb-style)
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const APS: [usize; 4] = [556, 441, 341, 225];

struct Reverb {
    sr: f64,
    comb: Vec<Vec<f32>>,
    ap: Vec<Vec<f32>>,
    comb_idx: [usize; 8],
    ap_idx: [usize; 4],
    store: [f32; 8],
    pre: DelayLine,
    mix: Smoother,
}
impl Reverb {
    fn new(sr: f64) -> Self {
        let s = sr / 44100.0;
        Self {
            sr,
            comb: COMBS.iter().map(|&n| vec![0.0; (n as f64 * s) as usize + 1]).collect(),
            ap: APS.iter().map(|&n| vec![0.0; (n as f64 * s) as usize + 1]).collect(),
            comb_idx: [0; 8],
            ap_idx: [0; 4],
            store: [0.0; 8],
            pre: DelayLine::new((sr * 0.21) as usize),
            mix: Smoother::default(),
        }
    }
}
impl Processor for Reverb {
    fn reset(&mut self, c: &EffectControl) {
        for v in self.comb.iter_mut().chain(self.ap.iter_mut()) {
            v.fill(0.0);
        }
        self.comb_idx = [0; 8];
        self.ap_idx = [0; 4];
        self.store = [0.0; 8];
        self.pre.reset();
        self.mix.init(self.sr, 20.0, c.get(3) * 0.01);
    }
    fn process(&mut self, b: &mut [f32], c: &EffectControl) {
        let room = 0.7 + 0.28 * c.get(0) * 0.01;
        let damp = c.get(1) * 0.01 * 0.4;
        let pd = (c.get(2) * 0.001 * self.sr as f32).max(1.0);
        let target = c.get(3) * 0.01;
        for x in b.iter_mut() {
            self.pre.push(*x);
            let input = self.pre.read(pd) * 0.015;
            let mut out = 0.0;
            for ci in 0..8 {
                let buf = &mut self.comb[ci];
                let idx = &mut self.comb_idx[ci];
                let y = buf[*idx];
                self.store[ci] = y * (1.0 - damp) + self.store[ci] * damp;
                buf[*idx] = input + self.store[ci] * room;
                *idx += 1;
                if *idx >= buf.len() {
                    *idx = 0;
                }
                out += y;
            }
            for ai in 0..4 {
                let buf = &mut self.ap[ai];
                let idx = &mut self.ap_idx[ai];
                let bo = buf[*idx];
                buf[*idx] = out + bo * 0.5;
                out = bo - out;
                *idx += 1;
                if *idx >= buf.len() {
                    *idx = 0;
                }
            }
            let m = self.mix.next(target);
            *x = *x * (1.0 - m * 0.5) + out * 3.0 * m;
        }
    }
}
