//! Quaver adapter: `.qr` replays + `.qua` charts -> shared model.

pub mod clip;
pub mod mods;
pub mod qr;
pub mod qua;
pub mod sim;

pub use clip::{clip_qua_yaml, ClipOptions, ClippedQua};
pub use qr::{parse_replay, QuaverReplay};
pub use qua::{md5_hex, parse_chart};
pub use sim::{reconstruct, Reconstruction};

use crate::error::{Error, Result};
use crate::model::Chart;

/// Refuse to pair a replay with the wrong chart or key mode.
pub fn check_compat(chart: &Chart, replay: &QuaverReplay) -> Result<()> {
    if !chart.hash.eq_ignore_ascii_case(&replay.map_md5) {
        return Err(Error::Format(format!(
            "replay was recorded on chart {} but this chart's MD5 is {}",
            replay.map_md5, chart.hash
        )));
    }
    let base = chart.key_count - u8::from(chart.has_scratch);
    match qua::key_count_for_mode_id(replay.mode) {
        Some(k) if k == base => Ok(()),
        other => Err(Error::Format(format!("replay key mode {other:?} does not match chart {base}K"))),
    }
}
