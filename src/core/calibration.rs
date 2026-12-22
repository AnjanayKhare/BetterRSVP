//! Online personal calibration for ACT-R memory parameters.
//!
//! Gently adapts forgetting threshold (`tau`) and memory cost weight (`alpha_mem`)
//! based on when the reader actually triggers Look-Behind lookups or rewinds over
//! returning characters.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalibrationParams {
    /// ACT-R power-law decay exponent (typically `0.4..=0.6`).
    pub decay_d: f64,
    /// Retrieval activation threshold for 50% recall probability.
    pub tau: f64,
    /// Logistic transition sharpness / noise parameter.
    pub noise_s: f64,
    /// Max log-duration bonus allocated to completely forgotten / brand-new entities.
    pub alpha_mem: f64,
    /// Recall probability below which a subtle dormant whisper chip may appear.
    pub dormant_cutoff: f64,
    /// Number of look-behind lookups recorded so far.
    pub lookups: u32,
}

impl Default for CalibrationParams {
    fn default() -> Self {
        Self {
            decay_d: 0.50,
            tau: -2.60,
            noise_s: 0.45,
            alpha_mem: 0.42,
            dormant_cutoff: 0.35,
            lookups: 0,
        }
    }
}

impl CalibrationParams {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Nudges calibration when the reader opens the Look-Behind card for an entity.
    /// If the model assumed the reader still remembered them (`recall_prob > 0.45`),
    /// gently raise `tau` and `alpha_mem` so future cues arrive earlier and smoother.
    pub fn record_entity_lookup(&mut self, recall_prob: f64) {
        self.lookups = self.lookups.saturating_add(1);
        if recall_prob > 0.45 {
            self.tau = (self.tau + 0.08).clamp(-4.2, -1.2);
            self.alpha_mem = (self.alpha_mem + 0.02).clamp(0.08, 0.85);
        } else if recall_prob < 0.15 {
            // Very expected lookup; tiny stabilizing nudge.
            self.alpha_mem = (self.alpha_mem + 0.01).clamp(0.08, 0.85);
        }
    }

    /// Subtle nudge when the reader rewinds across a returning character.
    pub fn record_rewind(&mut self, recall_prob: Option<f64>) {
        if let Some(p) = recall_prob {
            if p < 0.65 {
                self.tau = (self.tau + 0.03).clamp(-4.2, -1.2);
            }
        }
    }
}
