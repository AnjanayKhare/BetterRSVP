//! Offline proper-noun extraction, Russian-lit alias clustering, and manual overrides.
//!
//! Designed to handle multi-word names, patronymics, honorifics, transliteration
//! variants, and diminutives (e.g., *Rodion Romanovich Raskolnikov*, *Raskolnikov*,
//! *Rodya*, *Rodenka*) conservatively so precision stays high and manual 1-tap merges
//! can refine the graph to 100% accuracy.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::core::text::{clean_word, is_sentence_end};

const STOP_WORDS: &[&str] = &[
    "the", "and", "but", "for", "nor", "yet", "not", "you", "your", "she", "her", "hers", "his",
    "him", "they", "them", "their", "this", "that", "these", "those", "what", "which", "when",
    "where", "while", "with", "from", "into", "over", "after", "before", "under", "about", "there",
    "here", "then", "than", "also", "very", "just", "only", "still", "even", "much", "many",
    "some", "such", "each", "both", "more", "most", "other", "another", "first", "second", "third",
    "well", "yes", "now", "how", "why", "who", "whom", "whose", "will", "would", "could", "should",
    "shall", "must", "may", "might", "can", "did", "does", "done", "was", "were", "been", "being",
    "have", "has", "had", "say", "said", "says", "asked", "replied", "cried", "shouted", "whispered",
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january",
    "february", "march", "april", "june", "july", "august", "september", "october", "november",
    "december", "christmas", "easter", "chapter", "part", "book", "page", "section", "volume",
    "god", "lord", "heaven", "hell", "oh", "ah", "alas", "no", "one", "two", "three", "four",
    "five", "all", "never", "always", "perhaps", "indeed", "however", "therefore", "though",
    "although", "because", "since", "until", "unless", "once", "twice", "sir", "madam", "lady",
    "gentleman", "gentlemen", "my", "our", "its", "dear", "good", "old", "young", "poor", "great",
    "little", "big", "new", "man", "woman", "boy", "girl", "father", "mother", "brother", "sister",
];

const TITLES: &[&str] = &[
    "mr", "mrs", "ms", "miss", "dr", "prof", "professor", "st", "saint", "prince", "princess",
    "count", "countess", "baron", "baroness", "duke", "duchess", "general", "colonel", "captain",
    "major", "lieutenant", "inspector", "father", "brother", "sister", "uncle", "aunt", "lord",
    "lady", "madame", "monsieur", "herr", "frau", "don", "dona",
];

const DIMINUTIVE_SUFFIXES: &[&str] = &[
    "ochka", "echka", "ushka", "enka", "inka", "usha", "usha", "sha", "ya", "ka", "ik", "ek",
];

const INFLECTION_SUFFIXES: &[&str] = &[
    "skaya", "skiy", "sky", "ova", "eva", "ina", "ov", "ev", "in",
];

/// A resolved character, place, or recurring named entity.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub id: usize,
    pub canonical: String,
    pub aliases: Vec<String>,
    /// Sorted word indices across the book where this entity (or any alias) appears.
    pub occurrences: Vec<usize>,
    #[serde(default)]
    pub note: String,
}

impl Entity {
    pub fn mention_count(&self) -> usize {
        self.occurrences.len()
    }
}

/// User-authored overrides persisted per book (schema v3).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityOverrides {
    /// Pairs of `(alias_name, canonical_name)` merged manually by the reader.
    #[serde(default)]
    pub merges: Vec<(String, String)>,
    /// Surface forms explicitly unlinked from automatic clustering.
    #[serde(default)]
    pub splits: Vec<String>,
    /// Optional 1-line user note keyed by canonical entity name.
    #[serde(default)]
    pub notes: HashMap<String, String>,
    /// Optional custom display name keyed by canonical entity name.
    #[serde(default)]
    pub renames: HashMap<String, String>,
}

/// Complete entity lookup index for a loaded book.
#[derive(Debug, Clone, Default)]
pub struct EntityIndex {
    pub entities: Vec<Entity>,
    /// Maps each word index in `book.words` to its entity ID, if any.
    pub word_to_entity: Vec<Option<usize>>,
}

impl EntityIndex {
    pub fn get(&self, id: usize) -> Option<&Entity> {
        self.entities.get(id)
    }

    pub fn entity_at(&self, word_idx: usize) -> Option<&Entity> {
        let id = self.word_to_entity.get(word_idx).copied().flatten()?;
        self.entities.get(id)
    }

    /// Finds the entity on `word_idx`, or the most recent one within `max_lookback` words.
    /// Useful when the reader hits Look-Behind or peeks a beat after seeing a name.
    pub fn entity_at_or_before(&self, word_idx: usize, max_lookback: usize) -> Option<(usize, &Entity)> {
        if self.word_to_entity.is_empty() {
            return None;
        }
        let end = word_idx.min(self.word_to_entity.len() - 1);
        let start = end.saturating_sub(max_lookback);
        for i in (start..=end).rev() {
            if let Some(id) = self.word_to_entity[i] {
                if let Some(entity) = self.entities.get(id) {
                    return Some((i, entity));
                }
            }
        }
        None
    }
}

/// Builds a complete `EntityIndex` from book words and optional manual overrides.
pub fn build_entity_index(words: &[String], overrides: &EntityOverrides) -> EntityIndex {
    let n = words.len();
    if n == 0 {
        return EntityIndex::default();
    }

    let stop_set: HashSet<&str> = STOP_WORDS.iter().copied().collect();
    let title_set: HashSet<&str> = TITLES.iter().copied().collect();

    // Pass 1: Score every token by mid-sentence capitalization frequency.
    let mut cap_mid: HashMap<String, usize> = HashMap::new();
    let mut lower_cnt: HashMap<String, usize> = HashMap::new();

    for i in 0..n {
        let raw = &words[i];
        let cleaned = strip_possessive(&clean_word(raw));
        let char_len = cleaned.chars().count();
        if char_len < 2 {
            continue;
        }
        let lower = cleaned.to_lowercase();
        let starts_upper = cleaned.chars().next().is_some_and(|c| c.is_uppercase());
        let is_sentence_start = i == 0 || is_sentence_end(&words[i - 1]) || starts_dialogue_word(raw);

        if starts_upper {
            if !is_sentence_start {
                *cap_mid.entry(lower).or_insert(0) += 1;
            }
        } else {
            *lower_cnt.entry(lower).or_insert(0) += 1;
        }
    }

    let is_proper_token = |raw: &str, idx: usize| -> Option<String> {
        let cleaned = strip_possessive(&clean_word(raw));
        let char_len = cleaned.chars().count();
        if char_len < 3 {
            return None;
        }
        let lower = cleaned.to_lowercase();
        if stop_set.contains(lower.as_str()) {
            return None;
        }
        let starts_upper = cleaned.chars().next().is_some_and(|c| c.is_uppercase());
        if !starts_upper {
            return None;
        }
        let cm = cap_mid.get(&lower).copied().unwrap_or(0) as f64;
        let lc = lower_cnt.get(&lower).copied().unwrap_or(0) as f64;
        let score = cm / (cm + lc + 1.0);

        let is_title = title_set.contains(lower.as_str());
        let is_sent_start =
            idx == 0 || is_sentence_end(&words[idx - 1]) || starts_dialogue_word(raw);

        if is_title {
            return Some(cleaned);
        }
        // Accept mid-sentence proper nouns confidently, or sentence-initial ones
        // that have already proven themselves proper mid-sentence elsewhere.
        if score >= 0.55 || (!is_sent_start && cm >= 1.0 && lc == 0.0) {
            Some(cleaned)
        } else {
            None
        }
    };

    // Pass 2: Extract multi-word proper-noun mentions & single-word occurrences.
    let mut mention_positions: HashMap<String, Vec<usize>> = HashMap::new();
    let mut raw_spans: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;

    while i < n {
        if let Some(first_tok) = is_proper_token(&words[i], i) {
            let start = i;
            let mut parts = vec![first_tok];
            i += 1;

            // Extend across adjacent proper-noun tokens within the same sentence (max 4 words).
            while i < n && parts.len() < 4 && !is_sentence_end(&words[i - 1]) {
                if let Some(next_tok) = is_proper_token(&words[i], i) {
                    parts.push(next_tok);
                    i += 1;
                } else {
                    break;
                }
            }

            // Skip standalone titles without a following name (e.g., "Prince" alone only if not recurring).
            let joined = parts.join(" ");
            let all_titles = parts
                .iter()
                .all(|p| title_set.contains(p.to_lowercase().as_str()));
            if !all_titles && joined.chars().count() >= 3 {
                mention_positions.entry(joined.clone()).or_default().push(start);
                raw_spans.push((start, i, joined));
            }
        } else {
            i += 1;
        }
    }

    // Keep surfaces with >= 1 valid mention; build deterministic list sorted by frequency desc.
    let mut surfaces: Vec<String> = mention_positions.keys().cloned().collect();
    surfaces.sort_by(|a, b| {
        let ca = mention_positions.get(a).map_or(0, Vec::len);
        let cb = mention_positions.get(b).map_or(0, Vec::len);
        cb.cmp(&ca).then_with(|| a.cmp(b))
    });

    if surfaces.is_empty() {
        return EntityIndex {
            entities: Vec::new(),
            word_to_entity: vec![None; n],
        };
    }

    // Pass 3: Union-Find conservative alias clustering.
    let split_set: HashSet<String> = overrides
        .splits
        .iter()
        .map(|s| s.to_lowercase())
        .collect();

    let mut parent: Vec<usize> = (0..surfaces.len()).collect();
    let surface_idx: HashMap<String, usize> = surfaces
        .iter()
        .enumerate()
        .map(|(idx, s)| (s.to_lowercase(), idx))
        .collect();

    for a in 0..surfaces.len() {
        let sa = &surfaces[a];
        if split_set.contains(&sa.to_lowercase()) {
            continue;
        }
        for b in (a + 1)..surfaces.len() {
            let sb = &surfaces[b];
            if split_set.contains(&sb.to_lowercase()) {
                continue;
            }
            if should_merge_aliases(sa, sb, &title_set) {
                uf_union(&mut parent, a, b);
            }
        }
    }

    // Apply explicit manual merges from overrides.
    for (alias, canonical) in &overrides.merges {
        if let (Some(&ia), Some(&ib)) = (
            surface_idx.get(&alias.to_lowercase()),
            surface_idx.get(&canonical.to_lowercase()),
        ) {
            uf_union(&mut parent, ib, ia);
        }
    }

    // Pass 4: Collect clusters into final Entity structs.
    let mut clusters: HashMap<usize, Vec<usize>> = HashMap::new();
    for idx in 0..surfaces.len() {
        let root = uf_find(&mut parent, idx);
        clusters.entry(root).or_default().push(idx);
    }

    let mut entities: Vec<Entity> = Vec::new();
    let mut surface_to_entity: HashMap<String, usize> = HashMap::new();

    for (_root, members) in clusters {
        // Choose canonical display name: prefer the most frequent multi-word or single name.
        let mut best_member = members[0];
        let mut best_score = 0usize;
        for &m in &members {
            let count = mention_positions.get(&surfaces[m]).map_or(0, Vec::len);
            let bonus = if surfaces[m].contains(' ') { 2 } else { 1 };
            let score = count * bonus;
            if score > best_score {
                best_score = score;
                best_member = m;
            }
        }

        let mut canonical = surfaces[best_member].clone();
        if let Some(renamed) = overrides.renames.get(&canonical) {
            if !renamed.trim().is_empty() {
                canonical = renamed.trim().to_string();
            }
        }

        let mut aliases: Vec<String> = Vec::new();
        let mut occurrences: Vec<usize> = Vec::new();
        let entity_id = entities.len();

        for &m in &members {
            let s = &surfaces[m];
            surface_to_entity.insert(s.clone(), entity_id);
            if s != &canonical {
                aliases.push(s.clone());
            }
            if let Some(pos_list) = mention_positions.get(s) {
                occurrences.extend(pos_list.iter().copied());
            }
        }

        occurrences.sort_unstable();
        occurrences.dedup();
        aliases.sort();
        aliases.dedup();

        let note = overrides
            .notes
            .get(&surfaces[best_member])
            .or_else(|| overrides.notes.get(&canonical))
            .cloned()
            .unwrap_or_default();

        entities.push(Entity {
            id: entity_id,
            canonical,
            aliases,
            occurrences,
            note,
        });
    }

    // Sort entities by descending mention count and remap IDs cleanly.
    entities.sort_by(|a, b| {
        b.occurrences
            .len()
            .cmp(&a.occurrences.len())
            .then_with(|| a.canonical.cmp(&b.canonical))
    });
    let mut old_to_new: Vec<usize> = vec![0; entities.len()];
    for (new_id, ent) in entities.iter_mut().enumerate() {
        old_to_new[ent.id] = new_id;
        ent.id = new_id;
    }

    // Build word-index lookup array.
    let mut word_to_entity = vec![None; n];
    for (start, end, surface) in raw_spans {
        if let Some(&old_id) = surface_to_entity.get(&surface) {
            let new_id = old_to_new[old_id];
            for slot in word_to_entity.iter_mut().take(end.min(n)).skip(start) {
                *slot = Some(new_id);
            }
        }
    }

    EntityIndex {
        entities,
        word_to_entity,
    }
}

/// Conservative alias matcher combining surname/token sharing, Russian diminutive
/// stem stripping, transliteration normalization, and Jaro-Winkler similarity.
fn should_merge_aliases(a: &str, b: &str, titles: &HashSet<&str>) -> bool {
    let toks_a = meaningful_tokens(a, titles);
    let toks_b = meaningful_tokens(b, titles);
    if toks_a.is_empty() || toks_b.is_empty() {
        return false;
    }

    // Rule 1: Exact normalized match (after stripping titles/possessives/inflections).
    if toks_a == toks_b {
        return true;
    }

    // Rule 2: Multi-word containment where one is a single token matching first/last token.
    if toks_a.len() == 1 && toks_b.len() > 1 {
        let single = &toks_a[0];
        if single.len() >= 4 && (toks_b[0] == *single || toks_b.last() == Some(single)) {
            return true;
        }
    } else if toks_b.len() == 1 && toks_a.len() > 1 {
        let single = &toks_b[0];
        if single.len() >= 4 && (toks_a[0] == *single || toks_a.last() == Some(single)) {
            return true;
        }
    }

    // Rule 3: Single-token Russian diminutive & transliteration similarity.
    if toks_a.len() == 1 && toks_b.len() == 1 {
        let sa = russian_stem(&transliterate_normalize(&toks_a[0]));
        let sb = russian_stem(&transliterate_normalize(&toks_b[0]));

        if sa.len() >= 3 && sb.len() >= 3 {
            if sa == sb {
                return true;
            }
            // Prefix diminutive match (e.g., "rod" vs "rodion", "alyosh" vs "alexei").
            let shorter = sa.len().min(sb.len());
            if shorter >= 3 && (sa.starts_with(&sb) || sb.starts_with(&sa)) && sa.len().abs_diff(sb.len()) <= 4 {
                return true;
            }
            let sim = jaro_winkler(&sa, &sb);
            if sim >= 0.88 && shorter >= 4 {
                return true;
            }
        }
    }

    false
}

fn meaningful_tokens(surface: &str, titles: &HashSet<&str>) -> Vec<String> {
    surface
        .split_whitespace()
        .map(|t| t.to_lowercase())
        .filter(|t| !titles.contains(t.as_str()))
        .map(|t| strip_inflection(&t))
        .filter(|t| !t.is_empty())
        .collect()
}

fn strip_possessive(word: &str) -> String {
    if let Some(stripped) = word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")) {
        stripped.to_string()
    } else {
        word.to_string()
    }
}

fn starts_dialogue_word(raw: &str) -> bool {
    raw.chars()
        .next()
        .is_some_and(|c| matches!(c, '“' | '"' | '‘' | '—' | '–'))
}

fn transliterate_normalize(s: &str) -> String {
    s.replace("ph", "f")
        .replace("ks", "x")
        .replace("ae", "e")
        .replace("oy", "oi")
        .replace('y', "i")
        .replace('w', "v")
}

fn strip_inflection(s: &str) -> String {
    for suf in INFLECTION_SUFFIXES {
        if s.len() > suf.len() + 3 && s.ends_with(suf) {
            return s[..s.len() - suf.len()].to_string();
        }
    }
    s.to_string()
}

fn russian_stem(s: &str) -> String {
    for suf in DIMINUTIVE_SUFFIXES {
        if s.len() > suf.len() + 2 && s.ends_with(suf) {
            return s[..s.len() - suf.len()].to_string();
        }
    }
    s.to_string()
}

/// Standard Jaro-Winkler string similarity in `[0.0, 1.0]`.
pub fn jaro_winkler(s1: &str, s2: &str) -> f64 {
    let a: Vec<char> = s1.chars().collect();
    let b: Vec<char> = s2.chars().collect();
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }

    let match_dist = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut a_matched = vec![false; a.len()];
    let mut b_matched = vec![false; b.len()];

    let mut matches = 0usize;
    for i in 0..a.len() {
        let start = i.saturating_sub(match_dist);
        let end = (i + match_dist + 1).min(b.len());
        for j in start..end {
            if b_matched[j] || a[i] != b[j] {
                continue;
            }
            a_matched[i] = true;
            b_matched[j] = true;
            matches += 1;
            break;
        }
    }

    if matches == 0 {
        return 0.0;
    }

    let mut transpositions = 0usize;
    let mut k = 0usize;
    for i in 0..a.len() {
        if !a_matched[i] {
            continue;
        }
        while !b_matched[k] {
            k += 1;
        }
        if a[i] != b[k] {
            transpositions += 1;
        }
        k += 1;
    }

    let m = matches as f64;
    let jaro = (m / a.len() as f64 + m / b.len() as f64 + (m - (transpositions as f64 / 2.0)) / m)
        / 3.0;

    let prefix = a
        .iter()
        .zip(b.iter())
        .take(4)
        .take_while(|(ca, cb)| ca == cb)
        .count() as f64;

    (jaro + prefix * 0.1 * (1.0 - jaro)).clamp(0.0, 1.0)
}

fn uf_find(parent: &mut [usize], x: usize) -> usize {
    if parent[x] != x {
        parent[x] = uf_find(parent, parent[x]);
    }
    parent[x]
}

fn uf_union(parent: &mut [usize], a: usize, b: usize) {
    let ra = uf_find(parent, a);
    let rb = uf_find(parent, b);
    if ra != rb {
        parent[rb] = ra;
    }
}
