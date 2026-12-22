//! Multi-dimensional intrinsic word complexity scoring for natural RSVP pacing.
//!
//! All heuristics run offline in pure Rust with zero external dependencies and are
//! designed to work smoothly on narrow phone screens as well as desktop viewports.

const PREFIXES: &[&str] = &[
    "un", "re", "in", "im", "il", "ir", "dis", "mis", "non", "pre", "pro", "sub", "inter",
    "super", "trans", "over", "under", "anti", "auto", "counter", "multi", "semi", "hyper",
];

const ABSTRACT_SUFFIXES: &[&str] = &[
    "ation", "ition", "tion", "sion", "ment", "ness", "ity", "ism", "ist", "ology", "ometry",
    "graphy", "phobia", "cracy", "ship", "hood", "ance", "ence", "itude", "ical", "ious", "eous",
    "able", "ible",
];

const INFLECTION_SUFFIXES: &[&str] = &["ing", "ed", "er", "est", "ly", "es", "s"];

/// Breakdown of intrinsic complexity signals for a single cleaned word.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WordComplexity {
    /// Estimated syllable count normalized roughly to `[0.0, 1.0]`.
    pub syllable_load: f64,
    /// Consonant-cluster density & wide-letter crowding on small screens.
    pub visual_crowding: f64,
    /// Derivational affix depth & hyphenation.
    pub morph_depth: f64,
    /// Abstract nominalization / concept density proxy.
    pub abstraction: f64,
    /// Contains digits (dates, figures, quantities).
    pub has_digits: bool,
    /// Contains an internal hyphen (compound word).
    pub is_compound: bool,
}

impl WordComplexity {
    /// Weighted composite score roughly in `[0.0, 1.0]`.
    pub fn total(self) -> f64 {
        let mut score = 0.34 * self.syllable_load
            + 0.24 * self.visual_crowding
            + 0.20 * self.morph_depth
            + 0.14 * self.abstraction;
        if self.has_digits {
            score += 0.25;
        }
        if self.is_compound {
            score += 0.12;
        }
        score.clamp(0.0, 1.25)
    }
}

/// Computes the multi-dimensional complexity profile for a cleaned word token.
pub fn analyze_word(cleaned: &str) -> WordComplexity {
    let lower: String = cleaned.chars().flat_map(|c| c.to_lowercase()).collect();
    let char_len = lower.chars().count();

    if char_len == 0 {
        return WordComplexity {
            syllable_load: 0.0,
            visual_crowding: 0.0,
            morph_depth: 0.0,
            abstraction: 0.0,
            has_digits: false,
            is_compound: false,
        };
    }

    let syllables = estimate_syllables(&lower);
    let syllable_load = ((syllables as f64 - 1.0) / 5.0).clamp(0.0, 1.0);

    let max_consonants = max_consonant_cluster(&lower);
    let wide_ratio = wide_char_ratio(&lower, char_len);
    let visual_crowding =
        (0.65 * ((max_consonants as f64 - 1.0) / 3.5).clamp(0.0, 1.0) + 0.35 * wide_ratio)
            .clamp(0.0, 1.0);

    let (morph_depth, abstraction) = analyze_morphology(&lower, char_len);
    let has_digits = lower.chars().any(|c| c.is_ascii_digit());
    let is_compound = lower.contains('-') && char_len >= 4;

    WordComplexity {
        syllable_load,
        visual_crowding,
        morph_depth,
        abstraction,
        has_digits,
        is_compound,
    }
}

/// Convenience helper returning the composite complexity score directly.
pub fn score_word(cleaned: &str) -> f64 {
    analyze_word(cleaned).total()
}

/// Fast vowel-cluster syllable estimator with silent-`e` and trailing-`le` adjustments.
pub fn estimate_syllables(lower_word: &str) -> usize {
    let chars: Vec<char> = lower_word.chars().filter(|c| c.is_alphabetic()).collect();
    if chars.is_empty() {
        return 0;
    }
    if chars.len() <= 3 {
        return 1;
    }

    let mut groups = 0usize;
    let mut prev_vowel = false;
    for &ch in &chars {
        let is_v = is_vowel(ch);
        if is_v && !prev_vowel {
            groups += 1;
        }
        prev_vowel = is_v;
    }

    // Silent trailing 'e' (unless word ends with consonant + "le", e.g., "table").
    let n = chars.len();
    if chars[n - 1] == 'e' && groups > 1 {
        let ends_consonant_le =
            n >= 3 && chars[n - 2] == 'l' && !is_vowel(chars[n - 3]);
        if !ends_consonant_le {
            groups -= 1;
        }
    }

    groups.max(1)
}

fn is_vowel(ch: char) -> bool {
    matches!(
        ch,
        'a' | 'e'
            | 'i'
            | 'o'
            | 'u'
            | 'y'
            | 'à'
            | 'á'
            | 'â'
            | 'ä'
            | 'è'
            | 'é'
            | 'ê'
            | 'ë'
            | 'ì'
            | 'í'
            | 'î'
            | 'ï'
            | 'ò'
            | 'ó'
            | 'ô'
            | 'ö'
            | 'ù'
            | 'ú'
            | 'û'
            | 'ü'
    )
}

fn max_consonant_cluster(lower_word: &str) -> usize {
    let mut best = 0usize;
    let mut current = 0usize;
    for ch in lower_word.chars() {
        if ch.is_alphabetic() && !is_vowel(ch) {
            current += 1;
            if current > best {
                best = current;
            }
        } else {
            current = 0;
        }
    }
    best
}

/// Fraction of wide glyphs (`m`, `w`, `q`, `g`) that increase visual crowding on narrow screens.
fn wide_char_ratio(lower_word: &str, char_len: usize) -> f64 {
    let wide = lower_word
        .chars()
        .filter(|c| matches!(c, 'm' | 'w' | 'g' | 'o' | 'q' | 'b' | 'd' | 'p'))
        .count();
    (wide as f64 / char_len.max(1) as f64).clamp(0.0, 1.0)
}

/// Estimates derivational affix depth and abstract nominalization proxy.
fn analyze_morphology(lower_word: &str, char_len: usize) -> (f64, f64) {
    if char_len < 5 {
        return (0.0, 0.0);
    }

    let mut depth = 0u32;
    let mut remaining = lower_word;

    for prefix in PREFIXES {
        if remaining.starts_with(prefix) && remaining.len() >= prefix.len() + 3 {
            depth += 1;
            remaining = &remaining[prefix.len()..];
            break;
        }
    }

    let mut abstraction = 0.0_f64;
    for suffix in ABSTRACT_SUFFIXES {
        if remaining.ends_with(suffix) && remaining.len() >= suffix.len() + 2 {
            depth += 1;
            abstraction = match *suffix {
                "ology" | "ometry" | "graphy" | "ism" | "cracy" | "itude" => 1.0,
                "ation" | "ition" | "tion" | "sion" | "ment" | "ness" | "ity" => 0.85,
                _ => 0.6,
            };
            remaining = &remaining[..remaining.len() - suffix.len()];
            break;
        }
    }

    if abstraction == 0.0 {
        for suffix in INFLECTION_SUFFIXES {
            if remaining.ends_with(suffix) && remaining.len() >= suffix.len() + 3 {
                depth += 1;
                break;
            }
        }
    }

    // Extra depth for very long multi-part words (e.g., "incomprehensible").
    if char_len >= 12 {
        depth += 1;
    }

    let morph_norm = (depth as f64 / 3.0).clamp(0.0, 1.0);
    (morph_norm, abstraction)
}
