//! OMNISCAN: Local-first, configurable Optical Mark Recognition (OMR) engine.
//!
//! This library crate exposes the foundational domain types, errors, CLI definitions,
//! normalized layout templates, dataset manifests, ground-truth parsers, and imaging abstractions.

pub mod candidate;
pub mod cli;
pub mod core;
pub mod error;
pub mod evaluation;
pub mod imaging;
pub mod labels;
pub mod layout;
pub mod manifest;
pub mod recognition;

pub use candidate::{
    classify_digit_column, classify_digit_column_full, decode_candidate_id,
    decode_candidate_id_full, decode_candidate_id_with_config, decode_optional_candidate_id,
    decode_required_candidate_id, resolve_candidate_identity,
    resolve_candidate_identity_with_mapping, resolve_optional_candidate_identity,
    AmbiguousIdentityReason, CandidateDecodingError, CandidateIdDecodingResult,
    CandidateIdentityResult, CandidateIdentityStatus, CandidateMapping, CandidateMappingEntry,
    CandidateMappingError, CandidateRecord, ClassifiedDigitColumn, DecodedCandidateId,
    DigitColumnOutcome, MappingError, MappingResult, UnresolvedIdentityReason,
    CANDIDATE_ID_COLUMN_COUNT, CANDIDATE_ID_DIGITS_PER_COLUMN, CANDIDATE_ID_LENGTH,
    MAX_ROLL_NUMBER_BYTES,
};
pub use cli::{Cli, Commands, PreprocessMethod};
pub use error::{ImageError, OmniscanError, Result};
pub use evaluation::{
    div_round_ties_away_from_zero, evaluate_recognition_report, evaluate_sheet_responses,
    evaluate_single_response, validate_answer_key_against_template, AnswerKey, AnswerKeyBuilder,
    AnswerKeyBuilderError, AnswerKeyCsvError, AnswerKeyJsonError, AnswerKeyQuestion,
    AssessmentEvaluation, AssessmentOutcome, CsvAnswerKeyConfig, EvaluationError, EvaluationStatus,
    MarkingRule, MarkingRuleValidationError, PartialCreditPolicy, QuestionEvaluation, Score,
    ScoreError, ScoreParseError, ValidationOptions, CURRENT_ANSWER_KEY_SCHEMA_VERSION,
    EVALUATION_REPORT_SCHEMA_VERSION,
};
pub use imaging::{
    adaptive_gaussian_threshold, adaptive_gaussian_threshold_default, compute_latency_stats,
    decode_gray_image, decode_image, decode_image_with_order, execute_preprocess,
    is_supported_format, otsu_threshold, otsu_threshold_with_level, render_debug_overlay,
    render_debug_overlay_full, render_debug_overlay_with_candidate,
    render_debug_overlay_with_config, save_binary_image, save_gray_image, to_grayscale,
    AdaptiveGaussianParams, BenchmarkSummary, BinaryImage, ColorOrder, GrayImage, ImageBuffer,
    LatencyStats, OverlayConfig, PixelFormat, PreprocessConfig, PreprocessResult,
    PreprocessingDiagnostics, TimingBreakdown, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXEL_BYTES,
    PREPROCESSING_DIAGNOSTICS_SCHEMA_VERSION,
};
pub use layout::Template;
pub use recognition::{
    aggregate_question, aggregate_question_classifications, aggregate_sheet,
    aggregate_sheet_with_config, analyze_sheet_responses, analyze_sheet_responses_with_config,
    classify_bubble, classify_options, classify_question, classify_sheet,
    estimate_candidate_section_baseline, estimate_section_background, generate_recognition_report,
    generate_recognition_report_with_candidate_id, measure_bubble, measure_sheet,
    measure_sheet_with_config, resolve_bubble_geometry, resolve_bubble_geometry_core,
    resolve_candidate_id_geometry, resolve_sheet_geometry, resolve_sheet_geometry_with_config,
    AmbiguityReason, BackgroundStatus, BoundaryContainment, BubbleClassification,
    BubbleClassificationCounts, BubbleFeatures, BubbleMeasurement, CandidateIdMeasurement,
    ClassificationReason, ClassificationState, ClassifierConfig, DigitColumnMeasurement,
    GeometryConfig, MeasurementStatus, PixelRect, PixelSamplingZone, QuestionMeasurement,
    QuestionResponse, RecognitionError, RecognitionOutcome, RecognitionPipelineResult,
    RecognitionStageTimings, RecognitionSummary, ResolvedBubbleGeometry,
    ResolvedCandidateIdGeometry, ResolvedDigitBubbleGeometry, ResolvedDigitColumnGeometry,
    ResolvedQuestionGeometry, ResolvedSheetGeometry, ResponseState, ResponseStatus, SamplingConfig,
    ShapeSamplingGeometry, SheetMeasurement, SheetRecognitionReport, SheetResponse,
    SheetResponseReport, ZonePixelCounts, MAX_RASTER_DIMENSION, RECOGNITION_REPORT_SCHEMA_VERSION,
};
