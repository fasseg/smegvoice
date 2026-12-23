//! Persistence: app settings and user presets (JSON in ~/.config/smegvoice/).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use svdsp::ChainControl;
use svdsp::presets::{Preset, PresetEffect};

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("smegvoice")
}

/// Writes atomically (temp file + rename).
fn write_atomic(path: &PathBuf, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    /// Full effect state: {"<effect>": {"enabled": bool, "params": {"<param>": value}}}
    pub effects: Map<String, Value>,
    pub preset: Option<String>,
    pub modified: bool,
    pub gain_db: f32,
    pub auto_level: bool,
    /// Input node.name; None = system default.
    pub input: Option<String>,
    /// Sink node.name for "hear myself"; None = system default.
    pub output: Option<String>,
    pub monitor: bool,
    pub tray_hint_shown: bool,
    /// Name of the UI theme, see `theme.rs`.
    pub theme: String,
    /// UI zoom factor, 1.0 = 100 %.
    pub ui_scale: f32,
    /// Closing the window keeps SmegVoice running in the tray.
    pub close_to_tray: bool,
    /// Start without a window, as with `--hidden`.
    pub start_hidden: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            effects: Map::new(),
            preset: Some("Clean".into()),
            modified: false,
            gain_db: 0.0,
            auto_level: true,
            input: None,
            output: None,
            monitor: false,
            tray_hint_shown: false,
            theme: crate::theme::DEFAULT.into(),
            ui_scale: 1.0,
            close_to_tray: true,
            start_hidden: false,
        }
    }
}

impl Settings {
    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }
    pub fn load() -> Settings {
        std::fs::read(Self::path())
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_atomic(&Self::path(), &serde_json::to_vec_pretty(self).unwrap_or_default())
    }
}

pub fn chain_to_json(chain: &ChainControl) -> Map<String, Value> {
    let mut root = Map::new();
    for e in &chain.effects {
        let mut params = Map::new();
        for (i, p) in e.info().params.iter().enumerate() {
            params.insert(p.id.into(), json!(e.get(i)));
        }
        root.insert(e.info().id.into(), json!({ "enabled": e.enabled(), "params": params }));
    }
    root
}

pub fn chain_from_json(chain: &ChainControl, obj: &Map<String, Value>) {
    for e in &chain.effects {
        let Some(eo) = obj.get(e.info().id).and_then(Value::as_object) else { continue };
        e.reset_defaults();
        if let Some(params) = eo.get("params").and_then(Value::as_object) {
            for (k, v) in params {
                if let Some(v) = v.as_f64() {
                    e.set_by_id(k, v as f32);
                }
            }
        }
        e.set_enabled(eo.get("enabled").and_then(Value::as_bool).unwrap_or(false));
    }
}

pub fn preset_to_json(p: &Preset) -> Value {
    let mut effects = Map::new();
    for pe in &p.effects {
        let params: Map<String, Value> = pe.params.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        effects.insert(pe.id.clone(), Value::Object(params));
    }
    let mut o = json!({ "name": p.name, "effects": effects });
    if !p.description.is_empty() {
        o["description"] = json!(p.description);
    }
    o
}

pub fn preset_from_json(v: &Value) -> Option<Preset> {
    let name = v.get("name")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let mut effects = Vec::new();
    if let Some(eff) = v.get("effects").and_then(Value::as_object) {
        for (id, params) in eff {
            let params = params
                .as_object()
                .map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_f64()? as f32))).collect())
                .unwrap_or_default();
            effects.push(PresetEffect { id: id.clone(), params });
        }
    }
    Some(Preset {
        name,
        group: String::new(),
        description: v.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
        effects,
    })
}

/// The user's own voices (same file format as SmegVoice 1.x).
#[derive(Default)]
pub struct UserPresets {
    pub list: Vec<Preset>,
}

impl UserPresets {
    pub fn path() -> PathBuf {
        config_dir().join("presets.json")
    }
    pub fn load() -> UserPresets {
        let list = std::fs::read(Self::path())
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
            .and_then(|v| v.get("presets").and_then(Value::as_array).cloned())
            .map(|arr| arr.iter().filter_map(preset_from_json).collect())
            .unwrap_or_default();
        UserPresets { list }
    }
    pub fn save(&self) -> std::io::Result<()> {
        let v = json!({ "version": 1, "presets": self.list.iter().map(preset_to_json).collect::<Vec<_>>() });
        write_atomic(&Self::path(), &serde_json::to_vec_pretty(&v).unwrap_or_default())
    }
    pub fn find(&self, name: &str) -> Option<&Preset> {
        self.list.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }
    pub fn put(&mut self, p: Preset) {
        match self.list.iter_mut().find(|q| q.name.eq_ignore_ascii_case(&p.name)) {
            Some(q) => *q = p,
            None => self.list.push(p),
        }
    }
    pub fn remove(&mut self, name: &str) {
        self.list.retain(|p| !p.name.eq_ignore_ascii_case(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_json_roundtrip() {
        let p = Preset {
            name: "Mine".into(),
            group: String::new(),
            description: "x".into(),
            effects: vec![PresetEffect { id: "pitch".into(), params: vec![("pitch".into(), -3.0)] }],
        };
        assert_eq!(preset_from_json(&preset_to_json(&p)), Some(p));
    }

    #[test]
    fn settings_from_older_versions_load() {
        let s: Settings = serde_json::from_str(r#"{"preset": "Demon", "gain_db": 3.0, "monitor": true}"#).unwrap();
        assert_eq!((s.preset.as_deref(), s.gain_db, s.monitor), (Some("Demon"), 3.0, true));
        assert_eq!((s.theme.as_str(), s.ui_scale), (crate::theme::DEFAULT, 1.0));
        assert!(s.close_to_tray && !s.start_hidden);
    }

    #[test]
    fn chain_json_roundtrip() {
        let a = ChainControl::new();
        let pitch = a.find("pitch").unwrap();
        pitch.set_enabled(true);
        pitch.set_by_id("pitch", 5.0);
        let b = ChainControl::new();
        chain_from_json(&b, &chain_to_json(&a));
        let pb = b.find("pitch").unwrap();
        assert!(pb.enabled());
        assert_eq!(pb.get(pb.param_index("pitch").unwrap()), 5.0);
    }
}
