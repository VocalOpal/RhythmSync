//! osu! legacy mod bits (the `.osr` mods field) that matter for osu!mania reconstruction.

pub const NO_FAIL: u32 = 1;
pub const EASY: u32 = 1 << 1;
pub const HIDDEN: u32 = 1 << 3;
pub const HARD_ROCK: u32 = 1 << 4;
pub const SUDDEN_DEATH: u32 = 1 << 5;
pub const DOUBLE_TIME: u32 = 1 << 6;
pub const HALF_TIME: u32 = 1 << 8;
pub const NIGHTCORE: u32 = 1 << 9;
pub const FLASHLIGHT: u32 = 1 << 10;
pub const AUTOPLAY: u32 = 1 << 11;
pub const PERFECT: u32 = 1 << 14;
pub const KEY4: u32 = 1 << 15;
pub const KEY5: u32 = 1 << 16;
pub const KEY6: u32 = 1 << 17;
pub const KEY7: u32 = 1 << 18;
pub const KEY8: u32 = 1 << 19;
pub const FADE_IN: u32 = 1 << 20;
pub const RANDOM: u32 = 1 << 21;
pub const CINEMA: u32 = 1 << 22;
pub const KEY9: u32 = 1 << 24;
pub const KEY_COOP: u32 = 1 << 25;
pub const KEY1: u32 = 1 << 26;
pub const KEY3: u32 = 1 << 27;
pub const KEY2: u32 = 1 << 28;
pub const SCORE_V2: u32 = 1 << 29;
pub const MIRROR: u32 = 1 << 30;

const NAMES: &[(u32, &str)] = &[
    (NO_FAIL, "NF"),
    (EASY, "EZ"),
    (HIDDEN, "HD"),
    (HARD_ROCK, "HR"),
    (SUDDEN_DEATH, "SD"),
    (NIGHTCORE, "NC"),
    (DOUBLE_TIME, "DT"),
    (HALF_TIME, "HT"),
    (FLASHLIGHT, "FL"),
    (AUTOPLAY, "AT"),
    (PERFECT, "PF"),
    (FADE_IN, "FI"),
    (RANDOM, "RD"),
    (CINEMA, "CN"),
    (KEY_COOP, "Coop"),
    (SCORE_V2, "V2"),
    (MIRROR, "MR"),
    (KEY1, "1K"),
    (KEY2, "2K"),
    (KEY3, "3K"),
    (KEY4, "4K"),
    (KEY5, "5K"),
    (KEY6, "6K"),
    (KEY7, "7K"),
    (KEY8, "8K"),
    (KEY9, "9K"),
];

/// Short mod acronyms, e.g. `["HR", "DT"]` (NC implies DT, so DT is not repeated).
pub fn mod_names(mods: u32) -> Vec<&'static str> {
    let mut out = Vec::new();
    for &(bit, name) in NAMES {
        if mods & bit == 0 {
            continue;
        }
        if bit == DOUBLE_TIME && mods & NIGHTCORE != 0 {
            continue;
        }
        if bit == SUDDEN_DEATH && mods & PERFECT != 0 {
            continue;
        }
        out.push(name);
    }
    out
}

/// Playback rate from legacy bits (lazer custom speeds come from the score JSON instead).
pub fn rate_from_mods(mods: u32) -> f64 {
    if mods & (DOUBLE_TIME | NIGHTCORE) != 0 {
        1.5
    } else if mods & HALF_TIME != 0 {
        0.75
    } else {
        1.0
    }
}

/// Hit-window multiplier: HardRock tightens windows by 1.4×, Easy widens them by 1.4×.
pub fn window_multiplier(mods: u32) -> f64 {
    if mods & HARD_ROCK != 0 {
        1.0 / 1.4
    } else if mods & EASY != 0 {
        1.4
    } else {
        1.0
    }
}

/// Mods that make a faithful reconstruction impossible.
pub fn unsupported_mods(mods: u32) -> Vec<&'static str> {
    let mut out = Vec::new();
    if mods & RANDOM != 0 {
        out.push("Random (column shuffle is not stored in the replay)");
    }
    if mods & AUTOPLAY != 0 || mods & CINEMA != 0 {
        out.push("Autoplay/Cinema");
    }
    out
}

/// Legacy flags for mods that affect reconstruction or have a legacy representation.
pub(super) fn legacy_bit(acronym: &str) -> u32 {
    match acronym {
        "DC" => HALF_TIME,
        "DS" => KEY_COOP,
        "SV2" => SCORE_V2,
        _ => NAMES.iter().find(|&&(_, name)| name == acronym).map_or(0, |&(bit, _)| bit),
    }
}

pub(super) fn unsupported_lazer_mod(acronym: &str) -> bool {
    matches!(acronym, "WU" | "WD" | "AS" | "HO" | "IN" | "NR")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_native_key_mods_and_prefers_perfect_over_sudden_death() {
        assert!(unsupported_mods(KEY1 | KEY2 | KEY3 | KEY4 | KEY5 | KEY6 | KEY7 | KEY8 | KEY9).is_empty());
        assert_eq!(mod_names(KEY1 | KEY3 | KEY9 | SUDDEN_DEATH | PERFECT), ["PF", "1K", "3K", "9K"]);
    }

    #[test]
    fn rates_names_and_unsupported() {
        assert_eq!(rate_from_mods(DOUBLE_TIME | NIGHTCORE), 1.5);
        assert_eq!(rate_from_mods(HALF_TIME), 0.75);
        assert_eq!(mod_names(DOUBLE_TIME | NIGHTCORE | MIRROR), vec!["NC", "MR"]);
        assert!(unsupported_mods(MIRROR | HARD_ROCK).is_empty());
        assert_eq!(unsupported_mods(RANDOM).len(), 1);
        assert!((window_multiplier(HARD_ROCK) - 1.0 / 1.4).abs() < 1e-12);
    }
}
