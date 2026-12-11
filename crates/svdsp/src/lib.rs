//! SmegVoice DSP: dependency-free real-time voice effects.
//!
//! [`ChainControl`] is the shared, lock-free control surface (UI side); [`Chain`] is the
//! audio-thread processor that reads it.

mod chain;
mod effect;
mod effects;
mod fx;
pub mod presets;
pub mod util;
pub mod wav;

pub use chain::{Chain, ChainControl};
pub use effect::{Category, EffectControl, EffectInfo, ParamInfo, Scale};
