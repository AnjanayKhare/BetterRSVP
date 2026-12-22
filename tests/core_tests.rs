use better_rsvp::core::calibration::CalibrationParams;
use better_rsvp::core::complexity::{estimate_syllables, score_word};
use better_rsvp::core::entities::{build_entity_index, jaro_winkler, EntityOverrides};
use better_rsvp::core::memory::{
    base_level_activation, build_flashback_card, compute_word_recall_costs, recall_probability,
};
use better_rsvp::core::models::{BookMeta, Part, Prefs, Section};
use better_rsvp::core::navigation::{
    format_eta, next_sentence, page_of, page_start, prev_paragraph, prev_sentence, total_pages,
};
use better_rsvp::core::orp::{orp_index, split_word};
use better_rsvp::core::pacing::{
    build_pace_profile, build_pace_profile_for_wpm, fit_scale_multiplier, word_delay_ms,
};
use better_rsvp::core::state::ReaderState;
use better_rsvp::core::text::{is_sentence_end, migrate_v1_book, parse_parts, split_dashes};

#[test]
fn orp_matches_original_breakpoints() {
    assert_eq!(orp_index(0), 0);
    assert_eq!(orp_index(1), 0);
    assert_eq!(orp_index(2), 1);
    assert_eq!(orp_index(5), 1);
    assert_eq!(orp_index(6), 2);
    assert_eq!(orp_index(9), 2);
    assert_eq!(orp_index(10), 3);
    assert_eq!(orp_index(13), 3);
    assert_eq!(orp_index(14), 4);
}

#[test]
fn split_word_handles_utf8_safely() {
    let s = split_word("café");
    assert_eq!(s.left, "c");
    assert_eq!(s.pivot, "a");
    assert_eq!(s.right, "fé");

    let e = split_word("");
    assert_eq!(e.left, "");
    assert_eq!(e.pivot, "");
    assert_eq!(e.right, "");

    let one = split_word("I");
    assert_eq!(one.left, "");
    assert_eq!(one.pivot, "I");
    assert_eq!(one.right, "");
}

#[test]
fn split_dashes_separates_joined_em_and_en_dashes() {
    assert_eq!(split_dashes("well—maybe"), vec!["well—", "maybe"]);
    assert_eq!(split_dashes("2020–2025"), vec!["2020–", "2025"]);
    assert_eq!(split_dashes("trailing—"), vec!["trailing—"]);
    assert_eq!(split_dashes("—leading"), vec!["—leading"]);
    assert_eq!(split_dashes("plain"), vec!["plain"]);
}

#[test]
fn sentence_end_detection() {
    assert!(is_sentence_end("end."));
    assert!(is_sentence_end("really?"));
    assert!(is_sentence_end("stop!"));
    assert!(is_sentence_end("done.”"));
    assert!(is_sentence_end("note.)"));
    assert!(!is_sentence_end("comma,"));
    assert!(!is_sentence_end("middle"));
}

#[test]
fn parse_parts_builds_sections_paragraphs_headings_and_sentences() {
    let parts = vec![Part {
        label: "Chapter 1".to_string(),
        pg: None,
        text: "\u{0001}The Beginning\n\nFirst sentence here. Second one—yes!\n\nNext paragraph."
            .to_string(),
    }];

    let book = parse_parts("b:1".into(), "demo.epub".into(), &parts, 0, 100.0);
    assert_eq!(book.display_title(), "demo");
    assert_eq!(book.sections.len(), 1);
    assert_eq!(book.headings, vec![0]);
    assert_eq!(book.paragraphs, vec![0, 2, 7]);
    assert!(book.words.contains(&"one—".to_string()));
    assert!(book.words.contains(&"yes!".to_string()));
    assert_eq!(book.sentences, vec![0, 5, 7]);
}

#[test]
fn pacing_profile_is_mean_normalized_and_slower_at_punctuation() {
    let words: Vec<String> = "the quick brown fox jumps over the lazy dog. Next sentence starts here."
        .split_whitespace()
        .map(String::from)
        .collect();
    let profile = build_pace_profile(&words, &[0], &[], 1.0, true);
    assert_eq!(profile.weights.len(), words.len());

    let mean: f64 =
        profile.weights.iter().map(|&w| w as f64).sum::<f64>() / profile.weights.len() as f64;
    assert!((mean - 1.0).abs() < 1e-3, "expected mean ~1.0, got {mean}");

    // Word ending a sentence ("dog.") should linger longer than a plain common word ("the").
    assert!(profile.weight_at(8) > profile.weight_at(0));
}

#[test]
fn navigation_and_eta() {
    let parts = vec![
        Part {
            label: "Page 1".into(),
            pg: Some(1),
            text: "One two three four. Five six seven eight.".into(),
        },
        Part {
            label: "Page 2".into(),
            pg: Some(2),
            text: "Nine ten eleven. Twelve thirteen.".into(),
        },
    ];
    let book = parse_parts("p:1".into(), "sample.pdf".into(), &parts, 2, 0.0);

    assert_eq!(total_pages(&book), 2);
    assert_eq!(page_of(&book, 0), 1);
    assert_eq!(page_of(&book, 8), 2);
    assert_eq!(page_start(&book, 2), 8);

    assert_eq!(next_sentence(&book, 0), 4);
    assert_eq!(prev_sentence(&book, 4), 0);
    assert_eq!(prev_sentence(&book, 7), 4);
    assert_eq!(prev_paragraph(&book, 11), 8);

    assert_eq!(format_eta(100, 350), "<1 min left");
    assert_eq!(format_eta(700, 350), "2 min left");
}

#[test]
fn migrate_v1_remaps_indices_after_dash_split() {
    let meta = BookMeta {
        id: "old:1".into(),
        name: "old.txt".into(),
        n: 4,
        pdf_pages: 0,
        secs: vec![Section {
            i: 2,
            label: "Sec 2".into(),
            pg: None,
        }],
        paras: vec![0, 3],
        heads: vec![2],
        v: 0,
        added: 1.0,
    };

    let (book, remapped_pos) = migrate_v1_book(meta, "hello well—maybe next end", 3);
    assert_eq!(
        book.words,
        vec!["hello", "well—", "maybe", "next", "end"]
    );
    assert_eq!(book.sections[0].i, 3);
    assert_eq!(book.headings, vec![3]);
    assert_eq!(remapped_pos, 4);
}

#[test]
fn reader_state_adaptive_slowdown_and_delay() {
    let mut state = ReaderState::new(Prefs::default());
    let parts = vec![Part {
        label: "Start".into(),
        pg: None,
        text: "one two three four five six seven eight nine ten eleven twelve".into(),
    }];
    let book = parse_parts("t:1".into(), "test.txt".into(), &parts, 0, 0.0);
    state.load_book(book, 10);

    // First back jump does not trigger slowdown yet.
    assert!(state.note_back(1_000.0).is_none());
    // Second back jump within 60s lowers adapt from 1.0 to 0.94.
    let eased = state.note_back(5_000.0);
    assert_eq!(eased, Some((350.0_f64 * 0.94).round() as u32));

    let base_delay = word_delay_ms(350, 1.0, 1.0, false, 0);
    let ramp_delay = word_delay_ms(350, 1.0, 1.0, true, 8);
    assert!(ramp_delay > base_delay);
}

#[test]
fn complexity_ranks_dense_and_abstract_words_higher() {
    assert_eq!(estimate_syllables("cat"), 1);
    assert!(estimate_syllables("extraordinary") >= 5);
    assert!(estimate_syllables("table") >= 2);

    assert!(score_word("extraordinary") > score_word("cat"));
    assert!(score_word("Svidrigailov") > score_word("Bob"));
    assert!(score_word("philosophical") > score_word("run"));
    assert!(score_word("1866") > score_word("the"));
}

#[test]
fn pacing_slew_limiter_prevents_jarring_jumps_and_preserves_budget() {
    let words: Vec<String> = "the of and in to it is that for on with as at extraordinarily incomprehensibility metaphysical the of and in to it is that"
        .split_whitespace()
        .map(String::from)
        .collect();
    let profile = build_pace_profile_for_wpm(&words, &[0], &[], 1.0, false, 350);

    // Fixed WPM budget invariant: mean weight must remain 1.0 (zero net slowdown).
    let mean: f64 =
        profile.weights.iter().map(|&w| w as f64).sum::<f64>() / profile.weights.len() as f64;
    assert!((mean - 1.0).abs() < 1e-3, "expected mean ~1.0, got {mean}");

    // All weights remain finite and strictly positive.
    assert!(profile.weights.iter().all(|w| w.is_finite() && *w > 0.0));

    // Anti-whiplash invariant: adjacent weight changes stay bounded.
    for pair in profile.weights.windows(2) {
        let delta = (pair[1] - pair[0]).abs();
        assert!(delta < 0.35, "excessive jump between adjacent words: {delta}");
    }
}

#[test]
fn high_wpm_damping_smooths_dynamic_range() {
    let words: Vec<String> = "the cat sat on the mat while extraordinary philosophical contemplations echoed softly through the room."
        .split_whitespace()
        .map(String::from)
        .collect();

    let slow = build_pace_profile_for_wpm(&words, &[0], &[], 1.0, false, 250);
    let fast = build_pace_profile_for_wpm(&words, &[0], &[], 1.0, false, 750);

    let variance = |ws: &[f32]| -> f64 {
        ws.iter().map(|&w| (w as f64 - 1.0).powi(2)).sum::<f64>() / ws.len() as f64
    };

    assert!(
        variance(&fast.weights) < variance(&slow.weights),
        "expected tighter variance at 750 WPM than 250 WPM"
    );
}

#[test]
fn phone_fit_scale_multiplier_gives_small_bonus_when_shrunk() {
    assert!((fit_scale_multiplier(1.0) - 1.0).abs() < 1e-6);
    assert!(fit_scale_multiplier(0.75) > 1.0);
    assert!(fit_scale_multiplier(0.6) > fit_scale_multiplier(0.8));
}

#[test]
fn act_r_activation_drops_sharply_over_190_page_gap() {
    let early = vec![100, 120, 150, 210, 240];
    let recent_activation = base_level_activation(&early, 300, 0.5);
    let after_190_pages = base_level_activation(&early, 52_500, 0.5);

    assert!(
        after_190_pages < recent_activation,
        "expected activation to drop after ~190 pages"
    );

    let p_recent = recall_probability(recent_activation, -2.6, 0.45);
    let p_dormant = recall_probability(after_190_pages, -2.6, 0.45);
    assert!(p_recent > p_dormant);
    assert!(p_dormant < 0.25, "expected dormant entity recall < 0.25, got {p_dormant}");
}

#[test]
fn russian_lit_aliases_cluster_and_manual_overrides_apply() {
    let text = "In the tiny garret lived Rodion Raskolnikov. Later Rodya walked down the stairs. \
                The landlord shouted at Raskolnikov again. Someone whispered Rodenka near the bridge. \
                Even Marmeladov spoke gently to Rodya and Raskolnikov.";
    let words: Vec<String> = text.split_whitespace().map(String::from).collect();
    let idx = build_entity_index(&words, &EntityOverrides::default());

    assert!(
        idx.entities.iter().any(|e| {
            e.canonical.contains("Raskolnikov")
                && e.mention_count() >= 3
        }),
        "expected Raskolnikov cluster to group mentions"
    );

    assert!(jaro_winkler("rodion", "rody") > 0.7);

    // Manual override merge + note works cleanly.
    let mut overrides = EntityOverrides::default();
    overrides
        .merges
        .push(("Marmeladov".to_string(), "Raskolnikov".to_string()));
    overrides
        .notes
        .insert("Raskolnikov".to_string(), "former student".to_string());
    let merged = build_entity_index(&words, &overrides);
    assert!(merged
        .entities
        .iter()
        .any(|e| e.note == "former student" || e.aliases.iter().any(|a| a == "Marmeladov")));
}

#[test]
fn flashback_card_and_calibration_work_together() {
    let parts = vec![
        Part {
            label: "Page 1".into(),
            pg: Some(1),
            text: "A quiet evening began with Svidrigailov entering the hallway slowly.".into(),
        },
        Part {
            label: "Page 195".into(),
            pg: Some(195),
            text: "Suddenly Svidrigailov appeared beside the window again.".into(),
        },
    ];
    let book = parse_parts("r:1".into(), "novel.pdf".into(), &parts, 195, 0.0);
    let entities = build_entity_index(&book.words, &EntityOverrides::default());
    let cal = CalibrationParams::default();

    let costs = compute_word_recall_costs(&entities, book.words.len(), &cal);
    assert_eq!(costs.len(), book.words.len());

    let ent = entities
        .entities
        .iter()
        .find(|e| e.canonical.contains("Svidrigailov"))
        .expect("Svidrigailov should be extracted");
    let last_occ = *ent.occurrences.last().unwrap();
    let card = build_flashback_card(&book, ent, last_occ, &cal);
    assert_eq!(card.pages_ago, 194);
    assert!(card.first_snippet.contains("Svidrigailov"));

    // Personal calibration gently raises tau when reader looks up a high-recall entity.
    let mut cal_mut = CalibrationParams::default();
    let old_tau = cal_mut.tau;
    cal_mut.record_entity_lookup(0.75);
    assert!(cal_mut.tau > old_tau);
    assert_eq!(cal_mut.lookups, 1);
    cal_mut.reset();
    assert_eq!(cal_mut.lookups, 0);
}
