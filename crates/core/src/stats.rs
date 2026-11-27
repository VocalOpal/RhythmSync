//! Small, dependency-free robust statistics. Deterministic (seeded bootstrap).

use serde::{Deserialize, Serialize};

pub fn mean(x: &[f64]) -> f64 {
    if x.is_empty() {
        return f64::NAN;
    }
    x.iter().sum::<f64>() / x.len() as f64
}

/// Sample standard deviation (n-1).
pub fn sd(x: &[f64]) -> f64 {
    if x.len() < 2 {
        return f64::NAN;
    }
    let m = mean(x);
    (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (x.len() - 1) as f64).sqrt()
}

pub fn sorted(x: &[f64]) -> Vec<f64> {
    let mut v: Vec<f64> = x.iter().copied().filter(|v| v.is_finite()).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    v
}

/// Linear-interpolated quantile on sorted data (type 7, as R/NumPy default).
pub fn quantile_sorted(s: &[f64], q: f64) -> f64 {
    if s.is_empty() {
        return f64::NAN;
    }
    let h = (s.len() - 1) as f64 * q.clamp(0.0, 1.0);
    let lo = h.floor() as usize;
    let hi = h.ceil() as usize;
    s[lo] + (h - lo as f64) * (s[hi] - s[lo])
}

/// O(n) in-place median on a slice of finite f64 values (mutates element order).
#[inline]
pub fn median_inplace(buf: &mut [f64]) -> f64 {
    let n = buf.len();
    if n == 0 {
        return f64::NAN;
    }
    let mid = n / 2;
    let (_, hi, _) = buf.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    let hi_val = *hi;
    if n % 2 == 1 {
        hi_val
    } else {
        let lo_val = buf[..mid].iter().copied().fold(f64::NEG_INFINITY, f64::max);
        0.5 * (lo_val + hi_val)
    }
}

/// O(n) in-place MAD (scaled by 1.4826) on a slice of finite f64 values (mutates buffer).
#[inline]
pub fn mad_inplace(buf: &mut [f64]) -> f64 {
    if buf.is_empty() {
        return f64::NAN;
    }
    let m = median_inplace(buf);
    for v in buf.iter_mut() {
        *v = (*v - m).abs();
    }
    median_inplace(buf) * 1.4826
}

pub fn median(x: &[f64]) -> f64 {
    let mut v: Vec<f64> = x.iter().copied().filter(|v| v.is_finite()).collect();
    median_inplace(&mut v)
}

/// Median absolute deviation, scaled by 1.4826 so it estimates SD under normality.
pub fn mad(x: &[f64]) -> f64 {
    let mut v: Vec<f64> = x.iter().copied().filter(|v| v.is_finite()).collect();
    mad_inplace(&mut v)
}

/// Fast dispatch: uses zero-allocation O(n) quickselect when `stat` is `median` or `mad`
/// and all inputs are finite (guaranteed by callers in analysis/calibration/growth).
#[inline]
fn eval_stat_inplace(stat: fn(&[f64]) -> f64, buf: &mut [f64], all_finite: bool) -> f64 {
    if all_finite {
        let p = stat as *const () as usize;
        if p == median as *const () as usize {
            return median_inplace(buf);
        }
        if p == mad as *const () as usize {
            return mad_inplace(buf);
        }
    }
    stat(buf)
}

/// Rousseeuw & Croux (1993) S_n robust scale estimator:
/// `1.1926 * c_n * lomed_i himed_j |x_i - x_j|`.
/// Achieves 58% Gaussian efficiency (vs 37% for MAD), 50% breakdown point,
/// does not assume symmetry around the median, and resists collapse on
/// integer-quantized timing data. Runs in O(n log n) via binary search on sorted input.
pub fn sn_scale(x: &[f64]) -> f64 {
    let s = sorted(x);
    sn_scale_sorted(&s)
}

fn sn_scale_sorted(s: &[f64]) -> f64 {
    let n = s.len();
    if n < 2 {
        return f64::NAN;
    }
    // For each i, find the upper median (index n/2 in 0-based sorted order of all n distances
    // including 0 = |s[i] - s[i]|) of {|s[i] - s[j]| : 0 <= j < n}.
    let target = n / 2; // count of j with |s[i] - s[j]| <= d must be >= target + 1
    let mut inner = Vec::with_capacity(n);
    for i in 0..n {
        let xi = s[i];
        // Binary search the smallest k-th distance among left (0..=i) and right (i..n).
        // The count of elements in [xi - d, xi + d] is monotonic in d.
        let mut lo = 0.0f64;
        let mut hi = (xi - s[0]).max(s[n - 1] - xi);
        // Since distances are drawn from a finite set, locate the exact element via rank search.
        // Merge-free O(log n) search: expand two pointers from i using binary search on distance.
        for _ in 0..48 {
            let mid = 0.5 * (lo + hi);
            let l = s.partition_point(|&v| v < xi - mid);
            let r = s.partition_point(|&v| v <= xi + mid);
            if r - l > target {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        inner.push(hi);
    }
    inner.sort_by(|a, b| a.total_cmp(b));
    // Lower median of inner medians: index (n - 1) / 2.
    let raw = inner[(n - 1) / 2];
    // Finite-sample correction factor c_n from Croux & Rousseeuw (1992).
    let cn = match n {
        2 => 0.743,
        3 => 1.851,
        4 => 0.954,
        5 => 1.351,
        6 => 0.993,
        7 => 1.198,
        8 => 1.005,
        9 => 1.131,
        n if n % 2 == 1 => n as f64 / (n as f64 - 0.9),
        _ => 1.0,
    };
    1.1926 * cn * raw
}

/// Standard normal two-sided p-value `2 * (1 - Phi(|z|))` via Abramowitz & Stegun (7.1.26).
pub fn normal_two_sided_p(z: f64) -> f64 {
    if !z.is_finite() {
        return 1.0;
    }
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    (poly * (-x * x).exp()).clamp(0.0, 1.0)
}

/// Benjamini & Hochberg (1995) step-up False Discovery Rate control at level `q`.
/// Returns a boolean mask of rejected hypotheses in the original input order.
pub fn benjamini_hochberg(p_values: &[f64], q: f64) -> Vec<bool> {
    benjamini_hochberg_q(p_values).into_iter().map(|adj| adj <= q).collect()
}

/// Benjamini & Hochberg (1995) step-up FDR-adjusted q-values in original order.
pub fn benjamini_hochberg_q(p_values: &[f64]) -> Vec<f64> {
    let m = p_values.len();
    if m == 0 {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&i, &j| p_values[i].total_cmp(&p_values[j]));
    let mut adj = vec![1.0f64; m];
    let mut running_min = 1.0f64;
    for rank0 in (0..m).rev() {
        let k = rank0 + 1;
        let idx = order[rank0];
        let val = (p_values[idx] * m as f64 / k as f64).min(1.0);
        running_min = running_min.min(val);
        adj[idx] = running_min;
    }
    adj
}

/// Lag-1 autocorrelation (do consecutive errors resemble each other?).
pub fn lag1_autocorr(x: &[f64]) -> f64 {
    if x.len() < 3 {
        return f64::NAN;
    }
    let m = mean(x);
    let den: f64 = x.iter().map(|v| (v - m).powi(2)).sum();
    if den == 0.0 {
        return 0.0;
    }
    let num: f64 = x.windows(2).map(|w| (w[0] - m) * (w[1] - m)).sum();
    num / den
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Regression {
    pub slope: f64,
    pub intercept: f64,
    pub slope_se: f64,
    pub n: usize,
}

impl Regression {
    /// |t| for the slope; > ~2 suggests a real trend.
    pub fn t(&self) -> f64 {
        if self.slope_se > 0.0 { self.slope / self.slope_se } else { 0.0 }
    }
}

/// Ordinary least squares y = a + b x.
pub fn linreg(xs: &[f64], ys: &[f64]) -> Option<Regression> {
    let n = xs.len().min(ys.len());
    if n < 3 {
        return None;
    }
    let mx = mean(&xs[..n]);
    let my = mean(&ys[..n]);
    let sxx: f64 = xs[..n].iter().map(|x| (x - mx).powi(2)).sum();
    if sxx == 0.0 {
        return None;
    }
    let sxy: f64 = (0..n).map(|i| (xs[i] - mx) * (ys[i] - my)).sum();
    let b = sxy / sxx;
    let a = my - b * mx;
    let rss: f64 = (0..n).map(|i| (ys[i] - a - b * xs[i]).powi(2)).sum();
    let se = (rss / (n as f64 - 2.0) / sxx).sqrt();
    Some(Regression { slope: b, intercept: a, slope_se: se, n })
}

/// OLS slope with Newey & West (1987) Bartlett-kernel Heteroskedasticity and
/// Autocorrelation Consistent (HAC) standard error, using the Newey & West (1994)
/// automatic lag truncation `floor(4 * (n / 100)^(2/9))`.
/// Valid when timing errors are serially correlated across consecutive notes/beats.
pub fn linreg_hac(xs: &[f64], ys: &[f64]) -> Option<Regression> {
    let base = linreg(xs, ys)?;
    let n = base.n;
    if n < 6 {
        return Some(base);
    }
    let mx = mean(&xs[..n]);
    let sxx: f64 = xs[..n].iter().map(|x| (x - mx).powi(2)).sum();
    let u: Vec<f64> = (0..n)
        .map(|i| (xs[i] - mx) * (ys[i] - base.intercept - base.slope * xs[i]))
        .collect();
    let max_lag = ((4.0 * (n as f64 / 100.0).powf(2.0 / 9.0)).floor() as usize).clamp(1, (n / 4).max(1));
    let mut v: f64 = u.iter().map(|v| v * v).sum();
    for lag in 1..=max_lag {
        let w = 1.0 - (lag as f64) / (max_lag as f64 + 1.0);
        let cov: f64 = (lag..n).map(|i| u[i] * u[i - lag]).sum();
        v += 2.0 * w * cov;
    }
    // Small-sample DOF adjustment n / (n - 2).
    let dof = n as f64 / (n as f64 - 2.0);
    let se_hac = (dof * v.max(0.0)).sqrt() / sxx;
    Some(Regression { slope: base.slope, intercept: base.intercept, slope_se: se_hac, n })
}

/// Theil–Sen slope: robust trend estimate (median of pairwise slopes).
pub fn theil_sen(xs: &[f64], ys: &[f64]) -> Option<f64> {
    let n = xs.len().min(ys.len());
    if n < 3 {
        return None;
    }
    let mut slopes = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in i + 1..n {
            let dx = xs[j] - xs[i];
            if dx.abs() > 1e-12 {
                slopes.push((ys[j] - ys[i]) / dx);
            }
        }
    }
    if slopes.is_empty() { None } else { Some(median(&slopes)) }
}

/// SplitMix64 — tiny deterministic PRNG for reproducible bootstrap intervals.
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    pub fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub fn default_nan() -> f64 {
    f64::NAN
}

/// JSON has no NaN: serde_json writes NaN as `null`. Read `null` back as NaN so stored analyses round-trip.
pub fn f64_or_nan<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Interval {
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub estimate: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub lo: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub hi: f64,
}

impl Interval {
    pub fn excludes_zero(&self) -> bool {
        self.lo > 0.0 || self.hi < 0.0
    }
}

const BOOT: usize = 1000;

/// Percentile bootstrap 95% CI of a statistic (i.i.d. observations).
pub fn bootstrap_ci(x: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Option<Interval> {
    if x.len() < 5 {
        return None;
    }
    let all_finite = x.iter().all(|v| v.is_finite());
    let mut rng = Rng::new(seed ^ x.len() as u64);
    let mut buf = vec![0.0; x.len()];
    let mut res = Vec::with_capacity(BOOT);
    for _ in 0..BOOT {
        for b in buf.iter_mut() {
            *b = x[rng.below(x.len())];
        }
        res.push(eval_stat_inplace(stat, &mut buf, all_finite));
    }
    let s = sorted(&res);
    Some(Interval { estimate: stat(x), lo: quantile_sorted(&s, 0.025), hi: quantile_sorted(&s, 0.975) })
}

/// Stationary Block Bootstrap 95% CI (Politis & Romano 1994, JASA) for serially
/// correlated sequences (e.g., consecutive rhythm timing errors / tap asynchronies).
/// Expected block length adapts automatically to positive lag-1 autocorrelation;
/// collapses cleanly to i.i.d. bootstrap when lag-1 autocorrelation <= 0.05.
pub fn stationary_bootstrap_ci(x: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Option<Interval> {
    let n = x.len();
    if n < 5 {
        return None;
    }
    let r1 = lag1_autocorr(x);
    let mean_block = if r1.is_finite() && r1 > 0.05 {
        let r = r1.min(0.95);
        ((1.0 + 2.0 * r / (1.0 - r)).ceil() as usize).clamp(1, (n / 4).max(1))
    } else {
        1
    };
    if mean_block <= 1 {
        return bootstrap_ci(x, stat, seed);
    }
    let all_finite = x.iter().all(|v| v.is_finite());
    let p_new = 1.0 / mean_block as f64;
    let mut rng = Rng::new(seed ^ (n as u64).wrapping_mul(0x517CC1B727220A95));
    let mut buf = vec![0.0; n];
    let mut res = Vec::with_capacity(BOOT);
    for _ in 0..BOOT {
        let mut idx = rng.below(n);
        for b in buf.iter_mut() {
            *b = x[idx];
            if rng.next_f64() < p_new {
                idx = rng.below(n);
            } else {
                idx = (idx + 1) % n;
            }
        }
        res.push(eval_stat_inplace(stat, &mut buf, all_finite));
    }
    let s = sorted(&res);
    Some(Interval { estimate: stat(x), lo: quantile_sorted(&s, 0.025), hi: quantile_sorted(&s, 0.975) })
}

/// Bootstrap 95% CI for `stat(a) - stat(b)` (independent samples).
pub fn bootstrap_diff(a: &[f64], b: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Option<Interval> {
    if a.len() < 5 || b.len() < 5 {
        return None;
    }
    let fa = a.iter().all(|v| v.is_finite());
    let fb = b.iter().all(|v| v.is_finite());
    let mut rng = Rng::new(seed ^ ((a.len() as u64) << 20) ^ b.len() as u64);
    let mut ba = vec![0.0; a.len()];
    let mut bb = vec![0.0; b.len()];
    let mut res = Vec::with_capacity(BOOT);
    for _ in 0..BOOT {
        for v in ba.iter_mut() {
            *v = a[rng.below(a.len())];
        }
        for v in bb.iter_mut() {
            *v = b[rng.below(b.len())];
        }
        res.push(eval_stat_inplace(stat, &mut ba, fa) - eval_stat_inplace(stat, &mut bb, fb));
    }
    let s = sorted(&res);
    Some(Interval { estimate: stat(a) - stat(b), lo: quantile_sorted(&s, 0.025), hi: quantile_sorted(&s, 0.975) })
}

/// Bootstrap 95% CI for `|stat(a)| - |stat(b)|` (distance from zero, e.g. timing bias).
/// Negative means `a` is closer to zero than `b`.
pub fn bootstrap_abs_diff(a: &[f64], b: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Option<Interval> {
    if a.len() < 5 || b.len() < 5 {
        return None;
    }
    let fa = a.iter().all(|v| v.is_finite());
    let fb = b.iter().all(|v| v.is_finite());
    let mut rng = Rng::new(seed ^ ((a.len() as u64) << 20) ^ b.len() as u64);
    let mut ba = vec![0.0; a.len()];
    let mut bb = vec![0.0; b.len()];
    let mut res = Vec::with_capacity(BOOT);
    for _ in 0..BOOT {
        for v in ba.iter_mut() {
            *v = a[rng.below(a.len())];
        }
        for v in bb.iter_mut() {
            *v = b[rng.below(b.len())];
        }
        res.push(eval_stat_inplace(stat, &mut ba, fa).abs() - eval_stat_inplace(stat, &mut bb, fb).abs());
    }
    let s = sorted(&res);
    Some(Interval {
        estimate: stat(a).abs() - stat(b).abs(),
        lo: quantile_sorted(&s, 0.025),
        hi: quantile_sorted(&s, 0.975),
    })
}

/// Two-sided Monte Carlo permutation p-value for `stat(a) - stat(b)` using the
/// Phipson & Smyth (2010) conservative never-zero estimator `(x + 1) / (M + 1)`.
pub fn permutation_p_diff(a: &[f64], b: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Option<f64> {
    permutation_p_diff_iters(a, b, stat, seed, BOOT)
}

/// Configurable-iteration variant of `permutation_p_diff` (higher `iters` gives finer
/// p-value resolution when feeding Benjamini–Hochberg FDR across large hypothesis families).
pub fn permutation_p_diff_iters(
    a: &[f64],
    b: &[f64],
    stat: fn(&[f64]) -> f64,
    seed: u64,
    iters: usize,
) -> Option<f64> {
    if iters == 0 {
        return None;
    }
    let fa: Vec<f64> = a.iter().copied().filter(|v| v.is_finite()).collect();
    let fb: Vec<f64> = b.iter().copied().filter(|v| v.is_finite()).collect();
    if fa.len() < 3 || fb.len() < 3 {
        return None;
    }
    let obs = (stat(&fa) - stat(&fb)).abs();
    if !obs.is_finite() {
        return None;
    }
    let na = fa.len();
    let nb = fb.len();
    let mut pool = Vec::with_capacity(na + nb);
    pool.extend_from_slice(&fa);
    pool.extend_from_slice(&fb);
    let n = pool.len();
    let mut sa = vec![0.0; na];
    let mut sb = vec![0.0; nb];
    let mut rng = Rng::new(seed ^ ((na as u64) << 24) ^ nb as u64);
    let mut extreme = 0usize;
    for _ in 0..iters {
        for i in (1..n).rev() {
            let j = rng.below(i + 1);
            pool.swap(i, j);
        }
        sa.copy_from_slice(&pool[..na]);
        sb.copy_from_slice(&pool[na..]);
        let d = (eval_stat_inplace(stat, &mut sa, true) - eval_stat_inplace(stat, &mut sb, true)).abs();
        if d >= obs - 1e-12 {
            extreme += 1;
        }
    }
    Some((extreme + 1) as f64 / (iters + 1) as f64)
}

/// Two-sided Monte Carlo permutation p-value for `|stat(a)| - |stat(b)|` (Phipson & Smyth 2010).
pub fn permutation_p_abs_diff(a: &[f64], b: &[f64], stat: fn(&[f64]) -> f64, seed: u64) -> Option<f64> {
    let fa: Vec<f64> = a.iter().copied().filter(|v| v.is_finite()).collect();
    let fb: Vec<f64> = b.iter().copied().filter(|v| v.is_finite()).collect();
    if fa.len() < 3 || fb.len() < 3 {
        return None;
    }
    let obs = (stat(&fa).abs() - stat(&fb).abs()).abs();
    if !obs.is_finite() {
        return None;
    }
    let na = fa.len();
    let nb = fb.len();
    let mut pool = Vec::with_capacity(na + nb);
    pool.extend_from_slice(&fa);
    pool.extend_from_slice(&fb);
    let n = pool.len();
    let mut sa = vec![0.0; na];
    let mut sb = vec![0.0; nb];
    let mut rng = Rng::new(seed ^ ((na as u64) << 24) ^ nb as u64);
    let mut extreme = 0usize;
    for _ in 0..BOOT {
        for i in (1..n).rev() {
            let j = rng.below(i + 1);
            pool.swap(i, j);
        }
        sa.copy_from_slice(&pool[..na]);
        sb.copy_from_slice(&pool[na..]);
        let d = (eval_stat_inplace(stat, &mut sa, true).abs() - eval_stat_inplace(stat, &mut sb, true).abs()).abs();
        if d >= obs - 1e-12 {
            extreme += 1;
        }
    }
    Some((extreme + 1) as f64 / (BOOT + 1) as f64)
}

/// Distribution summary of timing errors (ms).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Summary {
    pub n: usize,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub mean: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub median: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub sd: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub mad: f64,
    /// Rousseeuw & Croux (1993) S_n scale estimator (58% efficiency, asymmetry-safe).
    #[serde(default = "crate::stats::default_nan", deserialize_with = "crate::stats::f64_or_nan")] pub sn: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub p05: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub p25: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub p75: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub p95: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub early_frac: f64,
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub late_frac: f64,
    /// Fraction more than 3 robust SDs from the median.
    #[serde(deserialize_with = "crate::stats::f64_or_nan")] pub outlier_frac: f64,
}

pub fn summarize(x: &[f64]) -> Summary {
    let s = sorted(x);
    if s.is_empty() {
        return Summary::default();
    }
    let med = quantile_sorted(&s, 0.5);
    let mut dev: Vec<f64> = s.iter().map(|v| (v - med).abs()).collect();
    let m = median_inplace(&mut dev) * 1.4826;
    let sn = sn_scale_sorted(&s);
    let n = s.len() as f64;
    Summary {
        n: s.len(),
        mean: mean(&s),
        median: med,
        sd: sd(&s),
        mad: m,
        sn,
        p05: quantile_sorted(&s, 0.05),
        p25: quantile_sorted(&s, 0.25),
        p75: quantile_sorted(&s, 0.75),
        p95: quantile_sorted(&s, 0.95),
        early_frac: s.iter().filter(|v| **v < 0.0).count() as f64 / n,
        late_frac: s.iter().filter(|v| **v > 0.0).count() as f64 / n,
        outlier_frac: if m > 0.0 {
            s.iter().filter(|v| (**v - med).abs() > 3.0 * m).count() as f64 / n
        } else {
            0.0
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robust_stats_resist_outliers() {
        let mut x: Vec<f64> = (0..200).map(|i| (i % 21) as f64 - 10.0).collect();
        let clean_med = median(&x);
        let clean_mad = mad(&x);
        x.extend([500.0, 600.0, -700.0, 800.0]);
        assert!((median(&x) - clean_med).abs() < 1.0);
        assert!((mad(&x) - clean_mad).abs() < 1.5);
        assert!(sd(&x) > 3.0 * clean_mad); // the non-robust SD is wrecked
    }

    #[test]
    fn quantiles_and_regression() {
        let s = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(quantile_sorted(&s, 0.5), 2.5);
        let xs: Vec<f64> = (0..50).map(|i| i as f64).collect();
        let ys: Vec<f64> = xs.iter().map(|x| 2.0 * x + 1.0).collect();
        let r = linreg(&xs, &ys).unwrap();
        assert!((r.slope - 2.0).abs() < 1e-9 && (r.intercept - 1.0).abs() < 1e-9);
        assert!((theil_sen(&xs, &ys).unwrap() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn bootstrap_is_deterministic_and_sensible() {
        let x: Vec<f64> = (0..300).map(|i| 8.0 + ((i * 37) % 17) as f64 - 8.0).collect();
        let a = bootstrap_ci(&x, median, 1).unwrap();
        let b = bootstrap_ci(&x, median, 1).unwrap();
        assert_eq!(a, b);
        assert!(a.lo <= a.estimate && a.estimate <= a.hi);
        assert!(a.excludes_zero());
        assert!(bootstrap_ci(&x[..3], median, 1).is_none());
    }

    #[test]
    fn stationary_bootstrap_widens_ci_under_autocorrelation() {
        // Strongly autocorrelated AR(1) series (phi = 0.85) around 0.
        let mut x = Vec::with_capacity(400);
        let mut rng = Rng::new(77);
        let mut prev = 0.0;
        for _ in 0..400 {
            let eps = (rng.next_f64() - 0.5) * 20.0;
            prev = 0.85 * prev + eps;
            x.push(prev);
        }
        let iid = bootstrap_ci(&x, median, 11).unwrap();
        let stat = stationary_bootstrap_ci(&x, median, 11).unwrap();
        assert!(stat.hi - stat.lo > (iid.hi - iid.lo) * 1.4, "stationary CI should widen for autocorrelated series: iid={iid:?}, stat={stat:?}");
    }

    #[test]
    fn hac_regression_inflates_se_for_autocorrelated_residuals() {
        let n = 400;
        let xs: Vec<f64> = (0..n).map(|i| i as f64 / 100.0).collect();
        let mut rng = Rng::new(99);
        let mut prev = 0.0;
        let mut ys = Vec::with_capacity(n);
        for &x in &xs {
            prev = 0.85 * prev + (rng.next_f64() - 0.5) * 10.0;
            ys.push(0.5 * x + prev);
        }
        let ols = linreg(&xs, &ys).unwrap();
        let hac = linreg_hac(&xs, &ys).unwrap();
        assert!((ols.slope - hac.slope).abs() < 1e-12);
        assert!(hac.slope_se > ols.slope_se * 1.5, "HAC SE should be larger under positive autocorrelation: ols={} hac={}", ols.slope_se, hac.slope_se);
    }

    #[test]
    fn benjamini_hochberg_controls_fdr_and_phipson_smyth_never_zero() {
        let mask = benjamini_hochberg(&[0.001, 0.008, 0.039, 0.041, 0.042, 0.2, 0.5, 0.8, 0.9, 0.99], 0.05);
        assert!(mask[0] && mask[1]);
        assert!(!mask[5] && !mask[9]);
        // Phipson & Smyth (2010): p-value is strictly > 0 even for completely separated groups.
        let a = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
        let b = [100.0, 101.0, 102.0, 103.0, 104.0, 105.0];
        let p_mean = permutation_p_diff(&a, &b, mean, 5).unwrap();
        let p_med = permutation_p_diff(&a, &b, median, 5).unwrap();
        assert!(p_mean > 0.0 && p_mean < 0.01, "p_mean={p_mean}");
        assert!(p_med > 0.0 && p_med < 0.05, "p_med={p_med}");
    }

    #[test]
    fn sn_scale_matches_gaussian_sd_and_resists_outliers() {
        // Pseudo-normal sample via Box-Muller
        let mut rng = Rng::new(123);
        let mut x: Vec<f64> = (0..600)
            .map(|_| {
                let u1 = rng.next_f64().max(1e-12);
                let u2 = rng.next_f64();
                15.0 * (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
            })
            .collect();
        let s_clean = sn_scale(&x);
        assert!((s_clean - 15.0).abs() < 2.0, "S_n={s_clean}");
        x.extend([500.0, -600.0, 700.0, 900.0]);
        assert!((sn_scale(&x) - s_clean).abs() < 1.5);
    }

    #[test]
    fn permutation_returns_none_on_non_finite_input() {
        let a = [f64::NAN, f64::NAN, f64::NAN];
        let b = [1.0, 2.0, 3.0];
        assert_eq!(permutation_p_diff(&a, &b, median, 7), None);
        assert_eq!(permutation_p_diff(&a, &b, mad, 7), None);
        assert_eq!(permutation_p_abs_diff(&a, &b, median, 7), None);
        // Mixed finite/NaN with < 3 finite values in either arm must also return None.
        let sparse = [0.0, f64::NAN, f64::NAN];
        assert_eq!(permutation_p_diff(&sparse, &b, median, 7), None);
        assert_eq!(permutation_p_abs_diff(&sparse, &b, median, 7), None);
    }
}
