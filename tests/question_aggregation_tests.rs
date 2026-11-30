//! Comprehensive unit and integration test suite for Milestone M4 Phase 4D: Question-Level Response Aggregation.
//!
//! Validates question response aggregation across all 20 required scenarios:
//!
//! ### SingleChoice:
//! 1. One Filled, all others Blank -> Selected
//! 2. All Blank -> Blank
//! 3. Two Filled -> Multiple
//! 4. One Filled plus one Uncertain -> Ambiguous
//! 5. All Uncertain -> Ambiguous
//! 6. Winner with insufficient margin -> Ambiguous
//! 7. Single option question
//! 8. Question with missing classification
//!
//! ### MultipleSelect:
//! 9. All Blank -> Blank
//! 10. One Filled, remaining Blank -> Selected
//! 11. Multiple Filled, remaining Blank -> Selected
//! 12. One Filled plus one Uncertain -> Ambiguous
//! 13. All Uncertain -> Ambiguous
//! 14. Empty or incomplete classification set
//!
//! ### Integration and Robustness:
//! 15. Question ordering preserved
//! 16. Option ordering preserved
//! 17. Duplicate labels handled safely
//! 18. Missing or unexpected option identifiers handled explicitly
//! 19. Deterministic repeated aggregation
//! 20. Sheet-level aggregation across mixed question types

use omniscan::layout::QuestionType;
use omniscan::recognition::{
    aggregate_question, aggregate_question_classifications, aggregate_sheet, AmbiguityReason,
    BubbleClassification, ClassificationReason, ClassificationState, MeasurementStatus,
    QuestionMeasurement, ResponseState, ResponseStatus, SheetMeasurement,
};

// ---------------------------------------------------------------------------
// Synthetic Test Helpers
// ---------------------------------------------------------------------------

fn mock_classif(
    label: &str,
    state: ClassificationState,
    reason: ClassificationReason,
    confidence: f64,
) -> BubbleClassification {
    BubbleClassification {
        label: label.to_string(),
        state,
        reason,
        confidence,
        review_recommended: state.is_uncertain(),
    }
}

fn mock_question(id: &str, num: u32, qtype: QuestionType, labels: &[&str]) -> QuestionMeasurement {
    QuestionMeasurement {
        question_id: id.to_string(),
        question_number: num,
        question_type: qtype,
        section_id: "SEC1".to_string(),
        options: labels
            .iter()
            .map(|l| omniscan::recognition::BubbleMeasurement {
                label: l.to_string(),
                status: MeasurementStatus::Valid,
                features: None,
                warning: None,
            })
            .collect(),
    }
}

// ===========================================================================
// Category 1: SingleChoice Question Scenarios (1 - 8)
// ===========================================================================

#[test]
fn test_01_single_choice_one_filled_others_blank() {
    let q = mock_question("Q01", 1, QuestionType::SingleChoice, &["A", "B", "C", "D"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.95,
        ),
        mock_classif(
            "B",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.92,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.98,
        ),
        mock_classif(
            "D",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.94,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.question_id, "Q01");
    assert_eq!(resp.status, ResponseStatus::Selected);
    assert_eq!(resp.state, ResponseState::Selected(vec!["B".to_string()]));
    assert_eq!(resp.selected_options(), &["B"]);
    assert_eq!(resp.confidence, 0.92);
    assert!(!resp.review_required);
    assert!(resp.review_reason.is_none());
    assert!(resp.is_selected());
    assert!(!resp.is_blank());
    assert!(!resp.is_multiple());
    assert!(!resp.is_ambiguous());
}

#[test]
fn test_02_single_choice_all_blank() {
    let q = mock_question("Q02", 2, QuestionType::SingleChoice, &["A", "B", "C", "D"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.85,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.95,
        ),
        mock_classif(
            "D",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Blank);
    assert_eq!(resp.state, ResponseState::Blank);
    assert!(resp.selected_options().is_empty());
    assert!(!resp.review_required);
    assert!(resp.is_blank());
    assert!((resp.confidence - 0.90).abs() < 1e-6);
}

#[test]
fn test_03_single_choice_two_filled_multiple() {
    let q = mock_question("Q03", 3, QuestionType::SingleChoice, &["A", "B", "C", "D"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.88,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.95,
        ),
        mock_classif(
            "C",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.82,
        ),
        mock_classif(
            "D",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Multiple);
    assert_eq!(
        resp.state,
        ResponseState::Multiple(vec!["A".to_string(), "C".to_string()])
    );
    assert_eq!(resp.selected_options(), &["A", "C"]);
    assert!(resp.review_required);
    assert_eq!(resp.confidence, 0.0);
    assert!(resp.is_multiple());
    assert!(resp.review_reason.is_some());
}

#[test]
fn test_04_single_choice_one_filled_one_uncertain() {
    let q = mock_question("Q04", 4, QuestionType::SingleChoice, &["A", "B", "C", "D"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.85,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.95,
        ),
        mock_classif(
            "C",
            ClassificationState::Uncertain,
            ClassificationReason::HighInteriorVariance,
            0.0,
        ),
        mock_classif(
            "D",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.92,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    // Invariant: An uncertain bubble MUST prevent confident Selected output
    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::SuspectedErasure)
    );
    assert!(resp.selected_options().is_empty());
    assert!(resp.review_required);
    assert_eq!(resp.confidence, 0.0);
    assert!(resp.is_ambiguous());
}

#[test]
fn test_05_single_choice_all_uncertain() {
    let q = mock_question("Q05", 5, QuestionType::SingleChoice, &["A", "B", "C", "D"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Uncertain,
            ClassificationReason::MarginalFill,
            0.0,
        ),
        mock_classif(
            "B",
            ClassificationState::Uncertain,
            ClassificationReason::MarginalFill,
            0.0,
        ),
        mock_classif(
            "C",
            ClassificationState::Uncertain,
            ClassificationReason::MarginalFill,
            0.0,
        ),
        mock_classif(
            "D",
            ClassificationState::Uncertain,
            ClassificationReason::MarginalFill,
            0.0,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::MarginalFill)
    );
    assert!(resp.review_required);
    assert!(resp.is_ambiguous());
}

#[test]
fn test_06_single_choice_winner_with_insufficient_margin() {
    let q = mock_question("Q06", 6, QuestionType::SingleChoice, &["A", "B"]);
    // Option A was demoted by Phase 4C to Uncertain(InsufficientMargin)
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Uncertain,
            ClassificationReason::InsufficientMargin,
            0.0,
        ),
        mock_classif(
            "B",
            ClassificationState::Uncertain,
            ClassificationReason::InsufficientMargin,
            0.0,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::InsufficientMargin)
    );
    assert!(resp.review_required);
    assert!(resp.is_ambiguous());
}

#[test]
fn test_07_single_choice_single_option_question() {
    let q = mock_question("Q07", 7, QuestionType::SingleChoice, &["YES"]);

    // Filled case
    let classifs_filled = vec![mock_classif(
        "YES",
        ClassificationState::Filled,
        ClassificationReason::ClearFilled,
        0.96,
    )];
    let resp_filled = aggregate_question(&q, &classifs_filled).expect("Aggregation must succeed");
    assert_eq!(resp_filled.status, ResponseStatus::Selected);
    assert_eq!(resp_filled.selected_options(), &["YES"]);

    // Blank case
    let classifs_blank = vec![mock_classif(
        "YES",
        ClassificationState::Blank,
        ClassificationReason::ClearBlank,
        0.90,
    )];
    let resp_blank = aggregate_question(&q, &classifs_blank).expect("Aggregation must succeed");
    assert_eq!(resp_blank.status, ResponseStatus::Blank);
    assert!(resp_blank.selected_options().is_empty());
}

#[test]
fn test_08_single_choice_missing_classification() {
    let q = mock_question("Q08", 8, QuestionType::SingleChoice, &["A", "B", "C", "D"]);
    // Empty classification list
    let resp = aggregate_question(&q, &[]).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::MissingInformation)
    );
    assert!(resp.review_required);
    assert!(resp.is_ambiguous());
}

// ===========================================================================
// Category 2: MultipleSelect Question Scenarios (9 - 14)
// ===========================================================================

#[test]
fn test_09_multiple_select_all_blank() {
    let q = mock_question("Q09", 9, QuestionType::MultipleSelect, &["A", "B", "C"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.92,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.88,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.96,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Blank);
    assert_eq!(resp.state, ResponseState::Blank);
    assert!(resp.selected_options().is_empty());
    assert!(!resp.review_required);
    assert!(resp.is_blank());
}

#[test]
fn test_10_multiple_select_one_filled_remaining_blank() {
    let q = mock_question("Q10", 10, QuestionType::MultipleSelect, &["A", "B", "C"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
        mock_classif(
            "B",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.85,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.92,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Selected);
    assert_eq!(resp.state, ResponseState::Selected(vec!["B".to_string()]));
    assert_eq!(resp.selected_options(), &["B"]);
    assert!(!resp.review_required);
    assert!(resp.is_selected());
}

#[test]
fn test_11_multiple_select_multiple_filled_remaining_blank() {
    let q = mock_question(
        "Q11",
        11,
        QuestionType::MultipleSelect,
        &["A", "B", "C", "D"],
    );
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.94,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
        mock_classif(
            "C",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.88,
        ),
        mock_classif(
            "D",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.92,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    // In MultipleSelect, multiple filled bubbles is a valid SELECTED response, NOT Multiple error!
    assert_eq!(resp.status, ResponseStatus::Selected);
    assert_eq!(
        resp.state,
        ResponseState::Selected(vec!["A".to_string(), "C".to_string()])
    );
    assert_eq!(resp.selected_options(), &["A", "C"]);
    assert!(!resp.review_required);
    assert_eq!(resp.confidence, 0.88); // min of filled option confidences
    assert!(resp.is_selected());
    assert!(!resp.is_multiple());
}

#[test]
fn test_12_multiple_select_one_filled_one_uncertain() {
    let q = mock_question("Q12", 12, QuestionType::MultipleSelect, &["A", "B", "C"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.90,
        ),
        mock_classif(
            "B",
            ClassificationState::Uncertain,
            ClassificationReason::AsymmetricMark,
            0.0,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.95,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::NonUniformMarkTopology)
    );
    assert!(resp.review_required);
    assert_eq!(resp.confidence, 0.0);
    assert!(resp.is_ambiguous());
}

#[test]
fn test_13_multiple_select_all_uncertain() {
    let q = mock_question("Q13", 13, QuestionType::MultipleSelect, &["A", "B"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Uncertain,
            ClassificationReason::UnreliableBackground,
            0.0,
        ),
        mock_classif(
            "B",
            ClassificationState::Uncertain,
            ClassificationReason::UnreliableBackground,
            0.0,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::UnreliableBackground)
    );
    assert!(resp.review_required);
    assert!(resp.is_ambiguous());
}

#[test]
fn test_14_multiple_select_empty_or_incomplete_classification() {
    let q = mock_question("Q14", 14, QuestionType::MultipleSelect, &["A", "B"]);
    let resp = aggregate_question(&q, &[]).expect("Aggregation must succeed");

    assert_eq!(resp.status, ResponseStatus::Ambiguous);
    assert_eq!(
        resp.state,
        ResponseState::Ambiguous(AmbiguityReason::MissingInformation)
    );
    assert!(resp.review_required);
}

// ===========================================================================
// Category 3: Integration and Robustness Scenarios (15 - 20)
// ===========================================================================

#[test]
fn test_15_question_ordering_preserved() {
    let q1 = mock_question("Q01", 1, QuestionType::SingleChoice, &["A", "B"]);
    let q2 = mock_question("Q02", 2, QuestionType::SingleChoice, &["A", "B"]);
    let q3 = mock_question("Q03", 3, QuestionType::SingleChoice, &["A", "B"]);

    let sheet = SheetMeasurement {
        template_id: "test_template".to_string(),
        candidate_id: None,
        questions: vec![q1, q2, q3],
    };

    let classifications = vec![
        (
            "Q01".to_string(),
            vec![
                mock_classif(
                    "A",
                    ClassificationState::Filled,
                    ClassificationReason::ClearFilled,
                    0.9,
                ),
                mock_classif(
                    "B",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.9,
                ),
            ],
        ),
        (
            "Q02".to_string(),
            vec![
                mock_classif(
                    "A",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.9,
                ),
                mock_classif(
                    "B",
                    ClassificationState::Filled,
                    ClassificationReason::ClearFilled,
                    0.9,
                ),
            ],
        ),
        (
            "Q03".to_string(),
            vec![
                mock_classif(
                    "A",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.9,
                ),
                mock_classif(
                    "B",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.9,
                ),
            ],
        ),
    ];

    let sheet_resp =
        aggregate_sheet(&sheet, &classifications).expect("Sheet aggregation must succeed");

    assert_eq!(sheet_resp.responses.len(), 3);
    assert_eq!(sheet_resp.responses[0].question_id, "Q01");
    assert_eq!(sheet_resp.responses[1].question_id, "Q02");
    assert_eq!(sheet_resp.responses[2].question_id, "Q03");

    assert_eq!(sheet_resp.responses[0].status, ResponseStatus::Selected);
    assert_eq!(sheet_resp.responses[1].status, ResponseStatus::Selected);
    assert_eq!(sheet_resp.responses[2].status, ResponseStatus::Blank);
}

#[test]
fn test_16_option_ordering_preserved() {
    // Options given in reverse alphabetical order D, C, B, A
    let q = mock_question(
        "Q16",
        16,
        QuestionType::MultipleSelect,
        &["D", "C", "B", "A"],
    );
    let classifs = vec![
        mock_classif(
            "D",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.90,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
        mock_classif(
            "B",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.85,
        ),
        mock_classif(
            "A",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    // Must preserve input option ordering D, B
    assert_eq!(resp.selected_options(), &["D", "B"]);
}

#[test]
fn test_17_duplicate_labels_handled_safely() {
    let q = mock_question("Q17", 17, QuestionType::SingleChoice, &["A", "A", "B"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.90,
        ),
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.90,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
    ];

    let resp = aggregate_question(&q, &classifs).expect("Aggregation must succeed");

    // Deduplication should safely yield 1 selected label "A" rather than multiple
    assert_eq!(resp.status, ResponseStatus::Selected);
    assert_eq!(resp.selected_options(), &["A"]);
}

#[test]
fn test_18_missing_or_unexpected_option_identifiers() {
    let q1 = mock_question("Q18A", 18, QuestionType::SingleChoice, &["A", "B"]);
    let sheet = SheetMeasurement {
        template_id: "test_template".to_string(),
        candidate_id: None,
        questions: vec![q1],
    };

    // Classifications list does not contain Q18A, but contains unexpected Q99
    let classifications = vec![(
        "Q99".to_string(),
        vec![mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.9,
        )],
    )];

    let sheet_resp =
        aggregate_sheet(&sheet, &classifications).expect("Sheet aggregation must succeed");

    assert_eq!(sheet_resp.responses.len(), 1);
    assert_eq!(sheet_resp.responses[0].question_id, "Q18A");
    assert_eq!(sheet_resp.responses[0].status, ResponseStatus::Ambiguous);
    assert_eq!(
        sheet_resp.responses[0].state,
        ResponseState::Ambiguous(AmbiguityReason::MissingInformation)
    );
    assert!(sheet_resp.responses[0].review_required);
}

#[test]
fn test_19_deterministic_repeated_aggregation() {
    let q = mock_question("Q19", 19, QuestionType::SingleChoice, &["A", "B", "C"]);
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
        mock_classif(
            "B",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.88,
        ),
        mock_classif(
            "C",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.92,
        ),
    ];

    let resp1 = aggregate_question(&q, &classifs).unwrap();
    let resp2 = aggregate_question(&q, &classifs).unwrap();
    let resp3 = aggregate_question(&q, &classifs).unwrap();

    assert_eq!(resp1, resp2);
    assert_eq!(resp2, resp3);
}

#[test]
fn test_20_sheet_level_aggregation_across_mixed_question_types() {
    let q_sc = mock_question("Q20_SC", 20, QuestionType::SingleChoice, &["A", "B", "C"]);
    let q_ms = mock_question("Q21_MS", 21, QuestionType::MultipleSelect, &["A", "B", "C"]);

    let sheet = SheetMeasurement {
        template_id: "mixed_sheet_template".to_string(),
        candidate_id: None,
        questions: vec![q_sc, q_ms],
    };

    let classifications = vec![
        (
            "Q20_SC".to_string(),
            vec![
                mock_classif(
                    "A",
                    ClassificationState::Filled,
                    ClassificationReason::ClearFilled,
                    0.95,
                ),
                mock_classif(
                    "B",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.90,
                ),
                mock_classif(
                    "C",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.90,
                ),
            ],
        ),
        (
            "Q21_MS".to_string(),
            vec![
                mock_classif(
                    "A",
                    ClassificationState::Filled,
                    ClassificationReason::ClearFilled,
                    0.92,
                ),
                mock_classif(
                    "B",
                    ClassificationState::Filled,
                    ClassificationReason::ClearFilled,
                    0.86,
                ),
                mock_classif(
                    "C",
                    ClassificationState::Blank,
                    ClassificationReason::ClearBlank,
                    0.90,
                ),
            ],
        ),
    ];

    let sheet_resp =
        aggregate_sheet(&sheet, &classifications).expect("Sheet aggregation must succeed");

    assert_eq!(sheet_resp.total_questions(), 2);
    assert_eq!(sheet_resp.selected_count(), 2);
    assert_eq!(sheet_resp.blank_count(), 0);
    assert_eq!(sheet_resp.multiple_count(), 0);
    assert_eq!(sheet_resp.ambiguous_count(), 0);
    assert_eq!(sheet_resp.review_required_count(), 0);

    // Q20_SC is SingleChoice with 1 filled option -> Selected(["A"])
    let r0 = &sheet_resp.responses[0];
    assert_eq!(r0.question_type, QuestionType::SingleChoice);
    assert_eq!(r0.status, ResponseStatus::Selected);
    assert_eq!(r0.selected_options(), &["A"]);

    // Q21_MS is MultipleSelect with 2 filled options -> Selected(["A", "B"])
    let r1 = &sheet_resp.responses[1];
    assert_eq!(r1.question_type, QuestionType::MultipleSelect);
    assert_eq!(r1.status, ResponseStatus::Selected);
    assert_eq!(r1.selected_options(), &["A", "B"]);

    assert!(sheet_resp.mean_confidence() > 0.85);
}

#[test]
fn test_21_aggregate_question_classifications_direct() {
    let classifs = vec![
        mock_classif(
            "A",
            ClassificationState::Filled,
            ClassificationReason::ClearFilled,
            0.95,
        ),
        mock_classif(
            "B",
            ClassificationState::Blank,
            ClassificationReason::ClearBlank,
            0.90,
        ),
    ];

    let resp = aggregate_question_classifications("Q21", 21, QuestionType::SingleChoice, &classifs)
        .expect("Direct classification aggregation must succeed");

    assert_eq!(resp.question_id, "Q21");
    assert_eq!(resp.question_number, 21);
    assert_eq!(resp.status, ResponseStatus::Selected);
    assert_eq!(resp.selected_options(), &["A"]);
}
