use crate::core::entities::{build_entity_index, EntityIndex, EntityOverrides};
use crate::core::memory::{build_flashback_card, compute_word_recall_costs, entity_recall_at, FlashbackCard};
use crate::core::models::{Book, Prefs};
use crate::core::pacing::{
    build_pace_profile_with_memory, fit_scale_multiplier, word_delay_ms, PaceProfile,
};

/// Pure Rust state machine holding everything needed to drive the RSVP reader.
pub struct ReaderState {
    pub prefs: Prefs,
    pub book: Option<Book>,
    pub entities: EntityIndex,
    pub overrides: EntityOverrides,
    pub pace: PaceProfile,
    pub idx: usize,
    pub playing: bool,
    pub ramp: u32,
    pub adapt: f64,
    pub last_fit_scale: f64,
    pub no_rew: bool,
    pub paused_at_ms: f64,
    pub next_at_ms: f64,
    pub text_page: usize,
    pub in_library: bool,
    pub last_whisper_entity: Option<usize>,
    back_timestamps_ms: Vec<f64>,
}

impl Default for ReaderState {
    fn default() -> Self {
        Self::new(Prefs::default())
    }
}

impl ReaderState {
    pub fn new(prefs: Prefs) -> Self {
        Self {
            prefs,
            book: None,
            entities: EntityIndex::default(),
            overrides: EntityOverrides::default(),
            pace: PaceProfile::default(),
            idx: 0,
            playing: false,
            ramp: 0,
            adapt: 1.0,
            last_fit_scale: 1.0,
            no_rew: false,
            paused_at_ms: 0.0,
            next_at_ms: 0.0,
            text_page: 1,
            in_library: true,
            last_whisper_entity: None,
            back_timestamps_ms: Vec::new(),
        }
    }

    pub fn load_book(&mut self, book: Book, saved_pos: usize) {
        self.load_book_with_overrides(book, saved_pos, EntityOverrides::default());
    }

    pub fn load_book_with_overrides(
        &mut self,
        book: Book,
        saved_pos: usize,
        overrides: EntityOverrides,
    ) {
        let last = book.words.len().saturating_sub(1);
        self.idx = saved_pos.min(last);
        self.overrides = overrides;
        self.entities = build_entity_index(&book.words, &self.overrides);
        self.book = Some(book);
        self.no_rew = false;
        self.adapt = 1.0;
        self.last_whisper_entity = None;
        self.back_timestamps_ms.clear();
        self.pace.signature.clear();
        self.rebuild_pace_if_needed();
    }

    pub fn reapply_entity_overrides(&mut self) {
        if let Some(book) = &self.book {
            self.entities = build_entity_index(&book.words, &self.overrides);
            self.pace.signature.clear();
            self.rebuild_pace_if_needed();
        }
    }

    pub fn rebuild_pace_if_needed(&mut self) {
        let Some(book) = &self.book else {
            return;
        };
        let cal = &self.prefs.calibration;
        let sig = format!(
            "{}|{}|{}|{}|{:.2}|{:.2}",
            self.prefs.pace,
            self.prefs.punct,
            PaceProfile::wpm_bucket(self.prefs.wpm),
            book.words.len(),
            cal.tau,
            cal.alpha_mem
        );
        if self.pace.signature != sig {
            let mem_costs = compute_word_recall_costs(&self.entities, book.words.len(), cal);
            let mut profile = build_pace_profile_with_memory(
                &book.words,
                &book.paragraphs,
                &book.headings,
                &mem_costs,
                self.prefs.pace,
                self.prefs.punct,
                self.prefs.wpm,
            );
            profile.signature = sig;
            self.pace = profile;
        }
    }

    /// Returns a subtle dormant-character whisper message when a previously seen
    /// character re-appears after a significant gap (`pages_ago >= 3` and low recall).
    pub fn dormant_whisper_at_current(&mut self) -> Option<(usize, String)> {
        if !self.prefs.whisper {
            return None;
        }
        let book = self.book.as_ref()?;
        let entity = self.entities.entity_at(self.idx)?;
        if self.last_whisper_entity == Some(entity.id) {
            return None;
        }
        let recall = entity_recall_at(entity, self.idx, &self.prefs.calibration);
        if recall >= self.prefs.calibration.dormant_cutoff {
            return None;
        }
        let card = build_flashback_card(book, entity, self.idx, &self.prefs.calibration);
        if card.pages_ago < 3 {
            return None;
        }
        self.last_whisper_entity = Some(entity.id);
        let label = format!(
            "{} · p. {} ({} pp. ago)",
            card.canonical,
            card.last_seen_page.unwrap_or(1),
            card.pages_ago
        );
        Some((entity.id, label))
    }

    /// Builds a Look-Behind card for the entity at or shortly before `self.idx`.
    pub fn flashback_for_current(&self, max_lookback: usize) -> Option<FlashbackCard> {
        let book = self.book.as_ref()?;
        let (_pos, entity) = self.entities.entity_at_or_before(self.idx, max_lookback)?;
        Some(build_flashback_card(
            book,
            entity,
            self.idx,
            &self.prefs.calibration,
        ))
    }

    /// Builds a Look-Behind card for a specific entity ID (e.g., from the Cast tab).
    pub fn flashback_for_entity(&self, entity_id: usize) -> Option<FlashbackCard> {
        let book = self.book.as_ref()?;
        let entity = self.entities.get(entity_id)?;
        Some(build_flashback_card(
            book,
            entity,
            self.idx,
            &self.prefs.calibration,
        ))
    }

    pub fn word_count(&self) -> usize {
        self.book.as_ref().map_or(0, |b| b.words.len())
    }

    pub fn current_word(&self) -> &str {
        self.book
            .as_ref()
            .and_then(|b| b.words.get(self.idx))
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn progress_percent(&self) -> f64 {
        let denom = self.word_count().saturating_sub(1).max(1) as f64;
        (self.idx as f64 / denom) * 100.0
    }

    /// Transitions into playing state, applying the short rewind-on-resume when paused > 4s.
    pub fn begin_play(&mut self, now_ms: f64) -> bool {
        let count = self.word_count();
        if count == 0 {
            return false;
        }
        if self.idx >= count - 1 {
            self.idx = 0;
        } else if !self.no_rew && self.idx > 8 && (now_ms - self.paused_at_ms) > 4_000.0 {
            self.idx -= 6;
        }
        self.no_rew = false;
        self.playing = true;
        self.ramp = 8;
        self.next_at_ms = 0.0;
        true
    }

    pub fn pause(&mut self, now_ms: f64) {
        self.playing = false;
        self.paused_at_ms = now_ms;
        self.next_at_ms = 0.0;
    }

    pub fn clamp_jump(&mut self, target: isize) {
        let count = self.word_count();
        if count == 0 {
            self.idx = 0;
            return;
        }
        self.idx = target.clamp(0, (count - 1) as isize) as usize;
        self.no_rew = true;
    }

    /// Advances one word; returns `false` if the book reached the end.
    pub fn step_forward(&mut self) -> bool {
        let count = self.word_count();
        if count == 0 || self.idx >= count - 1 {
            return false;
        }
        self.idx += 1;
        if self.idx % 100 == 0 && self.adapt < 1.0 {
            self.adapt = (self.adapt + 0.01).min(1.0);
        }
        true
    }

    /// Computes the next delay in milliseconds and decrements the ease-in ramp counter.
    pub fn next_delay_ms(&mut self) -> f64 {
        let weight = self.pace.weight_at(self.idx) * fit_scale_multiplier(self.last_fit_scale);
        let delay = word_delay_ms(
            self.prefs.wpm,
            weight,
            self.adapt,
            self.prefs.ramp,
            self.ramp,
        );
        if self.prefs.ramp && self.ramp > 0 {
            self.ramp -= 1;
        }
        delay
    }

    /// Records a backward jump; if the user jumps back twice within 60s, gently eases pace.
    /// Returns `Some(effective_wpm)` when adaptive slowdown triggers.
    pub fn note_back(&mut self, now_ms: f64) -> Option<u32> {
        let recall = self
            .entities
            .entity_at_or_before(self.idx, 6)
            .map(|(pos, e)| entity_recall_at(e, pos, &self.prefs.calibration));
        self.prefs.calibration.record_rewind(recall);

        self.back_timestamps_ms.retain(|&t| now_ms - t < 60_000.0);
        self.back_timestamps_ms.push(now_ms);
        if self.back_timestamps_ms.len() >= 2 {
            self.adapt = (self.adapt - 0.06).max(0.75);
            self.back_timestamps_ms.clear();
            return Some((self.prefs.wpm as f64 * self.adapt).round() as u32);
        }
        None
    }
}
