//! ACT-R base-level memory activation & flashback snippet generator.
//!
//! Tracks how strongly a reader remembers each character/entity at any word index `t`.
//! When an entity returns after a long gap (e.g., 190 pages / ~52,000 words), its
//! activation drops sharply, allowing the pacer to allocate a bit more comprehension
//! time and the UI to show a gentle non-intrusive look-behind cue.

use crate::core::calibration::CalibrationParams;
use crate::core::entities::{Entity, EntityIndex};
use crate::core::models::Book;
use crate::core::navigation::{page_of, sentence_index};

/// Stability offset `c0` (in words) to avoid singularity on immediate repetition.
const ACTIVATION_OFFSET_C0: f64 = 5.0;

/// Exact-sum window size before switching to the O(1) Petrov power-law tail integral.
const EXACT_WINDOW_K: usize = 32;

/// Data rendered inside the non-intrusive Look-Behind entity card.
#[derive(Debug, Clone)]
pub struct FlashbackCard {
    pub entity_id: usize,
    pub canonical: String,
    pub aliases: Vec<String>,
    pub note: String,
    pub total_mentions: usize,
    pub recall_prob: f64,
    pub last_seen_idx: Option<usize>,
    pub last_seen_page: Option<usize>,
    pub pages_ago: usize,
    pub prev_snippet: Option<String>,
    pub first_snippet: String,
    pub first_idx: usize,
    pub first_page: usize,
}

/// Computes ACT-R base-level activation `B_e(t)` from strictly earlier occurrences.
///
/// Uses the exact sum for recent mentions and Petrov's closed-form power-law integral
/// for older history when there are more than `EXACT_WINDOW_K` prior mentions.
pub fn base_level_activation(occurrences: &[usize], current_idx: usize, decay_d: f64) -> f64 {
    let prior_end = occurrences.partition_point(|&occ| occ < current_idx);
    if prior_end == 0 {
        // Never seen before: very low activation (brand-new introduction).
        return -6.0;
    }

    let d = decay_d.clamp(0.1, 0.9);
    let exact_start = prior_end.saturating_sub(EXACT_WINDOW_K);

    let mut sum = 0.0_f64;
    for &tk in &occurrences[exact_start..prior_end] {
        let age = (current_idx.saturating_sub(tk) as f64) + ACTIVATION_OFFSET_C0;
        sum += age.powf(-d);
    }

    // Petrov O(1) tail approximation for older mentions beyond EXACT_WINDOW_K.
    if exact_start > 0 {
        let k_old = exact_start as f64;
        let t_first = (current_idx.saturating_sub(occurrences[0]) as f64) + ACTIVATION_OFFSET_C0;
        let t_cutoff =
            (current_idx.saturating_sub(occurrences[exact_start]) as f64) + ACTIVATION_OFFSET_C0;
        if t_first > t_cutoff && (1.0 - d).abs() > 1e-6 {
            let integral = (t_first.powf(1.0 - d) - t_cutoff.powf(1.0 - d)) / (1.0 - d);
            sum += k_old * integral / (t_first - t_cutoff);
        }
    }

    if sum > 0.0 {
        sum.ln()
    } else {
        -6.0
    }
}

/// Maps base-level activation into recall probability in `(0.0, 1.0)`.
pub fn recall_probability(activation: f64, tau: f64, noise_s: f64) -> f64 {
    let s = noise_s.max(0.05);
    let exponent = -((activation - tau) / s);
    let clamped = exponent.clamp(-20.0, 20.0);
    1.0 / (1.0 + clamped.exp())
}

/// Computes the logistic recall probability of an entity at `current_idx`.
pub fn entity_recall_at(
    entity: &Entity,
    current_idx: usize,
    cal: &CalibrationParams,
) -> f64 {
    let activation = base_level_activation(&entity.occurrences, current_idx, cal.decay_d);
    recall_probability(activation, cal.tau, cal.noise_s)
}

/// Computes a per-word recall probability vector (`1.0` for non-entity words)
/// so the pacing engine can allocate extra comprehension time to brand-new or
/// returning dormant entities.
pub fn compute_word_recall_costs(
    entity_index: &EntityIndex,
    word_count: usize,
    cal: &CalibrationParams,
) -> Vec<f32> {
    let mut costs = vec![0.0_f32; word_count];
    for entity in &entity_index.entities {
        for &occ in &entity.occurrences {
            if occ >= word_count {
                continue;
            }
            let p_recall = entity_recall_at(entity, occ, cal);
            let cost = (cal.alpha_mem * (1.0 - p_recall)).clamp(0.0, 1.0) as f32;
            if cost > costs[occ] {
                costs[occ] = cost;
            }
        }
    }
    costs
}

/// Builds a compact `FlashbackCard` for an entity at the reader's current position.
pub fn build_flashback_card(
    book: &Book,
    entity: &Entity,
    current_idx: usize,
    cal: &CalibrationParams,
) -> FlashbackCard {
    let recall_prob = entity_recall_at(entity, current_idx, cal);
    let prior_end = entity.occurrences.partition_point(|&occ| occ < current_idx);
    let last_seen_idx = if prior_end > 0 {
        Some(entity.occurrences[prior_end - 1])
    } else {
        None
    };

    let current_page = page_of(book, current_idx);
    let last_seen_page = last_seen_idx.map(|i| page_of(book, i));
    let pages_ago = last_seen_page
        .map(|p| current_page.saturating_sub(p))
        .unwrap_or(0);

    let first_idx = entity.occurrences.first().copied().unwrap_or(current_idx);
    let first_page = page_of(book, first_idx);
    let first_snippet = extract_sentence_snippet(book, first_idx, 22);

    let prev_snippet = last_seen_idx
        .filter(|&prev| prev != first_idx)
        .map(|prev| extract_sentence_snippet(book, prev, 22));

    FlashbackCard {
        entity_id: entity.id,
        canonical: entity.canonical.clone(),
        aliases: entity.aliases.clone(),
        note: entity.note.clone(),
        total_mentions: entity.occurrences.len(),
        recall_prob,
        last_seen_idx,
        last_seen_page,
        pages_ago,
        prev_snippet,
        first_snippet,
        first_idx,
        first_page,
    }
}

/// Extracts a concise readable snippet around `word_idx` bounded to its sentence.
fn extract_sentence_snippet(book: &Book, word_idx: usize, max_words: usize) -> String {
    if book.words.is_empty() {
        return String::new();
    }
    let idx = word_idx.min(book.words.len() - 1);
    let si = sentence_index(book, idx);
    let sent_start = book.sentences.get(si).copied().unwrap_or(0);
    let sent_end = book
        .sentences
        .get(si + 1)
        .copied()
        .unwrap_or(book.words.len());

    let start = if idx.saturating_sub(sent_start) > max_words / 2 {
        idx - max_words / 2
    } else {
        sent_start
    };
    let end = (start + max_words).min(sent_end).min(book.words.len());

    let prefix = if start > sent_start { "… " } else { "" };
    let suffix = if end < sent_end { " …" } else { "" };
    format!("{prefix}{}{suffix}", book.words[start..end].join(" "))
}
