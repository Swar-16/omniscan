//! Optical Mark Recognition (OMR) interpretation subsystem.
//!
//! Milestone M4 delivers bubble geometry resolution, concentric sampling, mark feature
//! extraction, thresholded classification, question-level response aggregation, and diagnostics.
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this
//! subsystem is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

pub mod aggregation;
pub mod classification;
pub mod error;
pub mod geometry;
pub mod sampling;

pub use aggregation::{
    aggregate_question, aggregate_question_classifications, aggregate_sheet,
    aggregate_sheet_with_config, AmbiguityReason, QuestionResponse, ResponseState, ResponseStatus,
    SheetResponse,
};
pub use classification::{
    classify_bubble, classify_options, classify_question, classify_sheet, BubbleClassification,
    ClassificationReason, ClassificationState, ClassifierConfig,
};
pub use error::{RecognitionError, Result};
pub use geometry::{
    resolve_bubble_geometry, resolve_sheet_geometry, resolve_sheet_geometry_with_config,
    BoundaryContainment, GeometryConfig, PixelRect, PixelSamplingZone, ResolvedBubbleGeometry,
    ResolvedQuestionGeometry, ResolvedSheetGeometry, ShapeSamplingGeometry, ZonePixelCounts,
    MAX_RASTER_DIMENSION,
};
pub use sampling::{
    estimate_section_background, measure_bubble, measure_sheet, measure_sheet_with_config,
    BackgroundStatus, BubbleFeatures, BubbleMeasurement, MeasurementStatus, QuestionMeasurement,
    SamplingConfig, SheetMeasurement,
};
