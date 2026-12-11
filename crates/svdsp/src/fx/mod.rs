//! Additional effect packs. Each exposes `pub(crate) fn <id>() -> (EffectInfo, Factory)`;
//! `effects::catalogue()` slots them into the processing order.

pub(crate) mod creature;
pub(crate) mod lofi;
pub(crate) mod musical;
pub(crate) mod scifi;
