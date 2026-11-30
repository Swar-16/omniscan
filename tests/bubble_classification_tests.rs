//! Comprehensive unit and integration test suite for Milestone M4 Phase 4C: Bubble Classification.
//!
//! Validates the rule-based classification engine across all 16 required scenarios:
//! 1. Clearly blank bubble
//! 2. Clearly filled bubble
//! 3. Intermediate score
//! 4. Score exactly at blank threshold
//! 5. Score exactly at filled threshold
//! 6. High interior variance gate
//! 7. Conflicting optical and binary evidence
//! 8. Unreliable background status
//! 9. Section-fallback background
//! 10. Interior-clipped bubble
//! 11. Annulus-clipped but recovered bubble
//! 12. Insufficient sampling resolution
//! 13. Missing features payload
//! 14. Missing optional symmetry (blank bubble)
//! 15. Classification determinism
//! 16. Winning-margin boundary cases

use omniscan::layout::QuestionType;
use omniscan::recognition::{
    classify_bubble, classify_options, classify_question, classify_sheet, BackgroundStatus,
    BubbleFeatures, BubbleMeasurement, ClassificationReason, ClassificationState, ClassifierConfig,
    MeasurementStatus, QuestionMeasurement, SheetMeasurement,
};

// ---------------------------------------------------------------------------
// Synthetic Test Helpers
// ---------------------------------------------------------------------------

fn mock_features(
    label: &str,
    composite_fill: f64,
    contrast_fill: f64,
    binary_fill: f64,
    variance: f64,
    symmetry: Option<f64>,
    bg_status: BackgroundStatus,
) -> BubbleFeatures {
    BubbleFeatures {
        label: label.to_string(),
        interior_mean: 255.0 * (1.0 - contrast_fill),
        background_mean: 255.0,
        background_status: bg_status,
        optical_contrast: 255.0 * contrast_fill,
        contrast_fill_ratio: contrast_fill,
        binary_fill_ratio: binary_fill,
        interior_variance: variance,
        quadrant_symmetry: symmetry,
        centroid_shift_px: Some(0.1),
        composite_fill,
        interior_sample_count: 350,
        background_sample_count: 500,
    }
}

fn mock_measurement(
    label: &str,
    status: MeasurementStatus,
    features: Option<BubbleFeatures>,
) -> BubbleMeasurement {
    BubbleMeasurement {
        label: label.to_string(),
        status,
        features,
        warning: None,
    }
}

// ---------------------------------------------------------------------------
// 16 Required Classification Scenarios
// ---------------------------------------------------------------------------

#[test]
fn test_01_clearly_blank_bubble() {
    let f = mock_features(
        "A",
        0.04,
        0.03,
        0.05,
        12.0,
        None,
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("A", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.label, "A");
    assert_eq!(res.state, ClassificationState::Blank);
    assert_eq!(res.reason, ClassificationReason::ClearBlank);
    assert!(res.is_blank());
    assert!(!res.is_filled());
    assert!(!res.is_uncertain());
    assert!(!res.review_recommended);
    assert!(res.confidence > 0.70);
}

#[test]
fn test_02_clearly_filled_bubble() {
    let f = mock_features(
        "B",
        0.85,
        0.88,
        0.82,
        45.0,
        Some(0.92),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("B", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.label, "B");
    assert_eq!(res.state, ClassificationState::Filled);
    assert_eq!(res.reason, ClassificationReason::ClearFilled);
    assert!(res.is_filled());
    assert!(!res.is_blank());
    assert!(!res.is_uncertain());
    assert!(!res.review_recommended);
    assert!(res.confidence > 0.70);
}

#[test]
fn test_03_intermediate_score_hysteresis_deadband() {
    // Fill 0.25 lies strictly in (0.15, 0.35)
    let f = mock_features(
        "C",
        0.25,
        0.26,
        0.24,
        80.0,
        Some(0.85),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("C", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::MarginalFill);
    assert!(res.is_uncertain());
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_04_score_exactly_at_blank_threshold() {
    // Fill 0.15 is <= blank_threshold (0.15)
    let f = mock_features(
        "A",
        0.15,
        0.15,
        0.15,
        25.0,
        None,
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("A", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Blank);
    assert_eq!(res.reason, ClassificationReason::ClearBlank);
    assert!(!res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_05_score_exactly_at_filled_threshold() {
    // Fill 0.35 is >= filled_threshold (0.35)
    let f = mock_features(
        "B",
        0.35,
        0.35,
        0.35,
        30.0,
        Some(0.90),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("B", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Filled);
    assert_eq!(res.reason, ClassificationReason::ClearFilled);
    assert!(!res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_06_high_interior_variance_gate() {
    // High fill (0.60) but variance 720.0 > 650.0 (incomplete erasure / graphite smudge)
    let f = mock_features(
        "A",
        0.60,
        0.60,
        0.60,
        720.0,
        Some(0.88),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("A", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::HighInteriorVariance);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_07_conflicting_optical_and_binary_evidence() {
    // Contrast fill 0.70 vs binary fill 0.10: disparity 0.60 > max_evidence_disparity (0.40)
    let f = mock_features(
        "C",
        0.46,
        0.70,
        0.10,
        50.0,
        Some(0.85),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("C", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::ConflictingEvidence);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_08_unreliable_background_status() {
    // Bubble has normal features, but background is Unreliable
    let f = mock_features(
        "D",
        0.02,
        0.02,
        0.02,
        10.0,
        None,
        BackgroundStatus::Unreliable,
    );
    let m = mock_measurement("D", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::UnreliableBackground);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_09_section_fallback_background_permits_valid_classification() {
    // Section fallback with clean baseline permits normal classification
    let f_blank = mock_features(
        "A",
        0.05,
        0.05,
        0.05,
        15.0,
        None,
        BackgroundStatus::SectionFallback,
    );
    let m_blank = mock_measurement("A", MeasurementStatus::Valid, Some(f_blank));
    let cfg = ClassifierConfig::default();

    let res_blank = classify_bubble(&m_blank, &cfg);
    assert_eq!(res_blank.state, ClassificationState::Blank);
    assert_eq!(res_blank.reason, ClassificationReason::ClearBlank);
    assert!(!res_blank.review_recommended);

    let f_filled = mock_features(
        "B",
        0.80,
        0.82,
        0.78,
        40.0,
        Some(0.90),
        BackgroundStatus::SectionFallback,
    );
    let m_filled = mock_measurement("B", MeasurementStatus::Valid, Some(f_filled));

    let res_filled = classify_bubble(&m_filled, &cfg);
    assert_eq!(res_filled.state, ClassificationState::Filled);
    assert_eq!(res_filled.reason, ClassificationReason::ClearFilled);
    assert!(!res_filled.review_recommended);
}

#[test]
fn test_10_interior_clipped_bubble() {
    let m = mock_measurement("A", MeasurementStatus::InteriorClipped, None);
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::InteriorClipped);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_11_annulus_clipped_recovered_bubble() {
    let f = mock_features(
        "A",
        0.06,
        0.06,
        0.06,
        18.0,
        None,
        BackgroundStatus::SectionFallback,
    );
    let m = mock_measurement("A", MeasurementStatus::AnnulusClippedRecovered, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Blank);
    assert_eq!(res.reason, ClassificationReason::ClearBlank);
    assert!(!res.review_recommended);
}

#[test]
fn test_12_insufficient_sampling_resolution() {
    let m = mock_measurement("B", MeasurementStatus::InsufficientResolution, None);
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::InsufficientResolution);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_13_missing_features_payload() {
    let m = mock_measurement("C", MeasurementStatus::Valid, None);
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::MissingFeatures);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_14_missing_optional_symmetry_on_blank_bubble() {
    // Clean blank bubble naturally has None for quadrant symmetry
    let f = mock_features(
        "A",
        0.02,
        0.01,
        0.03,
        8.0,
        None,
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("A", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Blank);
    assert_eq!(res.reason, ClassificationReason::ClearBlank);
    assert!(!res.review_recommended);
}

#[test]
fn test_15_classification_determinism() {
    let f = mock_features(
        "A",
        0.72,
        0.74,
        0.70,
        35.0,
        Some(0.88),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("A", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let run1 = classify_bubble(&m, &cfg);
    let run2 = classify_bubble(&m, &cfg);
    let run3 = classify_bubble(&m, &cfg);

    assert_eq!(run1, run2);
    assert_eq!(run2, run3);
    assert_eq!(run1.state, ClassificationState::Filled);
    assert_eq!(run1.reason, ClassificationReason::ClearFilled);
}

#[test]
fn test_16_winning_margin_boundary_cases() {
    let cfg = ClassifierConfig::default();
    assert_eq!(cfg.min_winning_margin, 0.15);

    // Case 16A: Sufficient margin (Delta = 0.45 - 0.30 = 0.15 >= 0.15)
    let opt_a = mock_measurement(
        "A",
        MeasurementStatus::Valid,
        Some(mock_features(
            "A",
            0.45,
            0.45,
            0.45,
            30.0,
            Some(0.9),
            BackgroundStatus::LocalClean,
        )),
    );
    let opt_b = mock_measurement(
        "B",
        MeasurementStatus::Valid,
        Some(mock_features(
            "B",
            0.30,
            0.30,
            0.30,
            30.0,
            Some(0.9),
            BackgroundStatus::LocalClean,
        )),
    );

    let res_sufficient = classify_options(&[opt_a.clone(), opt_b.clone()], &cfg);
    assert_eq!(res_sufficient[0].state, ClassificationState::Filled);
    assert_eq!(res_sufficient[0].reason, ClassificationReason::ClearFilled);
    assert!(!res_sufficient[0].review_recommended);
    assert_eq!(res_sufficient[1].state, ClassificationState::Uncertain);
    assert_eq!(res_sufficient[1].reason, ClassificationReason::MarginalFill);

    // Case 16B: Insufficient margin (Delta = 0.42 - 0.36 = 0.06 < 0.15)
    let opt_c = mock_measurement(
        "A",
        MeasurementStatus::Valid,
        Some(mock_features(
            "A",
            0.42,
            0.42,
            0.42,
            30.0,
            Some(0.9),
            BackgroundStatus::LocalClean,
        )),
    );
    let opt_d = mock_measurement(
        "B",
        MeasurementStatus::Valid,
        Some(mock_features(
            "B",
            0.36,
            0.36,
            0.36,
            30.0,
            Some(0.9),
            BackgroundStatus::LocalClean,
        )),
    );

    let res_insufficient = classify_options(&[opt_c, opt_d], &cfg);
    assert_eq!(res_insufficient[0].state, ClassificationState::Uncertain);
    assert_eq!(
        res_insufficient[0].reason,
        ClassificationReason::InsufficientMargin
    );
    assert!(res_insufficient[0].review_recommended);
    assert_eq!(res_insufficient[1].state, ClassificationState::Uncertain);
    assert_eq!(
        res_insufficient[1].reason,
        ClassificationReason::InsufficientMargin
    );
    assert!(res_insufficient[1].review_recommended);

    // Case 16C: Decisive single fill against clean blank options
    let opt_clear = mock_measurement(
        "A",
        MeasurementStatus::Valid,
        Some(mock_features(
            "A",
            0.85,
            0.85,
            0.85,
            30.0,
            Some(0.95),
            BackgroundStatus::LocalClean,
        )),
    );
    let opt_blank = mock_measurement(
        "B",
        MeasurementStatus::Valid,
        Some(mock_features(
            "B",
            0.02,
            0.02,
            0.02,
            10.0,
            None,
            BackgroundStatus::LocalClean,
        )),
    );

    let res_decisive = classify_options(&[opt_clear, opt_blank], &cfg);
    assert_eq!(res_decisive[0].state, ClassificationState::Filled);
    assert_eq!(res_decisive[0].reason, ClassificationReason::ClearFilled);
    assert_eq!(res_decisive[1].state, ClassificationState::Blank);
    assert_eq!(res_decisive[1].reason, ClassificationReason::ClearBlank);
}

// ---------------------------------------------------------------------------
// Additional Configuration and Integration Tests
// ---------------------------------------------------------------------------

#[test]
fn test_17_asymmetric_mark_gating() {
    // Fill 0.70 but symmetry 0.25 < min_quadrant_symmetry (0.50) -> cross-out or tick mark
    let f = mock_features(
        "A",
        0.70,
        0.70,
        0.70,
        40.0,
        Some(0.25),
        BackgroundStatus::LocalClean,
    );
    let m = mock_measurement("A", MeasurementStatus::Valid, Some(f));
    let cfg = ClassifierConfig::default();

    let res = classify_bubble(&m, &cfg);

    assert_eq!(res.state, ClassificationState::Uncertain);
    assert_eq!(res.reason, ClassificationReason::AsymmetricMark);
    assert!(res.review_recommended);
    assert_eq!(res.confidence, 0.0);
}

#[test]
fn test_18_classifier_config_validation() {
    let valid_cfg = ClassifierConfig::default();
    assert!(valid_cfg.validate().is_ok());

    let invalid_nan = ClassifierConfig {
        blank_threshold: f64::NAN,
        ..Default::default()
    };
    assert!(invalid_nan.validate().is_err());

    let invalid_inversion = ClassifierConfig {
        blank_threshold: 0.40,
        filled_threshold: 0.20,
        ..Default::default()
    };
    assert!(invalid_inversion.validate().is_err());

    let invalid_negative_var = ClassifierConfig {
        max_interior_variance: -10.0,
        ..Default::default()
    };
    assert!(invalid_negative_var.validate().is_err());
}

#[test]
fn test_19_classify_question_and_sheet_helpers() {
    let q = QuestionMeasurement {
        question_id: "Q1".to_string(),
        question_number: 1,
        question_type: QuestionType::SingleChoice,
        section_id: "SEC1".to_string(),
        options: vec![
            mock_measurement(
                "A",
                MeasurementStatus::Valid,
                Some(mock_features(
                    "A",
                    0.03,
                    0.03,
                    0.03,
                    10.0,
                    None,
                    BackgroundStatus::LocalClean,
                )),
            ),
            mock_measurement(
                "B",
                MeasurementStatus::Valid,
                Some(mock_features(
                    "B",
                    0.90,
                    0.90,
                    0.90,
                    25.0,
                    Some(0.92),
                    BackgroundStatus::LocalClean,
                )),
            ),
        ],
    };

    let cfg = ClassifierConfig::default();
    let q_res = classify_question(&q, &cfg);
    assert_eq!(q_res.len(), 2);
    assert_eq!(q_res[0].state, ClassificationState::Blank);
    assert_eq!(q_res[1].state, ClassificationState::Filled);

    let sheet = SheetMeasurement {
        template_id: "test_template".to_string(),
        candidate_id: None,
        questions: vec![q],
    };

    let sheet_res = classify_sheet(&sheet, &cfg);
    assert_eq!(sheet_res.len(), 1);
    assert_eq!(sheet_res[0].0, "Q1");
    assert_eq!(sheet_res[0].1.len(), 2);
}

#[test]
fn test_20_reason_descriptions_are_informative() {
    let reasons = [
        ClassificationReason::ClearBlank,
        ClassificationReason::ClearFilled,
        ClassificationReason::MarginalFill,
        ClassificationReason::HighInteriorVariance,
        ClassificationReason::AsymmetricMark,
        ClassificationReason::ConflictingEvidence,
        ClassificationReason::UnreliableBackground,
        ClassificationReason::InteriorClipped,
        ClassificationReason::InsufficientResolution,
        ClassificationReason::MissingFeatures,
        ClassificationReason::InsufficientMargin,
    ];

    for r in &reasons {
        assert!(!r.description().is_empty());
    }
}
