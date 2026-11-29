//! Question-level response aggregation and marking semantics.
//!
//! Milestone M4 Phase 4D: Aggregates option-level bubble classifications into question-level
//! responses ([`QuestionResponse`]), distinguishing [`ResponseStatus::Selected`],
//! [`ResponseStatus::Blank`], [`ResponseStatus::Multiple`], and [`ResponseStatus::Ambiguous`].
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this module
//! is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

use serde::{Deserialize, Serialize};

use crate::layout::QuestionType;
use crate::recognition::classification::{
    BubbleClassification, ClassificationReason, ClassifierConfig,
};
use crate::recognition::error::Result;
use crate::recognition::sampling::{QuestionMeasurement, SheetMeasurement};

/// Discrete response status category matching ADR-014 and `docs/03-domain-contracts.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseStatus {
    /// Exactly one recognized option (SingleChoice) or one or more valid marks (MultipleSelect).
    Selected,
    /// Unanswered question (no mark exceeds blank threshold).
    Blank,
    /// More than one option filled on a single-choice question.
    Multiple,
    /// Ambiguous response requiring manual proctor review (faint mark, smudge, clipped border, or margin conflict).
    Ambiguous,
}

impl ResponseStatus {
    /// Whether this status represents a successful selection.
    #[inline]
    pub fn is_selected(&self) -> bool {
        matches!(self, Self::Selected)
    }

    /// Whether this status represents an unattempted question.
    #[inline]
    pub fn is_blank(&self) -> bool {
        matches!(self, Self::Blank)
    }

    /// Whether this status represents conflicting multiple marks on single choice.
    #[inline]
    pub fn is_multiple(&self) -> bool {
        matches!(self, Self::Multiple)
    }

    /// Whether this status represents an ambiguous or uncertain question response.
    #[inline]
    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous)
    }
}

/// Detailed response state carrying option value payloads or ambiguity reasons.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum ResponseState {
    /// One or more options successfully selected.
    Selected(Vec<String>),
    /// Question left blank (unattempted).
    Blank,
    /// Invalid conflicting marks on a single-choice question.
    Multiple(Vec<String>),
    /// Ambiguous evidence requiring manual proctor review.
    Ambiguous(AmbiguityReason),
}

impl ResponseState {
    /// Returns the discrete status category of this response state.
    #[inline]
    pub fn status(&self) -> ResponseStatus {
        match self {
            Self::Selected(_) => ResponseStatus::Selected,
            Self::Blank => ResponseStatus::Blank,
            Self::Multiple(_) => ResponseStatus::Multiple,
            Self::Ambiguous(_) => ResponseStatus::Ambiguous,
        }
    }

    /// Whether this response is selected.
    #[inline]
    pub fn is_selected(&self) -> bool {
        matches!(self, Self::Selected(_))
    }

    /// Whether this response is blank.
    #[inline]
    pub fn is_blank(&self) -> bool {
        matches!(self, Self::Blank)
    }

    /// Whether this response is multiple.
    #[inline]
    pub fn is_multiple(&self) -> bool {
        matches!(self, Self::Multiple(_))
    }

    /// Whether this response is ambiguous.
    #[inline]
    pub fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous(_))
    }
}

/// Explicit, auditable taxonomy of causes triggering an ambiguous question response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbiguityReason {
    /// Winning option does not achieve required margin over second candidate.
    InsufficientMargin,
    /// Mark falls in uncertain hysteresis deadband [T_blank, T_fill].
    MarginalFill,
    /// Conflicting filled marks detected on a single-choice question.
    ConflictingMarksSingleChoice,
    /// High interior variance or faint uneven pattern indicates suspected erasure.
    SuspectedErasure,
    /// Mark failed topological uniformity (cross-out, checkmark, or stray stroke).
    NonUniformMarkTopology,
    /// Contradictory optical contrast vs binary foreground measurements.
    ConflictingEvidence,
    /// Local background paper baseline could not be reliably determined.
    UnreliableBackground,
    /// Bubble interior sampling disk is clipped by physical image bounds.
    BoundaryClipped,
    /// Sampling resolution is below minimum pixel requirements.
    InsufficientResolution,
    /// Missing classification or option features payload.
    MissingInformation,
}

impl AmbiguityReason {
    /// Human-readable explanation of this ambiguity cause.
    pub fn description(&self) -> &'static str {
        match self {
            Self::InsufficientMargin => {
                "Candidate marks lack sufficient margin to determine intent"
            }
            Self::MarginalFill => "Mark fill falls within the uncertain hysteresis deadband",
            Self::ConflictingMarksSingleChoice => {
                "Multiple conflicting marks detected on single-choice question"
            }
            Self::SuspectedErasure => {
                "High interior variance indicates suspected incomplete erasure"
            }
            Self::NonUniformMarkTopology => {
                "Asymmetric mark distribution indicates cross-out, checkmark, or stray stroke"
            }
            Self::ConflictingEvidence => {
                "Optical contrast and binary foreground evidence strongly contradict each other"
            }
            Self::UnreliableBackground => {
                "Paper background reflectance baseline is unreliable or missing"
            }
            Self::BoundaryClipped => "Bubble interior sampling region is clipped by image boundary",
            Self::InsufficientResolution => {
                "Sampling resolution is below minimum pixel area or radius requirements"
            }
            Self::MissingInformation => "Missing option measurement or classification payload",
        }
    }

    /// Diagnostic severity rank used to prioritize the primary cause when multiple bubbles are uncertain.
    fn severity_rank(&self) -> usize {
        match self {
            Self::BoundaryClipped => 10,
            Self::UnreliableBackground => 9,
            Self::InsufficientResolution => 8,
            Self::MissingInformation => 7,
            Self::InsufficientMargin => 6,
            Self::SuspectedErasure => 5,
            Self::NonUniformMarkTopology => 4,
            Self::ConflictingEvidence => 3,
            Self::ConflictingMarksSingleChoice => 2,
            Self::MarginalFill => 1,
        }
    }
}

/// Aggregated assessment question response record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionResponse {
    /// Question identifier (e.g. "Q01").
    pub question_id: String,
    /// 1-based question number.
    pub question_number: u32,
    /// Question type (SingleChoice or MultipleSelect).
    pub question_type: QuestionType,
    /// Discrete response status (Selected, Blank, Multiple, Ambiguous).
    pub status: ResponseStatus,
    /// Detailed response state carrying option values or ambiguity reason.
    pub state: ResponseState,
    /// Option labels selected by the candidate (empty if Blank or Ambiguous).
    pub selected_options: Vec<String>,
    /// Aggregated confidence score normalized to `[0.0, 1.0]`.
    pub confidence: f64,
    /// Whether manual human proctor review is required.
    pub review_required: bool,
    /// Reason description for review if review_required is true.
    pub review_reason: Option<String>,
    /// Underlying option classifications that produced this response.
    pub option_classifications: Vec<BubbleClassification>,
}

impl QuestionResponse {
    /// Whether this question response represents a successful selection.
    #[inline]
    pub fn is_selected(&self) -> bool {
        self.status.is_selected()
    }

    /// Whether this question response is blank.
    #[inline]
    pub fn is_blank(&self) -> bool {
        self.status.is_blank()
    }

    /// Whether this question response has multiple conflicting marks.
    #[inline]
    pub fn is_multiple(&self) -> bool {
        self.status.is_multiple()
    }

    /// Whether this question response is ambiguous.
    #[inline]
    pub fn is_ambiguous(&self) -> bool {
        self.status.is_ambiguous()
    }

    /// Selected option labels.
    #[inline]
    pub fn selected_options(&self) -> &[String] {
        &self.selected_options
    }
}

/// Aggregated responses for an entire OMR answer sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetResponse {
    /// Template identifier.
    pub template_id: String,
    /// Ordered list of question responses preserving original template sequence.
    pub responses: Vec<QuestionResponse>,
}

impl SheetResponse {
    /// Total number of questions.
    #[inline]
    pub fn total_questions(&self) -> usize {
        self.responses.len()
    }

    /// Number of questions with Selected status.
    #[inline]
    pub fn selected_count(&self) -> usize {
        self.responses.iter().filter(|r| r.is_selected()).count()
    }

    /// Number of questions with Blank status.
    #[inline]
    pub fn blank_count(&self) -> usize {
        self.responses.iter().filter(|r| r.is_blank()).count()
    }

    /// Number of questions with Multiple status.
    #[inline]
    pub fn multiple_count(&self) -> usize {
        self.responses.iter().filter(|r| r.is_multiple()).count()
    }

    /// Number of questions with Ambiguous status.
    #[inline]
    pub fn ambiguous_count(&self) -> usize {
        self.responses.iter().filter(|r| r.is_ambiguous()).count()
    }

    /// Number of questions requiring manual human review.
    #[inline]
    pub fn review_required_count(&self) -> usize {
        self.responses.iter().filter(|r| r.review_required).count()
    }

    /// Mean confidence across all question responses in `[0.0, 1.0]`.
    pub fn mean_confidence(&self) -> f64 {
        if self.responses.is_empty() {
            0.0
        } else {
            let sum: f64 = self.responses.iter().map(|r| r.confidence).sum();
            sum / (self.responses.len() as f64)
        }
    }

    /// Retrieves a question response by `question_id`.
    pub fn get_question(&self, question_id: &str) -> Option<&QuestionResponse> {
        self.responses.iter().find(|r| r.question_id == question_id)
    }
}

/// Maps a Phase 4C bubble [`ClassificationReason`] to a question-level [`AmbiguityReason`].
fn map_classification_reason_to_ambiguity(reason: ClassificationReason) -> AmbiguityReason {
    match reason {
        ClassificationReason::InsufficientMargin => AmbiguityReason::InsufficientMargin,
        ClassificationReason::MarginalFill => AmbiguityReason::MarginalFill,
        ClassificationReason::HighInteriorVariance => AmbiguityReason::SuspectedErasure,
        ClassificationReason::AsymmetricMark => AmbiguityReason::NonUniformMarkTopology,
        ClassificationReason::ConflictingEvidence => AmbiguityReason::ConflictingEvidence,
        ClassificationReason::UnreliableBackground => AmbiguityReason::UnreliableBackground,
        ClassificationReason::InteriorClipped => AmbiguityReason::BoundaryClipped,
        ClassificationReason::InsufficientResolution => AmbiguityReason::InsufficientResolution,
        ClassificationReason::MissingFeatures => AmbiguityReason::MissingInformation,
        ClassificationReason::ClearBlank | ClassificationReason::ClearFilled => {
            AmbiguityReason::MarginalFill
        }
    }
}

/// Aggregates individual option classifications for a question into a [`QuestionResponse`].
///
/// Implements the frozen M4 Decision Truth Table (Section 8.2):
/// - **Empty set / missing information:** Returns `Ambiguous(MissingInformation)` with `review_required = true`.
/// - **Any Uncertain option:** Returns `Ambiguous` with the most severe underlying ambiguity cause and `review_required = true`.
/// - **SingleChoice:**
///   - All Blank -> `Blank` (`review_required = false`).
///   - Exactly 1 Filled -> `Selected([label])` (`review_required = false`).
///   - $\ge 2$ Filled -> `Multiple([labels])` (`review_required = true`).
/// - **MultipleSelect:**
///   - All Blank -> `Blank` (`review_required = false`).
///   - $\ge 1$ Filled -> `Selected([labels])` (`review_required = false`).
pub fn aggregate_question_classifications(
    question_id: &str,
    question_number: u32,
    question_type: QuestionType,
    classifications: &[BubbleClassification],
) -> Result<QuestionResponse> {
    // 1. Guard against empty classification set
    if classifications.is_empty() {
        let reason = AmbiguityReason::MissingInformation;
        return Ok(QuestionResponse {
            question_id: question_id.to_string(),
            question_number,
            question_type,
            status: ResponseStatus::Ambiguous,
            state: ResponseState::Ambiguous(reason),
            selected_options: Vec::new(),
            confidence: 0.0,
            review_required: true,
            review_reason: Some(reason.description().to_string()),
            option_classifications: Vec::new(),
        });
    }

    // 2. Collect uncertain bubbles and filled options preserving option ordering
    let mut uncertain_reasons: Vec<AmbiguityReason> = Vec::new();
    let mut filled_options: Vec<(String, f64)> = Vec::new();
    let mut blank_confidences: Vec<f64> = Vec::new();

    for c in classifications {
        match c.state {
            crate::recognition::classification::ClassificationState::Uncertain => {
                uncertain_reasons.push(map_classification_reason_to_ambiguity(c.reason));
            }
            crate::recognition::classification::ClassificationState::Filled => {
                // Deduplicate safely while preserving original ordering
                if !filled_options.iter().any(|(lbl, _)| lbl == &c.label) {
                    filled_options.push((c.label.clone(), c.confidence));
                }
            }
            crate::recognition::classification::ClassificationState::Blank => {
                blank_confidences.push(c.confidence);
            }
        }
    }

    // 3. Any Uncertain bubble forces Ambiguous (Invariant: uncertainty must be preserved)
    if !uncertain_reasons.is_empty() {
        // Pick the most critical ambiguity reason by severity rank
        uncertain_reasons.sort_by_key(|r| std::cmp::Reverse(r.severity_rank()));
        let primary_reason = uncertain_reasons[0];

        return Ok(QuestionResponse {
            question_id: question_id.to_string(),
            question_number,
            question_type,
            status: ResponseStatus::Ambiguous,
            state: ResponseState::Ambiguous(primary_reason),
            selected_options: Vec::new(),
            confidence: 0.0,
            review_required: true,
            review_reason: Some(primary_reason.description().to_string()),
            option_classifications: classifications.to_vec(),
        });
    }

    let selected_labels: Vec<String> = filled_options.iter().map(|(l, _)| l.clone()).collect();

    // 4. Decision logic based on QuestionType
    match question_type {
        QuestionType::SingleChoice => {
            if selected_labels.is_empty() {
                // All options are cleanly Blank
                let confidence = if blank_confidences.is_empty() {
                    1.0
                } else {
                    let sum: f64 = blank_confidences.iter().sum();
                    (sum / (blank_confidences.len() as f64)).clamp(0.0, 1.0)
                };
                Ok(QuestionResponse {
                    question_id: question_id.to_string(),
                    question_number,
                    question_type,
                    status: ResponseStatus::Blank,
                    state: ResponseState::Blank,
                    selected_options: Vec::new(),
                    confidence,
                    review_required: false,
                    review_reason: None,
                    option_classifications: classifications.to_vec(),
                })
            } else if selected_labels.len() == 1 {
                // Exactly one option filled
                let confidence = filled_options[0].1;
                Ok(QuestionResponse {
                    question_id: question_id.to_string(),
                    question_number,
                    question_type,
                    status: ResponseStatus::Selected,
                    state: ResponseState::Selected(selected_labels.clone()),
                    selected_options: selected_labels,
                    confidence,
                    review_required: false,
                    review_reason: None,
                    option_classifications: classifications.to_vec(),
                })
            } else {
                // More than one option filled on SingleChoice (conflicting multiple marks)
                let reason = AmbiguityReason::ConflictingMarksSingleChoice;
                Ok(QuestionResponse {
                    question_id: question_id.to_string(),
                    question_number,
                    question_type,
                    status: ResponseStatus::Multiple,
                    state: ResponseState::Multiple(selected_labels.clone()),
                    selected_options: selected_labels,
                    confidence: 0.0,
                    review_required: true,
                    review_reason: Some(reason.description().to_string()),
                    option_classifications: classifications.to_vec(),
                })
            }
        }
        QuestionType::MultipleSelect => {
            if selected_labels.is_empty() {
                // All options are cleanly Blank
                let confidence = if blank_confidences.is_empty() {
                    1.0
                } else {
                    let sum: f64 = blank_confidences.iter().sum();
                    (sum / (blank_confidences.len() as f64)).clamp(0.0, 1.0)
                };
                Ok(QuestionResponse {
                    question_id: question_id.to_string(),
                    question_number,
                    question_type,
                    status: ResponseStatus::Blank,
                    state: ResponseState::Blank,
                    selected_options: Vec::new(),
                    confidence,
                    review_required: false,
                    review_reason: None,
                    option_classifications: classifications.to_vec(),
                })
            } else {
                // One or more options filled on MultipleSelect is a valid selection
                let confidence = filled_options
                    .iter()
                    .map(|(_, c)| *c)
                    .fold(1.0, f64::min)
                    .clamp(0.0, 1.0);
                Ok(QuestionResponse {
                    question_id: question_id.to_string(),
                    question_number,
                    question_type,
                    status: ResponseStatus::Selected,
                    state: ResponseState::Selected(selected_labels.clone()),
                    selected_options: selected_labels,
                    confidence,
                    review_required: false,
                    review_reason: None,
                    option_classifications: classifications.to_vec(),
                })
            }
        }
    }
}

/// Aggregates a question measurement and its classified bubbles into a [`QuestionResponse`].
pub fn aggregate_question(
    question: &QuestionMeasurement,
    classifications: &[BubbleClassification],
) -> Result<QuestionResponse> {
    aggregate_question_classifications(
        &question.question_id,
        question.question_number,
        question.question_type,
        classifications,
    )
}

/// Aggregates all questions across an entire answer sheet, strictly preserving question ordering.
pub fn aggregate_sheet(
    sheet: &SheetMeasurement,
    classifications: &[(String, Vec<BubbleClassification>)],
) -> Result<SheetResponse> {
    let mut responses = Vec::with_capacity(sheet.questions.len());

    for q in &sheet.questions {
        if let Some((_, classifs)) = classifications
            .iter()
            .find(|(qid, _)| qid == &q.question_id)
        {
            let resp = aggregate_question(q, classifs)?;
            responses.push(resp);
        } else {
            // Missing classification payload for this question
            let reason = AmbiguityReason::MissingInformation;
            responses.push(QuestionResponse {
                question_id: q.question_id.clone(),
                question_number: q.question_number,
                question_type: q.question_type,
                status: ResponseStatus::Ambiguous,
                state: ResponseState::Ambiguous(reason),
                selected_options: Vec::new(),
                confidence: 0.0,
                review_required: true,
                review_reason: Some(reason.description().to_string()),
                option_classifications: Vec::new(),
            });
        }
    }

    Ok(SheetResponse {
        template_id: sheet.template_id.clone(),
        responses,
    })
}

/// Convenience function: classifies and aggregates sheet measurements end-to-end with the specified config.
pub fn aggregate_sheet_with_config(
    sheet: &SheetMeasurement,
    config: &ClassifierConfig,
) -> Result<SheetResponse> {
    let sheet_classifications = crate::recognition::classification::classify_sheet(sheet, config);
    aggregate_sheet(sheet, &sheet_classifications)
}
