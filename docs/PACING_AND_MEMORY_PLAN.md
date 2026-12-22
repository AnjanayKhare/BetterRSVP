# Pacing Engine & Character Look-Behind Plan

A mathematically grounded roadmap for upgrading **BetterRSVP** from a heuristic word-weight pacer into a **cognitive-memory-aware speed reader** built specifically for dense fiction (e.g., Russian literature with patronymics, diminutives, and 190-page character re-appearances).

All analysis runs **100% locally in Rust/WASM** with zero network calls and zero API dependencies.

---

## 1. Goals

1. **Speed-Preserving Optimal Allocation (Zero Net Slowdown)**: Never make you slower overall. Treat your target WPM as a **fixed time budget** and mathematically *redistribute* milliseconds from easy, predictable words to dense, rare, or dormant words so every word lands at the exact pace needed to read and understand it.
2. **Mathematical Pacing Accuracy**: Replace ad-hoc multiplicative tweaks in `src/core/pacing.rs` with a clean, calibrated model combining information density (surprisal), oculomotor word length, clause wrap-up spillover, and memory retrieval cost.
3. **Dormant Character Detection**: Automatically detect when a character, place, or term re-appears after a long gap (e.g., 190 pages) and shift extra comprehension time to that re-entry word instead of flashing right past it.
4. **Alias / Nickname Resolution**: Group multi-word names, surnames, patronymics, and diminutives (e.g., *Rodion Romanovich Raskolnikov*, *Raskolnikov*, *Rodya*, *Rodenka*) under one entity—with a fast 1-tap manual merge/split fallback so accuracy reaches 100% as you read.
5. **Zero-Friction Look-Behind**: Let you glance back at *who someone is*, *their aliases*, *when you last saw them*, and *their previous/first appearance snippet* without losing your place or breaking flow.

---

### Core Principle: Fixed Time-Budget Optimization (Not Slowing Down)

Over any book (or rolling window of words), your target speed $W$ defines a fixed time budget per word: $T_{\text{avg}} = \frac{60{,}000}{W}\text{ ms}$. The pacer solves a **comprehension-maximizing allocation** under that budget:

$$
\max_{\{t_i\}} \sum_{i=1}^{N} P_{\text{comp}}(t_i \mid C_i, B_i) \quad \text{subject to} \quad \frac{1}{N} \sum_{i=1}^{N} t_i = T_{\text{avg}}, \quad t_{\min} \le t_i \le t_{\max}
$$

- Because $P_{\text{comp}}$ (comprehension probability) is **concave with diminishing returns** (giving `the` 180 ms instead of 110 ms gains almost zero extra comprehension, while giving *Svidrigailov* 280 ms instead of 170 ms dramatically prevents missed recognition), the optimal allocation **automatically trims wasted milliseconds from easy words** and **spends them on words that actually need it**.
- **Result**: you finish the book in the *same exact time* (or faster, because you stop having to rewind!), while every single word feels matched to your brain's real processing speed.

---

## 2. Mathematical Model

### 2.1 Entity Memory via ACT-R Base-Level Activation

Instead of tracking only `seen_count == 1`, every entity $e$ maintains the history of its previous word-index occurrences $\{t_1, t_2, \dots, t_m\}$ (including **all** of its aliases).

At word position $t$, the **base-level activation** of entity $e$ follows the ACT-R power-law forgetting curve:

$$
B_e(t) = \ln \left( \sum_{k : t_k < t} \bigl(t - t_k + c_0\bigr)^{-d} \right)
$$

Where:
- $d \in [0.4, 0.6]$ (default $d = 0.5$) is the forgetting decay exponent.
- $c_0 \approx 5$ words avoids singularity on immediate repetition.
- **Exact behavior**:
  - A character seen 30 times in the last 2 pages has high activation ($B_e \gg 0$).
  - A character seen twice on page 12 and absent for 190 pages ($\Delta t \approx 52{,}250$ words) decays sharply ($B_e \ll 0$).
  - A character introduced *once* on page 12 and returning on page 202 has much lower activation than a major character who appeared 20 times before vanishing.

**Recall Probability** maps activation into $(0, 1)$ via the logistic retrieval equation:

$$
P_{\text{recall}}(e, t) = \frac{1}{1 + \exp\!\left(-\dfrac{B_e(t) - \tau}{s}\right)}
$$

Where:
- $\tau$ is the retrieval threshold (default tuned so a single mention fades below 50% recall after ~10–15 pages, while a recurring character stays above 50% longer).
- $s \approx 0.45$ controls transition sharpness.

**Memory Cost Factor** (bounded and smooth):

$$
c_{\text{mem}}(e, t) = \alpha_{\text{mem}} \cdot \bigl(1 - P_{\text{recall}}(e, t)\bigr)
$$

> **Performance Note:** Computing the exact sum over all $m$ occurrences is $O(m)$ per mention, which is still tiny for a novel. For very frequent entities ($m > 256$), we can use an exact **Petrov/ACT-R approximation** (keep the latest $K = 32$ exact timestamps + closed-form power-law integral for the older $m - K$ mentions), keeping memory and runtime strictly $O(1)$ per word!

---

### 2.2 Log-Linear Pacing Duration Model

Instead of stacking arbitrary linear bonuses that can explode or cancel awkwardly, compute the **log relative duration** $z_i$ of each word $w_i$, then exponentiate and normalize so the book average equals your chosen WPM:

$$
z_i = \underbrace{\beta_L \cdot \ln(1 + L_i)}_{\text{word length}} + \underbrace{\beta_I \cdot I(w_i)}_{\text{surprisal}} + \underbrace{\beta_N \cdot \mathbb{1}_{\text{num}}(w_i)}_{\text{numbers}} + \underbrace{\beta_H \cdot \mathbb{1}_{\text{hyphen}}(w_i)}_{\text{compounds}} + \underbrace{c_{\text{mem}}(e_i, i)}_{\text{entity recall cost}}
$$

1. **Smoothed Self-Information (Zipf Surprisal)**:

$$
I(w) = -\log_2 P(w), \qquad P(w) = \frac{\text{count}(w) + \lambda}{N + \lambda V}
$$

   - $N$ = total words in book, $V$ = vocabulary size, $\lambda = 0.5$ (Lidstone smoothing).
   - Optionally blend with a compact embedded top-5,000 English frequency prior for short articles where book-local counts are noisy.

2. **Asymmetric Anticipation & Spillover Kernel**:
   Human eyes don't spend extra time *only* on a hard word—they cushion slightly before and spill over after:

$$
\tilde{z}_i = 0.15 \, z_{i+1} + 0.65 \, z_i + 0.20 \, z_{i-1}
$$

   This eliminates abrupt speed jerks while preserving crisp contrast for sudden dormant entities.

3. **Exponentiate, Soft-Clip, Slew-Limit, Add Structural Pauses, and Normalize**:

$$
z_{\text{cap}, i} = z_{\max} \cdot \tanh\!\left(\frac{S \cdot (\tilde{z}_i - \mu_z)}{z_{\max}}\right)
$$

$$
r_i^{\text{raw}} = \exp(z_{\text{cap}, i})
$$

**Anti-Whiplash Slew-Rate Limiter (Critical for Natural Feel):**
Even a great complexity score feels jarring if duration jumps straight from `0.7×` to `1.8×` and snaps back on the next word. Apply an **asymmetric rate-of-change cap** across consecutive words:

$$
r_i = \text{clamp}\!\bigl(r_i^{\text{raw}},\; r_{i-1} - \Delta_{\text{accel}},\; r_{i-1} + \Delta_{\text{decel}}\bigr)
$$

- **Ease in slightly faster** than you speed back up: e.g., $\Delta_{\text{decel}} \approx 0.18$ (allow slowing down quickly enough to catch a hard word) vs. $\Delta_{\text{accel}} \approx 0.10$ (never slingshot back to top speed).
- **Backward look-ahead pass** (1–2 words): gently begins slowing down *before* a long/sophisticated word arrives instead of slamming the brakes on it.
- **High-WPM dynamic-range damping**: at higher speeds (500–800 WPM), the eye is more sensitive to tempo swings, so automatically narrow $z_{\max}$ as WPM increases (optionally tuned by a `Smoothness` slider in Settings).

Then add structural pauses and normalize so the book average equals your target WPM:

$$
d_i = r_i + P_{\text{punct}}(w_i) + P_{\text{para}}(i) + P_{\text{head}}(i), \qquad \text{weight}_i = \frac{d_i}{\frac{1}{N} \sum_{j=0}^{N-1} d_j}
$$

   Where $S$ is your selected pacing intensity (`Steady = 0.35`, `Natural = 1.0`, `Expressive = 1.6`).

4. **Online Personal Calibration (Optional Phase 4)**:
   Whenever you trigger a **rewind**, **peek**, or **entity look-behind**, nudge your personal memory sensitivity:
   - If you look up an entity whose $P_{\text{recall}}$ was above 0.5 → your personal forgetting threshold $\tau$ nudges slightly higher (you prefer more help/slower re-entries).
   - If you never look up dormant entities and frequently speed up → $\alpha_{\text{mem}}$ gently relaxes.

---

## 2.5 Word Complexity Ranking & Phone-First Factors

To make fast reading feel genuinely *natural*—especially on a narrow phone screen—every word gets a composite **complexity score** $C(w_i)$ built from orthogonal signals, rather than relying only on raw character count.

### A. Intrinsic Word Complexity $C(w_i)$

$$
C(w_i) = \omega_1 \hat{I}_{\text{lex}}(w_i) + \omega_2 \hat{S}_{\text{syll}}(w_i) + \omega_3 \hat{M}_{\text{morph}}(w_i) + \omega_4 \hat{O}_{\text{crowd}}(w_i) + \omega_5 \hat{A}_{\text{abs}}(w_i)
$$

Each component is normalized to roughly $[0, 1]$:

| Factor | How It's Computed (Offline Rust) | Why It Matters |
|---|---|---|
| **Lexical Surprisal $\hat{I}_{\text{lex}}$** | Blended book-local Lidstone surprisal + compact embedded top-5,000 Zipf frequency table | Ranks rare/literary words (*solipsism*, *magnanimous*) accurately even in short chapters |
| **Syllable / Sub-word Load $\hat{S}_{\text{syll}}$** | Fast vowel-cluster + silent-`e` syllable estimator | *extraordinary* (6 syllables) takes longer to sub-vocalize than *strengths* (1 syllable) |
| **Morphological Depth $\hat{M}_{\text{morph}}$** | Prefix/suffix peeling count + hyphenation (`un-` + `-abil` + `-ity`) | Multi-affix words carry layered meaning and need slightly longer integration |
| **Orthographic Crowding $\hat{O}_{\text{crowd}}$** | Longest consonant cluster + unfamiliar letter patterns (e.g., foreign names like *Svidrigailov*) | Dense consonant clusters slow letter recognition in peripheral vision |
| **Abstraction Proxy $\hat{A}_{\text{abs}}$** | Abstract nominalization suffixes (`-tion`, `-ment`, `-ness`, `-ity`, `-ism`, `-ology`) | Abstract ideas require more working-memory integration than concrete nouns |

### B. Sentence & Discourse Context Factors

- **Clause Nesting / Punctuation Density**: Track running clause depth inside the current sentence (`,`, `;`, `—`, `( )`, nested quotes). Long, multi-clause 19th-century prose gently eases pace; crisp dialogue speeds up slightly.
- **Bigram Predictability (Optional)**: Conditional surprisal $I(w_i \mid w_{i-1})$ so predictable glue pairs (*of the*, *in a*, *he said*) flow naturally faster while surprising collocations hold slightly longer.
- **Sentence Position Curve**: Slight cushion on the *first* word (new thought / topic shift) and *last* word (wrap-up integration), lighter in the middle.
- **Topic Shift Detection**: Paragraphs with a sudden jump in rare/new content words get a gentle entry slowdown.

### C. Phone-Specific (Small Screen) Factors

1. **Auto-Shrink Compensation**: On narrow screens, `fit_word()` in `src/ui/stage.rs` scales down very long words to stay inside the viewport. Feed that actual scale factor back into duration:

$$
m_{\text{fit}}(w_i) = 1 + \gamma_{\text{fit}} \cdot (1 - \text{scale}_i)
$$

   Shrunk words are slightly harder to parse visually, so they earn a small, automatic time bonus.
2. **Blink Windows at Structural Breaks**: Slightly fuller pauses at paragraph breaks and headings give your eyes a natural blink opportunity without losing a single word.
3. **Session Fatigue Drift (Optional)**: After long uninterrupted bursts (e.g., 15+ minutes continuous), optionally ease WPM by 2–5% or suggest a brief pause at the next chapter boundary.
4. **Ultra-Long Word Splitting (Optional)**: For words > 14–16 chars on narrow viewports, allow splitting at syllable/hyphen boundaries instead of shrinking text too small to read comfortably.

---

## 3. Alias & Nickname Engine (Russian-Lit-Ready)

### 3.1 Stage 1 — Reliable Proper-Noun Candidate Extraction
For every normalized word token $w$:
- Track `cap_mid_count` (capitalized when NOT sentence-initial and NOT immediately after quote/dash start) and `lower_count`.
- Candidate score:

$$
\text{proper\_score}(w) = \frac{\text{cap\_mid}(w)}{\text{cap\_mid}(w) + \text{lower}(w) + 1}
$$

- Keep tokens with `proper_score >= 0.65` and length ≥ 3 (excluding common stopwords/pronouns/months/days).
- **Multi-word grouping**: merge adjacent proper-noun tokens (e.g., *Rodion Romanovich Raskolnikov*, *Prince Andrei Bolkonsky*, *St. Petersburg*).

### 3.2 Stage 2 — Multi-Signal Alias Clustering
Score candidate alias pair $(a, b)$ using weighted evidence:

| Signal | Example | Weight |
|---|---|---|
| **Token containment / shared surname** | *Rodion Raskolnikov* ↔ *Raskolnikov* | High |
| **Patronymic / title normalization** | *Fyodorovich*, *Prince*, *Count*, *Mr.*, *Dr.* | Medium |
| **Russian diminutive suffix rules** | *Rodenka* → *Rod-*, *Alyoshenka* → *Alyosh-* (`-enka`, `-ochka`, `-usha`, `-ushka`, `-ka`, `-ya`, `-sha`, `-ik`) | Medium |
| **Stem similarity (Jaro-Winkler ≥ 0.86)** | *Rodya* ↔ *Rodion*, *Sonya* ↔ *Sofya* (with optional transliteration map: `y/i`, `f/ph`, `v/w`, `x/ks`, `ae/e`) | Medium |
| **Local co-occurrence & dialogue proximity** | *“Rodya!” … Raskolnikov replied* within ±2 sentences | High (boost) |
| **Gender/inflection suffix stripping** | `-ov/-ova/-ev/-eva/-in/-ina/-sky/-skaya` | Low (guardrail) |

Keep automatic merges **conservative** (high precision over aggressive false merges) so two different characters with similar names never collide silently.

### 3.3 Stage 3 — 1-Tap User Merge / Split & Notes
Because literary nicknames like *Mitya* (*Dmitri*) or *Katia* (*Ekaterina*) aren't always predictable from pure string distance:
- Right inside the Look-Behind card, provide:
  - **Add/Merge Alias** (searchable list of nearby/recent entities)
  - **Unlink Alias** (split a mistaken merge)
  - **1-Line Note** (e.g., *"student, lives in garret, pawned watch"*)
- All manual overrides are persisted in IndexedDB per book (`v3` schema) and **re-run the ACT-R memory curve** instantaneously across the merged occurrence timeline!

---

## 4. Non-Intrusive Look-Behind UX

Designed so you can read fast uninterrupted, and recover context in <1 second when needed:

1. **Subtle Dormant-Entity Cue (Passive)**
   - When a word belongs to an entity with $P_{\text{recall}}(e, t) < 0.35$:
     - Optional gentle slowdown from $c_{\text{mem}}(e, t)$.
     - Optional tiny **whisper chip** above the RSVP guide for ~1.2s: `Raskolnikov · last p. 48 (192 pp. ago)`.
     - Never blocks playback unless you interact.

2. **Instant Entity Look-Behind Card (Active)**
   - Triggered by:
     - Holding/peeking while on (or right after) a character name (integrates with existing `gestures.rs` peek mode!).
     - Pressing `E` or `Tab` on keyboard.
     - Tapping the subtle whisper chip.
   - Displays:
     - **Canonical Name** + alias pills (`Rodion`, `Rodya`, `Raskolnikov`)
     - **Memory Timeline**: `Last seen: p. 48 (192 pages ago) · 14 mentions total`
     - **Previous Appearance Snippet**: 1–2 sentences with the entity highlighted + tap to jump there
     - **First Introduction Snippet**: great for *"who even was this person?"*
     - **Your Note** (editable 1-line input) + **Merge Alias** button

3. **Cast / Glossary Tab (Optional)**
   - A compact **Cast** tab in the existing bottom sheet (`#sheet`) listing discovered characters sorted by:
     - *Currently Active* (highest $B_e$)
     - *Returning / Dormant*
     - *Total Mentions*
   - Great for a 10-second refresher before starting a reading session.

---

## 5. Module Architecture (Fits Current Rust/WASM Structure)

```text
src/core/
├── models.rs          # Add Entity, EntityAlias, EntityOverride, Book schema v3
├── text.rs            # Existing parser + sentence span offsets for snippets
├── entities.rs        # [NEW] Proper-noun extraction, transliteration & alias clustering
├── memory.rs          # [NEW] ACT-R activation, Petrov O(1) approx, recall prob, snippets
├── pacing.rs          # [UPGRADE] Log-linear surprisal + memory cost + spillover kernel
├── calibration.rs     # [NEW] Optional online feedback tuning (tau, alpha_mem)
└── state.rs           # Wire EntityIndex & MemoryState into ReaderState

src/platform/
└── storage.rs         # Save/load entity overrides & notes in IndexedDB (v3)

src/ui/
├── stage.rs           # Optional subtle whisper chip for dormant entities
├── entity_card.rs     # [NEW] Look-behind card (aliases, last-seen gap, snippets, merge)
├── sheet.rs           # Optional "Cast" tab in bottom sheet
├── gestures.rs        # Connect peek/chip tap to entity_card
└── keyboard.rs        # Add shortcut (e.g. `E`) to open look-behind for recent entity
```

---

## 6. Phased Implementation Plan

### Phase 1 — Mathematical Pacing & Word Complexity (`src/core/pacing.rs`, `src/core/complexity.rs`)
- [ ] Replace ad-hoc multipliers with log-linear duration model (`length + Lidstone surprisal + numeric + compound`).
- [ ] Add `src/core/complexity.rs`: syllable estimator, consonant-cluster crowding score, morphological/abstraction suffix scoring, and optional compact English Zipf prior.
- [ ] Add sentence clause-nesting density and `fit_word()` auto-shrink compensation for narrow phone screens.
- [ ] Add asymmetric anticipation/spillover kernel `[0.15, 0.65, 0.20]`, `tanh` dynamic-range soft-clipping, and asymmetric slew-rate limiting (`decel = 0.18`, `accel = 0.10`) with high-WPM damping.
- [ ] Add unit tests comparing smoothness (max word-to-word delta), mean normalization (`mean == 1.0 ± 1e-4`), and ranking of rare/complex vs. simple words.

### Phase 2 — Entity Extraction & ACT-R Memory Engine (`src/core/entities.rs`, `src/core/memory.rs`)
- [ ] Implement mid-sentence proper-noun scoring & multi-word name grouping.
- [ ] Implement ACT-R base-level activation $B_e(t)$ and recall probability $P_{\text{recall}}(e, t)$ with $O(1)$ Petrov approximation for high-frequency entities.
- [ ] Implement flashback snippet extractor (first appearance + previous appearance sentence slice).
- [ ] Feed $c_{\text{mem}}(e, t)$ directly into `pacing.rs`.
- [ ] Write unit tests simulating a **190-page gap** (~52,000 words) and verifying recall probability drops and pacing eases on return.

### Phase 3 — Russian-Lit Alias Clustering & Manual Overrides
- [ ] Add conservative alias clustering (shared surname, patronymic/title normalization, diminutive suffix stripping, Jaro-Winkler + transliteration normalization).
- [ ] Add `EntityOverride` persistence (merge, split, canonical name, 1-line note) in IndexedDB schema `v3`.
- [ ] Test against a synthetic *Crime and Punishment* / *Brothers Karamazov* fixture (*Rodion / Rodya / Rodenka / Raskolnikov*).

### Phase 4 — Look-Behind UI & Cast Tab (`src/ui/entity_card.rs`, `src/ui/sheet.rs`)
- [ ] Add optional dormant-entity whisper chip in `#stage` (toggleable in Settings).
- [ ] Build the instant Look-Behind card (aliases, gap stats, previous & first snippets, tap-to-jump, merge/note controls).
- [ ] Add keyboard shortcut (`E`) and integrate with hold-to-peek gesture.
- [ ] Add a **Cast** tab to the bottom sheet.

### Phase 5 — Online Personal Calibration (`src/core/calibration.rs`)
- [ ] Track lookup/rewind events paired with `(surprisal, P_recall)`.
- [ ] Slowly adapt personal `tau` (forgetting threshold) and `alpha_mem` (slowdown strength), persisted in `Prefs`.
- [ ] Add a "Reset adaptive calibration" button in Settings.

---

## 7. Key Tuning Defaults & Invariants

| Parameter | Default | Meaning |
|---|---|---|
| `decay_d` | `0.5` | ACT-R power-law forgetting rate |
| `offset_c0` | `5.0` | Stability offset (words) |
| `threshold_tau` | `-2.6` | Activation threshold for 50% recall |
| `noise_s` | `0.45` | Steepness of recall curve |
| `alpha_mem` | `0.50` | Max log-duration boost for completely forgotten entity |
| `dormant_cutoff` | `0.35` | $P_{\text{recall}}$ below which whisper chip may appear |
| `lidstone_lambda` | `0.5` | Smoothing constant for unigram surprisal |
| `spillover` | `[0.15, 0.65, 0.20]` | Anticipation / focus / spillover weights |
| `z_max` | `0.55` | Soft-clip cap on log-deviation (prevents extreme outliers) |
| `slew_decel` | `0.18` | Max duration increase per word when slowing down |
| `slew_accel` | `0.10` | Max duration decrease per word when speeding back up |

**Invariants to enforce in tests:**
1. Mean normalized pacing weight across any non-empty book is always `1.0 ± 1e-3`.
2. Re-merging two aliases **never** decreases the entity's activation $B_e(t)$.
3. Increasing the gap $\Delta t$ since last appearance **strictly decreases** $B_e(t)$ and $P_{\text{recall}}(e, t)$.
4. All pacing weights remain finite and strictly positive for arbitrary UTF-8 input.
