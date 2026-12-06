import { invoke } from "@tauri-apps/api/core";

// ---- Types mirroring the Rust side (serde snake_case) ----

export type Judgement = "marv" | "perf" | "great" | "good" | "okay" | "miss";
export const JUDGEMENTS: Judgement[] = ["marv", "perf", "great", "good", "okay", "miss"];
export const JUDGEMENT_LABEL: Record<Judgement, string> = { marv: "Marvelous", perf: "Perfect", great: "Great", good: "Good", okay: "Okay", miss: "Miss" };

export interface Interval { estimate: number; lo: number; hi: number }
export interface Summary {
  n: number; mean: number; median: number; sd: number; mad: number; sn?: number;
  p05: number; p25: number; p75: number; p95: number;
  early_frac: number; late_frac: number; outlier_frac: number;
}

export interface PlaySummary {
  id: number; played_at: number; status: string; status_detail: string; rate: number; mod_names: string; tags: string;
  chart_id: number | null; title: string; artist: string; difficulty_name: string; creator: string; key_count: number | null;
  avg_nps: number | null; game_difficulty: number | null; accuracy: number; grade: string; counts: number[]; max_combo: number;
  spread: number | null; bias: number | null; ended_early: boolean; device_profile_id: number | null; device_name: string | null;
  game_offset_ms: number | null; game_offset_source: string | null; background_path: string | null;
  scroll_speed?: number | null; frame_quant_ms?: number | null; fps_limit?: number | null;
  /** "quaver" or "osu_mania". */
  game?: GameId;
}

export type GameId = "quaver" | "osu_mania";

export interface OsuInfo {
  lazer_dir: string | null; stable_dir: string | null; play_count: number;
}

export interface AnalysedEvent {
  note_index: number; lane: number; kind: "head" | "release" | "mine"; target_ms: number; input_ms: number | null;
  judgement: Judgement; game_hit_difference: number | null; hit_error_ms: number | null;
  miss_kind: "no_input" | "early_press" | "early_release" | "held_too_long" | null;
  tags: number; local_nps: number; position: number;
}

export type InsightCategory = "measured" | "observation" | "hypothesis" | "insufficient_evidence";
export type Confidence = "low" | "moderate" | "high";
export interface Evidence { label: string; value: number; unit: string; ci: Interval | null; n: number }
export interface Insight { key: string; category: InsightCategory; confidence: Confidence; title: string; detail: string; evidence: Evidence[] }

export interface GroupStats {
  key: string; label: string; rule: string; n_events: number; n_hits: number; n_miss: number; miss_rate: number; accuracy: number;
  summary: Summary; spread_vs_rest: Interval | null; bias_vs_rest: Interval | null;
}
export interface SectionStats { start_ms: number; end_ms: number; n_hits: number; n_miss: number; median: number; mad: number; accuracy: number; nps: number }
export interface Histogram { start_ms: number; bin_ms: number; counts: number[] }

export interface SkillsetShare {
  key: string;
  label: string;
  pct: number;
  count: number;
  detail: string;
}

export interface MapDna {
  primary_style: string;
  secondary_style: string | null;
  summary: string;
  note_count: number;
  peak_nps: number;
  median_nps: number;
  chord_pct: number;
  hand_quad_pct: number;
  ln_pct: number;
  jack_pct: number;
  stream_pct: number;
  tech_pct: number;
  skillset_bars: SkillsetShare[];
}

export interface PatternImpact {
  key: string;
  tag_bit: number;
  label: string;
  category: string;
  n_events: number;
  n_miss: number;
  accuracy: number;
  centered_accuracy: number;
  mad: number;
  median: number;
  miss_rate: number;
  acc_loss_pts: number;
  worst_section_ms: number | null;
}

export interface AccuracyBreakdown {
  actual_accuracy: number;
  centered_accuracy: number;
  actual_grade: string;
  centered_grade: string;
  center_shift_ms: number;
  loss_from_bias: number;
  loss_from_spread: number;
  loss_from_misses: number;
  counts: number[];
  centered_counts: number[];
  loss_by_judgement: number[];
  total_events: number;
  hit_rate_pct: number;
  takeaway: string;
  strongest_patterns: PatternImpact[];
  costliest_patterns: PatternImpact[];
}

export interface CoHoldBucket {
  n: number;
  co_held: number;
  co_hold_rate: number;
  median_dwell_ms: number;
  median_ln_remaining_ms: number;
}

export interface CoHoldStats {
  baseline_tap_dwell_ms: number;
  baseline_p90_dwell_ms: number;
  baseline_n: number;
  threshold_ms: number;
  co_onset_same_hand: CoHoldBucket;
  co_onset_opp_hand: CoHoldBucket;
  mid_hold_same_hand: CoHoldBucket;
  mid_hold_opp_hand: CoHoldBucket;
}

export interface SessionAnalysis {
  version: string; rate: number; heads: Summary; head_median_ci: Interval | null; releases: Summary; release_median_ci: Interval | null;
  ln_count: number; early_releases: number; held_too_long: number; lag1_autocorr: number;
  drift: { slope_ms_per_min: number; t: number; start_ms: number; end_ms: number } | null;
  head_histogram: Histogram; release_histogram: Histogram; lanes: GroupStats[]; hands?: GroupStats[]; patterns: GroupStats[]; density: GroupStats[];
  thirds: GroupStats[]; sections: SectionStats[]; chord_spread: Summary;
  map_dna?: MapDna | null;
  accuracy_breakdown?: AccuracyBreakdown | null;
  co_hold?: CoHoldStats | null;
  insights: Insight[];
}

export interface Validation {
  status: "verified" | "approximate" | "mismatch" | "unsupported";
  recorded: Record<Judgement, number>; reconstructed: Record<Judgement, number>;
  recorded_accuracy: number; reconstructed_accuracy: number; recorded_max_combo: number; reconstructed_max_combo: number;
  recorded_score: number; reconstructed_score: number; notes: string[];
}

export interface ChartMeta {
  title: string; artist: string; creator: string; difficulty_name: string; key_count: number; note_count: number; ln_count: number;
  length_ms: number; dominant_bpm: number; avg_nps: number; peak_nps: number; local_offset_ms: number | null; online_offset_ms: number | null;
  game_difficulty: number | null; map_id: number | null; path: string | null;
}

export interface QuaverTimingConfig {
  fps_limiter_type: string | null;
  custom_fps_limit: number | null;
  smooth_audio_timing: boolean | null;
  device_period_ms: number | null;
  device_buffer_mult: number | null;
  device_buffer_ms: number | null;
}

export interface SessionDetail {
  play: PlaySummary; chart: ChartMeta | null; recorded: any;
  validation: { validation: Validation; windows_ms: number[]; rate: number; ended_early_at_ms: number | null } | null;
  analysis: SessionAnalysis | null; events: AnalysedEvent[] | null; analysis_version: string | null; plays_on_chart: number;
  lane_keys?: string[];
  pattern_rules: { bit: number; key: string; label: string; rule: string; tier?: "core" | "advanced"; category?: string }[];
  prediction_comparison?: PlayPredictionComparison | null;
  quaver_timing?: QuaverTimingConfig | null;
  timing_baseline?: TimingBaseline | null;
}

/** This chart's timing vs the player's usual timing on other charts (same offset, no per-map offsets). */
export interface TimingBaseline {
  player_median_ms: number;
  n_charts: number;
  chart_median_ms: number;
  chart_plays: number;
  chart_vs_player_ms: number;
  verdict: "map" | "player" | "neutral";
  suggested_local_offset_ms: number | null;
}

export interface ImportReport {
  scanned: number; imported: number; duplicates: number; verified: number; approximate: number; mismatch: number;
  unsupported: number; chart_missing: number; errors: string[];
}

export interface DimensionTrend {
  key: string; label: string; description: string; unit: string;
  points: { play_id: number; played_at_ms: number; value: number; n: number; chart_label: string }[];
  slope_per_week: number | null; recent_median: number | null; earlier_median: number | null; change: Interval | null; verdict: string;
}

export interface ExerciseTemplate {
  title: string; purpose: string; instructions: string[]; suggested_rate: number; target: string; focus: unknown; metric_key: string; calibration_first: boolean;
}
export interface Weakness {
  key: string; title: string; status: "verified" | "emerging"; plays_present: number; plays_eligible: number; metric_key: string;
  recent_median: number; example: Insight;
  evidence: { play_id: number; chart_label: string; played_at_ms: number; present: boolean; value: number; n: number }[];
  template: ExerciseTemplate | null;
}
export interface PracticeSection { start_ms: number; end_ms: number; lead_in_ms: number; focus_notes: number; focus_misses: number; focus_spread: number }
export interface Suggestion { play_id: number; chart_id: number; chart_label: string; rate: number; section: PracticeSection }
export interface WeaknessItem {
  weakness: Weakness;
  suggestion: Suggestion | null;
  alternatives?: Suggestion[];
  recently_completed_at?: number | null;
  needs_retest?: boolean;
}

export interface Phase { label: string; description: string; n_plays: number; median: number | null; vs_baseline: Interval | null; verdict: string }
export interface GradedRep {
  play_id: number | null;
  played_at_ms: number;
  chart_label: string;
  rate: number;
  accuracy: number | null;
  ended_early: boolean;
  is_clip: boolean;
  metric_value: number | null;
  threshold: number | null;
  unit: string;
  clean: boolean;
  tier: "clean" | "progress" | "building" | string;
  win?: string | null;
  is_warmup?: boolean;
  reason: string;
  source: string;
}
export interface DrillCoaching {
  threshold: number;
  threshold_label: string;
  unit: string;
  recommended_rate: number;
  rate_delta: number;
  rate_reason: string;
  stage: "start" | "build" | "step_up" | "step_down" | "retest_ready" | string;
  headline: string;
  detail: string;
  clean_streak: number;
  rough_streak: number;
  auto_reps: number;
  auto_clean: number;
  auto_progress: number;
  latest_metric: number | null;
  baseline_median: number | null;
  wins: string[];
  offset_confound_ms: number | null;
  graded_reps: GradedRep[];
}
export interface PollQuaverResult {
  changed: boolean;
  imported: number;
  latest_rep: {
    exercise_id: number;
    exercise_title: string;
    play_id: number | null;
    clean: boolean;
    tier?: "clean" | "progress" | "building" | string;
    win?: string | null;
    reason: string;
    headline: string;
    recommended_rate: number;
    rest_seconds: number;
    auto_reps: number;
    auto_clean: number;
    auto_progress?: number;
    target_reps: number;
  } | null;
}
export interface ApplyQuaverSettingResult {
  status: "applied" | "quaver_open" | "queued" | "restarted";
  setting: string;
  value: number;
  backup_path: string | null;
  quaver_running: boolean;
  in_game_path: string;
  reason?: string;
}
export interface Exercise {
  id: number; created_at: number; weakness_key: string; metric_key: string; title: string; purpose: string; instructions: string[];
  source_chart_id: number | null; practice_chart_id: number | null; section: PracticeSection | null; rate: number; target_reps: number;
  rest_seconds: number; target: string; baseline: { values: number[]; median: number }; status: "active" | "completed" | "abandoned";
  completed_at: number | null; notes: string; chart_label: string | null; chart_length_ms?: number | null; key_count?: number | null;
  evaluation: { metric_key: string; baseline: Phase; practice: Phase; retest: Phase; retention: Phase; transfer: Phase };
  coaching?: DrillCoaching;
  manual_attempts: number; clean_attempts: number; imported_attempts: number;
  attempts: { logged_at: number; clean: boolean; note: string }[];
}

export interface Device {
  id: number | null; name: string; audio_output: string; audio_connection: string; audio_settings: string; input_device: string;
  input_connection: string; polling_hz: number | null; display: string; refresh_hz: number | null; key_layout: string; notes: string;
  activated_at?: number | null; created_at?: number | null;
}

export type TestKind = "audio_tap" | "visual_tap" | "audio_visual_tap" | "loopback";
export interface TapResult {
  kind: TestKind; n_stimuli: number; n_matched: number; n_extra_taps: number; offsets_ms?: number[]; summary: Summary;
  median_ci: Interval | null; drift_ms_per_min: number | null; sufficient: boolean; components: string; limitations: string[]; notes: string[];
}
export interface CalibrationRun {
  id: number; kind: TestKind; created_at: number; result: TapResult; note: string; device_profile_id: number | null; device_name: string | null; params: any;
}
export interface OffsetRecommendation {
  n_charts: number; n_hits: number; estimate: Interval | null; per_chart: { chart_id: number; label: string; n: number; median: number }[];
  held_out_before: number | null; held_out_after: number | null; sign_agreement: number | null; recommended_change_ms: number | null;
  current_offset_ms: number | null; recommended_offset_ms: number | null; reasons: string[]; caveats: string[];
  /** Robust spread of chart medians: how much map timing varies between charts. */
  map_spread_ms?: number | null;
  /** Charts far from the rest; most likely mapped early/late, so not an offset problem. */
  off_mapped_charts?: { chart_id: number; label: string; n: number; median: number }[];
}

export interface AppInfo {
  app_version?: string;
  data_dir: string; schema_version: number; parser_version: string; analysis_version: string; quaver_dir: string | null;
  quaver_audio_offset: number | null; quaver_visual_offset: number | null;
  quaver_scroll_speed_4k?: number | null; quaver_fps_limit?: number | null; quaver_fps_limiter_type?: string | null;
  quaver_smooth_audio_timing?: boolean | null; quaver_device_buffer_ms?: number | null; quaver_volume_effect?: number | null;
  player_name: string | null; display_name: string | null;
  play_count: number; chart_count: number;
  /** Games with imported plays, most recently played first. */
  games?: GameId[];
  /** The game the coach, training and offset pages look at. */
  active_game?: GameId;
}

export interface PracticePackResult {
  pack_path: string; title: string; difficulty_name: string; note_count: number; audio_sliced: boolean; audio_note: string; launched: boolean;
}

export interface QuaverClipInfo {
  folder_name: string; title: string; difficulty_name: string; size_bytes: number;
}

export interface CleanupClipsResult {
  synced_plays: number; removed_folders: number; removed_packs: number; removed_db_rows: number; skipped_in_use: string[];
}

export interface ScrollSpeedBand {
  band: string; n_plays: number; median_bias_ms: number; median_mad_ms: number | null; avg_acc: number; is_current: boolean;
}

export interface LocalOffsetAudit {
  chart_id: number; label: string; n_hits: number; median_ms: number; vs_global_ms: number;
  current_local_offset_ms: number; suggested_local_offset_ms: number;
}

export interface QuaverAutoComparison {
  latest_chart: string; n_hits: number; mean_error_ms: number;
  quaver_suggested_change_ms: number; quaver_suggested_offset_ms: number | null;
}

export interface OffsetBucket {
  offset_ms: number;
  verified: boolean;
  n_plays: number;
  n_charts: number;
  n_hits: number;
  median_bias_ms: number;
  median_mad_ms: number | null;
  avg_accuracy: number;
  centered_bias_ms: number | null;
  is_current: boolean;
  is_sweet_spot: boolean;
}
export interface BeatLockDiagnostic {
  mode: "sound_locked" | "note_watching" | "mixed" | "insufficient" | string;
  label: string;
  detail: string;
  slope_k: number | null;
  slope_ci: Interval | null;
  paired_charts: number;
  preliminary: boolean;
  from_offset_ms: number | null;
  to_offset_ms: number | null;
  expected_shift_ms: number | null;
  observed_shift_ms: number | null;
}
export interface OffsetChasingStatus {
  active: boolean;
  reasons: string[];
  changes_7d: number;
  reversals_14d: number;
  hits_at_current: number;
  charts_at_current: number;
  hits_needed: number;
  charts_needed: number;
}
export interface OffsetChangeEvent {
  changed_at_ms: number;
  setting: string;
  from_value: number;
  to_value: number;
  hits_since_prev: number;
  charts_since_prev: number;
}
export interface OffsetProfile {
  buckets: OffsetBucket[];
  sweet_spot_offset_ms: number | null;
  beat_lock: BeatLockDiagnostic;
  chasing: OffsetChasingStatus;
  recommended_lever: "global_offset" | "visual_offset" | "cooldown" | "keep" | string;
  visual_offset_current_ms: number | null;
  visual_offset_suggested_ms: number | null;
  visual_offset_change_ms: number | null;
  visual_offset_reason: string | null;
  recent_changes: OffsetChangeEvent[];
}

export interface OffsetRecommendationResponse {
  recommendation: OffsetRecommendation;
  /** Game the recommendation is for; osu! advice is relative because replays don't record the offset. */
  game?: GameId;
  other_offset_plays: number;
  excluded_unknown_offset: number;
  offset_response: { from_offset: number; to_offset: number; expected_shift_ms: number; observed_shift_ms: number; follows: boolean; hits_from: number; hits_to: number } | null;
  excluded_local_offset: number;
  assumed_offset_plays: number;
  current_scroll_speed_4k?: number | null;
  scroll_speed_profile?: ScrollSpeedBand[];
  scroll_confound?: string | null;
  local_offset_audit?: LocalOffsetAudit[];
  quaver_auto_comparison?: QuaverAutoComparison | null;
  offset_profile?: OffsetProfile | null;
}

export interface CheckItem { category: string; status: "good" | "warn" | "info"; title: string; detail: string }
export interface QuaverConfigSummary {
  global_audio_offset: number | null; visual_offset: number | null;
  scroll_speed_4k?: number | null; scroll_speed_7k?: number | null; skin?: string | null;
  background_brightness?: number | null; volume_effect?: number | null; volume_global?: number | null;
  fps_limiter_type: string | null; custom_fps_limit: number | null; smooth_audio_timing?: boolean | null;
  fullscreen: boolean | null; device_period_ms: number | null; device_buffer_mult: number | null; audio_output_device: string | null;
  keys_4k: string[]; keys_7k: string[];
}
export interface SystemSnapshot {
  cpu: string; gpu: string; power_plan: string; usb_selective_suspend: boolean | null;
  monitor_name: string; resolution: string; refresh_hz: number | null; max_refresh_hz: number | null; display_connection: string;
  game_mode: boolean | null; hags_enabled: boolean | null; game_dvr_enabled: boolean | null; windowed_optimizations: boolean | null;
  default_audio_output: string; audio_sample_rate_hz: number | null; audio_bits: number | null; audio_enhancements_off: boolean | null;
  default_audio_input: string; keyboard_name: string; keyboard_polling_hint_hz: number | null; filter_keys_on: boolean | null; keyboard_delay: number | null;
  quaver: QuaverConfigSummary | null; checks: CheckItem[];
}

export interface HomeData {
  recent: PlaySummary[]; weaknesses: Weakness[]; key_count?: number | null;
  active_exercises: {
    id: number; title: string; created_at: number; target_reps: number;
    auto_reps?: number; auto_clean?: number; recommended_rate?: number;
    coaching_headline?: string; coaching_detail?: string;
  }[];
  calibration_tasks: { key: string; title: string; detail: string; to: string }[];
  next: { title: string; detail: string; action: string };
  validated_plays: number; total_plays: number; hero_image: string | null;
}

export type Verdict = "better" | "worse" | "unclear" | "not_enough";
export interface GrowthComparison {
  key: "accuracy" | "spread" | "bias" | "completed"; label: string; unit: string; better_when: "higher" | "lower" | "closer_to_zero";
  then: number | null; now: number | null; then_n: number; now_n: number; diff: Interval | null; verdict: Verdict; sentence: string;
}
export interface GrowthAttempt {
  play_id: number; played_at_ms: number; accuracy: number; completed: boolean; spread: number | null;
  bias?: number | null; marv_pct?: number | null; scroll_speed?: number | null; notes_judged?: number;
  jack_miss_rate?: number | null; jack_events?: number;
}
export interface ChartProgress {
  chart_id: number; label: string; rate: number; background_path: string | null; attempts: GrowthAttempt[];
  first: number; latest: number; best: number; change: number;
  bias_first?: number | null; bias_latest?: number | null;
  spread_first?: number | null; spread_latest?: number | null;
  marv_first?: number | null; marv_latest?: number | null;
}
export interface SittingRun {
  play_id: number; chart_id: number; chart_label: string; short_label: string; played_at_ms: number;
  accuracy: number; marv_pct: number | null; bias: number | null; spread: number | null;
  scroll_speed: number | null; game_offset_ms: number | null; completed: boolean; is_pb: boolean;
  notes_judged: number; jack_miss_rate: number | null; jack_events: number; frame_quant_ms: number | null;
}
export interface SettingDivider { before_index: number; label: string }
export interface AbRow { label: string; before: string; after: string; improved: boolean | null }
export interface AbCard { eyebrow: string; title: string; play_id_after: number; rows: AbRow[] }
export interface LatestSitting {
  start_ms: number; end_ms: number; headline: string; subheadline: string;
  runs: SittingRun[]; dividers: SettingDivider[]; ab_cards: AbCard[]; skill_wins: AbRow[];
  fps_warning: string | null;
  timing_warning_kind?: "fps_cap" | "audio_clock" | string | null;
  fatigue_nudge?: string | null;
}
export interface GrowthSession {
  start_ms: number; end_ms: number; plays: number; completed: number; accuracy_median: number; accuracy_q25: number; accuracy_q75: number;
  spread_median: number | null; bias_median: number | null; difficulty_mean: number | null; best_play_id: number; best_label: string;
  best_accuracy: number; gap_days: number | null;
}
export interface Milestone { played_at_ms: number; play_id: number; kind: "chart_best" | "first_clear" | "grade"; title: string; detail: string }
export interface Growth {
  total_plays: number; window: number; then_range: [number, number] | null; now_range: [number, number] | null;
  comparisons: GrowthComparison[]; difficulty_then: number | null; difficulty_now: number | null;
  charts: ChartProgress[]; charts_improved: number; charts_median_change: number | null; sessions: GrowthSession[]; milestones: Milestone[];
  latest_sitting?: LatestSitting | null;
  /** Key mode these numbers are for. */
  key_count?: number | null;
  /** Key modes with validated plays in the active game, in ascending order. */
  key_counts?: number[];
}

// ---- Adaptive Skill Model, Self-Correcting Calibration & Native Quaver Playlists ----

export type SkillsetKey = "stream" | "jumpstream" | "handstream" | "jackspeed" | "chordjack" | "technical" | "long_notes" | "stamina";
export type DifficultyZone = "comfort" | "reinforce" | "razors_edge" | "breakthrough" | "overwhelming";
export type CalibrationStatus = "insufficient_data" | "learning" | "calibrated" | "uncertain";
export type PlaylistSlotKey =
  | "todays_session"
  | "warm_up"
  | "push_limits"
  | "breakthrough"
  | "weakness_training"
  | "progress_validation"
  | "stamina"
  | "sight_reading"
  | "accuracy_training"
  | "skillset_exploration"
  | "rate_push"
  | "experiments";

export interface SkillState {
  skill: SkillsetKey;
  label: string;
  mu: number;
  sigma: number;
  width: number;
  n_obs: number;
  total_notes: number;
  last_played_ms: number | null;
  ceiling: number;
  frontier_nps: number;
  ceiling_nps: number;
  delta_30d: number | null;
  relative_strength: number | null;
}

export interface StaminaPoint {
  window_secs: number;
  sustained_nps: number;
  n_supporting: number;
}

export interface StaminaCurve {
  points: StaminaPoint[];
  burst_nps: number;
  decay_slope_k: number;
  comfortable_length_s: number;
  n_plays: number;
}

export interface SpreadCurvePoint {
  nps: number;
  mad_ms: number;
  n: number;
}

export interface SpreadCurve {
  points: SpreadCurvePoint[];
  coeff_a: number | null;
  exp_b: number;
  nps_at_20ms: number | null;
  nps_at_30ms: number | null;
  spread_at_frontier: number | null;
}

export interface PredictedSectionRisk {
  start_ms: number;
  end_ms: number;
  nps: number;
  primary_skill: SkillsetKey;
  predicted_raw_acc: number;
  predicted_mad_ms: number;
  predicted_misses: number;
  risk_score: number;
  reason: string;
}

export interface DeteriorationHypothesis {
  key: string;
  title: string;
  detail: string;
  evidence_level: EvidenceLevel;
}

export interface SectionPrediction {
  start_ms: number;
  end_ms: number;
  nps: number;
  peak_2s_nps: number;
  primary_skill: SkillsetKey;
  predicted_raw_acc: number;
  predicted_centered_acc: number;
  predicted_mad_ms: number;
  predicted_misses: number;
  cumulative_strain: number;
  risk_score: number;
}

export interface ChartPrediction {
  p_clear: number;
  predicted_acc: number;
  centered_predicted_acc: number;
  interval_lo: number;
  interval_hi: number;
  centered_interval_lo: number;
  centered_interval_hi: number;
  predicted_misses: number;
  misses_lo: number;
  misses_hi: number;
  predicted_miss_rate: number;
  predicted_mad_ms: number;
  mad_lo: number;
  mad_hi: number;
  predicted_bias_ms: number;
  p_target: number;
  zone: DifficultyZone;
  dominant_skill: SkillsetKey;
  effective_nps: number;
  uncertainty_pp: number;
  max_skill_gap: number;
  confidence_level: EvidenceLevel;
  confidence_score: number;
  confidence_note: string;
  archetype: string;
  struggle_sections: PredictedSectionRisk[];
  section_predictions?: SectionPrediction[];
  deterioration_hypotheses: DeteriorationHypothesis[];
}

export interface MetricCalibration {
  key: string;
  label: string;
  unit: string;
  n_evaluated: number;
  mae: number | null;
  signed_bias: number | null;
  coverage_80: number | null;
  winkler_80: number | null;
  crps: number | null;
  baseline_mean_mae: number | null;
  baseline_mean_winkler: number | null;
  baseline_diff_mae: number | null;
  beats_naive: boolean;
  beats_game_diff: boolean;
  below_rate?: number;
  above_rate?: number;
  paired_naive_n?: number;
  paired_naive_gain?: number | null;
  paired_naive_ci_lo?: number | null;
  paired_diff_n?: number;
  paired_diff_gain?: number | null;
  paired_diff_ci_lo?: number | null;
}

export interface CalibrationBin {
  lo: number;
  hi: number;
  n: number;
  mean_probability: number | null;
  clear_rate: number | null;
}

export interface SurvivalCalibration {
  n_evaluated: number;
  clear_rate: number | null;
  brier_score: number | null;
  log_loss: number | null;
  baseline_rate_brier: number | null;
  baseline_diff_brier: number | null;
  beats_base_rate: boolean;
  beats_game_diff: boolean;
  reliability?: number;
  resolution?: number;
  uncertainty?: number;
  calibration_bins?: CalibrationBin[];
  paired_base_n?: number;
  paired_base_gain?: number | null;
  paired_base_ci_lo?: number | null;
  paired_diff_n?: number;
  paired_diff_gain?: number | null;
  paired_diff_ci_lo?: number | null;
}

export interface SubsetAuditSummary {
  n_evaluated: number;
  mae_pp: number | null;
  signed_bias_pp: number | null;
  coverage_80: number | null;
  winkler_80: number | null;
  survival_brier: number | null;
}

export interface ArchetypeCalibration {
  skill: SkillsetKey;
  label: string;
  n_evaluated: number;
  mae_pp: number | null;
  signed_bias_pp: number | null;
  coverage_80: number | null;
  winkler_80: number | null;
  mad_mae_ms: number | null;
  miss_mae: number | null;
  clear_rate: number | null;
}

export interface PredictionAuditPoint {
  play_id: number;
  chart_hash?: string;
  chart_label: string;
  played_at_ms: number;
  is_unfamiliar?: boolean;
  p_clear?: number;
  survived?: boolean;
  predicted_acc: number;
  actual_acc: number;
  error_pp: number;
  interval_lo: number;
  interval_hi: number;
  in_80_interval: boolean;
  winkler_80?: number;
  crps?: number;
  p_target: number;
  hit_target: boolean;
  rate: number;
  primary_skill: SkillsetKey;
}

export interface CalibrationReport {
  n_evaluated: number;
  mae_pp: number | null;
  rmse_pp: number | null;
  signed_bias_pp: number | null;
  brier_score: number | null;
  interval_80_coverage: number | null;
  winkler_80_pp?: number | null;
  crps_pp?: number | null;
  baseline_mean_mae_pp: number | null;
  baseline_mean_winkler_pp?: number | null;
  baseline_diff_mae_pp: number | null;
  skill_vs_naive_gain_pp: number;
  beats_naive: boolean;
  beats_game_diff: boolean;
  weight_skill: number;
  weight_game_diff: number;
  weight_mean: number;
  learned_rate_exponent: number;
  learned_acc_slope: number;
  residual_sd_pp: number;
  skill_only_mae_pp: number | null;
  mae_trend_pp: number | null;
  survival?: SurvivalCalibration;
  metrics?: MetricCalibration[];
  unfamiliar_audit?: SubsetAuditSummary;
  familiar_audit?: SubsetAuditSummary;
  by_archetype?: ArchetypeCalibration[];
  status: CalibrationStatus;
  verdict: string;
  recent_points: PredictionAuditPoint[];
}

export interface HandLaneProfile {
  weaker_hand: string | null;
  hand_gap_ms: number | null;
  weakest_lane: number | null;
  lane_gap_ms: number | null;
}

export interface PlayerSkillModel {
  model_version: string;
  key_count: number;
  n_plays: number;
  target_acc: number;
  overall_frontier_nps: number;
  overall_ceiling_nps: number;
  typical_clear_diff?: number | null;
  ceiling_clear_diff?: number | null;
  typical_clear_nps?: number;
  skills: SkillState[];
  weakest_skill: SkillsetKey | null;
  strongest_skill: SkillsetKey | null;
  skill_imbalance: number;
  rust_days: number;
  is_rusty: boolean;
  stamina: StaminaCurve;
  spread_curve: SpreadCurve;
  hand_profile: HandLaneProfile;
  calibration: CalibrationReport;
  built_at_ms: number;
}

export interface PlannedItem {
  md5: string;
  chart_id: number | null;
  map_id: number | null;
  mapset_id: number | null;
  title: string;
  artist: string;
  difficulty_name: string;
  creator: string;
  background_path: string | null;
  rate: number;
  game_difficulty?: number | null;
  avg_nps?: number;
  p_clear?: number;
  predicted_acc: number;
  centered_predicted_acc?: number;
  interval_lo: number;
  interval_hi: number;
  centered_interval_lo?: number;
  centered_interval_hi?: number;
  predicted_misses?: number;
  misses_lo?: number;
  misses_hi?: number;
  predicted_mad_ms?: number;
  mad_lo?: number;
  mad_hi?: number;
  predicted_bias_ms?: number;
  p_target: number;
  target_acc: number;
  zone: DifficultyZone;
  role: string;
  primary_skill: SkillsetKey;
  reason: string;
  what_it_challenges?: string;
  confidence_level?: EvidenceLevel | null;
  confidence_score?: number;
  confidence_note?: string;
  is_unfamiliar?: boolean;
  struggle_sections?: PredictedSectionRisk[];
  deterioration_hypotheses?: DeteriorationHypothesis[];
  pattern_summary: string;
  pattern_tags?: string[];
  length_ms: number;
  score: number;
}

export interface PlannedPlaylist {
  slot: PlaylistSlotKey;
  slot_key: PlaylistSlotKey;
  name: string;
  creator: string;
  description: string;
  rate: number | null;
  items: PlannedItem[];
  rationale: string;
}

export interface FullTrainingPlan {
  planner_version: string;
  model_version: string;
  generated_at_ms: number;
  target_acc: number;
  session_mix: [string, number][];
  playlists: PlannedPlaylist[];
  notes: string[];
}

export interface ManagedPlaylistState {
  slot_key: string;
  quaver_playlist_id: number | null;
  name: string;
  enabled: boolean;
  last_synced_at: number | null;
  synced_count: number;
}

export interface LivePredictionSummary {
  n_resolved: number;
  n_pending: number;
  n_unfamiliar_resolved?: number;
  mae_pp: number | null;
  signed_bias_pp: number | null;
  coverage_80: number | null;
  winkler_80_pp?: number | null;
  survival_brier?: number | null;
  version_note?: string | null;
}

export interface MetricComparison {
  key: string;
  label: string;
  predicted_text: string;
  actual_text: string;
  delta_text: string;
  in_interval: boolean | null;
  tone: "as_expected" | "better" | "worse";
}

export interface DiscrepancyHypothesis {
  key: string;
  title: string;
  detail: string;
  evidence_level: EvidenceLevel;
}

export interface SectionComparison {
  start_ms: number;
  end_ms: number;
  nps: number;
  predicted_raw_acc: number;
  actual_raw_acc: number;
  predicted_mad_ms: number;
  actual_mad_ms: number;
  predicted_misses: number;
  actual_misses: number;
}

export interface DiscrepancyReport {
  source: "prospective" | "prequential_backtest";
  verdict: "as_predicted" | "outperformed" | "underperformed" | "unexpected_clear" | "unexpected_fail";
  headline: string;
  surprise_z: number;
  is_unfamiliar: boolean;
  winkler_acc: number | null;
  brier_clear: number;
  section_correlation: number | null;
  metrics: MetricComparison[];
  hypotheses: DiscrepancyHypothesis[];
  what_system_learned: string;
  suggested_experiment_key: string | null;
  section_comparisons: SectionComparison[];
}

export interface PlayPredictionComparison {
  prediction_id: number | null;
  recorded_at_ms: number | null;
  slot_key: string | null;
  prediction: ChartPrediction;
  report: DiscrepancyReport;
}

export interface ProgressionInsight {
  key: string;
  title: string;
  detail: string;
  evidence_level: EvidenceLevel;
}

export interface SkillTrajectory {
  skill: SkillsetKey;
  label: string;
  n_obs: number;
  recent_30d_obs: number;
  delta_30d_pct: number | null;
  recent_unfamiliar_residual_pp: number | null;
  status: "improving" | "plateau" | "declining" | "insufficient_data";
  evidence_level: EvidenceLevel;
  detail: string;
}

export interface WeaknessResolution {
  skill: SkillsetKey;
  label: string;
  status: "resolved" | "improving" | "persistent" | "insufficient_evidence";
  unfamiliar_plays_recent: number;
  detail: string;
  evidence_level: EvidenceLevel;
}

export interface CusumDriftReport {
  n_sittings: number;
  cusum_pos: number;
  cusum_neg: number;
  threshold: number;
  status: "upward_drift" | "downward_drift" | "stable" | "insufficient_data";
  summary: string;
  evidence_level: EvidenceLevel;
  n_survival_sittings?: number;
  mean_survival_residual?: number | null;
}

export interface ProgressionIntelligence {
  headline: string;
  transfer: {
    unfamiliar_n: number;
    familiar_n: number;
    unfamiliar_recent_residual_pp: number | null;
    unfamiliar_trend_pp: number | null;
    familiar_vs_unfamiliar_gap_pp: number | null;
    verdict: string;
    evidence_level: EvidenceLevel;
  };
  skill_trajectories: SkillTrajectory[];
  fatigue: {
    fresh_n: number;
    fatigued_n: number;
    fresh_residual_pp: number | null;
    fatigued_residual_pp: number | null;
    fatigue_cost_pp: number | null;
    verdict: string;
    evidence_level: EvidenceLevel;
  };
  difficulty_dosing: {
    sittings_analyzed: number;
    best_zone: DifficultyZone | null;
    overwhelming_rate: number;
    verdict: string;
    evidence_level: EvidenceLevel;
  };
  weakness_resolutions: WeaknessResolution[];
  fastest_responding_skill: SkillsetKey | null;
  insights: ProgressionInsight[];
  drift_monitor?: CusumDriftReport | null;
}

export interface CatalogSyncReport {
  total: number;
  newly_indexed: number;
  updated: number;
  removed: number;
  skipped: number;
}

export interface PlaylistSyncResult {
  mode: "sqlite" | "live-ipc" | "queued" | string;
  synced: number;
  removed: number;
  skipped_missing_md5s: number;
  backup_path: string | null;
  quaver_running: boolean;
  playlist_ids: [string, number][];
  notes: string[];
}

export interface ExistingQuaverPlaylist {
  id: number;
  name: string;
  creator: string;
  description: string;
  map_count: number;
  is_rhythmsync: boolean;
}

export type EvidenceLevel =
  | "verified_measurement"
  | "supported_observation"
  | "testable_hypothesis"
  | "insufficient_evidence";

export interface EvidenceClaim {
  key: string;
  level: EvidenceLevel;
  title: string;
  summary: string;
  evidence: string;
  action_hint: string | null;
}

export type ExperimentKind =
  | "mirror_hand_asymmetry"
  | "speed_rushing_vs_offset"
  | "rate_pattern_isolation"
  | "prediction_discrepancy_probe";
export type ExperimentStatus = "proposed" | "in_progress" | "confirmed" | "refuted" | "inconclusive";

export interface ExperimentTargetChart {
  md5: string;
  chart_id: number | null;
  map_id: number | null;
  mapset_id: number | null;
  title: string;
  difficulty_name: string;
  instruction: string;
  mod_required: string;
  rate: number;
  has_control_play: boolean;
  has_test_play: boolean;
}

export interface ExperimentOutcomeBranch {
  condition: string;
  interpretation: string;
}

export interface ExperimentReport {
  id: string;
  kind: ExperimentKind;
  status: ExperimentStatus;
  evidence_level: EvidenceLevel;
  title: string;
  observed: string;
  hypothesis: string;
  protocol: string;
  controls_note: string;
  branches: ExperimentOutcomeBranch[];
  verdict: string;
  pairs_completed: number;
  pairs_target: number;
  effect_estimate: number | null;
  effect_unit: string | null;
  confound_warnings: string[];
  target_charts: ExperimentTargetChart[];
  e_value?: number | null;
  e_threshold?: number;
  exact_paired_p?: number | null;
  evidence_note?: string;
}

export interface ExperimentSuite {
  claims: EvidenceClaim[];
  experiments: ExperimentReport[];
  confirmed_weaker_hand: string | null;
  refuted_hand_weakness: boolean;
  playlist_md5s: string[];
}

export interface TrainingCoachResponse {
  key_count: number;
  available_key_counts: number[];
  catalog_count: number;
  in_session_fatigue: boolean;
  quaver_running: boolean;
  pending_playlist_sync: boolean;
  auto_sync_playlists: boolean;
  model: PlayerSkillModel;
  plan: FullTrainingPlan;
  live_predictions: LivePredictionSummary;
  managed_playlists: ManagedPlaylistState[];
  experiments?: ExperimentSuite;
  progression?: ProgressionIntelligence;
}

export interface TrainingCoachRequest {
  key_count?: number;
  push_bias?: number;
  target_acc?: number | null;
  playlist_size?: number;
  include_rate_push?: boolean;
  seed?: number;
  read_only?: boolean;
}

// ---- Commands ----

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  inspectSystem: () => invoke<SystemSnapshot>("inspect_system"),
  setQuaverDir: (path: string) => invoke<void>("set_quaver_dir", { path }),
  scanQuaver: () => invoke<ImportReport>("scan_quaver"),
  osuInfo: () => invoke<OsuInfo>("osu_info"),
  setOsuDir: (path: string) => invoke<"lazer" | "stable">("set_osu_dir", { path }),
  scanOsu: () => invoke<ImportReport>("scan_osu"),
  pollOsuChanges: (full = false) => invoke<ImportReport>("poll_osu_changes", { full }),
  pollQuaverChanges: () => invoke<PollQuaverResult>("poll_quaver_changes"),
  importFiles: (paths: string[]) => invoke<ImportReport>("import_files", { paths }),
  recomputeAll: () => invoke<ImportReport>("recompute_all"),
  listPlays: () => invoke<PlaySummary[]>("list_plays"),
  getSession: (id: number) => invoke<SessionDetail>("get_session", { id }),
  updatePlay: (update: { id: number; tags?: string; device_profile_id?: number | null }) => invoke<void>("update_play", { update }),
  getProfile: (keyCount?: number) => invoke<{ dimensions: DimensionTrend[]; validated_plays: number; key_count: number | null }>("get_profile", { keyCount }),
  getGrowth: (window: number, keyCount?: number) => invoke<Growth>("get_growth", { window, keyCount }),
  getWeaknesses: (keyCount?: number) => invoke<{ weaknesses: WeaknessItem[]; validated_plays: number; key_count: number | null }>("get_weaknesses", { keyCount }),
  createExercise: (input: { weakness_key: string; rate: number | null; target_reps: number; rest_seconds: number; notes: string; chart_id?: number | null }, keyCount?: number) => invoke<number>("create_exercise", { input, keyCount }),
  listExercises: () => invoke<Exercise[]>("list_exercises"),
  logAttempt: (exerciseId: number, clean: boolean, note: string) => invoke<void>("log_attempt", { exerciseId, clean, note }),
  updateExerciseRate: (exerciseId: number, rate: number) => invoke<void>("update_exercise_rate", { exerciseId, rate }),
  setExerciseStatus: (id: number, status: string) => invoke<{ status: string; synced_plays: number; cleanup: { removed_folders: number; skipped_in_use: string[] } | null }>("set_exercise_status", { id, status }),
  deleteExercise: (id: number) => invoke<void>("delete_exercise", { id }),
  listDevices: () => invoke<Device[]>("list_devices"),
  saveDevice: (device: Device) => invoke<number>("save_device", { device }),
  activateDevice: (id: number) => invoke<void>("activate_device", { id }),
  deleteDevice: (id: number) => invoke<void>("delete_device", { id }),
  saveTapRun: (run: { kind: TestKind; interval_ms: number; stimuli_ms: number[]; taps_ms: number[]; warmup: number; reported_latency_ms: number | null; note: string; environment: unknown }) =>
    invoke<{ id: number; result: TapResult }>("save_tap_run", { run }),
  saveLoopbackRun: (run: { scheduled_ms: number[]; onsets_ms: number[]; interval_ms: number; note: string; environment: unknown }) =>
    invoke<{ id: number; result: TapResult }>("save_loopback_run", { run }),
  listCalibrationRuns: () => invoke<{ runs: CalibrationRun[]; repeatability: { device_profile_id: number | null; kind: string; runs: number; median_of_runs: number; sd_between_runs: number | null }[] }>("list_calibration_runs"),
  compareRuns: (a: number, b: number) => invoke<{ label_a: string; label_b: string; difference: Interval | null; conclusive: boolean; explanation: string }>("compare_runs", { a, b }),
  deleteCalibrationRun: (id: number) => invoke<void>("delete_calibration_run", { id }),
  offsetRecommendation: () => invoke<OffsetRecommendationResponse>("offset_recommendation"),
  applyQuaverSetting: (setting: string, value: number, mode?: "auto" | "queue" | "restart") =>
    invoke<ApplyQuaverSettingResult>("apply_quaver_setting", { setting, value, mode: mode ?? null }),
  listPendingQuaverSettings: () => invoke<{ setting: string; value: number }[]>("list_pending_quaver_settings"),
  openExternalUrl: (url: string) => invoke<void>("open_external_url", { url }),
  launchInQuaver: (opts: { chartId?: number; playId?: number; mapId?: number; mapsetId?: number }) =>
    invoke<{ launched: boolean; mode: string; target: string | null; title: string }>("launch_in_quaver", {
      chartId: opts.chartId ?? null,
      playId: opts.playId ?? null,
      mapId: opts.mapId ?? null,
      mapsetId: opts.mapsetId ?? null,
    }),
  syncChartCatalog: () => invoke<CatalogSyncReport>("sync_chart_catalog"),
  getTrainingCoach: (req?: TrainingCoachRequest) =>
    invoke<TrainingCoachResponse>("get_training_coach", { req: req ?? {} }),
  predictChartPreview: (md5: string, rate?: number, mods?: number) =>
    invoke<ChartPrediction>("predict_chart_preview", { md5, rate: rate ?? null, mods: mods ?? null }),
  setChartPreference: (md5: string, pref: -1 | 0 | 1) =>
    invoke<void>("set_chart_preference", { md5, pref }),
  setPlaylistSlotEnabled: (slotKey: string, enabled: boolean) =>
    invoke<void>("set_playlist_slot_enabled", { slotKey, enabled }),
  syncQuaverPlaylists: (opts?: { mode?: "auto" | "live" | "queue"; req?: TrainingCoachRequest }) =>
    invoke<PlaylistSyncResult>("sync_quaver_playlists", {
      mode: opts?.mode ?? "auto",
      req: opts?.req ?? {},
    }),
  listQuaverPlaylists: () => invoke<ExistingQuaverPlaylist[]>("list_quaver_playlists"),
  removeQuaverPlaylists: () => invoke<PlaylistSyncResult>("remove_quaver_playlists"),
  createPracticeClip: (input: { chart_id: number; start_ms: number; end_ms: number; lead_in_ms?: number; loops?: number; focus_label?: string; launch?: boolean; exercise_id?: number }) =>
    invoke<PracticePackResult>("create_practice_clip", { input }),
  listQuaverClips: () => invoke<QuaverClipInfo[]>("list_quaver_clips"),
  cleanupQuaverClips: (opts?: { titlePrefix?: string; syncFirst?: boolean }) =>
    invoke<CleanupClipsResult>("cleanup_quaver_clips", { titlePrefix: opts?.titlePrefix ?? null, syncFirst: opts?.syncFirst ?? true }),
  getHome: () => invoke<HomeData>("get_home"),
  getSettings: () => invoke<Record<string, string>>("get_settings"),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  backupNow: () => invoke<string>("backup_now"),
  listBackups: () => invoke<{ path: string; size: number; name: string }[]>("list_backups"),
  restoreBackup: (path: string) => invoke<void>("restore_backup", { path }),
};
