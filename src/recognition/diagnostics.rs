//! Recognition diagnostics, telemetry, and structured reporting.
//!
//! Milestone M4 Phase 4E: Aggregates question-level and option-level recognition outcomes,
//! records microsecond latency breakdowns across all M4 pipeline stages, and serializes
//! comprehensive, auditable JSON reports.
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this module
//! is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

use serde::{Deserialize, Serialize};

use crate::candidate::{CandidateIdentityResult, DecodedCandidateId};
use crate::evaluation::AssessmentEvaluation;
use crate::recognition::aggregation::{QuestionResponse, SheetResponse};
use crate::recognition::classification::ClassificationState;

/// Schema version string for sheet recognition reports.
pub const RECOGNITION_REPORT_SCHEMA_VERSION: &str = "omniscan-recognition-report-v2";

/// Overall recognition outcome category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecognitionOutcome {
    /// All questions recognized cleanly with high confidence and no ambiguities or conflicts.
    Success,
    /// Recognition completed, but one or more questions require human proctor review
    /// (ambiguous marks, conflicting single-choice marks, erased marks, or clipped bubbles).
    ReviewRequired,
    /// Severe fatal error during recognition (e.g. invalid template geometry or missing data).
    Failure,
}

impl RecognitionOutcome {
    /// Returns a human-readable display string.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Success => "SUCCESS",
            Self::ReviewRequired => "REVIEW_REQUIRED",
            Self::Failure => "FAILURE",
        }
    }
}

/// Aggregated counts of individual bubble classifications across the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BubbleClassificationCounts {
    /// Total number of option bubbles evaluated.
    pub total_bubbles: usize,
    /// Number of bubbles classified as positively filled.
    pub filled_count: usize,
    /// Number of bubbles classified as clean/blank.
    pub blank_count: usize,
    /// Number of bubbles classified as uncertain (marginal fill, suspected erasure, or asymmetric).
    pub uncertain_count: usize,
}

/// High-level summary of recognized sheet responses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecognitionSummary {
    /// Total number of assessment questions.
    pub total_questions: usize,
    /// Number of questions with a valid selected response.
    pub selected_count: usize,
    /// Number of questions left blank.
    pub blank_count: usize,
    /// Number of questions with conflicting multiple marks (SingleChoice).
    pub multiple_count: usize,
    /// Number of questions with ambiguous responses.
    pub ambiguous_count: usize,
    /// Number of questions flagged as requiring manual proctor review.
    pub review_required_count: usize,
    /// Mean confidence score across all question responses in `[0.0, 1.0]`.
    pub mean_confidence: f64,
    /// Underlying option bubble classification counts.
    pub bubble_counts: BubbleClassificationCounts,
}

/// Detailed stage timings in microseconds for Milestone M4 recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecognitionStageTimings {
    /// Stage 1: Geometry resolution from template to canonical pixel coordinates.
    pub geometry_resolution_us: u64,
    /// Stage 2: Concentric sampling, background estimation, and feature extraction.
    pub sampling_and_features_us: u64,
    /// Stage 3: Hysteresis thresholding and bubble classification.
    pub classification_us: u64,
    /// Stage 4: Question-level response aggregation and margin verification.
    pub aggregation_us: u64,
    /// Stage 5: Visual debug overlay image rendering (0 if not requested).
    pub overlay_rendering_us: u64,
    /// Total recognition latency in microseconds.
    pub total_recognition_us: u64,
}

impl RecognitionStageTimings {
    /// Total recognition latency in milliseconds.
    pub fn total_ms(&self) -> f64 {
        (self.total_recognition_us as f64) / 1000.0
    }
}

/// Complete persisted response and diagnostics report for an OMR sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetRecognitionReport {
    /// Schema version for schema verification and forward/backward compatibility.
    pub schema_version: String,
    /// Identifier of the template used for interpretation.
    pub template_id: String,
    /// Ingested scan image file path or URI.
    pub source_image: String,
    /// Overall recognition outcome (`success` or `review_required`).
    pub outcome: RecognitionOutcome,
    /// Optical decoding outcome for candidate ID grid (M5), if present in template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_id_decoding: Option<DecodedCandidateId>,
    /// Identity resolution result from candidate roster mapping (M5), if present in template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_identity: Option<CandidateIdentityResult>,
    /// Assessment evaluation result against answer key (M6), if answer key was provided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluation: Option<AssessmentEvaluation>,
    /// High-level response and bubble count summary.
    pub summary: RecognitionSummary,
    /// Microsecond timing telemetry across all recognition stages.
    pub stage_timings: RecognitionStageTimings,
    /// Detailed question-level responses preserving original template sequence.
    pub responses: Vec<QuestionResponse>,
}

/// Backward-compatible alias for [`SheetRecognitionReport`].
pub type SheetResponseReport = SheetRecognitionReport;

impl SheetRecognitionReport {
    /// Serializes this report to a compact JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Serializes this report to a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a report from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Attaches an assessment evaluation to this recognition report.
    pub fn with_evaluation(mut self, evaluation: AssessmentEvaluation) -> Self {
        self.evaluation = Some(evaluation);
        self
    }
}

/// Generates a [`SheetRecognitionReport`] with optional candidate ID decoding and identity resolution.
pub fn generate_recognition_report_with_candidate_id(
    template_id: &str,
    source_image: &str,
    responses: &SheetResponse,
    stage_timings: RecognitionStageTimings,
    candidate_id_decoding: Option<DecodedCandidateId>,
    candidate_identity: Option<CandidateIdentityResult>,
) -> SheetRecognitionReport {
    let mut bubble_counts = BubbleClassificationCounts::default();

    for resp in &responses.responses {
        for cls in &resp.option_classifications {
            bubble_counts.total_bubbles += 1;
            match cls.state {
                ClassificationState::Filled => bubble_counts.filled_count += 1,
                ClassificationState::Blank => bubble_counts.blank_count += 1,
                ClassificationState::Uncertain => bubble_counts.uncertain_count += 1,
            }
        }
    }

    let review_required_count = responses.review_required_count();
    let candidate_review_required = candidate_identity
        .as_ref()
        .is_some_and(|c| c.review_required());

    let outcome = if review_required_count > 0 || candidate_review_required {
        RecognitionOutcome::ReviewRequired
    } else {
        RecognitionOutcome::Success
    };

    let summary = RecognitionSummary {
        total_questions: responses.total_questions(),
        selected_count: responses.selected_count(),
        blank_count: responses.blank_count(),
        multiple_count: responses.multiple_count(),
        ambiguous_count: responses.ambiguous_count(),
        review_required_count,
        mean_confidence: responses.mean_confidence(),
        bubble_counts,
    };

    SheetRecognitionReport {
        schema_version: RECOGNITION_REPORT_SCHEMA_VERSION.to_string(),
        template_id: template_id.to_string(),
        source_image: source_image.to_string(),
        outcome,
        candidate_id_decoding,
        candidate_identity,
        evaluation: None,
        summary,
        stage_timings,
        responses: responses.responses.clone(),
    }
}

/// Generates a [`SheetRecognitionReport`] from a [`SheetResponse`] and stage timings.
pub fn generate_recognition_report(
    template_id: &str,
    source_image: &str,
    responses: &SheetResponse,
    stage_timings: RecognitionStageTimings,
) -> SheetRecognitionReport {
    generate_recognition_report_with_candidate_id(
        template_id,
        source_image,
        responses,
        stage_timings,
        None,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::QuestionType;
    use crate::recognition::aggregation::{AmbiguityReason, ResponseState, ResponseStatus};
    use crate::recognition::classification::{BubbleClassification, ClassificationReason};

    fn make_dummy_classification(label: &str, state: ClassificationState) -> BubbleClassification {
        BubbleClassification {
            label: label.to_string(),
            state,
            reason: match state {
                ClassificationState::Filled => ClassificationReason::ClearFilled,
                ClassificationState::Blank => ClassificationReason::ClearBlank,
                ClassificationState::Uncertain => ClassificationReason::MarginalFill,
            },
            confidence: 0.95,
            review_recommended: state == ClassificationState::Uncertain,
        }
    }

    #[test]
    fn test_report_generation_and_json_roundtrip() {
        let q1 = QuestionResponse {
            question_id: "Q01".to_string(),
            question_number: 1,
            question_type: QuestionType::SingleChoice,
            status: ResponseStatus::Selected,
            state: ResponseState::Selected(vec!["A".to_string()]),
            selected_options: vec!["A".to_string()],
            confidence: 0.95,
            review_required: false,
            review_reason: None,
            option_classifications: vec![
                make_dummy_classification("A", ClassificationState::Filled),
                make_dummy_classification("B", ClassificationState::Blank),
            ],
        };

        let q2 = QuestionResponse {
            question_id: "Q02".to_string(),
            question_number: 2,
            question_type: QuestionType::SingleChoice,
            status: ResponseStatus::Ambiguous,
            state: ResponseState::Ambiguous(AmbiguityReason::MarginalFill),
            selected_options: vec![],
            confidence: 0.40,
            review_required: true,
            review_reason: Some("Marginal mark".to_string()),
            option_classifications: vec![
                make_dummy_classification("A", ClassificationState::Uncertain),
                make_dummy_classification("B", ClassificationState::Blank),
            ],
        };

        let sheet_resp = SheetResponse {
            template_id: "tpl_1".to_string(),
            responses: vec![q1, q2],
        };

        let timings = RecognitionStageTimings {
            geometry_resolution_us: 100,
            sampling_and_features_us: 5000,
            classification_us: 200,
            aggregation_us: 150,
            overlay_rendering_us: 0,
            total_recognition_us: 5450,
        };

        let report = generate_recognition_report("tpl_1", "scan.png", &sheet_resp, timings);

        assert_eq!(report.schema_version, RECOGNITION_REPORT_SCHEMA_VERSION);
        assert_eq!(report.outcome, RecognitionOutcome::ReviewRequired);
        assert_eq!(report.summary.total_questions, 2);
        assert_eq!(report.summary.selected_count, 1);
        assert_eq!(report.summary.ambiguous_count, 1);
        assert_eq!(report.summary.review_required_count, 1);
        assert_eq!(report.summary.bubble_counts.total_bubbles, 4);
        assert_eq!(report.summary.bubble_counts.filled_count, 1);
        assert_eq!(report.summary.bubble_counts.blank_count, 2);
        assert_eq!(report.summary.bubble_counts.uncertain_count, 1);

        let json = report
            .to_json_pretty()
            .expect("serialization should succeed");
        let deserialized =
            SheetRecognitionReport::from_json(&json).expect("deserialization should succeed");
        assert_eq!(report, deserialized);
        assert!(deserialized.candidate_id_decoding.is_none());
        assert!(deserialized.candidate_identity.is_none());
    }

    #[test]
    fn test_v1_report_fixture_deserialization() {
        let v1_json = r#"{
  "schema_version": "omniscan-recognition-report-v1",
  "template_id": "standard_exam_v1",
  "source_image": "/data/scans/sheet_001.png",
  "outcome": "success",
  "summary": {
    "total_questions": 1,
    "selected_count": 1,
    "blank_count": 0,
    "multiple_count": 0,
    "ambiguous_count": 0,
    "review_required_count": 0,
    "mean_confidence": 0.98,
    "bubble_counts": {
      "total_bubbles": 4,
      "filled_count": 1,
      "blank_count": 3,
      "uncertain_count": 0
    }
  },
  "stage_timings": {
    "geometry_resolution_us": 120,
    "sampling_and_features_us": 4500,
    "classification_us": 180,
    "aggregation_us": 140,
    "overlay_rendering_us": 0,
    "total_recognition_us": 4940
  },
  "responses": [
    {
      "question_id": "Q01",
      "question_number": 1,
      "question_type": "single_choice",
      "status": "selected",
      "state": {
        "status": "selected",
        "value": ["A"]
      },
      "selected_options": ["A"],
      "confidence": 0.98,
      "review_required": false,
      "review_reason": null,
      "option_classifications": [
        {
          "label": "A",
          "state": "filled",
          "reason": "clear_filled",
          "confidence": 0.98,
          "review_recommended": false
        }
      ]
    }
  ]
}"#;

        let report = SheetRecognitionReport::from_json(v1_json)
            .expect("v1 report must deserialize cleanly under v2 structs");
        assert_eq!(report.schema_version, "omniscan-recognition-report-v1");
        assert_eq!(report.outcome, RecognitionOutcome::Success);
        assert_eq!(report.template_id, "standard_exam_v1");
        assert!(report.candidate_id_decoding.is_none());
        assert!(report.candidate_identity.is_none());
        assert_eq!(report.responses.len(), 1);
        assert_eq!(report.responses[0].selected_options, vec!["A"]);
    }

    #[test]
    fn test_report_generation_with_candidate_id() {
        let sheet_resp = SheetResponse {
            template_id: "tpl_cand".to_string(),
            responses: vec![],
        };
        let timings = RecognitionStageTimings::default();

        let decoded = DecodedCandidateId::Complete {
            candidate_id: "004271".to_string(),
            confidence: 0.99,
            digits: ['0', '0', '4', '2', '7', '1'],
        };

        let identity = CandidateIdentityResult::Resolved {
            candidate_id: "004271".to_string(),
            roll_number: "ROLL-101".to_string(),
            name: Some("Alice".to_string()),
            confidence: 0.99,
        };

        let report = generate_recognition_report_with_candidate_id(
            "tpl_cand",
            "cand.png",
            &sheet_resp,
            timings,
            Some(decoded.clone()),
            Some(identity.clone()),
        );

        assert_eq!(report.schema_version, RECOGNITION_REPORT_SCHEMA_VERSION);
        assert_eq!(report.outcome, RecognitionOutcome::Success);
        assert_eq!(report.candidate_id_decoding, Some(decoded));
        assert_eq!(report.candidate_identity, Some(identity));

        let json = report.to_json_pretty().expect("serialization");
        assert!(json.contains("\"omniscan-recognition-report-v2\""));
        assert!(json.contains("\"candidate_id\": \"004271\""));
        assert!(json.contains("\"roll_number\": \"ROLL-101\""));

        let roundtrip = SheetRecognitionReport::from_json(&json).expect("deserialization");
        assert_eq!(report, roundtrip);
    }
}
