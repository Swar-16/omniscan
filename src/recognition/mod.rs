//! Optical Mark Recognition (OMR) interpretation subsystem.
//!
//! Milestone M4 delivers bubble geometry resolution, concentric sampling, mark feature
//! extraction, thresholded classification, question-level response aggregation, diagnostics,
//! and end-to-end pipeline orchestration.
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this
//! subsystem is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

use std::time::Instant;

use crate::imaging::buffer::{BinaryImage, GrayImage};
use crate::layout::Template;

pub mod aggregation;
pub mod classification;
pub mod diagnostics;
pub mod error;
pub mod geometry;
pub mod sampling;

pub use crate::candidate::{
    classify_digit_column, classify_digit_column_full, decode_candidate_id,
    decode_candidate_id_full, decode_candidate_id_with_config, decode_optional_candidate_id,
    decode_required_candidate_id, CandidateDecodingError, CandidateIdDecodingResult,
    ClassifiedDigitColumn, DecodedCandidateId, DigitColumnOutcome, CANDIDATE_ID_COLUMN_COUNT,
    CANDIDATE_ID_DIGITS_PER_COLUMN,
};
pub use aggregation::{
    aggregate_question, aggregate_question_classifications, aggregate_sheet,
    aggregate_sheet_with_config, AmbiguityReason, QuestionResponse, ResponseState, ResponseStatus,
    SheetResponse,
};
pub use classification::{
    classify_bubble, classify_options, classify_question, classify_sheet, BubbleClassification,
    ClassificationReason, ClassificationState, ClassifierConfig,
};
pub use diagnostics::{
    generate_recognition_report, generate_recognition_report_with_candidate_id,
    BubbleClassificationCounts, RecognitionOutcome, RecognitionStageTimings, RecognitionSummary,
    SheetRecognitionReport, SheetResponseReport, RECOGNITION_REPORT_SCHEMA_VERSION,
};
pub use error::{RecognitionError, Result};
pub use geometry::{
    resolve_bubble_geometry, resolve_bubble_geometry_core, resolve_candidate_id_geometry,
    resolve_sheet_geometry, resolve_sheet_geometry_with_config, BoundaryContainment,
    GeometryConfig, PixelRect, PixelSamplingZone, ResolvedBubbleGeometry,
    ResolvedCandidateIdGeometry, ResolvedDigitBubbleGeometry, ResolvedDigitColumnGeometry,
    ResolvedQuestionGeometry, ResolvedSheetGeometry, ShapeSamplingGeometry, ZonePixelCounts,
    MAX_RASTER_DIMENSION,
};
pub use sampling::{
    estimate_candidate_section_baseline, estimate_section_background, measure_bubble,
    measure_sheet, measure_sheet_with_config, BackgroundStatus, BubbleFeatures, BubbleMeasurement,
    CandidateIdMeasurement, DigitColumnMeasurement, MeasurementStatus, QuestionMeasurement,
    SamplingConfig, SheetMeasurement,
};

/// High-level result bundle produced by the M4 recognition orchestrator.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognitionPipelineResult {
    /// Fully resolved canonical pixel geometry for all questions and bubbles.
    pub geometry: ResolvedSheetGeometry,
    /// Extracted features and measurements across all bubbles.
    pub measurement: SheetMeasurement,
    /// Bubble classifications grouped by question ID.
    pub classifications: Vec<(String, Vec<BubbleClassification>)>,
    /// Aggregated question responses.
    pub responses: SheetResponse,
    /// Microsecond timing telemetry across all M4 stages.
    pub stage_timings: RecognitionStageTimings,
}

impl RecognitionPipelineResult {
    /// Generates a structured [`SheetRecognitionReport`] for audit and persistence.
    pub fn to_report(&self, source_image: &str) -> SheetRecognitionReport {
        generate_recognition_report(
            &self.geometry.template_id,
            source_image,
            &self.responses,
            self.stage_timings,
        )
    }
}

/// Executes the end-to-end M4 bubble recognition pipeline on canonical raster images.
///
/// Executes:
/// 1. Geometry resolution (`resolve_sheet_geometry`)
/// 2. Concentric bubble sampling & feature extraction (`measure_sheet`)
/// 3. Hysteresis thresholding & bubble classification (`classify_sheet`)
/// 4. Question-level response aggregation (`aggregate_sheet`)
/// 5. Telemetry & stage timing instrumentation
///
/// Operates entirely in safe, deterministic Rust without OpenCV dependencies.
pub fn analyze_sheet_responses(
    gray_image: &GrayImage,
    binary_image: &BinaryImage,
    template: &Template,
) -> Result<RecognitionPipelineResult> {
    analyze_sheet_responses_with_config(
        gray_image,
        binary_image,
        template,
        &GeometryConfig::default(),
        &SamplingConfig::default(),
        &ClassifierConfig::default(),
    )
}

/// Executes the end-to-end M4 bubble recognition pipeline with custom configuration.
pub fn analyze_sheet_responses_with_config(
    gray_image: &GrayImage,
    binary_image: &BinaryImage,
    template: &Template,
    geometry_config: &GeometryConfig,
    sampling_config: &SamplingConfig,
    classifier_config: &ClassifierConfig,
) -> Result<RecognitionPipelineResult> {
    let total_start = Instant::now();

    // Stage 1: Geometry resolution
    let geo_start = Instant::now();
    let geometry = resolve_sheet_geometry_with_config(
        template,
        gray_image.width(),
        gray_image.height(),
        geometry_config,
    )?;
    let geometry_resolution_us = geo_start.elapsed().as_micros() as u64;

    // Stage 2: Bubble sampling & feature extraction
    let samp_start = Instant::now();
    let measurement =
        measure_sheet_with_config(&geometry, gray_image, binary_image, sampling_config)?;
    let sampling_and_features_us = samp_start.elapsed().as_micros() as u64;

    // Stage 3: Bubble classification
    let class_start = Instant::now();
    let classifications = classify_sheet(&measurement, classifier_config);
    let classification_us = class_start.elapsed().as_micros() as u64;

    // Stage 4: Question aggregation
    let agg_start = Instant::now();
    let responses = aggregate_sheet(&measurement, &classifications)?;
    let aggregation_us = agg_start.elapsed().as_micros() as u64;

    let total_recognition_us = total_start.elapsed().as_micros() as u64;

    let stage_timings = RecognitionStageTimings {
        geometry_resolution_us,
        sampling_and_features_us,
        classification_us,
        aggregation_us,
        overlay_rendering_us: 0,
        total_recognition_us,
    };

    Ok(RecognitionPipelineResult {
        geometry,
        measurement,
        classifications,
        responses,
        stage_timings,
    })
}
