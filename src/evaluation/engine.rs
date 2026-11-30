//! Assessment evaluation engine and deterministic scoring rules.
//!
//! Milestone M6 Phase 6C: Maps recognized question responses ([`QuestionResponse`])
//! and an authoritative answer key ([`AnswerKey`]) into question-level evaluations
//! ([`QuestionEvaluation`]) and sheet-level aggregate assessments ([`AssessmentEvaluation`]).
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-011, ADR-012), this module
//! is implemented entirely in safe, deterministic Rust without OpenCV or floating-point scoring drift.

use std::collections::{HashMap, HashSet};

use crate::candidate::CandidateIdentityResult;
use crate::evaluation::answer_key::{AnswerKey, AnswerKeyQuestion};
use crate::evaluation::error::EvaluationError;
use crate::evaluation::marking::{MarkingRule, PartialCreditPolicy};
use crate::evaluation::results::{
    AssessmentEvaluation, AssessmentOutcome, EvaluationStatus, QuestionEvaluation,
    EVALUATION_REPORT_SCHEMA_VERSION,
};
use crate::evaluation::score::Score;
use crate::layout::QuestionType;
use crate::recognition::aggregation::{QuestionResponse, ResponseStatus, SheetResponse};
use crate::recognition::diagnostics::SheetRecognitionReport;

/// Deterministic integer division with half-way ties rounded away from zero.
///
/// Implements the authoritative M6 rounding formula:
/// - If $A \ge 0$: $(A + \lfloor B / 2 \rfloor) / B$
/// - If $A < 0$: $(A - \lfloor B / 2 \rfloor) / B$
///
/// Where $B > 0$ is a strictly positive integer denominator.
pub fn div_round_ties_away_from_zero(a: i64, b: i64) -> Result<i64, EvaluationError> {
    if b <= 0 {
        return Err(EvaluationError::Config(format!(
            "Division by non-positive denominator: {b}"
        )));
    }
    let half = b / 2;
    if a >= 0 {
        let num = a.checked_add(half).ok_or_else(|| {
            EvaluationError::Config("Integer overflow in division rounding".to_string())
        })?;
        Ok(num / b)
    } else {
        let num = a.checked_sub(half).ok_or_else(|| {
            EvaluationError::Config("Integer overflow in division rounding".to_string())
        })?;
        Ok(num / b)
    }
}

/// Clamps a signed millimark value to `[min_millimarks, max_millimarks]`.
#[inline]
fn clamp_millimarks(val: i64, min_millimarks: i64, max_millimarks: i64) -> i64 {
    val.max(min_millimarks).min(max_millimarks)
}

/// Evaluates a single question response against an optional answer key question expectation.
///
/// - If `key` is `None`: evaluates as `EvaluationStatus::Unkeyed` with 0 marks and flags review.
/// - If `key` is `Some`: applies the question-level rule override (or default rule),
///   maps optical recognition status to evaluation status, and calculates exact marks.
pub fn evaluate_single_response(
    response: &QuestionResponse,
    key: Option<&AnswerKeyQuestion>,
    default_rule: &MarkingRule,
) -> Result<QuestionEvaluation, EvaluationError> {
    let key_question = match key {
        Some(k) => k,
        None => {
            // Question recognized on sheet but omitted from partial answer key
            return Ok(QuestionEvaluation {
                question_id: response.question_id.clone(),
                question_number: response.question_number,
                question_type: response.question_type,
                recognition_status: Some(response.status),
                selected_options: response.selected_options.clone(),
                expected_options: Vec::new(),
                evaluation_status: EvaluationStatus::Unkeyed,
                awarded_marks: Score::ZERO,
                max_marks: Score::ZERO,
                review_required: true,
                review_reason: Some("Question omitted from partial key".to_string()),
            });
        }
    };

    let rule = key_question.marking_rule.as_ref().unwrap_or(default_rule);
    let expected_options = key_question.correct_options.clone();
    let selected_options = response.selected_options.clone();
    let max_marks = rule.correct;

    match response.status {
        ResponseStatus::Blank => Ok(QuestionEvaluation {
            question_id: response.question_id.clone(),
            question_number: response.question_number,
            question_type: response.question_type,
            recognition_status: Some(response.status),
            selected_options,
            expected_options,
            evaluation_status: EvaluationStatus::Unattempted,
            awarded_marks: rule.unattempted,
            max_marks,
            review_required: false,
            review_reason: None,
        }),

        ResponseStatus::Ambiguous => Ok(QuestionEvaluation {
            question_id: response.question_id.clone(),
            question_number: response.question_number,
            question_type: response.question_type,
            recognition_status: Some(response.status),
            selected_options,
            expected_options,
            evaluation_status: EvaluationStatus::Ambiguous,
            awarded_marks: Score::ZERO,
            max_marks,
            review_required: true,
            review_reason: response
                .review_reason
                .clone()
                .or_else(|| Some("Ambiguous mark".to_string())),
        }),

        ResponseStatus::Multiple => Ok(QuestionEvaluation {
            question_id: response.question_id.clone(),
            question_number: response.question_number,
            question_type: response.question_type,
            recognition_status: Some(response.status),
            selected_options,
            expected_options,
            evaluation_status: EvaluationStatus::MultipleMarks,
            awarded_marks: rule.multiple,
            max_marks,
            review_required: false,
            review_reason: None,
        }),

        ResponseStatus::Selected => match response.question_type {
            QuestionType::SingleChoice => {
                let is_correct = selected_options == expected_options;
                if is_correct {
                    Ok(QuestionEvaluation {
                        question_id: response.question_id.clone(),
                        question_number: response.question_number,
                        question_type: response.question_type,
                        recognition_status: Some(response.status),
                        selected_options,
                        expected_options,
                        evaluation_status: EvaluationStatus::Correct,
                        awarded_marks: rule.correct,
                        max_marks,
                        review_required: false,
                        review_reason: None,
                    })
                } else {
                    Ok(QuestionEvaluation {
                        question_id: response.question_id.clone(),
                        question_number: response.question_number,
                        question_type: response.question_type,
                        recognition_status: Some(response.status),
                        selected_options,
                        expected_options,
                        evaluation_status: EvaluationStatus::Incorrect,
                        awarded_marks: rule.incorrect,
                        max_marks,
                        review_required: false,
                        review_reason: None,
                    })
                }
            }

            QuestionType::MultipleSelect => {
                let s_set: HashSet<&str> = selected_options.iter().map(|s| s.as_str()).collect();
                let c_set: HashSet<&str> = expected_options.iter().map(|s| s.as_str()).collect();

                // 1. Exact match
                if s_set == c_set {
                    return Ok(QuestionEvaluation {
                        question_id: response.question_id.clone(),
                        question_number: response.question_number,
                        question_type: response.question_type,
                        recognition_status: Some(response.status),
                        selected_options,
                        expected_options,
                        evaluation_status: EvaluationStatus::Correct,
                        awarded_marks: rule.correct,
                        max_marks,
                        review_required: false,
                        review_reason: None,
                    });
                }

                // 2. Empty selection
                if s_set.is_empty() {
                    return Ok(QuestionEvaluation {
                        question_id: response.question_id.clone(),
                        question_number: response.question_number,
                        question_type: response.question_type,
                        recognition_status: Some(response.status),
                        selected_options,
                        expected_options,
                        evaluation_status: EvaluationStatus::Unattempted,
                        awarded_marks: rule.unattempted,
                        max_marks,
                        review_required: false,
                        review_reason: None,
                    });
                }

                // 3. Partial credit calculation
                let n_correct = s_set.intersection(&c_set).count();
                let n_wrong = s_set.difference(&c_set).count();
                let n_total_correct = c_set.len();

                let all_options: HashSet<&str> = if !response.option_classifications.is_empty() {
                    response
                        .option_classifications
                        .iter()
                        .map(|b| b.label.as_str())
                        .collect()
                } else {
                    s_set.union(&c_set).copied().collect()
                };
                let n_total_incorrect = all_options.difference(&c_set).count();

                let (awarded_marks, evaluation_status) = match rule.partial_credit_policy {
                    PartialCreditPolicy::AllOrNothing => {
                        (rule.incorrect, EvaluationStatus::Incorrect)
                    }

                    PartialCreditPolicy::ProportionalStrict => {
                        if n_correct > 0 && n_wrong == 0 {
                            let numerator = rule
                                .correct
                                .millimarks()
                                .checked_mul(n_correct as i64)
                                .ok_or_else(|| {
                                    EvaluationError::Config(
                                        "Multiplication overflow in proportional scoring"
                                            .to_string(),
                                    )
                                })?;
                            let raw_millimarks =
                                div_round_ties_away_from_zero(numerator, n_total_correct as i64)?;
                            let clamped = clamp_millimarks(
                                raw_millimarks,
                                rule.incorrect.millimarks(),
                                rule.correct.millimarks(),
                            );
                            (
                                Score::try_from_millimarks(clamped)?,
                                EvaluationStatus::PartiallyCorrect,
                            )
                        } else {
                            (rule.incorrect, EvaluationStatus::Incorrect)
                        }
                    }

                    PartialCreditPolicy::ProportionalWithPenalty => {
                        let num_correct = rule
                            .correct
                            .millimarks()
                            .checked_mul(n_correct as i64)
                            .ok_or_else(|| {
                            EvaluationError::Config(
                                "Multiplication overflow in proportional credit".to_string(),
                            )
                        })?;
                        let p_correct =
                            div_round_ties_away_from_zero(num_correct, n_total_correct as i64)?;

                        let p_penalty = if n_total_incorrect == 0 {
                            0
                        } else {
                            let penalty_magnitude =
                                rule.incorrect.millimarks().unsigned_abs() as i64;
                            let num_penalty = penalty_magnitude
                                .checked_mul(n_wrong as i64)
                                .ok_or_else(|| {
                                    EvaluationError::Config(
                                        "Multiplication overflow in proportional penalty"
                                            .to_string(),
                                    )
                                })?;
                            div_round_ties_away_from_zero(num_penalty, n_total_incorrect as i64)?
                        };

                        let p_raw = p_correct - p_penalty;
                        let clamped = clamp_millimarks(
                            p_raw,
                            rule.incorrect.millimarks(),
                            rule.correct.millimarks(),
                        );
                        let score = Score::try_from_millimarks(clamped)?;

                        let status = if clamped > rule.incorrect.millimarks()
                            && clamped > 0
                            && n_correct > 0
                        {
                            EvaluationStatus::PartiallyCorrect
                        } else {
                            EvaluationStatus::Incorrect
                        };

                        (score, status)
                    }

                    PartialCreditPolicy::DiscretePerOption => {
                        if n_wrong == 0 && n_correct > 0 {
                            let p_raw = (n_correct as i64).checked_mul(1000).ok_or_else(|| {
                                EvaluationError::Config(
                                    "Multiplication overflow in discrete scoring".to_string(),
                                )
                            })?;
                            let clamped = clamp_millimarks(
                                p_raw,
                                rule.incorrect.millimarks(),
                                rule.correct.millimarks(),
                            );
                            (
                                Score::try_from_millimarks(clamped)?,
                                EvaluationStatus::PartiallyCorrect,
                            )
                        } else {
                            (rule.incorrect, EvaluationStatus::Incorrect)
                        }
                    }
                };

                Ok(QuestionEvaluation {
                    question_id: response.question_id.clone(),
                    question_number: response.question_number,
                    question_type: response.question_type,
                    recognition_status: Some(response.status),
                    selected_options,
                    expected_options,
                    evaluation_status,
                    awarded_marks,
                    max_marks,
                    review_required: false,
                    review_reason: None,
                })
            }
        },
    }
}

/// Evaluates complete sheet responses against an answer key, optionally incorporating candidate identity.
pub fn evaluate_sheet_responses(
    responses: &SheetResponse,
    key: &AnswerKey,
    candidate: Option<&CandidateIdentityResult>,
) -> Result<AssessmentEvaluation, EvaluationError> {
    if !responses.template_id.is_empty()
        && !key.template_id.is_empty()
        && responses.template_id != key.template_id
    {
        return Err(EvaluationError::TemplateMismatch {
            key_template_id: key.template_id.clone(),
            template_id: responses.template_id.clone(),
        });
    }

    let key_map: HashMap<&str, &AnswerKeyQuestion> = key
        .questions
        .iter()
        .map(|q| (q.question_id.as_str(), q))
        .collect();

    let mut questions = Vec::with_capacity(responses.responses.len().max(key.questions.len()));
    let mut seen_response_qids = HashSet::with_capacity(responses.responses.len());

    // 1. Evaluate recognized questions preserving sheet sequence
    for response in &responses.responses {
        seen_response_qids.insert(response.question_id.as_str());
        let key_q = key_map.get(response.question_id.as_str()).copied();
        let q_eval = evaluate_single_response(response, key_q, &key.default_marking)?;
        questions.push(q_eval);
    }

    // 2. Identify and evaluate any questions present in key but missing from recognition
    for key_q in &key.questions {
        if !seen_response_qids.contains(key_q.question_id.as_str()) {
            let rule = key_q.marking_rule.as_ref().unwrap_or(&key.default_marking);
            let missing_eval = QuestionEvaluation {
                question_id: key_q.question_id.clone(),
                question_number: (questions.len() + 1) as u32,
                question_type: if key_q.correct_options.len() > 1 {
                    QuestionType::MultipleSelect
                } else {
                    QuestionType::SingleChoice
                },
                recognition_status: None,
                selected_options: Vec::new(),
                expected_options: key_q.correct_options.clone(),
                evaluation_status: EvaluationStatus::MissingResponse,
                awarded_marks: Score::ZERO,
                max_marks: rule.correct,
                review_required: true,
                review_reason: Some("Question omitted in recognition".to_string()),
            };
            questions.push(missing_eval);
        }
    }

    // 3. Compute aggregate statistics
    let total_questions = questions.len();
    let mut correct_count = 0;
    let mut partially_correct_count = 0;
    let mut incorrect_count = 0;
    let mut unattempted_count = 0;
    let mut multiple_marks_count = 0;
    let mut ambiguous_count = 0;
    let mut missing_response_count = 0;
    let mut unkeyed_count = 0;
    let mut review_required_count = 0;

    let mut total_awarded_marks = Score::ZERO;
    let mut total_max_marks = Score::ZERO;

    for q in &questions {
        match q.evaluation_status {
            EvaluationStatus::Correct => correct_count += 1,
            EvaluationStatus::PartiallyCorrect => partially_correct_count += 1,
            EvaluationStatus::Incorrect => incorrect_count += 1,
            EvaluationStatus::Unattempted => unattempted_count += 1,
            EvaluationStatus::MultipleMarks => multiple_marks_count += 1,
            EvaluationStatus::Ambiguous => ambiguous_count += 1,
            EvaluationStatus::MissingResponse => missing_response_count += 1,
            EvaluationStatus::Unkeyed => unkeyed_count += 1,
        }

        if q.review_required {
            review_required_count += 1;
        }

        total_awarded_marks = total_awarded_marks
            .checked_add(q.awarded_marks)
            .ok_or_else(|| {
                EvaluationError::Config("Overflow summing total awarded marks".to_string())
            })?;
        total_max_marks = total_max_marks.checked_add(q.max_marks).ok_or_else(|| {
            EvaluationError::Config("Overflow summing total max marks".to_string())
        })?;
    }

    let evaluated_questions = total_questions - unkeyed_count;

    let percentage = if total_max_marks.millimarks() <= 0 {
        0.0
    } else {
        (total_awarded_marks.millimarks() as f64 / total_max_marks.millimarks() as f64) * 100.0
    };

    let candidate_review = candidate.map(|c| c.review_required()).unwrap_or(false);
    let outcome = if review_required_count > 0 || candidate_review {
        AssessmentOutcome::ReviewRequired
    } else {
        AssessmentOutcome::Completed
    };

    Ok(AssessmentEvaluation {
        schema_version: EVALUATION_REPORT_SCHEMA_VERSION.to_string(),
        key_id: key.key_id.clone(),
        template_id: key.template_id.clone(),
        outcome,
        candidate: candidate.cloned(),
        total_questions,
        evaluated_questions,
        correct_count,
        partially_correct_count,
        incorrect_count,
        unattempted_count,
        multiple_marks_count,
        ambiguous_count,
        missing_response_count,
        unkeyed_count,
        review_required_count,
        total_awarded_marks,
        total_max_marks,
        percentage,
        questions,
    })
}

/// Evaluates a full [`SheetRecognitionReport`] against an answer key.
pub fn evaluate_recognition_report(
    report: &SheetRecognitionReport,
    key: &AnswerKey,
) -> Result<AssessmentEvaluation, EvaluationError> {
    let sheet_response = SheetResponse {
        template_id: report.template_id.clone(),
        responses: report.responses.clone(),
    };
    evaluate_sheet_responses(&sheet_response, key, report.candidate_identity.as_ref())
}
