//! Speed-preserving, anti-whiplash RSVP pacing engine.
//!
//! Core principle: your target WPM is treated as a **fixed time budget** (zero net
//! slowdown). Time is smoothly redistributed from easy, predictable words to dense,
//! rare, or complex words using:
//! 1. Log-linear cost combining length, Lidstone-smoothed Zipf surprisal, intrinsic
//!    word complexity (`complexity.rs`), novelty, clause nesting, and paragraph drift.
//! 2. Asymmetric anticipation/spillover kernel (`[0.15, 0.65, 0.20]`).
//! 3. `tanh` soft-clipping damped automatically at higher WPM.
//! 4. Backward look-ahead ease-in + asymmetric slew-rate limiting (gentle acceleration
//!    back up after a hard word so pacing never feels jarring or jerky).
//! 5. Strict mean normalization (`mean == 1.0`).

use std::collections::{HashMap, HashSet};

use crate::core::complexity;
use crate::core::text::{
    clean_word, is_major_clause_end, is_minor_clause_end, is_sentence_end, normalize_word,
};

const COMMON_WORDS: &[&str] = &[
    "the", "a", "an", "of", "to", "in", "and", "is", "it", "that", "was", "he", "she", "they",
    "his", "her", "i", "you", "for", "on", "with", "as", "at", "be", "by", "this", "had", "not",
    "but", "are", "from", "or", "have", "said", "there", "were", "what", "so", "we", "if", "one",
    "all", "would", "them", "their", "then", "when", "me", "my", "him", "up", "out", "no", "do",
];

/// Lidstone smoothing parameter for book-local unigram surprisal.
const LIDSTONE_LAMBDA: f64 = 0.5;

/// Default `tanh` soft-clip cap on log-deviation before high-WPM damping.
const BASE_Z_MAX: f64 = 0.55;

/// Max duration increase per word when slowing down into a harder word.
const SLEW_DECEL: f64 = 0.18;

/// Max duration decrease per word when speeding back up after a harder word.
/// Intentionally gentler than `SLEW_DECEL` so the reader recovers smoothly.
const SLEW_ACCEL: f64 = 0.10;

/// Small bonus multiplier factor for words shrunk to fit a narrow phone viewport.
const PHONE_FIT_GAMMA: f64 = 0.28;

/// Cached pacing profile for a book at a given `(pace_strength, punct_pause, wpm_bucket)`.
#[derive(Debug, Clone, Default)]
pub struct PaceProfile {
    pub weights: Vec<f32>,
    pub signature: String,
}

impl PaceProfile {
    /// Buckets WPM to 100-WPM steps so small +/-25 taps stay instant while high-WPM
    /// damping still adapts smoothly across speed ranges.
    pub fn wpm_bucket(wpm: u32) -> u32 {
        (wpm / 100) * 100
    }

    pub fn make_signature(
        pace_strength: f64,
        punct_pause: bool,
        wpm: u32,
        word_count: usize,
    ) -> String {
        let bucket = Self::wpm_bucket(wpm);
        format!("{pace_strength}|{punct_pause}|{bucket}|{word_count}")
    }

    pub fn weight_at(&self, index: usize) -> f64 {
        self.weights.get(index).copied().unwrap_or(1.0) as f64
    }
}

/// Builds a speed-preserving, anti-whiplash pacing profile normalized to `mean == 1.0`.
pub fn build_pace_profile(
    words: &[String],
    paragraphs: &[usize],
    headings: &[usize],
    pace_strength: f64,
    punct_pause: bool,
) -> PaceProfile {
    build_pace_profile_for_wpm(words, paragraphs, headings, pace_strength, punct_pause, 350)
}

/// Builds a pacing profile tuned for the target WPM (automatically damping dynamic range
/// at higher speeds where the eye is more sensitive to tempo swings).
pub fn build_pace_profile_for_wpm(
    words: &[String],
    paragraphs: &[usize],
    headings: &[usize],
    pace_strength: f64,
    punct_pause: bool,
    wpm: u32,
) -> PaceProfile {
    build_pace_profile_with_memory(
        words,
        paragraphs,
        headings,
        &[],
        pace_strength,
        punct_pause,
        wpm,
    )
}

/// Builds a speed-preserving pacing profile combining intrinsic word complexity,
/// Lidstone surprisal, clause nesting, anti-whiplash slew-rate limiting, AND optional
/// ACT-R entity memory recall costs (`memory_costs[i]` in `[0.0, 1.0]`).
pub fn build_pace_profile_with_memory(
    words: &[String],
    paragraphs: &[usize],
    headings: &[usize],
    memory_costs: &[f32],
    pace_strength: f64,
    punct_pause: bool,
    wpm: u32,
) -> PaceProfile {
    let n = words.len();
    let signature = PaceProfile::make_signature(pace_strength, punct_pause, wpm, n);
    if n == 0 {
        return PaceProfile {
            weights: Vec::new(),
            signature,
        };
    }

    let common: HashSet<&str> = COMMON_WORDS.iter().copied().collect();
    let para_set: HashSet<usize> = paragraphs.iter().copied().collect();
    let head_set: HashSet<usize> = headings.iter().copied().collect();

    // Precompute normalized keys and Lidstone-smoothed unigram frequencies.
    let norm_keys: Vec<String> = words.iter().map(|w| normalize_word(w)).collect();
    let mut freq: HashMap<&str, usize> = HashMap::with_capacity(n / 2);
    for key in &norm_keys {
        *freq.entry(key.as_str()).or_insert(0) += 1;
    }
    let vocab_size = freq.len().max(1) as f64;
    let total_tokens = n as f64;
    let max_surprisal = ((total_tokens + LIDSTONE_LAMBDA * vocab_size) / LIDSTONE_LAMBDA)
        .log2()
        .max(1.0);

    // Per-paragraph difficulty drift & sentence clause-nesting load.
    let drift_log = compute_paragraph_drift_log(words, &norm_keys, paragraphs, pace_strength);
    let clause_load = compute_clause_nesting(words);

    // Step 1: Raw log-duration score z_i for every word.
    let mut raw_z = vec![0.0_f64; n];
    let mut seen: HashMap<&str, usize> = HashMap::with_capacity(n / 2);

    for i in 0..n {
        let raw = &words[i];
        let cleaned = clean_word(raw);
        let key = norm_keys[i].as_str();
        let len = cleaned.chars().count();
        let is_common = common.contains(key);
        let is_start = i == 0 || is_sentence_end(&words[i - 1]);
        let is_end = is_sentence_end(raw);

        // Lidstone-smoothed Zipf self-information normalized to [0, 1].
        let count = freq.get(key).copied().unwrap_or(0) as f64;
        let prob = (count + LIDSTONE_LAMBDA) / (total_tokens + LIDSTONE_LAMBDA * vocab_size);
        let surprisal_norm = (-prob.log2() / max_surprisal).clamp(0.0, 1.0);

        // Multi-dimensional word complexity (syllables, visual crowding, morphology, abstraction).
        let comp = complexity::score_word(&cleaned);

        // Sublinear length term (oculomotor fixation width).
        let len_term = (1.0 + len as f64 / 3.0).ln();

        // Combine into raw log cost.
        let mem_cost = memory_costs.get(i).copied().unwrap_or(0.0) as f64;
        let mut z = 0.28 * len_term + 0.52 * surprisal_norm + 0.48 * comp + drift_log[i] + mem_cost;

        if is_common {
            z -= 0.16;
        }

        // Novelty & mid-sentence proper-noun (character/place) boost.
        let seen_count = seen.entry(key).or_insert(0);
        *seen_count += 1;
        let current_seen = *seen_count;
        let starts_upper = cleaned.chars().next().is_some_and(|c| c.is_uppercase());

        if !is_common && len >= 4 {
            if starts_upper && !is_start {
                z += match current_seen {
                    1 => 0.28,
                    2 => 0.15,
                    3..=4 => 0.06,
                    _ => 0.0,
                };
            } else if current_seen == 1 && count <= 3.0 {
                z += 0.18;
            } else if count >= 15.0 {
                z -= 0.06;
            }
        }

        // Gentle sentence-position curve: tiny cushion on topic-shift start & wrap-up end.
        if is_start {
            z += 0.06;
        }
        if is_end {
            z += 0.05;
        }

        // Subtle cadence ease for deeply nested 19th-century sentences.
        z += 0.08 * clause_load[i];

        raw_z[i] = z;
    }

    // Step 2: Asymmetric anticipation & spillover kernel [0.15, 0.65, 0.20].
    let mut smooth_z = vec![0.0_f64; n];
    let mut sum_z = 0.0_f64;
    for i in 0..n {
        let prev = if i > 0 { raw_z[i - 1] } else { raw_z[i] };
        let curr = raw_z[i];
        let next = if i + 1 < n { raw_z[i + 1] } else { raw_z[i] };
        let val = 0.20 * prev + 0.65 * curr + 0.15 * next;
        smooth_z[i] = val;
        sum_z += val;
    }
    let mean_z = sum_z / n as f64;

    // Step 3: High-WPM damping + tanh soft-clipping to prevent extreme outliers.
    let wpm_damp = high_wpm_damping(wpm);
    let z_max = (BASE_Z_MAX * wpm_damp).max(0.18);
    let mut rel = vec![1.0_f64; n];
    for i in 0..n {
        let scaled = pace_strength * wpm_damp * (smooth_z[i] - mean_z);
        let clipped = z_max * (scaled / z_max).tanh();
        rel[i] = clipped.exp();
    }

    // Step 4: Anti-whiplash look-ahead ease-in + asymmetric slew-rate limiter.
    apply_slew_limits(&mut rel, SLEW_DECEL, SLEW_ACCEL);

    // Step 5: Structural pauses (punctuation, paragraph blink windows, headings)
    // and strict fixed-budget normalization (mean == 1.0).
    let pause_scale = 0.5 + 0.5 * pace_strength;
    let mut weights = vec![0.0_f32; n];
    let mut sum = 0.0_f64;

    for i in 0..n {
        let raw = &words[i];
        let mut d = rel[i];

        if punct_pause {
            if is_sentence_end(raw) {
                d += 0.85 * pause_scale;
            } else if is_major_clause_end(raw) {
                d += 0.58 * pause_scale;
            } else if is_minor_clause_end(raw) {
                d += 0.36 * pause_scale;
            }
        }

        // Paragraph breaks & headings act as natural blink/recovery windows.
        if para_set.contains(&i) {
            d += 0.55 * pause_scale;
        }
        if head_set.contains(&i) {
            d += 1.05 * pause_scale;
        }

        weights[i] = d as f32;
        sum += d;
    }

    let mean = if sum > 0.0 { sum / n as f64 } else { 1.0 };
    for w in &mut weights {
        *w = ((*w as f64) / mean).max(0.25) as f32;
    }

    // Re-normalize once more after the safety floor so mean stays exact.
    let final_mean = weights.iter().map(|&w| w as f64).sum::<f64>() / n as f64;
    if final_mean > 0.0 {
        for w in &mut weights {
            *w = (*w as f64 / final_mean) as f32;
        }
    }

    PaceProfile { weights, signature }
}

/// Damps dynamic range smoothly at higher WPM (500–1000) where tempo swings feel harsher.
fn high_wpm_damping(wpm: u32) -> f64 {
    if wpm <= 350 {
        1.0
    } else {
        let excess = (wpm - 350) as f64 / 650.0;
        (1.0 - 0.38 * excess).clamp(0.62, 1.0)
    }
}

/// Applies a backward look-ahead pass (so the eye begins easing *before* a hard word)
/// followed by a forward asymmetric slew-rate pass (gentle acceleration back up).
fn apply_slew_limits(rel: &mut [f64], max_decel: f64, max_accel: f64) {
    let n = rel.len();
    if n <= 1 {
        return;
    }

    // Backward pass: ensure we don't slam abruptly into a sudden spike from below.
    let mut lookahead = rel.to_vec();
    for i in (0..n - 1).rev() {
        let next = lookahead[i + 1];
        if lookahead[i] < next - max_decel {
            lookahead[i] = next - max_decel;
        }
    }

    // Forward pass: allow moderately quick deceleration, gentler acceleration back up.
    rel[0] = lookahead[0];
    for i in 1..n {
        let prev = rel[i - 1];
        let lower = (prev - max_accel).max(0.25);
        let upper = prev + max_decel;
        rel[i] = lookahead[i].clamp(lower, upper);
    }
}

/// Tracks subtle clause nesting inside each sentence (commas, semicolons, em-dashes, parens).
fn compute_clause_nesting(words: &[String]) -> Vec<f64> {
    let mut load = vec![0.0_f64; words.len()];
    let mut clauses_in_sent = 0u32;
    let mut paren_depth = 0u32;

    for (i, w) in words.iter().enumerate() {
        if w.contains('(') || w.contains('[') {
            paren_depth += 1;
        }
        let depth = ((clauses_in_sent as f64) / 4.0 + 0.5 * paren_depth as f64).clamp(0.0, 1.0);
        load[i] = depth;

        if is_sentence_end(w) {
            clauses_in_sent = 0;
            paren_depth = 0;
        } else if is_major_clause_end(w) || is_minor_clause_end(w) {
            clauses_in_sent = clauses_in_sent.saturating_add(1);
        }

        if w.contains(')') || w.contains(']') {
            paren_depth = paren_depth.saturating_sub(1);
        }
    }

    load
}

/// Computes smoothed per-paragraph difficulty drift in log-duration space.
fn compute_paragraph_drift_log(
    words: &[String],
    norm_keys: &[String],
    paragraphs: &[usize],
    pace_strength: f64,
) -> Vec<f64> {
    let n = words.len();
    let mut drift = vec![0.0_f64; n];
    let default_paras = [0usize];
    let paras = if paragraphs.is_empty() {
        &default_paras[..]
    } else {
        paragraphs
    };

    let mut f = 0.0_f64;
    let strength_clamped = pace_strength.min(1.0);

    for k in 0..paras.len() {
        let start = paras[k].min(n);
        let end = if k + 1 < paras.len() {
            paras[k + 1].min(n)
        } else {
            n
        };
        let count = end.saturating_sub(start).max(1);

        let mut total_len = 0usize;
        let mut sentence_count = 0usize;
        for i in start..end {
            total_len += norm_keys[i].chars().count();
            if is_sentence_end(&words[i]) {
                sentence_count += 1;
            }
        }

        let avg_word_len = total_len as f64 / count as f64;
        let avg_sent_len = count as f64 / sentence_count.max(1) as f64;
        let difficulty =
            (0.5 * (avg_word_len - 4.4) + 0.5 * ((avg_sent_len - 16.0) / 12.0)).clamp(-1.0, 1.0);

        let starts_dialogue = words
            .get(start)
            .and_then(|w| w.chars().next())
            .is_some_and(|c| matches!(c, '“' | '"' | '‘' | '—'));
        let dialogue_bonus = if starts_dialogue { -0.07 } else { 0.0 };

        f = 0.6 * f + 0.4 * ((0.10 * difficulty + dialogue_bonus) * strength_clamped);
        for d in &mut drift[start..end] {
            *d = f;
        }
    }

    drift
}

/// Computes a gentle duration multiplier when `fit_word()` had to shrink a long word
/// to fit a narrow phone screen (`scale` in `(0.0, 1.0]`).
pub fn fit_scale_multiplier(scale: f64) -> f64 {
    let clamped = scale.clamp(0.4, 1.0);
    1.0 + PHONE_FIT_GAMMA * (1.0 - clamped)
}

/// Computes the display duration in milliseconds for the current word.
pub fn word_delay_ms(
    wpm: u32,
    pace_weight: f64,
    adapt: f64,
    ramp_enabled: bool,
    ramp_remaining: u32,
) -> f64 {
    let base = 60_000.0 / (wpm.max(1) as f64);
    let mut delay = base * pace_weight / adapt.max(0.1);
    if ramp_enabled && ramp_remaining > 0 {
        delay *= 1.0 + 0.9 * (ramp_remaining as f64 / 8.0);
    }
    delay
}
