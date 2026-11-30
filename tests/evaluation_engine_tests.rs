//! Comprehensive test suite for Milestone M6 Phase 6C: Assessment Evaluation Engine & Scoring Rules.
//!
//! Verifies:
//! - Exact integer arithmetic and nearest-millimark rounding with ties away from zero.
//! - SingleChoice evaluation: correct, incorrect, unattempted (blank), multiple marks (penalty without review),
//!   and ambiguous marks (preserving M4 optical reason and flagging review).
//! - MultipleSelect evaluation under all four partial credit policies:
//!   - AllOrNothing
//!   - ProportionalStrict
//!   - ProportionalWithPenalty (including N_total_incorrect == 0 guard and clamping)
//!   - DiscretePerOption (JEE Advanced step credit)
//! - Missing recognition response detection and Unkeyed question handling in partial keys.
//! - Aggregate calculations: awarded marks, max marks denominator, percentage, and completion outcome.
//! - Candidate identity integration: Resolved, DecodedOnly, UnknownCode, Ambiguous, Unresolved.
//! - Determinism, ordering stability, and immutability.

use omniscan::candidate::{
    AmbiguousIdentityReason, CandidateIdentityResult, DigitColumnOutcome, UnresolvedIdentityReason,
    CANDIDATE_ID_COLUMN_COUNT,
};
use omniscan::evaluation::{
    div_round_ties_away_from_zero, evaluate_recognition_report, evaluate_sheet_responses,
    evaluate_single_response, AnswerKey, AnswerKeyQuestion, AssessmentOutcome, EvaluationError,
    EvaluationStatus, MarkingRule, PartialCreditPolicy, Score,
};
use omniscan::layout::QuestionType;
use omniscan::recognition::aggregation::{
    AmbiguityReason, QuestionResponse, ResponseState, ResponseStatus, SheetResponse,
};
use omniscan::recognition::classification::{
    BubbleClassification, ClassificationReason, ClassificationState,
};
use omniscan::recognition::diagnostics::{
    BubbleClassificationCounts, RecognitionOutcome, RecognitionStageTimings, RecognitionSummary,
    SheetRecognitionReport, RECOGNITION_REPORT_SCHEMA_VERSION,
};

// ============================================================================
// HELPER FACTORIES
// ============================================================================

fn make_bubble(label: &str, state: ClassificationState) -> BubbleClassification {
    BubbleClassification {
        label: label.to_string(),
        state,
        confidence: 0.99,
        reason: match state {
            ClassificationState::Filled => ClassificationReason::ClearFilled,
            ClassificationState::Blank => ClassificationReason::ClearBlank,
            ClassificationState::Uncertain => ClassificationReason::MarginalFill,
        },
        review_recommended: state == ClassificationState::Uncertain,
    }
}

fn make_single_choice_response(
    id: &str,
    num: u32,
    selected: Option<&str>,
    all_options: &[&str],
) -> QuestionResponse {
    let (status, state, selected_options) = match selected {
        Some(opt) => (
            ResponseStatus::Selected,
            ResponseState::Selected(vec![opt.to_string()]),
            vec![opt.to_string()],
        ),
        None => (ResponseStatus::Blank, ResponseState::Blank, Vec::new()),
    };

    let option_classifications = all_options
        .iter()
        .map(|&opt| {
            let state = if selected == Some(opt) {
                ClassificationState::Filled
            } else {
                ClassificationState::Blank
            };
            make_bubble(opt, state)
        })
        .collect();

    QuestionResponse {
        question_id: id.to_string(),
        question_number: num,
        question_type: QuestionType::SingleChoice,
        status,
        state,
        selected_options,
        confidence: 0.99,
        review_required: false,
        review_reason: None,
        option_classifications,
    }
}

fn make_multiple_response(
    id: &str,
    num: u32,
    selected: &[&str],
    all_options: &[&str],
) -> QuestionResponse {
    let selected_options: Vec<String> = selected.iter().map(|s| s.to_string()).collect();
    let option_classifications = all_options
        .iter()
        .map(|&opt| {
            let state = if selected.contains(&opt) {
                ClassificationState::Filled
            } else {
                ClassificationState::Blank
            };
            make_bubble(opt, state)
        })
        .collect();

    QuestionResponse {
        question_id: id.to_string(),
        question_number: num,
        question_type: QuestionType::SingleChoice,
        status: ResponseStatus::Multiple,
        state: ResponseState::Multiple(selected_options.clone()),
        selected_options,
        confidence: 0.99,
        review_required: false,
        review_reason: None,
        option_classifications,
    }
}

fn make_ambiguous_response(
    id: &str,
    num: u32,
    reason: AmbiguityReason,
    all_options: &[&str],
) -> QuestionResponse {
    let option_classifications = all_options
        .iter()
        .map(|&opt| make_bubble(opt, ClassificationState::Uncertain))
        .collect();

    QuestionResponse {
        question_id: id.to_string(),
        question_number: num,
        question_type: QuestionType::SingleChoice,
        status: ResponseStatus::Ambiguous,
        state: ResponseState::Ambiguous(reason),
        selected_options: Vec::new(),
        confidence: 0.50,
        review_required: true,
        review_reason: Some(reason.description().to_string()),
        option_classifications,
    }
}

fn make_multi_select_response(
    id: &str,
    num: u32,
    selected: &[&str],
    all_options: &[&str],
) -> QuestionResponse {
    let selected_options: Vec<String> = selected.iter().map(|s| s.to_string()).collect();
    let (status, state) = if selected.is_empty() {
        (ResponseStatus::Blank, ResponseState::Blank)
    } else {
        (
            ResponseStatus::Selected,
            ResponseState::Selected(selected_options.clone()),
        )
    };

    let option_classifications = all_options
        .iter()
        .map(|&opt| {
            let state = if selected.contains(&opt) {
                ClassificationState::Filled
            } else {
                ClassificationState::Blank
            };
            make_bubble(opt, state)
        })
        .collect();

    QuestionResponse {
        question_id: id.to_string(),
        question_number: num,
        question_type: QuestionType::MultipleSelect,
        status,
        state,
        selected_options,
        confidence: 0.99,
        review_required: false,
        review_reason: None,
        option_classifications,
    }
}

// ============================================================================
// 1. DETERMINISTIC INTEGER ARITHMETIC & ROUNDING TESTS
// ============================================================================

#[test]
fn test_01_div_round_exact_and_non_integral_division() {
    // Exact division: 3000 * 2 / 3 = 2000
    assert_eq!(div_round_ties_away_from_zero(6000, 3).unwrap(), 2000);
    assert_eq!(div_round_ties_away_from_zero(3000, 3).unwrap(), 1000);

    // Non-integral division: 4000 * 1 / 3 = (4000 + 1) / 3 = 1333
    assert_eq!(div_round_ties_away_from_zero(4000, 3).unwrap(), 1333);
    assert_eq!(div_round_ties_away_from_zero(8000, 3).unwrap(), 2667);
}

#[test]
fn test_02_div_round_half_millimark_ties_away_from_zero() {
    // Positive tie: +0.5 millimarks -> (1 + 1) / 2 = +1
    assert_eq!(div_round_ties_away_from_zero(1, 2).unwrap(), 1);
    assert_eq!(div_round_ties_away_from_zero(3, 2).unwrap(), 2);
    assert_eq!(div_round_ties_away_from_zero(5, 2).unwrap(), 3);

    // Negative tie: -0.5 millimarks -> (-1 - 1) / 2 = -1 (ties away from zero)
    assert_eq!(div_round_ties_away_from_zero(-1, 2).unwrap(), -1);
    assert_eq!(div_round_ties_away_from_zero(-3, 2).unwrap(), -2);
    assert_eq!(div_round_ties_away_from_zero(-5, 2).unwrap(), -3);

    // Zero numerator
    assert_eq!(div_round_ties_away_from_zero(0, 2).unwrap(), 0);
    assert_eq!(div_round_ties_away_from_zero(0, 5).unwrap(), 0);
}

#[test]
fn test_03_div_round_negative_non_integral_division() {
    // Negative non-integral: -4000 / 3 = (-4000 - 1) / 3 = -1333
    assert_eq!(div_round_ties_away_from_zero(-4000, 3).unwrap(), -1333);
    assert_eq!(div_round_ties_away_from_zero(-8000, 3).unwrap(), -2667);
}

#[test]
fn test_04_div_round_error_on_non_positive_denominator() {
    assert!(div_round_ties_away_from_zero(1000, 0).is_err());
    assert!(div_round_ties_away_from_zero(1000, -1).is_err());
}

// ============================================================================
// 2. SINGLE-CHOICE QUESTION EVALUATION TESTS
// ============================================================================

#[test]
fn test_05_single_choice_correct_awards_correct_marks() {
    let default_rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    let key_q = AnswerKeyQuestion::new("Q01", vec!["B".to_string()]);
    let resp = make_single_choice_response("Q01", 1, Some("B"), &["A", "B", "C", "D"]);

    let eval = evaluate_single_response(&resp, Some(&key_q), &default_rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval.awarded_marks.millimarks(), 4000);
    assert_eq!(eval.max_marks.millimarks(), 4000);
    assert!(!eval.review_required);
    assert!(eval.review_reason.is_none());
}

#[test]
fn test_06_single_choice_incorrect_awards_penalty() {
    let default_rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    let key_q = AnswerKeyQuestion::new("Q01", vec!["B".to_string()]);
    let resp = make_single_choice_response("Q01", 1, Some("A"), &["A", "B", "C", "D"]);

    let eval = evaluate_single_response(&resp, Some(&key_q), &default_rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval.awarded_marks.millimarks(), -1000);
    assert_eq!(eval.max_marks.millimarks(), 4000);
    assert!(!eval.review_required);
    assert!(eval.review_reason.is_none());
}

#[test]
fn test_07_single_choice_unattempted_awards_unattempted_marks() {
    let default_rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    let key_q = AnswerKeyQuestion::new("Q01", vec!["B".to_string()]);
    let resp = make_single_choice_response("Q01", 1, None, &["A", "B", "C", "D"]);

    let eval = evaluate_single_response(&resp, Some(&key_q), &default_rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::Unattempted);
    assert_eq!(eval.awarded_marks.millimarks(), 0);
    assert_eq!(eval.max_marks.millimarks(), 4000);
    assert!(!eval.review_required);
    assert!(eval.review_reason.is_none());
}

#[test]
fn test_08_single_choice_multiple_marks_awards_penalty_without_review() {
    let default_rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    let key_q = AnswerKeyQuestion::new("Q01", vec!["B".to_string()]);
    let resp = make_multiple_response("Q01", 1, &["A", "B"], &["A", "B", "C", "D"]);

    let eval = evaluate_single_response(&resp, Some(&key_q), &default_rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::MultipleMarks);
    assert_eq!(eval.awarded_marks.millimarks(), -1000);
    assert_eq!(eval.max_marks.millimarks(), 4000);
    // Multiple marks on SingleChoice is a definitive violation, NOT a proctor review condition
    assert!(!eval.review_required);
    assert!(eval.review_reason.is_none());
}

#[test]
fn test_09_single_choice_ambiguous_preserves_optical_reason_and_flags_review() {
    let default_rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    let key_q = AnswerKeyQuestion::new("Q01", vec!["B".to_string()]);
    let resp = make_ambiguous_response(
        "Q01",
        1,
        AmbiguityReason::SuspectedErasure,
        &["A", "B", "C", "D"],
    );

    let eval = evaluate_single_response(&resp, Some(&key_q), &default_rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::Ambiguous);
    assert_eq!(eval.awarded_marks.millimarks(), 0);
    assert_eq!(eval.max_marks.millimarks(), 4000);
    assert!(eval.review_required);
    assert!(eval
        .review_reason
        .as_deref()
        .unwrap()
        .contains("suspected incomplete erasure"));
}

// ============================================================================
// 3. MULTI-SELECT MARKING POLICIES TESTS
// ============================================================================

#[test]
fn test_10_multi_select_policy_1_all_or_nothing() {
    let mut rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    rule.partial_credit_policy = PartialCreditPolicy::AllOrNothing;

    let key_q = AnswerKeyQuestion::new("Q01", vec!["A".to_string(), "C".to_string()]);

    // Exact match: S = {A, C} -> +4.000
    let resp_exact = make_multi_select_response("Q01", 1, &["A", "C"], &["A", "B", "C", "D"]);
    let eval_exact = evaluate_single_response(&resp_exact, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_exact.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval_exact.awarded_marks.millimarks(), 4000);

    // Partial match: S = {A} -> -1.000 (Incorrect)
    let resp_part = make_multi_select_response("Q01", 1, &["A"], &["A", "B", "C", "D"]);
    let eval_part = evaluate_single_response(&resp_part, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_part.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_part.awarded_marks.millimarks(), -1000);

    // Wrong option included: S = {A, B} -> -1.000 (Incorrect)
    let resp_wrong = make_multi_select_response("Q01", 1, &["A", "B"], &["A", "B", "C", "D"]);
    let eval_wrong = evaluate_single_response(&resp_wrong, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_wrong.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_wrong.awarded_marks.millimarks(), -1000);

    // Unattempted: S = {} -> 0.000 (Unattempted)
    let resp_blank = make_multi_select_response("Q01", 1, &[], &["A", "B", "C", "D"]);
    let eval_blank = evaluate_single_response(&resp_blank, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_blank.evaluation_status, EvaluationStatus::Unattempted);
    assert_eq!(eval_blank.awarded_marks.millimarks(), 0);
}

#[test]
fn test_11_multi_select_policy_2_proportional_strict() {
    let mut rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(3000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    rule.partial_credit_policy = PartialCreditPolicy::ProportionalStrict;

    let key_q = AnswerKeyQuestion::new(
        "Q01",
        vec!["A".to_string(), "B".to_string(), "C".to_string()],
    );

    // Exact match: S = {A, B, C} -> +3.000
    let resp_exact = make_multi_select_response("Q01", 1, &["A", "B", "C"], &["A", "B", "C", "D"]);
    let eval_exact = evaluate_single_response(&resp_exact, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_exact.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval_exact.awarded_marks.millimarks(), 3000);

    // Clean subset: S = {A, B} -> div_round(3000 * 2, 3) = +2.000 (PartiallyCorrect)
    let resp_2 = make_multi_select_response("Q01", 1, &["A", "B"], &["A", "B", "C", "D"]);
    let eval_2 = evaluate_single_response(&resp_2, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_2.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_2.awarded_marks.millimarks(), 2000);

    // Clean subset: S = {A} -> div_round(3000 * 1, 3) = +1.000 (PartiallyCorrect)
    let resp_1 = make_multi_select_response("Q01", 1, &["A"], &["A", "B", "C", "D"]);
    let eval_1 = evaluate_single_response(&resp_1, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_1.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_1.awarded_marks.millimarks(), 1000);

    // Any wrong option marked: S = {A, B, D} -> -1.000 (Incorrect)
    let resp_wrong = make_multi_select_response("Q01", 1, &["A", "B", "D"], &["A", "B", "C", "D"]);
    let eval_wrong = evaluate_single_response(&resp_wrong, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_wrong.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_wrong.awarded_marks.millimarks(), -1000);
}

#[test]
fn test_12_multi_select_policy_3_proportional_with_penalty_case_a() {
    // Case A from doc: O = {A, B, C, D}, C = {A, C}, M_correct = +4.000, M_incorrect = -2.000
    let mut rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-2000).unwrap(),
    );
    rule.partial_credit_policy = PartialCreditPolicy::ProportionalWithPenalty;

    let key_q = AnswerKeyQuestion::new("Q01", vec!["A".to_string(), "C".to_string()]);

    // S = {A, C} -> +4.000 (Correct)
    let resp_exact = make_multi_select_response("Q01", 1, &["A", "C"], &["A", "B", "C", "D"]);
    let eval_exact = evaluate_single_response(&resp_exact, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_exact.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval_exact.awarded_marks.millimarks(), 4000);

    // S = {A} -> div_round(4000 * 1, 2) - 0 = +2.000 (PartiallyCorrect)
    let resp_a = make_multi_select_response("Q01", 1, &["A"], &["A", "B", "C", "D"]);
    let eval_a = evaluate_single_response(&resp_a, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_a.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_a.awarded_marks.millimarks(), 2000);

    // S = {A, B} -> div_round(4000 * 1, 2) - div_round(2000 * 1, 2) = 2000 - 1000 = +1.000 (PartiallyCorrect)
    let resp_ab = make_multi_select_response("Q01", 1, &["A", "B"], &["A", "B", "C", "D"]);
    let eval_ab = evaluate_single_response(&resp_ab, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_ab.evaluation_status,
        EvaluationStatus::PartiallyCorrect
    );
    assert_eq!(eval_ab.awarded_marks.millimarks(), 1000);

    // S = {B, D} -> 0 - div_round(2000 * 2, 2) = -2.000 (Incorrect)
    let resp_bd = make_multi_select_response("Q01", 1, &["B", "D"], &["A", "B", "C", "D"]);
    let eval_bd = evaluate_single_response(&resp_bd, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_bd.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_bd.awarded_marks.millimarks(), -2000);

    // S = {A, B, D} -> 2000 - 2000 = 0.000 (Incorrect)
    let resp_abd = make_multi_select_response("Q01", 1, &["A", "B", "D"], &["A", "B", "C", "D"]);
    let eval_abd = evaluate_single_response(&resp_abd, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_abd.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_abd.awarded_marks.millimarks(), 0);
}

#[test]
fn test_13_multi_select_policy_3_zero_incorrect_options_division_guard() {
    // Case B from doc: All options are correct: O = {A, B, C}, C = {A, B, C}, N_total_incorrect = 0
    let mut rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(3000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    rule.partial_credit_policy = PartialCreditPolicy::ProportionalWithPenalty;

    let key_q = AnswerKeyQuestion::new(
        "Q01",
        vec!["A".to_string(), "B".to_string(), "C".to_string()],
    );

    // S = {A, B} -> P_correct = 2000, P_penalty = 0 -> +2.000 (No division by zero!)
    let resp_ab = make_multi_select_response("Q01", 1, &["A", "B"], &["A", "B", "C"]);
    let eval_ab = evaluate_single_response(&resp_ab, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_ab.evaluation_status,
        EvaluationStatus::PartiallyCorrect
    );
    assert_eq!(eval_ab.awarded_marks.millimarks(), 2000);

    // S = {A} -> P_correct = 1000, P_penalty = 0 -> +1.000
    let resp_a = make_multi_select_response("Q01", 1, &["A"], &["A", "B", "C"]);
    let eval_a = evaluate_single_response(&resp_a, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_a.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_a.awarded_marks.millimarks(), 1000);

    // S = {A, B, C} -> +3.000 (Correct)
    let resp_abc = make_multi_select_response("Q01", 1, &["A", "B", "C"], &["A", "B", "C"]);
    let eval_abc = evaluate_single_response(&resp_abc, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_abc.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval_abc.awarded_marks.millimarks(), 3000);
}

#[test]
fn test_14_multi_select_policy_4_discrete_per_option_jee() {
    // C = {A, B, C, D}, M_correct = +4.000, M_incorrect = -2.000
    let rule = MarkingRule::jee_advanced_step(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-2000).unwrap(),
    );

    let key_q = AnswerKeyQuestion::new(
        "Q01",
        vec![
            "A".to_string(),
            "B".to_string(),
            "C".to_string(),
            "D".to_string(),
        ],
    );

    // S = {A, B, C, D} -> +4.000 (Correct)
    let resp_4 =
        make_multi_select_response("Q01", 1, &["A", "B", "C", "D"], &["A", "B", "C", "D", "E"]);
    let eval_4 = evaluate_single_response(&resp_4, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_4.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval_4.awarded_marks.millimarks(), 4000);

    // S = {A, B, C} -> 3 * 1000 = +3.000 (PartiallyCorrect)
    let resp_3 = make_multi_select_response("Q01", 1, &["A", "B", "C"], &["A", "B", "C", "D", "E"]);
    let eval_3 = evaluate_single_response(&resp_3, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_3.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_3.awarded_marks.millimarks(), 3000);

    // S = {A, B} -> 2 * 1000 = +2.000 (PartiallyCorrect)
    let resp_2 = make_multi_select_response("Q01", 1, &["A", "B"], &["A", "B", "C", "D", "E"]);
    let eval_2 = evaluate_single_response(&resp_2, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_2.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_2.awarded_marks.millimarks(), 2000);

    // S = {A} -> 1 * 1000 = +1.000 (PartiallyCorrect)
    let resp_1 = make_multi_select_response("Q01", 1, &["A"], &["A", "B", "C", "D", "E"]);
    let eval_1 = evaluate_single_response(&resp_1, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_1.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval_1.awarded_marks.millimarks(), 1000);

    // Wrong option selected: S = {A, B, E} -> full penalty -2.000 (Incorrect)
    let resp_wrong =
        make_multi_select_response("Q01", 1, &["A", "B", "E"], &["A", "B", "C", "D", "E"]);
    let eval_wrong = evaluate_single_response(&resp_wrong, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_wrong.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_wrong.awarded_marks.millimarks(), -2000);
}

// ============================================================================
// 4. MISSING RESPONSE AND UNKEYED QUESTION TESTS
// ============================================================================

#[test]
fn test_15_unkeyed_question_in_partial_key_mode() {
    let default_rule = MarkingRule::standard_positive();
    let resp = make_single_choice_response("Q10", 10, Some("A"), &["A", "B", "C", "D"]);

    // Key is None -> Unkeyed
    let eval = evaluate_single_response(&resp, None, &default_rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::Unkeyed);
    assert_eq!(eval.awarded_marks.millimarks(), 0);
    assert_eq!(eval.max_marks.millimarks(), 0);
    assert!(eval.review_required);
    assert_eq!(
        eval.review_reason.as_deref(),
        Some("Question omitted from partial key")
    );
}

#[test]
fn test_16_missing_recognition_response_detection() {
    let default_rule = MarkingRule::standard_positive();
    let key = AnswerKey::builder("k1", "t1")
        .default_marking(default_rule)
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .add_question_direct("Q02", vec!["B".to_string()])
        .unwrap()
        .build()
        .unwrap();

    // Sheet only contains response for Q01, missing Q02
    let sheet_response = SheetResponse {
        template_id: "t1".to_string(),
        responses: vec![make_single_choice_response(
            "Q01",
            1,
            Some("A"),
            &["A", "B", "C", "D"],
        )],
    };

    let evaluation = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    assert_eq!(evaluation.total_questions, 2);
    assert_eq!(evaluation.evaluated_questions, 2);
    assert_eq!(evaluation.missing_response_count, 1);
    assert_eq!(evaluation.outcome, AssessmentOutcome::ReviewRequired);

    let q2_eval = evaluation
        .questions
        .iter()
        .find(|q| q.question_id == "Q02")
        .unwrap();
    assert_eq!(q2_eval.evaluation_status, EvaluationStatus::MissingResponse);
    assert_eq!(q2_eval.awarded_marks.millimarks(), 0);
    assert_eq!(q2_eval.max_marks.millimarks(), 1000);
    assert!(q2_eval.review_required);
    assert_eq!(
        q2_eval.review_reason.as_deref(),
        Some("Question omitted in recognition")
    );
}

// ============================================================================
// 5. AGGREGATE ASSESSMENT EVALUATION TESTS
// ============================================================================

#[test]
fn test_17_aggregate_assessment_calculation_and_percentage() {
    let rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );

    let key = AnswerKey::builder("key_exam", "tmpl_exam")
        .default_marking(rule)
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .add_question_direct("Q02", vec!["B".to_string()])
        .unwrap()
        .add_question_direct("Q03", vec!["C".to_string()])
        .unwrap()
        .add_question_direct("Q04", vec!["D".to_string()])
        .unwrap()
        .build()
        .unwrap();

    // Q01: Correct (+4.000)
    // Q02: Incorrect (-1.000)
    // Q03: Blank (0.000)
    // Q04: Multiple (-1.000, no review required)
    let sheet_response = SheetResponse {
        template_id: "tmpl_exam".to_string(),
        responses: vec![
            make_single_choice_response("Q01", 1, Some("A"), &["A", "B", "C", "D"]),
            make_single_choice_response("Q02", 2, Some("A"), &["A", "B", "C", "D"]),
            make_single_choice_response("Q03", 3, None, &["A", "B", "C", "D"]),
            make_multiple_response("Q04", 4, &["A", "D"], &["A", "B", "C", "D"]),
        ],
    };

    let evaluation = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    assert_eq!(evaluation.total_questions, 4);
    assert_eq!(evaluation.evaluated_questions, 4);
    assert_eq!(evaluation.correct_count, 1);
    assert_eq!(evaluation.incorrect_count, 1);
    assert_eq!(evaluation.unattempted_count, 1);
    assert_eq!(evaluation.multiple_marks_count, 1);
    assert_eq!(evaluation.ambiguous_count, 0);
    assert_eq!(evaluation.review_required_count, 0);

    // Sum of awarded marks: 4000 + (-1000) + 0 + (-1000) = 2000 (+2.000)
    assert_eq!(evaluation.total_awarded_marks.millimarks(), 2000);
    // Total max marks: 4 * 4000 = 16000 (+16.000)
    assert_eq!(evaluation.total_max_marks.millimarks(), 16000);
    // Percentage: (2000 / 16000) * 100.0 = 12.5%
    assert!((evaluation.percentage - 12.5).abs() < 1e-9);

    // Multiple marks alone does NOT trigger review
    assert_eq!(evaluation.outcome, AssessmentOutcome::Completed);
}

#[test]
fn test_18_aggregate_unkeyed_questions_do_not_inflate_denominator() {
    let rule = MarkingRule::standard_positive();

    // Key only defines Q01 (+1.000)
    let key = AnswerKey::builder("k1", "t1")
        .default_marking(rule)
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .build()
        .unwrap();

    // Sheet has Q01 and Q02
    let sheet_response = SheetResponse {
        template_id: "t1".to_string(),
        responses: vec![
            make_single_choice_response("Q01", 1, Some("A"), &["A", "B"]),
            make_single_choice_response("Q02", 2, Some("B"), &["A", "B"]),
        ],
    };

    let evaluation = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    assert_eq!(evaluation.total_questions, 2);
    assert_eq!(evaluation.evaluated_questions, 1);
    assert_eq!(evaluation.unkeyed_count, 1);
    assert_eq!(evaluation.review_required_count, 1);

    // Max marks reflects only keyed question: 1000 millimarks (+1.000)
    assert_eq!(evaluation.total_max_marks.millimarks(), 1000);
    assert_eq!(evaluation.total_awarded_marks.millimarks(), 1000);
    assert!((evaluation.percentage - 100.0).abs() < 1e-9);

    // Unkeyed questions flag review
    assert_eq!(evaluation.outcome, AssessmentOutcome::ReviewRequired);
}

#[test]
fn test_19_zero_max_marks_handles_percentage_safely() {
    let key = AnswerKey::builder("k1", "t1")
        .default_marking(MarkingRule::standard_positive())
        .build()
        .unwrap();

    let sheet_response = SheetResponse {
        template_id: "t1".to_string(),
        responses: Vec::new(),
    };

    let evaluation = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    assert_eq!(evaluation.total_max_marks.millimarks(), 0);
    assert_eq!(evaluation.total_awarded_marks.millimarks(), 0);
    assert_eq!(evaluation.percentage, 0.0);
    assert_eq!(evaluation.outcome, AssessmentOutcome::Completed);
}

// ============================================================================
// 6. CANDIDATE IDENTITY INTEGRATION TESTS
// ============================================================================

#[test]
fn test_20_candidate_identity_outcomes_integration() {
    let key = AnswerKey::builder("k1", "t1")
        .default_marking(MarkingRule::standard_positive())
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let sheet_response = SheetResponse {
        template_id: "t1".to_string(),
        responses: vec![make_single_choice_response(
            "Q01",
            1,
            Some("A"),
            &["A", "B"],
        )],
    };

    // 1. Resolved candidate -> Completed
    let resolved = CandidateIdentityResult::Resolved {
        candidate_id: "004271".to_string(),
        roll_number: "ROLL-01".to_string(),
        name: Some("Alice".to_string()),
        confidence: 0.99,
    };
    let eval_resolved = evaluate_sheet_responses(&sheet_response, &key, Some(&resolved)).unwrap();
    assert_eq!(eval_resolved.outcome, AssessmentOutcome::Completed);
    assert_eq!(eval_resolved.candidate, Some(resolved));

    // 2. DecodedOnly candidate -> Completed (mapping omitted is not a defect)
    let decoded_only = CandidateIdentityResult::DecodedOnly {
        candidate_id: "004271".to_string(),
        confidence: 0.99,
    };
    let eval_decoded =
        evaluate_sheet_responses(&sheet_response, &key, Some(&decoded_only)).unwrap();
    assert_eq!(eval_decoded.outcome, AssessmentOutcome::Completed);

    // 3. UnknownCode candidate -> ReviewRequired
    let unknown = CandidateIdentityResult::UnknownCode {
        candidate_id: "999999".to_string(),
        confidence: 0.99,
    };
    let eval_unknown = evaluate_sheet_responses(&sheet_response, &key, Some(&unknown)).unwrap();
    assert_eq!(eval_unknown.outcome, AssessmentOutcome::ReviewRequired);

    // 4. Ambiguous candidate -> ReviewRequired
    let ambiguous = CandidateIdentityResult::Ambiguous {
        display_code: "00??71".to_string(),
        reason: AmbiguousIdentityReason::ConflictingMarks,
        columns: vec![
            DigitColumnOutcome::Blank {
                mean_confidence: 1.0,
            };
            CANDIDATE_ID_COLUMN_COUNT
        ],
    };
    let eval_ambiguous = evaluate_sheet_responses(&sheet_response, &key, Some(&ambiguous)).unwrap();
    assert_eq!(eval_ambiguous.outcome, AssessmentOutcome::ReviewRequired);

    // 5. Unresolved candidate -> ReviewRequired
    let unresolved = CandidateIdentityResult::Unresolved {
        display_code: "??????".to_string(),
        reason: UnresolvedIdentityReason::AllBlank,
        columns: vec![
            DigitColumnOutcome::Blank {
                mean_confidence: 1.0,
            };
            CANDIDATE_ID_COLUMN_COUNT
        ],
    };
    let eval_unresolved =
        evaluate_sheet_responses(&sheet_response, &key, Some(&unresolved)).unwrap();
    assert_eq!(eval_unresolved.outcome, AssessmentOutcome::ReviewRequired);
}

// ============================================================================
// 7. DETERMINISM, ORDERING & IMMUTABILITY TESTS
// ============================================================================

#[test]
fn test_21_repeated_evaluation_determinism_and_ordering() {
    let key = AnswerKey::builder("k1", "t1")
        .default_marking(MarkingRule::standard_positive())
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .add_question_direct("Q02", vec!["B".to_string()])
        .unwrap()
        .add_question_direct("Q03", vec!["C".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let sheet_response = SheetResponse {
        template_id: "t1".to_string(),
        responses: vec![
            make_single_choice_response("Q01", 1, Some("A"), &["A", "B", "C"]),
            make_single_choice_response("Q02", 2, Some("B"), &["A", "B", "C"]),
            make_single_choice_response("Q03", 3, Some("C"), &["A", "B", "C"]),
        ],
    };

    let eval_1 = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    let eval_2 = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();

    assert_eq!(eval_1, eval_2);
    assert_eq!(eval_1.questions[0].question_id, "Q01");
    assert_eq!(eval_1.questions[1].question_id, "Q02");
    assert_eq!(eval_1.questions[2].question_id, "Q03");
}

#[test]
fn test_22_template_mismatch_error() {
    let key = AnswerKey::builder("k1", "template_alpha")
        .default_marking(MarkingRule::standard_positive())
        .build()
        .unwrap();

    let sheet_response = SheetResponse {
        template_id: "template_beta".to_string(),
        responses: Vec::new(),
    };

    let res = evaluate_sheet_responses(&sheet_response, &key, None);
    assert!(matches!(
        res,
        Err(EvaluationError::TemplateMismatch {
            key_template_id,
            template_id,
        }) if key_template_id == "template_alpha" && template_id == "template_beta"
    ));
}

#[test]
fn test_23_evaluate_recognition_report_integration() {
    let key = AnswerKey::builder("k1", "t1")
        .default_marking(MarkingRule::standard_positive())
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let report = SheetRecognitionReport {
        schema_version: RECOGNITION_REPORT_SCHEMA_VERSION.to_string(),
        template_id: "t1".to_string(),
        source_image: "test_scan.png".to_string(),
        outcome: RecognitionOutcome::Success,
        candidate_id_decoding: None,
        candidate_identity: Some(CandidateIdentityResult::Resolved {
            candidate_id: "123456".to_string(),
            roll_number: "R01".to_string(),
            name: Some("Bob".to_string()),
            confidence: 0.99,
        }),
        evaluation: None,
        summary: RecognitionSummary {
            total_questions: 1,
            selected_count: 1,
            blank_count: 0,
            multiple_count: 0,
            ambiguous_count: 0,
            review_required_count: 0,
            mean_confidence: 0.99,
            bubble_counts: BubbleClassificationCounts::default(),
        },
        stage_timings: RecognitionStageTimings::default(),
        responses: vec![make_single_choice_response(
            "Q01",
            1,
            Some("A"),
            &["A", "B", "C"],
        )],
    };

    let eval = evaluate_recognition_report(&report, &key).expect("evaluate report");
    assert_eq!(eval.outcome, AssessmentOutcome::Completed);
    assert_eq!(eval.total_questions, 1);
    assert_eq!(eval.correct_count, 1);
    assert_eq!(eval.total_awarded_marks.millimarks(), 1000);
    assert_eq!(eval.percentage, 100.0);
    assert!(eval.candidate.is_some());
}

#[test]
fn test_24_per_question_marking_rule_override() {
    let default_rule = MarkingRule::standard_positive(); // +1.000 / 0.000
    let custom_override = MarkingRule::negative_marking(
        Score::try_from_millimarks(5000).unwrap(),
        Score::try_from_millimarks(-2500).unwrap(),
    );

    let key = AnswerKey::builder("k1", "t1")
        .default_marking(default_rule)
        .add_question_direct("Q01", vec!["A".to_string()])
        .unwrap()
        .add_question_with_rule("Q02", vec!["B".to_string()], custom_override)
        .unwrap()
        .build()
        .unwrap();

    let sheet = SheetResponse {
        template_id: "t1".to_string(),
        responses: vec![
            make_single_choice_response("Q01", 1, Some("A"), &["A", "B"]),
            make_single_choice_response("Q02", 2, Some("A"), &["A", "B"]), // incorrect under Q02 override
        ],
    };

    let eval = evaluate_sheet_responses(&sheet, &key, None).unwrap();
    assert_eq!(eval.questions[0].awarded_marks.millimarks(), 1000); // default rule: +1.000
    assert_eq!(eval.questions[0].max_marks.millimarks(), 1000);
    assert_eq!(eval.questions[1].awarded_marks.millimarks(), -2500); // override: -2.500
    assert_eq!(eval.questions[1].max_marks.millimarks(), 5000); // override: +5.000

    // Total max: 1000 + 5000 = 6000
    assert_eq!(eval.total_max_marks.millimarks(), 6000);
    // Total awarded: 1000 + (-2500) = -1500
    assert_eq!(eval.total_awarded_marks.millimarks(), -1500);
    // Percentage: (-1500 / 6000) * 100.0 = -25.0%
    assert!((eval.percentage - (-25.0)).abs() < 1e-9);
}

#[test]
fn test_25_all_ambiguity_reasons_preserved() {
    let default_rule = MarkingRule::standard_positive();
    let reasons = [
        AmbiguityReason::BoundaryClipped,
        AmbiguityReason::MarginalFill,
        AmbiguityReason::InsufficientResolution,
        AmbiguityReason::UnreliableBackground,
        AmbiguityReason::ConflictingEvidence,
        AmbiguityReason::InsufficientMargin,
    ];

    for reason in reasons {
        let resp = make_ambiguous_response("Q01", 1, reason, &["A", "B", "C", "D"]);
        let key_q = AnswerKeyQuestion::new("Q01", vec!["A".to_string()]);
        let eval = evaluate_single_response(&resp, Some(&key_q), &default_rule).unwrap();

        assert_eq!(eval.evaluation_status, EvaluationStatus::Ambiguous);
        assert!(eval.review_required);
        assert_eq!(
            eval.review_reason.as_deref(),
            Some(reason.description()),
            "Verbatim optical reason must be preserved for {reason:?}"
        );
    }
}

#[test]
fn test_26_all_options_selected_multi_select() {
    let mut rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-2000).unwrap(),
    );
    rule.partial_credit_policy = PartialCreditPolicy::ProportionalWithPenalty;

    let key_q = AnswerKeyQuestion::new("Q01", vec!["A".to_string(), "B".to_string()]);

    // Candidate selected ALL 4 options: {A, B, C, D}
    // True positives: N_correct = 2, N_total_correct = 2 -> P_correct = 4000
    // False positives: N_wrong = 2, N_total_incorrect = 2 -> P_penalty = 2000
    // Raw score: 4000 - 2000 = 2000 (+2.000)
    let resp = make_multi_select_response("Q01", 1, &["A", "B", "C", "D"], &["A", "B", "C", "D"]);
    let eval = evaluate_single_response(&resp, Some(&key_q), &rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::PartiallyCorrect);
    assert_eq!(eval.awarded_marks.millimarks(), 2000);
}

#[test]
fn test_27_clamping_bounds_multi_select() {
    let mut rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(2000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    rule.partial_credit_policy = PartialCreditPolicy::ProportionalWithPenalty;

    let key_q = AnswerKeyQuestion::new("Q01", vec!["A".to_string()]);

    // Candidate selected {B, C, D} (all 3 wrong, 0 correct)
    // P_correct = 0
    // P_penalty = (1000 * 3) / 3 = 1000
    // Raw = -1000, clamped to [-1000, 2000] -> -1000
    let resp = make_multi_select_response("Q01", 1, &["B", "C", "D"], &["A", "B", "C", "D"]);
    let eval = evaluate_single_response(&resp, Some(&key_q), &rule).unwrap();
    assert_eq!(eval.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval.awarded_marks.millimarks(), -1000);
}

#[test]
fn test_28_discrete_per_option_contract_cases() {
    // 1. Setup baseline rule: C = {A, B, C, D}, M_correct = +4.000, M_incorrect = -2.000, M_unattempted = 0.000
    let mut rule = MarkingRule::jee_advanced_step(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-2000).unwrap(),
    );
    let key_q = AnswerKeyQuestion::new(
        "Q01",
        vec![
            "A".to_string(),
            "B".to_string(),
            "C".to_string(),
            "D".to_string(),
        ],
    );

    // Case 1: Exact match -> Full correct marks (+4.000 / 4000 millimarks)
    let resp_exact =
        make_multi_select_response("Q01", 1, &["A", "B", "C", "D"], &["A", "B", "C", "D", "E"]);
    let eval_exact = evaluate_single_response(&resp_exact, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_exact.evaluation_status, EvaluationStatus::Correct);
    assert_eq!(eval_exact.awarded_marks.millimarks(), 4000);
    assert!(!eval_exact.review_required);

    // Case 2: One correctly selected option, no incorrect selections (N_correct = 1, N_wrong = 0)
    // -> +1.000 / 1000 millimarks (PartiallyCorrect)
    let resp_one = make_multi_select_response("Q01", 1, &["A"], &["A", "B", "C", "D", "E"]);
    let eval_one = evaluate_single_response(&resp_one, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_one.evaluation_status,
        EvaluationStatus::PartiallyCorrect
    );
    assert_eq!(eval_one.awarded_marks.millimarks(), 1000);
    assert!(!eval_one.review_required);

    // Case 3: Multiple correctly selected options, no incorrect selections
    // S = {A, B} -> +2.000 / 2000 millimarks (PartiallyCorrect)
    let resp_two = make_multi_select_response("Q01", 1, &["A", "B"], &["A", "B", "C", "D", "E"]);
    let eval_two = evaluate_single_response(&resp_two, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_two.evaluation_status,
        EvaluationStatus::PartiallyCorrect
    );
    assert_eq!(eval_two.awarded_marks.millimarks(), 2000);

    // S = {A, B, C} -> +3.000 / 3000 millimarks (PartiallyCorrect)
    let resp_three =
        make_multi_select_response("Q01", 1, &["A", "B", "C"], &["A", "B", "C", "D", "E"]);
    let eval_three = evaluate_single_response(&resp_three, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_three.evaluation_status,
        EvaluationStatus::PartiallyCorrect
    );
    assert_eq!(eval_three.awarded_marks.millimarks(), 3000);

    // Case 4: No incorrect selections verified by Case 2 and Case 3 above.

    // Case 5: At least one incorrect selection
    // S = {A, B, E} (2 correct, 1 wrong) -> Full incorrect penalty (-2.000 / -2000 millimarks)
    let resp_wrong =
        make_multi_select_response("Q01", 1, &["A", "B", "E"], &["A", "B", "C", "D", "E"]);
    let eval_wrong = evaluate_single_response(&resp_wrong, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_wrong.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_wrong.awarded_marks.millimarks(), -2000);

    // S = {E} (0 correct, 1 wrong) -> Full incorrect penalty (-2.000 / -2000 millimarks)
    let resp_only_wrong = make_multi_select_response("Q01", 1, &["E"], &["A", "B", "C", "D", "E"]);
    let eval_only_wrong = evaluate_single_response(&resp_only_wrong, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_only_wrong.evaluation_status,
        EvaluationStatus::Incorrect
    );
    assert_eq!(eval_only_wrong.awarded_marks.millimarks(), -2000);

    // Case 6: Blank response -> unattempted marks (0.000 / 0 millimarks, Unattempted)
    let resp_blank = make_multi_select_response("Q01", 1, &[], &["A", "B", "C", "D", "E"]);
    let eval_blank = evaluate_single_response(&resp_blank, Some(&key_q), &rule).unwrap();
    assert_eq!(eval_blank.evaluation_status, EvaluationStatus::Unattempted);
    assert_eq!(eval_blank.awarded_marks.millimarks(), 0);
    assert!(!eval_blank.review_required);

    // Blank response with custom unattempted = -0.500
    rule.unattempted = Score::try_from_millimarks(-500).unwrap();
    let eval_blank_neg = evaluate_single_response(&resp_blank, Some(&key_q), &rule).unwrap();
    assert_eq!(
        eval_blank_neg.evaluation_status,
        EvaluationStatus::Unattempted
    );
    assert_eq!(eval_blank_neg.awarded_marks.millimarks(), -500);

    // Case 7: Negative marking with severe penalty: M_incorrect = -3.000
    let rule_severe = MarkingRule::jee_advanced_step(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-3000).unwrap(),
    );
    let eval_severe = evaluate_single_response(&resp_wrong, Some(&key_q), &rule_severe).unwrap();
    assert_eq!(eval_severe.evaluation_status, EvaluationStatus::Incorrect);
    assert_eq!(eval_severe.awarded_marks.millimarks(), -3000);

    // Case 8: Score bounds clamping:
    // If M_correct = +2.500 (2500 millimarks), but candidate selected 3 correct options (A, B, C):
    // Raw p_raw = 3 * 1000 = 3000 millimarks.
    // Clamped to [M_incorrect, M_correct] = [-2000, 2500] -> 2500 millimarks.
    let rule_clamped = MarkingRule::jee_advanced_step(
        Score::try_from_millimarks(2500).unwrap(),
        Score::try_from_millimarks(-2000).unwrap(),
    );
    let eval_clamped = evaluate_single_response(&resp_three, Some(&key_q), &rule_clamped).unwrap();
    assert_eq!(
        eval_clamped.evaluation_status,
        EvaluationStatus::PartiallyCorrect
    );
    assert_eq!(eval_clamped.awarded_marks.millimarks(), 2500);
}

#[test]
fn test_29_nonzero_unattempted_positive_isolation() {
    // Deliberately set unattempted = +2.000 (2000 millimarks)
    let rule = MarkingRule {
        correct: Score::try_from_millimarks(4000).unwrap(),
        incorrect: Score::try_from_millimarks(-1000).unwrap(),
        unattempted: Score::try_from_millimarks(2000).unwrap(),
        ..Default::default()
    };

    let key = AnswerKey {
        schema_version: 1,
        key_id: "KEY_TEST".to_string(),
        template_id: "T_TEST".to_string(),
        name: None,
        description: None,
        default_marking: rule.clone(),
        questions: vec![
            AnswerKeyQuestion::new("Q01", vec!["A".to_string()]),
            AnswerKeyQuestion::new("Q02", vec!["B".to_string()]),
            AnswerKeyQuestion::new("Q03", vec!["C".to_string()]),
        ],
    };

    // Q01 is explicitly Blank
    let resp_blank = make_single_choice_response("Q01", 1, None, &["A", "B", "C", "D"]);
    let eval_blank = evaluate_single_response(&resp_blank, key.get_question("Q01"), &rule).unwrap();
    assert_eq!(eval_blank.evaluation_status, EvaluationStatus::Unattempted);
    assert_eq!(
        eval_blank.awarded_marks.millimarks(),
        2000,
        "Unattempted question must receive configured +2.000"
    );
    assert!(!eval_blank.review_required);

    // Q02 is Ambiguous (Optical conflict / erasure)
    let resp_ambiguous = make_ambiguous_response(
        "Q02",
        2,
        AmbiguityReason::SuspectedErasure,
        &["A", "B", "C", "D"],
    );
    let eval_ambiguous =
        evaluate_single_response(&resp_ambiguous, key.get_question("Q02"), &rule).unwrap();
    assert_eq!(
        eval_ambiguous.evaluation_status,
        EvaluationStatus::Ambiguous
    );
    assert_eq!(
        eval_ambiguous.awarded_marks.millimarks(),
        0,
        "Ambiguous question must strictly receive 0 millimarks, never inheriting unattempted score"
    );
    assert!(eval_ambiguous.review_required);
    assert_eq!(
        eval_ambiguous.review_reason.as_deref(),
        Some(AmbiguityReason::SuspectedErasure.description())
    );

    // In a sheet evaluation where Q03 is omitted from recognition:
    let sheet_response = SheetResponse {
        template_id: "T_TEST".to_string(),
        responses: vec![resp_blank, resp_ambiguous], // Q03 omitted
    };

    let sheet_eval = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    assert_eq!(sheet_eval.total_questions, 3);
    assert_eq!(sheet_eval.unattempted_count, 1);
    assert_eq!(sheet_eval.ambiguous_count, 1);
    assert_eq!(sheet_eval.missing_response_count, 1);

    let q03_eval = sheet_eval
        .questions
        .iter()
        .find(|q| q.question_id == "Q03")
        .expect("Q03 must be present as missing response");
    assert_eq!(
        q03_eval.evaluation_status,
        EvaluationStatus::MissingResponse
    );
    assert_eq!(
        q03_eval.awarded_marks.millimarks(),
        0,
        "Missing response must strictly receive 0 millimarks, never inheriting unattempted score"
    );
    assert!(q03_eval.review_required);
    assert_eq!(
        sheet_eval.total_awarded_marks.millimarks(),
        2000,
        "Total awarded marks must be exactly 2000 (Q01: 2000 + Q02: 0 + Q03: 0)"
    );
    assert_eq!(sheet_eval.outcome, AssessmentOutcome::ReviewRequired);
}

#[test]
fn test_30_nonzero_unattempted_negative_isolation() {
    // Deliberately set unattempted = -1.000 (-1000 millimarks)
    let rule = MarkingRule {
        correct: Score::try_from_millimarks(4000).unwrap(),
        incorrect: Score::try_from_millimarks(-2000).unwrap(),
        unattempted: Score::try_from_millimarks(-1000).unwrap(),
        ..Default::default()
    };

    let key = AnswerKey {
        schema_version: 1,
        key_id: "KEY_TEST_NEG".to_string(),
        template_id: "T_TEST".to_string(),
        name: None,
        description: None,
        default_marking: rule.clone(),
        questions: vec![
            AnswerKeyQuestion::new("Q01", vec!["A".to_string()]),
            AnswerKeyQuestion::new("Q02", vec!["B".to_string()]),
            AnswerKeyQuestion::new("Q03", vec!["C".to_string()]),
        ],
    };

    // Q01 is explicitly Blank
    let resp_blank = make_single_choice_response("Q01", 1, None, &["A", "B", "C", "D"]);
    let eval_blank = evaluate_single_response(&resp_blank, key.get_question("Q01"), &rule).unwrap();
    assert_eq!(eval_blank.evaluation_status, EvaluationStatus::Unattempted);
    assert_eq!(
        eval_blank.awarded_marks.millimarks(),
        -1000,
        "Unattempted question must receive configured -1.000"
    );
    assert!(!eval_blank.review_required);

    // Q02 is Ambiguous (Optical conflict / marginal fill)
    let resp_ambiguous = make_ambiguous_response(
        "Q02",
        2,
        AmbiguityReason::MarginalFill,
        &["A", "B", "C", "D"],
    );
    let eval_ambiguous =
        evaluate_single_response(&resp_ambiguous, key.get_question("Q02"), &rule).unwrap();
    assert_eq!(
        eval_ambiguous.evaluation_status,
        EvaluationStatus::Ambiguous
    );
    assert_eq!(
        eval_ambiguous.awarded_marks.millimarks(),
        0,
        "Ambiguous question must strictly receive 0 millimarks, never inheriting negative unattempted penalty"
    );
    assert!(eval_ambiguous.review_required);

    // In a sheet evaluation where Q03 is omitted from recognition:
    let sheet_response = SheetResponse {
        template_id: "T_TEST".to_string(),
        responses: vec![resp_blank, resp_ambiguous], // Q03 omitted
    };

    let sheet_eval = evaluate_sheet_responses(&sheet_response, &key, None).unwrap();
    assert_eq!(sheet_eval.total_questions, 3);
    assert_eq!(sheet_eval.unattempted_count, 1);
    assert_eq!(sheet_eval.ambiguous_count, 1);
    assert_eq!(sheet_eval.missing_response_count, 1);

    let q03_eval = sheet_eval
        .questions
        .iter()
        .find(|q| q.question_id == "Q03")
        .expect("Q03 must be present as missing response");
    assert_eq!(
        q03_eval.evaluation_status,
        EvaluationStatus::MissingResponse
    );
    assert_eq!(
        q03_eval.awarded_marks.millimarks(),
        0,
        "Missing response must strictly receive 0 millimarks, never inheriting negative unattempted penalty"
    );
    assert!(q03_eval.review_required);
    assert_eq!(
        sheet_eval.total_awarded_marks.millimarks(),
        -1000,
        "Total awarded marks must be exactly -1000 (Q01: -1000 + Q02: 0 + Q03: 0)"
    );
    assert_eq!(sheet_eval.outcome, AssessmentOutcome::ReviewRequired);
}
