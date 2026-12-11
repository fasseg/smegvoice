//! Voice presets.

use std::sync::OnceLock;

use crate::chain::ChainControl;
use crate::effect::Category;

#[derive(Clone, Debug, PartialEq)]
pub struct PresetEffect {
    pub id: String,
    /// Unlisted parameters use their defaults.
    pub params: Vec<(String, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    /// Theme group of built-in voices (see [`GROUPS`]); empty for user voices.
    pub group: String,
    pub description: String,
    /// Listed effects are enabled, all others disabled.
    pub effects: Vec<PresetEffect>,
}

type Spec = &'static [(&'static str, &'static [(&'static str, f32)])];

fn p(name: &str, description: &str, effects: Spec) -> Preset {
    Preset {
        name: name.to_string(),
        group: String::new(),
        description: description.to_string(),
        effects: effects
            .iter()
            .map(|(id, params)| PresetEffect {
                id: id.to_string(),
                params: params.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            })
            .collect(),
    }
}

/// Theme groups of the built-in voices, in display order.
pub const GROUPS: [&str; 7] = ["Natural", "Fantasy", "Horror", "Sci-Fi & Robots", "Radio & Comms", "Places", "Fun & Music"];

fn group(name: &str, mut presets: Vec<Preset>) -> Vec<Preset> {
    for p in &mut presets {
        p.group = name.to_string();
    }
    presets
}

pub fn builtin_presets() -> &'static [Preset] {
    static PRESETS: OnceLock<Vec<Preset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        let mut v = Vec::new();
        v.extend(group("Natural", vec![
            p("Clean", "Your normal voice (only the noise gate, if enabled).", &[]),
            p("Deeper Voice", "A natural-sounding lower, more masculine voice.", &[("pitch", &[("pitch", -4.0), ("formant", -2.5)])]),
            p("Higher Voice", "A natural-sounding higher, more feminine voice.", &[("pitch", &[("pitch", 5.0), ("formant", 2.5)])]),
            p("Child", "Small and young.", &[("pitch", &[("pitch", 7.0), ("formant", 4.5)])]),
            p("Elder", "Frail, shaky and thin.", &[("pitch", &[("pitch", 1.0)]), ("vibrato", &[("rate", 7.0), ("depth", 22.0)]), ("eq", &[("lowcut", 180.0), ("mid", 3.0), ("midfreq", 2000.0)])]),
            p("Pitch Corrected", "Your own voice, gently nudged in tune.", &[("autotune", &[("scale", 0.0), ("retune", 120.0), ("mix", 100.0)])]),
            p("Gramophone Narrator", "Crackly old newsreel narration.", &[("radio", &[("low", 250.0), ("high", 4500.0), ("drive", 4.0), ("noise", 0.0)]), ("vinyl", &[("crackle", 55.0), ("hiss", 25.0), ("hum", 10.0)]), ("wow", &[("wow", 25.0), ("flutter", 15.0), ("drift", 10.0)])]),
        ]));
        v.extend(group("Fantasy", vec![
            p("Giant", "Huge, slow-moving and resonant.", &[("pitch", &[("pitch", -7.0), ("formant", -5.0)]), ("reverb", &[("size", 80.0), ("mix", 20.0)])]),
            p("Dragon", "Ancient, enormous and fiery.", &[("pitch", &[("pitch", -12.0), ("formant", -6.0)]), ("distortion", &[("drive", 20.0), ("tone", 3000.0), ("mix", 55.0)]), ("reverb", &[("size", 90.0), ("mix", 25.0)])]),
            p("Orc", "Brutish, gravelly warrior.", &[("pitch", &[("pitch", -4.0), ("formant", -4.0)]), ("distortion", &[("drive", 18.0), ("tone", 2500.0), ("mix", 60.0)]), ("eq", &[("bass", 4.0)])]),
            p("Cave Troll", "Massive, slow and echoing from the depths.", &[("pitch", &[("pitch", -9.0), ("formant", -6.0)]), ("distortion", &[("drive", 8.0), ("mix", 30.0)]), ("reverb", &[("size", 85.0), ("damping", 30.0), ("predelay", 40.0), ("mix", 35.0)])]),
            p("Goblin", "Small, nasal and nasty.", &[("pitch", &[("pitch", 5.0), ("formant", 5.0)]), ("distortion", &[("drive", 8.0), ("mix", 40.0)]), ("eq", &[("mid", 6.0), ("midfreq", 1800.0)])]),
            p("Fairy", "Tiny, sparkly and magical.", &[("pitch", &[("pitch", 7.0), ("formant", 4.0)]), ("chorus", &[("mix", 40.0)]), ("reverb", &[("size", 50.0), ("mix", 25.0)])]),
            p("Wizard", "Wise, old and powerful.", &[("pitch", &[("pitch", -2.0), ("formant", -1.0)]), ("vibrato", &[("rate", 6.0), ("depth", 12.0)]), ("eq", &[("bass", 3.0)]), ("reverb", &[("size", 75.0), ("mix", 25.0)])]),
            p("Elf", "Graceful, airy and ageless.", &[("pitch", &[("pitch", 2.0), ("formant", 2.0)]), ("chorus", &[("rate", 0.4), ("depth", 2.0), ("mix", 25.0)]), ("shimmer", &[("size", 60.0), ("shimmer", 30.0), ("mix", 15.0)])]),
            p("Dwarf", "Stout, gruff and from the mountain halls.", &[("pitch", &[("pitch", -2.0), ("formant", -3.5)]), ("growl", &[("amount", 25.0), ("roughness", 25.0), ("sub", 0.0), ("mix", 60.0)]), ("eq", &[("bass", 4.0), ("mid", 3.0), ("midfreq", 900.0)]), ("reverb", &[("size", 45.0), ("mix", 12.0)])]),
            p("Gnome", "Tiny, quick and tinkering.", &[("pitch", &[("pitch", 6.0), ("formant", 6.0)]), ("eq", &[("mid", 4.0), ("midfreq", 2500.0)])]),
            p("Imp", "Small, cackling troublemaker.", &[("pitch", &[("pitch", 8.0), ("formant", 3.0)]), ("growl", &[("amount", 30.0), ("roughness", 60.0), ("sub", 0.0), ("mix", 60.0)]), ("distortion", &[("drive", 8.0), ("mix", 30.0)])]),
            p("Golem", "Living stone, grinding and hollow.", &[("pitch", &[("pitch", -8.0), ("formant", -6.0)]), ("growl", &[("amount", 40.0), ("roughness", 20.0), ("sub", 40.0)]), ("tube", &[("size", 9.0), ("resonance", 55.0), ("tone", 600.0), ("mix", 50.0)]), ("reverb", &[("size", 70.0), ("mix", 20.0)])]),
            p("Treant", "Ancient, slow and creaking like old wood.", &[("tape", &[("speed", 0.7), ("grain", 70.0)]), ("wow", &[("wow", 40.0), ("flutter", 0.0), ("drift", 40.0)]), ("growl", &[("amount", 25.0), ("roughness", 18.0), ("sub", 20.0), ("mix", 60.0)]), ("reverb", &[("size", 75.0), ("mix", 22.0)])]),
            p("Lizardfolk", "Hissing, cold-blooded and scaly.", &[("pitch", &[("pitch", -1.0), ("formant", 2.0)]), ("whisper", &[("mix", 35.0)]), ("growl", &[("amount", 35.0), ("roughness", 70.0), ("sub", 0.0), ("mix", 70.0)]), ("eq", &[("treble", 4.0)])]),
            p("Siren", "An enchanting voice from the waves.", &[("pitch", &[("pitch", 3.0), ("formant", 2.0)]), ("harmonizer", &[("int1", 12.0), ("lvl1", 35.0), ("int2", 7.0), ("lvl2", 25.0)]), ("vibrato", &[("rate", 5.0), ("depth", 15.0)]), ("shimmer", &[("size", 85.0), ("shimmer", 70.0), ("mix", 35.0)])]),
            p("Angel", "Radiant and heavenly.", &[("harmonizer", &[("int1", 12.0), ("lvl1", 30.0), ("int2", 7.0), ("lvl2", 20.0), ("dry", 70.0)]), ("shimmer", &[("size", 80.0), ("shimmer", 50.0), ("damping", 35.0), ("mix", 25.0)])]),
            p("Knight in Armour", "Speaking from inside a steel helm.", &[("tube", &[("size", 3.0), ("resonance", 55.0), ("tone", 1800.0), ("mix", 70.0)]), ("eq", &[("lowcut", 120.0)])]),
            p("Dark Lord", "Commanding, mechanical breath behind a mask.", &[("pitch", &[("pitch", -5.0), ("formant", -3.0)]), ("tube", &[("size", 2.5), ("resonance", 50.0), ("tone", 1200.0), ("mix", 60.0)]), ("eq", &[("bass", 5.0)]), ("reverb", &[("size", 40.0), ("mix", 12.0)])]),
            p("Oracle", "Many-voiced prophecy.", &[("harmonizer", &[("int1", -12.0), ("lvl1", 45.0), ("int2", 7.0), ("lvl2", 35.0)]), ("reverse", &[("chunk", 400.0), ("mix", 20.0)]), ("reverb", &[("size", 90.0), ("mix", 35.0)])]),
            p("Sea Monster", "Bubbling up from the abyss.", &[("pitch", &[("pitch", -10.0), ("formant", -6.0)]), ("vowel", &[("vowel", 4.0), ("rate", 0.3), ("depth", 40.0), ("q", 6.0), ("mix", 60.0)]), ("eq", &[("highcut", 1500.0), ("bass", 4.0)]), ("phaser", &[("rate", 0.2), ("mix", 35.0)])]),
        ]));
        v.extend(group("Horror", vec![
            p("Demon", "Deep layered voice with a hellish growl.", &[("pitch", &[("pitch", -8.0), ("formant", -3.0)]), ("octaver", &[("down1", 50.0), ("dry", 100.0)]), ("distortion", &[("drive", 10.0), ("mix", 35.0)]), ("reverb", &[("size", 60.0), ("mix", 18.0)])]),
            p("Ghost", "Breathy, wavering spirit.", &[("whisper", &[("mix", 55.0)]), ("vibrato", &[("rate", 4.0), ("depth", 20.0)]), ("echo", &[("time", 400.0), ("feedback", 30.0), ("mix", 20.0)]), ("reverb", &[("size", 90.0), ("damping", 50.0), ("mix", 40.0)])]),
            p("Whispering Spirit", "Only breath. Creepy.", &[("whisper", &[("mix", 100.0)]), ("reverb", &[("size", 85.0), ("mix", 35.0)])]),
            p("Possessed", "Something else is speaking through you.", &[("pitch", &[("pitch", -5.0), ("formant", -3.0)]), ("choir", &[("voices", 3.0), ("detune", 30.0), ("mix", 40.0)]), ("reverse", &[("chunk", 350.0), ("mix", 40.0)]), ("reverb", &[("size", 85.0), ("mix", 35.0)])]),
            p("Monster", "Deep, growling creature.", &[("tape", &[("speed", 0.62), ("grain", 60.0)]), ("octaver", &[("down1", 50.0), ("dry", 100.0)]), ("distortion", &[("drive", 20.0), ("tone", 2000.0), ("mix", 50.0)])]),
            p("Zombie", "Rotten, rasping and hungry.", &[("pitch", &[("pitch", -3.0), ("formant", -2.0)]), ("growl", &[("amount", 65.0), ("roughness", 30.0), ("sub", 40.0)]), ("vowel", &[("vowel", 3.0), ("q", 5.0), ("mix", 35.0)])]),
            p("Werewolf", "Half-human, half-beast snarl.", &[("pitch", &[("pitch", -5.0), ("formant", -4.0)]), ("growl", &[("amount", 80.0), ("roughness", 55.0), ("sub", 50.0)]), ("distortion", &[("drive", 10.0), ("tone", 3000.0), ("mix", 35.0)])]),
            p("Vampire", "Old-world, velvet and sinister.", &[("pitch", &[("pitch", -2.0), ("formant", -1.0)]), ("whisper", &[("mix", 25.0)]), ("reverb", &[("size", 80.0), ("damping", 50.0), ("mix", 25.0)])]),
            p("Banshee", "A wailing, shrieking spirit.", &[("pitch", &[("pitch", 7.0), ("formant", 3.0)]), ("harmonizer", &[("int1", 12.0), ("lvl1", 40.0), ("int2", 1.0), ("lvl2", 30.0)]), ("vibrato", &[("rate", 6.5), ("depth", 45.0)]), ("shimmer", &[("size", 90.0), ("shimmer", 70.0), ("mix", 40.0)])]),
            p("Lich", "Undead sorcerer with a voice like dry bones.", &[("pitch", &[("pitch", -4.0), ("formant", -1.0)]), ("growl", &[("amount", 40.0), ("roughness", 25.0), ("sub", 20.0), ("mix", 70.0)]), ("whisper", &[("mix", 30.0)]), ("shimmer", &[("size", 80.0), ("shimmer", 30.0), ("mix", 25.0)])]),
            p("Haunted Radio", "A voice from a dead station.", &[("radio", &[("low", 400.0), ("high", 3000.0), ("drive", 8.0), ("noise", 20.0)]), ("wow", &[("wow", 50.0), ("flutter", 30.0), ("drift", 50.0)]), ("vinyl", &[("crackle", 40.0), ("hiss", 30.0), ("hum", 40.0), ("talk", 0.0)]), ("reverse", &[("chunk", 300.0), ("mix", 25.0)])]),
            p("Poltergeist", "Something unseen, glitching through the walls.", &[("freqshift", &[("shift", -40.0), ("mix", 60.0)]), ("stutter", &[("chance", 25.0), ("slice", 90.0), ("repeats", 3.0)]), ("echo", &[("time", 350.0), ("feedback", 40.0), ("mix", 30.0)]), ("reverb", &[("size", 85.0), ("mix", 30.0)])]),
            p("Eldritch Horror", "Wrong in ways you cannot describe.", &[("pitch", &[("pitch", -7.0), ("formant", -4.0)]), ("freqshift", &[("shift", -25.0), ("mix", 50.0)]), ("choir", &[("voices", 4.0), ("detune", 40.0), ("mix", 50.0)]), ("growl", &[("amount", 45.0), ("roughness", 30.0), ("sub", 30.0), ("mix", 70.0)]), ("reverb", &[("size", 90.0), ("mix", 30.0)])]),
            p("Creepy Doll", "A wind-up toy that should not be talking.", &[("pitch", &[("pitch", 6.0), ("formant", 5.0)]), ("wow", &[("wow", 45.0), ("flutter", 30.0), ("drift", 30.0)]), ("vinyl", &[("crackle", 30.0), ("hiss", 15.0), ("hum", 0.0)]), ("reverb", &[("size", 40.0), ("mix", 15.0)])]),
        ]));
        v.extend(group("Sci-Fi & Robots", vec![
            p("Robot", "Monotone vocoder robot.", &[("robot", &[("note", 110.0)]), ("reverb", &[("size", 30.0), ("mix", 12.0)])]),
            p("Droid", "Small chirpy droid.", &[("robot", &[("note", 300.0)]), ("ringmod", &[("freq", 600.0), ("mix", 30.0)]), ("bitcrush", &[("bits", 8.0), ("rate", 16000.0), ("mix", 50.0)])]),
            p("Cyborg", "Metallic ring-modulated menace.", &[("ringmod", &[("freq", 30.0), ("mix", 100.0)]), ("distortion", &[("drive", 6.0), ("mix", 30.0)]), ("radio", &[("low", 300.0), ("high", 4000.0), ("drive", 4.0), ("noise", 0.0)])]),
            p("AI Overlord", "Vast synthetic intelligence.", &[("pitch", &[("pitch", -3.0), ("formant", -2.0)]), ("choir", &[("voices", 3.0), ("detune", 8.0), ("mix", 40.0)]), ("flanger", &[("rate", 0.1), ("feedback", 70.0), ("mix", 25.0)]), ("reverb", &[("size", 80.0), ("mix", 25.0)])]),
            p("Glitched AI", "Corrupted and malfunctioning.", &[("ringmod", &[("freq", 200.0), ("mix", 20.0)]), ("bitcrush", &[("bits", 8.0), ("rate", 12000.0), ("mix", 60.0)]), ("stutter", &[("chance", 35.0), ("slice", 60.0), ("repeats", 3.0)])]),
            p("Alien", "Not from around here.", &[("pitch", &[("pitch", 3.0), ("formant", 6.0)]), ("ringmod", &[("freq", 90.0), ("mix", 35.0)]), ("phaser", &[("rate", 1.5), ("mix", 50.0)])]),
            p("Insectoid", "Buzzing chitinous creature.", &[("pitch", &[("pitch", 4.0), ("formant", 8.0)]), ("ringmod", &[("freq", 300.0), ("mix", 25.0)]), ("tremolo", &[("rate", 25.0), ("depth", 70.0)])]),
            p("Hive Mind", "Many minds, one voice.", &[("choir", &[("voices", 8.0), ("detune", 35.0), ("mix", 85.0)]), ("flanger", &[("feedback", 40.0), ("mix", 20.0)]), ("reverb", &[("size", 60.0), ("mix", 20.0)])]),
            p("Space Marine Helmet", "Armoured trooper with a helmet radio.", &[("tube", &[("size", 1.5), ("resonance", 40.0), ("tone", 3000.0), ("mix", 60.0)]), ("radio", &[("low", 300.0), ("high", 5000.0), ("drive", 6.0), ("noise", 5.0)])]),
            p("Battle Mech", "Towering war machine.", &[("pitch", &[("pitch", -6.0), ("formant", -4.0)]), ("tube", &[("size", 8.0), ("resonance", 60.0), ("tone", 900.0), ("mix", 55.0)]), ("ringmod", &[("freq", 50.0), ("mix", 35.0)]), ("reverb", &[("size", 40.0), ("mix", 12.0)])]),
            p("Hologram", "A flickering projected message.", &[("freqshift", &[("shift", 12.0), ("mix", 50.0)]), ("chorus", &[("rate", 1.5), ("depth", 2.0), ("mix", 30.0)]), ("bitcrush", &[("bits", 10.0), ("rate", 16000.0), ("mix", 30.0)]), ("stutter", &[("chance", 8.0), ("slice", 50.0), ("repeats", 2.0)])]),
            p("Rogue AI", "Perfectly tuned and perfectly menacing.", &[("autotune", &[("retune", 0.0)]), ("freqshift", &[("shift", -15.0), ("mix", 40.0)]), ("reverb", &[("size", 50.0), ("mix", 15.0)])]),
            p("Ship Computer", "Calm, synthetic onboard assistant.", &[("autotune", &[("scale", 1.0), ("retune", 20.0)]), ("eq", &[("lowcut", 150.0), ("treble", 3.0)]), ("chorus", &[("rate", 0.3), ("depth", 1.0), ("mix", 20.0)]), ("reverb", &[("size", 35.0), ("mix", 15.0)])]),
            p("Cyber Tyrant", "Grating mechanical conqueror.", &[("ringmod", &[("freq", 30.0), ("mix", 100.0)]), ("tube", &[("size", 2.0), ("resonance", 45.0), ("tone", 2000.0), ("mix", 50.0)]), ("distortion", &[("drive", 12.0), ("mix", 40.0)])]),
            p("Psionic Horror", "Its voice is inside your head.", &[("freqshift", &[("shift", 30.0), ("mix", 50.0)]), ("choir", &[("voices", 3.0), ("detune", 25.0), ("mix", 40.0)]), ("reverse", &[("chunk", 250.0), ("mix", 30.0)]), ("reverb", &[("size", 90.0), ("mix", 40.0)])]),
            p("Clone Trooper", "One of thousands, speaking through a helmet.", &[("tube", &[("size", 1.8), ("resonance", 35.0), ("tone", 2500.0), ("mix", 55.0)]), ("choir", &[("voices", 2.0), ("detune", 5.0), ("mix", 25.0)]), ("radio", &[("low", 250.0), ("high", 5500.0), ("drive", 4.0), ("noise", 0.0)])]),
        ]));
        v.extend(group("Radio & Comms", vec![
            p("Radio Pilot", "Cockpit radio chatter.", &[("radio", &[("low", 450.0), ("high", 3000.0), ("drive", 10.0), ("noise", 25.0)])]),
            p("Old Telephone", "Crackly landline.", &[("radio", &[("low", 300.0), ("high", 3400.0), ("drive", 4.0), ("noise", 8.0)]), ("bitcrush", &[("bits", 8.0), ("rate", 8000.0), ("mix", 50.0)])]),
            p("Megaphone", "Loud, harsh, crowd-control.", &[("radio", &[("low", 600.0), ("high", 4500.0), ("drive", 20.0), ("noise", 0.0)]), ("distortion", &[("drive", 10.0), ("tone", 5000.0), ("mix", 40.0)]), ("echo", &[("time", 120.0), ("feedback", 10.0), ("mix", 10.0)])]),
            p("Space Station Comms", "Transmission from orbit.", &[("radio", &[("low", 300.0), ("high", 4000.0), ("drive", 6.0), ("noise", 20.0)]), ("flanger", &[("rate", 0.1), ("mix", 20.0)]), ("echo", &[("time", 90.0), ("feedback", 15.0), ("mix", 15.0)])]),
            p("Walkie-Talkie", "Push to talk. Over.", &[("radio", &[("low", 500.0), ("high", 2800.0), ("drive", 14.0), ("noise", 30.0)]), ("bitcrush", &[("bits", 10.0), ("rate", 11000.0), ("mix", 40.0)])]),
            p("Police Scanner", "Dispatch chatter through static.", &[("radio", &[("low", 600.0), ("high", 2600.0), ("drive", 12.0), ("noise", 40.0)]), ("bitcrush", &[("bits", 8.0), ("rate", 9000.0), ("mix", 35.0)])]),
            p("Drive-Thru Speaker", "Can I take your order?", &[("radio", &[("low", 700.0), ("high", 3500.0), ("drive", 18.0), ("noise", 15.0)]), ("tube", &[("size", 1.2), ("resonance", 45.0), ("tone", 2200.0), ("mix", 40.0)])]),
            p("Stadium Announcer", "Booming over the arena PA.", &[("eq", &[("lowcut", 120.0), ("bass", 3.0), ("mid", 4.0), ("midfreq", 2000.0)]), ("echo", &[("time", 180.0), ("feedback", 25.0), ("mix", 20.0)]), ("reverb", &[("size", 90.0), ("predelay", 50.0), ("mix", 30.0)])]),
            p("Cassette Tape", "A worn mixtape message.", &[("wow", &[("wow", 35.0), ("flutter", 25.0), ("drift", 30.0)]), ("vinyl", &[("crackle", 0.0), ("hiss", 30.0), ("hum", 0.0)]), ("eq", &[("highcut", 9000.0), ("bass", 2.0)])]),
            p("AM Radio DJ", "Late-night broadcast on the AM dial.", &[("radio", &[("low", 200.0), ("high", 4500.0), ("drive", 6.0), ("noise", 10.0)]), ("eq", &[("bass", 4.0)]), ("vinyl", &[("crackle", 10.0), ("hiss", 20.0), ("hum", 5.0)])]),
            p("Mission Control", "Houston-style ground-to-orbit comms.", &[("radio", &[("low", 350.0), ("high", 3200.0), ("drive", 8.0), ("noise", 15.0)]), ("freqshift", &[("shift", 5.0), ("mix", 40.0)])]),
        ]));
        v.extend(group("Places", vec![
            p("Small Room", "Subtle natural room ambience.", &[("reverb", &[("size", 25.0), ("damping", 60.0), ("predelay", 5.0), ("mix", 20.0)])]),
            p("Cathedral Priest", "Sermon from the altar.", &[("eq", &[("bass", 3.0)]), ("choir", &[("voices", 2.0), ("detune", 6.0), ("mix", 25.0)]), ("reverb", &[("size", 98.0), ("damping", 20.0), ("predelay", 60.0), ("mix", 45.0)])]),
            p("Echo Canyon", "Hello... hello... hello...", &[("echo", &[("time", 450.0), ("feedback", 45.0), ("mix", 40.0)]), ("reverb", &[("size", 50.0), ("mix", 10.0)])]),
            p("Underwater", "Glub glub.", &[("eq", &[("lowcut", 100.0), ("bass", 6.0), ("highcut", 700.0)]), ("chorus", &[("rate", 0.3), ("depth", 8.0), ("mix", 60.0)]), ("vibrato", &[("rate", 1.2), ("depth", 35.0)]), ("phaser", &[("rate", 0.2), ("mix", 30.0)])]),
            p("Bathroom", "Tiled and echoey.", &[("reverb", &[("size", 35.0), ("damping", 10.0), ("predelay", 5.0), ("mix", 35.0)]), ("eq", &[("mid", 3.0), ("midfreq", 1500.0)])]),
            p("Tunnel", "Deep underground passage.", &[("tube", &[("size", 15.0), ("resonance", 45.0), ("tone", 800.0), ("mix", 35.0)]), ("echo", &[("time", 220.0), ("feedback", 35.0), ("mix", 25.0)]), ("reverb", &[("size", 85.0), ("mix", 35.0)])]),
            p("Inside a Barrel", "Hollow and boxy.", &[("tube", &[("size", 12.0), ("resonance", 80.0), ("tone", 700.0), ("mix", 85.0)])]),
            p("Concert Hall", "On stage in a grand hall.", &[("reverb", &[("size", 92.0), ("damping", 35.0), ("predelay", 35.0), ("mix", 30.0)])]),
            p("Next Room Over", "Muffled through the wall.", &[("eq", &[("highcut", 900.0), ("lowcut", 80.0), ("bass", 3.0)]), ("reverb", &[("size", 30.0), ("damping", 80.0), ("mix", 25.0)])]),
        ]));
        v.extend(group("Fun & Music", vec![
            p("Chipmunk", "Classic sped-up squeaky voice.", &[("pitch", &[("pitch", 9.0), ("keep", 0.0)])]),
            p("Slow-Mo", "Slowed-down tape: deep and dopey.", &[("tape", &[("speed", 0.6), ("grain", 60.0)])]),
            p("Fast-Forward", "Sped-up tape: tiny and frantic.", &[("tape", &[("speed", 1.5), ("grain", 30.0)])]),
            p("8-bit Hero", "Retro console character.", &[("pitch", &[("pitch", 3.0), ("keep", 0.0)]), ("bitcrush", &[("bits", 4.0), ("rate", 6000.0)])]),
            p("Drunk Pirate", "Arr. Wobbly and slurred.", &[("pitch", &[("pitch", -2.0), ("formant", -1.0)]), ("vibrato", &[("rate", 0.8), ("depth", 60.0)]), ("distortion", &[("drive", 6.0), ("mix", 25.0)])]),
            p("Hard Auto-Tune", "Robotic pop-star pitch snapping.", &[("autotune", &[("retune", 0.0), ("mix", 100.0)])]),
            p("Pop Star", "Polished, in tune and a little sparkly.", &[("autotune", &[("scale", 1.0), ("retune", 40.0)]), ("chorus", &[("rate", 0.5), ("depth", 2.0), ("mix", 20.0)]), ("echo", &[("time", 250.0), ("feedback", 20.0), ("mix", 15.0)]), ("reverb", &[("size", 60.0), ("mix", 18.0)])]),
            p("Barbershop Trio", "Three-part harmony, every time.", &[("harmonizer", &[("int1", 4.0), ("lvl1", 60.0), ("int2", 7.0), ("lvl2", 50.0)]), ("reverb", &[("size", 40.0), ("mix", 12.0)])]),
            p("Robot Pop", "Auto-tuned android diva.", &[("autotune", &[("retune", 0.0)]), ("harmonizer", &[("int1", 12.0), ("lvl1", 30.0), ("int2", -12.0), ("lvl2", 30.0)]), ("bitcrush", &[("bits", 10.0), ("rate", 20000.0), ("mix", 30.0)])]),
            p("Duck", "Quack-adjacent.", &[("pitch", &[("pitch", 4.0), ("formant", 6.0)]), ("autowah", &[("sensitivity", 70.0), ("low", 300.0), ("high", 3000.0), ("q", 6.0)]), ("vowel", &[("vowel", 1.0), ("q", 10.0), ("mix", 50.0)])]),
            p("Kazoo", "Bzzzz, but with words.", &[("vowel", &[("vowel", 2.0), ("q", 12.0), ("mix", 70.0)]), ("distortion", &[("drive", 15.0), ("tone", 3500.0), ("mix", 50.0)]), ("autowah", &[("sensitivity", 50.0), ("low", 500.0), ("high", 2000.0), ("q", 8.0), ("mix", 50.0)])]),
            p("Helium Balloon", "One breath from the party balloon.", &[("pitch", &[("pitch", 2.0), ("formant", 10.0)])]),
            p("Spinning Fan", "Talking into a desk fan.", &[("rotary", &[("speed", 6.5), ("depth", 100.0)]), ("tremolo", &[("rate", 13.0), ("depth", 40.0)])]),
            p("Talk Box", "Your voice through a guitar talk box.", &[("vowel", &[("vowel", 1.0), ("rate", 1.2), ("depth", 100.0), ("q", 10.0)]), ("distortion", &[("drive", 8.0), ("mix", 30.0)])]),
            p("Lounge Singer", "Smooth, with a spinning organ speaker.", &[("autotune", &[("scale", 1.0), ("retune", 80.0)]), ("rotary", &[("speed", 0.8), ("depth", 70.0), ("mix", 60.0)]), ("reverb", &[("size", 55.0), ("mix", 20.0)])]),
        ]));
        v
    })
}

/// Case-insensitive lookup of a built-in preset.
pub fn find_builtin(name: &str) -> Option<&'static Preset> {
    builtin_presets().iter().find(|p| p.name.eq_ignore_ascii_case(name))
}

/// Applies a preset. Utility effects (noise gate) are left untouched unless the
/// preset lists them, so your gate setting survives preset switching. Unlisted
/// effects are disabled and reset to their defaults.
pub fn apply_preset(chain: &ChainControl, preset: &Preset) {
    for e in &chain.effects {
        match preset.effects.iter().find(|pe| pe.id == e.info().id) {
            None => {
                if e.info().category != Category::Utility {
                    e.set_enabled(false);
                    e.reset_defaults();
                }
            }
            Some(pe) => {
                e.reset_defaults();
                for (pid, v) in &pe.params {
                    e.set_by_id(pid, *v);
                }
                e.set_enabled(true);
            }
        }
    }
}

/// Captures the current chain state as a preset (enabled non-utility effects only).
pub fn capture_preset(chain: &ChainControl, name: &str) -> Preset {
    Preset {
        name: name.to_string(),
        group: String::new(),
        description: String::new(),
        effects: chain
            .effects
            .iter()
            .filter(|e| e.enabled() && e.info().category != Category::Utility)
            .map(|e| PresetEffect {
                id: e.info().id.to_string(),
                params: e.info().params.iter().enumerate().map(|(i, p)| (p.id.to_string(), e.get(i))).collect(),
            })
            .collect(),
    }
}
