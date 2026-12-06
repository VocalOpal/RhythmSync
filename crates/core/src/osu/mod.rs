//! osu!mania adapter: `.osr` replays + `.osu` beatmaps -> shared model.
//!
//! Supports osu!stable and osu!lazer replays of native mania beatmaps at any key count.
//! Converted beatmaps (osu!standard maps played in mania) are rejected.

pub mod beatmap;
pub mod mods;
pub mod osr;
pub mod sim;

pub use beatmap::{looks_like_osu, parse_beatmap, OsuBeatmapMeta, MAX_OSU_BYTES};
pub use osr::{parse_replay, OsuReplay, MAX_OSR_BYTES, MODE_MANIA};
pub use sim::{reconstruct, JudgeRules};

use crate::error::{Error, Result};
use crate::model::Chart;

/// PARSER_VERSION for osu! plays (Quaver plays keep `quaver-parser/1`).
pub const OSU_PARSER_VERSION: &str = "osu-parser/1";

/// True when the first bytes look like an osu!mania `.osr` (mode 3, plausible version, MD5 string).
pub fn looks_like_mania_replay(head: &[u8]) -> bool {
    head.len() >= 7
        && head[0] == MODE_MANIA
        && head[5] == 0x0b
        && head[6] == 32
        && (20_070_000..40_000_000).contains(&i32::from_le_bytes([head[1], head[2], head[3], head[4]]))
}

/// Refuse to pair a replay with the wrong chart or mode.
pub fn check_compat(chart: &Chart, replay: &OsuReplay) -> Result<()> {
    if replay.mode != MODE_MANIA {
        return Err(Error::Unsupported(format!("osu! mode {} replays are not supported (osu!mania only)", replay.mode)));
    }
    if !chart.hash.eq_ignore_ascii_case(&replay.beatmap_md5) {
        return Err(Error::Format(format!(
            "replay was recorded on beatmap {} but this beatmap's MD5 is {}",
            replay.beatmap_md5, chart.hash
        )));
    }
    Ok(())
}
