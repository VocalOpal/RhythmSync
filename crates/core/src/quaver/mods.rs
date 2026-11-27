//! Quaver `ModIdentifier` handling (subset needed for reconstruction).

use crate::model::{Chart, ChartNote};

const SPEED: [(u32, f64); 30] = [
    (1, 0.5), (24, 0.55), (2, 0.6), (25, 0.65), (3, 0.7), (26, 0.75), (4, 0.8), (27, 0.85),
    (5, 0.9), (28, 0.95), (33, 1.05), (6, 1.1), (34, 1.15), (7, 1.2), (35, 1.25), (8, 1.3),
    (36, 1.35), (9, 1.4), (37, 1.45), (10, 1.5), (38, 1.55), (11, 1.6), (39, 1.65), (12, 1.7),
    (40, 1.75), (13, 1.8), (41, 1.85), (14, 1.9), (42, 1.95), (15, 2.0),
];
const STRICT: i64 = 1 << 16;
const CHILL: i64 = 1 << 17;
pub const NO_LN: i64 = 1 << 22;
const RANDOMIZE: i64 = 1 << 23;
const INVERSE: i64 = 1 << 29;
const FULL_LN: i64 = 1 << 30;
pub const MIRROR: i64 = 1 << 31;
const COOP: i64 = 1 << 32;
const NO_MISS: i64 = 1 << 44;
const NO_MINES: i64 = 1 << 45;

pub fn has_mirror(mods: i64) -> bool {
    mods & MIRROR != 0
}

pub fn has_no_ln(mods: i64) -> bool {
    mods & NO_LN != 0
}

pub fn rate_from_mods(mods: i64) -> f64 {
    SPEED
        .iter()
        .find(|(bit, _)| mods & (1i64 << bit) != 0)
        .map(|(_, r)| *r)
        .unwrap_or(1.0)
}

pub fn unsupported_mods(mods: i64, seed: i32) -> Vec<&'static str> {
    let mut v = Vec::new();
    if mods & RANDOMIZE != 0 && seed != -1 {
        v.push("Randomize");
    }
    if mods & INVERSE != 0 {
        v.push("Inverse");
    }
    if mods & FULL_LN != 0 {
        v.push("FullLN");
    }
    if mods & (STRICT | CHILL) != 0 {
        v.push("Strict/Chill (legacy window mods)");
    }
    if mods & COOP != 0 {
        v.push("Co-op");
    }
    if mods & NO_MISS != 0 {
        v.push("NoMiss (instant fail)");
    }
    v
}

pub fn mod_names(mods: i64) -> Vec<String> {
    let mut v = Vec::new();
    let r = rate_from_mods(mods);
    if (r - 1.0).abs() > 1e-9 {
        v.push(format!("{r}x"));
    }
    for (bit, name) in [
        (MIRROR, "Mirror"), (NO_LN, "NoLN"), (NO_MINES, "NoMines"), (RANDOMIZE, "Randomize"),
        (INVERSE, "Inverse"), (FULL_LN, "FullLN"), (1 << 21, "NoFail"), (1 << 19, "Autoplay"),
        (STRICT, "Strict"), (CHILL, "Chill"), (NO_MISS, "NoMiss"), (1 << 0, "NoSV"),
    ] {
        if mods & bit != 0 {
            v.push(name.to_string());
        }
    }
    v
}

/// Apply the lane/LN-transforming mods exactly as `Qua.ApplyMods` does (supported subset).
pub fn apply_mods(chart: &Chart, mods: i64) -> Vec<ChartNote> {
    let mut notes = chart.notes.clone();
    if mods & NO_MINES != 0 {
        notes.retain(|n| !n.is_mine);
    }
    if mods & NO_LN != 0 {
        for n in &mut notes {
            n.end_ms = None;
        }
    }
    if has_mirror(mods) {
        let k = chart.key_count;
        for n in &mut notes {
            if chart.has_scratch {
                if n.lane != k {
                    n.lane = k - n.lane;
                }
            } else {
                n.lane = k - n.lane + 1;
            }
        }
    }
    for (i, n) in notes.iter_mut().enumerate() {
        n.index = i;
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rates() {
        assert_eq!(rate_from_mods(0), 1.0);
        assert_eq!(rate_from_mods(1 << 10), 1.5);
        assert_eq!(rate_from_mods(1 << 33), 1.05);
        assert_eq!(rate_from_mods(MIRROR | (1 << 4)), 0.8);
        assert!(has_mirror(MIRROR | (1 << 4)));
        assert!(!has_mirror(1 << 4));
    }
}
