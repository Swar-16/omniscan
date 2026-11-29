//! OMNISCAN: Local-first, configurable Optical Mark Recognition (OMR) engine.
//!
//! This library crate exposes the foundational domain types, errors, CLI definitions,
//! normalized layout templates, dataset manifests, ground-truth parsers, and imaging abstractions.

pub mod cli;
pub mod core;
pub mod error;
pub mod imaging;
pub mod labels;
pub mod layout;
pub mod manifest;
pub mod recognition;

pub use cli::{Cli, Commands, PreprocessMethod};
pub use error::{ImageError, OmniscanError, Result};
pub use imaging::{
    adaptive_gaussian_threshold, adaptive_gaussian_threshold_default, compute_latency_stats,
    decode_gray_image, decode_image, decode_image_with_order, execute_preprocess,
    is_supported_format, otsu_threshold, otsu_threshold_with_level, render_debug_overlay,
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
    estimate_section_background, generate_recognition_report, measure_bubble, measure_sheet,
    measure_sheet_with_config, resolve_bubble_geometry, resolve_sheet_geometry,
    resolve_sheet_geometry_with_config, AmbiguityReason, BackgroundStatus, BoundaryContainment,
    BubbleClassification, BubbleClassificationCounts, BubbleFeatures, BubbleMeasurement,
    ClassificationReason, ClassificationState, ClassifierConfig, GeometryConfig, MeasurementStatus,
    PixelRect, PixelSamplingZone, QuestionMeasurement, QuestionResponse, RecognitionError,
    RecognitionOutcome, RecognitionPipelineResult, RecognitionStageTimings, RecognitionSummary,
    ResolvedBubbleGeometry, ResolvedQuestionGeometry, ResolvedSheetGeometry, ResponseState,
    ResponseStatus, SamplingConfig, ShapeSamplingGeometry, SheetMeasurement,
    SheetRecognitionReport, SheetResponse, SheetResponseReport, ZonePixelCounts,
    MAX_RASTER_DIMENSION, RECOGNITION_REPORT_SCHEMA_VERSION,
};
