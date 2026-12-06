//! RhythmSync core: replay/chart adapters, reconstruction, analysis,
//! calibration statistics and training logic. Pure, deterministic, no I/O.

pub mod analysis;
pub mod calibration;
pub mod chart_profile;
pub mod diagnostics;
pub mod error;
pub mod experiments;
pub mod growth;
pub mod model;
pub mod osu;
pub mod patterns;
pub mod planner;
pub mod profile;
pub mod quaver;
pub mod skill_model;
pub mod stats;
pub mod training;
