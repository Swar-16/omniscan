//! Evaluation result and aggregate assessment models.
//!
//! Provides strongly-typed representations for question-level evaluation outcomes,
//! proctoring review flags, and aggregate assessment summaries.

use serde::{Deserialize, Serialize};

use crate::candidate::CandidateIdentityResult;
use crate::evaluation::score::Score;
use crate::layout::QuestionType;
use crate::recognition::aggregation::ResponseStatus;

/// Authoritative schema version string for standalone evaluation reports.
pub const EVALUATION_REPORT_SCHEMA_VERSION: &str = "omniscan-evaluation-report-v1";

/// Operational evaluation status for an individual assessment question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationStatus {
    /// Full correct marks awarded (exact match).
    Correct,
    /// Partial credit awarded under configured multi-select policy.
    PartiallyCorrect,
    /// Question attempted incorrectly, negative marking or zero penalty awarded.
    Incorrect,
    /// Blank unattempted response, unattempted score awarded (default 0.000).
    Unattempted,
    /// Conflicting marks on SingleChoice, definitive penalty awarded without review.
    MultipleMarks,
    /// Optical evidence uncertain, ambiguous score awarded, proctor review required.
    Ambiguous,
    /// Question expected in answer key but omitted from recognition output.
    MissingResponse,
    /// Question recognized on sheet but omitted from partial answer key.
    Unkeyed,
}

impl EvaluationStatus {
    /// Returns a human-readable display string.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Correct => "CORRECT",
            Self::PartiallyCorrect => "PARTIALLY_CORRECT",
            Self::Incorrect => "INCORRECT",
            Self::Unattempted => "UNATTEMPTED",
            Self::MultipleMarks => "MULTIPLE_MARKS",
            Self::Ambiguous => "AMBIGUOUS",
            Self::MissingResponse => "MISSING_RESPONSE",
            Self::Unkeyed => "UNKEYED",
        }
    }
}

/// Operational completion status of the assessment evaluation.
///
/// NOTE: `Completed` signifies that automated evaluation finished without requiring
/// human proctor intervention. It does not represent an academic passing grade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentOutcome {
    /// Evaluation completed definitively with zero items requiring review.
    Completed,
    /// One or more questions or candidate identity items require proctor inspection.
    ReviewRequired,
}

impl AssessmentOutcome {
    /// Returns a human-readable display string.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "COMPLETED",
            Self::ReviewRequired => "REVIEW_REQUIRED",
        }
    }
}

/// Comprehensive evaluation record for an individual question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionEvaluation {
    /// Target question identifier (e.g. "Q01").
    pub question_id: String,
    /// 1-based question sequence number.
    pub question_number: u32,
    /// Question layout type (SingleChoice or MultipleSelect).
    pub question_type: QuestionType,
    /// Optical recognition status from M4, or None if question was omitted in recognition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recognition_status: Option<ResponseStatus>,
    /// Option labels selected by the candidate.
    pub selected_options: Vec<String>,
    /// Option labels expected by the answer key.
    pub expected_options: Vec<String>,
    /// Resulting evaluation status.
    pub evaluation_status: EvaluationStatus,
    /// Fixed-point marks awarded for this question.
    pub awarded_marks: Score,
    /// Maximum possible marks attainable on this question.
    pub max_marks: Score,
    /// Whether manual human proctor review is required for this question.
    pub review_required: bool,
    /// Explanation of why proctor review is required, preserving M4 optical reason where applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_reason: Option<String>,
}

impl QuestionEvaluation {
    /// Whether this question was evaluated as fully correct.
    pub fn is_correct(&self) -> bool {
        self.evaluation_status == EvaluationStatus::Correct
    }

    /// Whether this question received partial credit.
    pub fn is_partially_correct(&self) -> bool {
        self.evaluation_status == EvaluationStatus::PartiallyCorrect
    }

    /// Whether this question was evaluated as incorrect.
    pub fn is_incorrect(&self) -> bool {
        self.evaluation_status == EvaluationStatus::Incorrect
    }

    /// Whether this question was unattempted (blank).
    pub fn is_unattempted(&self) -> bool {
        self.evaluation_status == EvaluationStatus::Unattempted
    }

    /// Whether this question has conflicting multiple marks.
    pub fn is_multiple_marks(&self) -> bool {
        self.evaluation_status == EvaluationStatus::MultipleMarks
    }

    /// Whether this question is ambiguous.
    pub fn is_ambiguous(&self) -> bool {
        self.evaluation_status == EvaluationStatus::Ambiguous
    }

    /// Whether this question was omitted from recognition.
    pub fn is_missing_response(&self) -> bool {
        self.evaluation_status == EvaluationStatus::MissingResponse
    }

    /// Whether this question was omitted from a partial answer key.
    pub fn is_unkeyed(&self) -> bool {
        self.evaluation_status == EvaluationStatus::Unkeyed
    }
}

/// Complete assessment evaluation report for an answer sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssessmentEvaluation {
    /// Schema version for forward/backward compatibility (`omniscan-evaluation-report-v1`).
    pub schema_version: String,
    /// Identifier of the answer key used for evaluation.
    pub key_id: String,
    /// Identifier of the template associated with the answer key.
    pub template_id: String,
    /// High-level operational completion outcome.
    pub outcome: AssessmentOutcome,
    /// Demographic and identity outcome of the candidate (M5), if available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<CandidateIdentityResult>,
    /// Total number of question records in this report.
    pub total_questions: usize,
    /// Number of keyed questions evaluated (`total_questions - unkeyed_count`).
    pub evaluated_questions: usize,
    /// Number of questions awarded full correct marks.
    pub correct_count: usize,
    /// Number of questions awarded partial credit.
    pub partially_correct_count: usize,
    /// Number of questions marked incorrect.
    pub incorrect_count: usize,
    /// Number of questions unattempted (blank).
    pub unattempted_count: usize,
    /// Number of single-choice questions with multiple marks.
    pub multiple_marks_count: usize,
    /// Number of questions with optically ambiguous responses.
    pub ambiguous_count: usize,
    /// Number of questions expected by key but omitted from recognition.
    pub missing_response_count: usize,
    /// Number of questions recognized but omitted from partial answer key.
    pub unkeyed_count: usize,
    /// Total number of questions requiring human proctor review.
    pub review_required_count: usize,
    /// Exact fixed-point total score awarded to the candidate.
    pub total_awarded_marks: Score,
    /// Exact fixed-point maximum attainable score across all keyed questions.
    pub total_max_marks: Score,
    /// Auxiliary display percentage score (`(total_awarded / total_max) * 100.0`).
    pub percentage: f64,
    /// Detailed per-question evaluation records.
    pub questions: Vec<QuestionEvaluation>,
}

impl AssessmentEvaluation {
    /// Serializes this evaluation report to a compact JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Serializes this evaluation report to a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes an evaluation report from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}
