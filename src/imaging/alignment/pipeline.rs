//! End-to-end sheet alignment pipeline orchestration.
//!
//! Connects the modular M3 alignment subsystems (candidate detection, grouping,
//! correspondence, homography estimation, sequential validation, and perspective
//! rectification) into a deterministic pipeline.
//!
//! # Pipeline Execution Stages
//! 1. **Input & Template Validation:** Verifies dimensional sanity, safety bounds,
//!    and registration marker declarations.
//! 2. **Binarization Preprocessing (if non-binary):** Applies Otsu or adaptive Gaussian
//!    thresholding to continuous grayscale/color scans.
//! 3. **Fiducial Candidate Detection:** Extracts square candidate contours and computes
//!    subpixel centroids via spatial moments.
//! 4. **Candidate Grouping & Selection:** Streaming combinatorial search evaluating Gate 1-4
//!    geometric pruning and joint scoring $J(Q)$.
//! 5. **Semantic Correspondence:** Maps the winning 4-tuple to canonical template corners
//!    under the UprightPresumed contract.
//! 6. **Homography Estimation:** Normalized DLT with SVD and conditioning checks.
//! 7. **Sequential Validation:** Geometric, denominator, horizon-crossing, and cycle consistency
//!    validation.
//! 8. **Perspective Rectification:** Projects source image to canonical sheet coordinates.
//! 9. **Diagnostics & Telemetry:** Records per-stage latencies and registration quality indicators.

use std::fs;
use std::ops::Deref;
use std::path::PathBuf;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::candidate::{decode_candidate_id_full, resolve_candidate_identity, CandidateMapping};
use crate::cli::{BinarizationChoice, BorderChoice, InterpolationChoice};
use crate::error::{ImageError, OmniscanError};
use crate::evaluation::AssessmentEvaluation;
use crate::imaging::alignment::correspondence::{
    establish_correspondence, CanonicalCorner, OrientationResolution,
};
use crate::imaging::alignment::detector::{detect_fiducial_candidates_with_config, DetectorConfig};
use crate::imaging::alignment::error::{AlignmentError, FiducialError};
use crate::imaging::alignment::grouping::{
    select_fiducial_group_with_config, CombinationIterator, GroupingConfig, SelectedFiducialGroup,
};
use crate::imaging::alignment::homography::estimate_homography;
use crate::imaging::alignment::validation::{
    validate_and_build_transform, AlignmentQualityMetrics, AlignmentTransform,
};
use crate::imaging::buffer::{
    BinaryImage, GrayImage, ImageBuffer, PixelFormat, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXEL_BYTES,
};
use crate::imaging::opencv_adapter::{decode_image, is_supported_format, save_image};
use crate::imaging::overlay::render_debug_overlay_with_candidate;
use crate::imaging::preprocessing::{
    adaptive_gaussian_threshold, otsu_threshold, to_grayscale, AdaptiveGaussianParams,
};
use crate::imaging::rectification::{
    rectify_binary_image, rectify_image, BorderMode, InterpolationMode, RectificationConfig,
    RectificationDiagnostics, RectificationError, RectifiedImage,
};
use crate::layout::Template;
use crate::recognition::{
    analyze_sheet_responses, generate_recognition_report_with_candidate_id, ClassifierConfig,
    SheetRecognitionReport,
};

/// Strongly-typed error conditions produced during alignment pipeline execution.
#[derive(Debug, Error, PartialEq)]
pub enum AlignmentPipelineError {
    #[error("Image error: {0}")]
    Image(#[from] ImageError),

    #[error("Fiducial detection failed: {0}")]
    Fiducial(#[from] FiducialError),

    #[error("Alignment failed: {0}")]
    Alignment(#[from] AlignmentError),

    #[error("Perspective rectification failed: {0}")]
    Rectification(#[from] RectificationError),

    #[error("Invalid pipeline configuration: {0}")]
    InvalidConfig(String),
}

/// Binarization strategy applied to non-binary scans before fiducial candidate detection.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum BinarizationStrategy {
    /// Otsu global thresholding (automatic bimodal threshold).
    #[default]
    Otsu,
    /// Spatially adaptive Gaussian thresholding with custom block size and constant C.
    Adaptive(AdaptiveGaussianParams),
}

/// Consolidated configuration for the complete end-to-end alignment pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentPipelineConfig {
    /// Configuration for fiducial candidate contour filtering and subpixel localization.
    pub detector: DetectorConfig,
    /// Configuration for combinatorial grouping, geometric pruning, and joint scoring.
    pub grouping: GroupingConfig,
    /// Configuration for perspective rectification (target dimensions, interpolation, border mode).
    pub rectification: RectificationConfig,
    /// Binarization strategy applied to grayscale/color images before fiducial detection.
    pub binarization: BinarizationStrategy,
}

impl AlignmentPipelineConfig {
    /// Constructs a pipeline configuration sized from a [`Template`]'s reference dimensions,
    /// with default detector, grouping, and rectification policies.
    pub fn from_template(template: &Template) -> Result<Self, RectificationError> {
        let rectification = RectificationConfig::from_template(template)?;
        Ok(Self {
            detector: DetectorConfig::default(),
            grouping: GroupingConfig::default(),
            rectification,
            binarization: BinarizationStrategy::default(),
        })
    }

    /// Builder method to customize the detector configuration.
    #[must_use]
    pub fn with_detector(mut self, detector: DetectorConfig) -> Self {
        self.detector = detector;
        self
    }

    /// Builder method to customize the candidate grouping configuration.
    #[must_use]
    pub fn with_grouping(mut self, grouping: GroupingConfig) -> Self {
        self.grouping = grouping;
        self
    }

    /// Builder method to customize the perspective rectification configuration.
    #[must_use]
    pub fn with_rectification(mut self, rectification: RectificationConfig) -> Self {
        self.rectification = rectification;
        self
    }

    /// Builder method to customize the binarization strategy.
    #[must_use]
    pub fn with_binarization(mut self, binarization: BinarizationStrategy) -> Self {
        self.binarization = binarization;
        self
    }
}

/// Detailed microsecond latencies for each sequential stage of the alignment pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PipelineStageTimings {
    /// Stage 1: Input and template geometry validation latency in microseconds.
    pub validation_us: u64,
    /// Preprocessing binarization latency in microseconds (0 if input was already binary).
    pub binarization_us: u64,
    /// Stage 2: Contour extraction and subpixel fiducial localization latency in microseconds.
    pub detection_us: u64,
    /// Stage 3: Combinatorial grouping, geometric pruning, and joint scoring latency in microseconds.
    pub grouping_us: u64,
    /// Stage 4: Semantic correspondence and orientation resolution latency in microseconds.
    pub correspondence_us: u64,
    /// Stage 5: Normalized DLT homography estimation latency in microseconds.
    pub homography_us: u64,
    /// Stage 6: Sequential geometric and numerical validation latency in microseconds.
    pub verification_us: u64,
    /// Stage 7: Perspective rectification and canonical sheet generation latency in microseconds.
    pub rectification_us: u64,
    /// Total end-to-end execution latency in microseconds.
    pub total_us: u64,
}

/// Comprehensive telemetry and diagnostic indicators recorded during alignment pipeline execution.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineDiagnostics {
    /// Total number of fiducial candidate shapes detected in Stage 2.
    pub candidate_count: usize,
    /// Number of 4-candidate combinations evaluated during Stage 3 grouping.
    pub evaluated_group_count: usize,
    /// Joint geometric confidence score J(Q) of the selected winning group.
    pub selected_group_score: f64,
    /// Resolved page orientation status (e.g. UprightPresumed).
    pub orientation: OrientationResolution,
    /// Hartley-normalized DLT system condition number kappa(A) = sigma_1 / sigma_8.
    pub condition_number: f64,
    /// Root-mean-square solver-fit reprojection residual on the 4 fiducials in canonical pixels.
    pub fiducial_residual_rmse: f64,
    /// Dimensions of the rectified canonical sheet raster (width, height).
    pub destination_dimensions: (u32, u32),
    /// Diagnostic telemetry of the perspective rectification operation.
    pub rectification: RectificationDiagnostics,
    /// Microsecond timing breakdown across all sequential pipeline stages.
    pub stage_timings: PipelineStageTimings,
    /// Total end-to-end pipeline execution latency in microseconds.
    pub total_latency_us: u64,
}

/// Project-owned consolidated result of a successful end-to-end alignment pipeline execution.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentPipelineResult {
    /// Perspective-rectified raster image in canonical sheet dimensions.
    pub rectified_image: RectifiedImage,
    /// Validated projective transformation mapping scan pixels to canonical pixels.
    pub transform: AlignmentTransform,
    /// The winning 4-fiducial candidate group selected by the grouping engine.
    pub selected_group: SelectedFiducialGroup,
    /// Comprehensive pipeline diagnostics and stage telemetry.
    pub diagnostics: PipelineDiagnostics,
}

impl AlignmentPipelineResult {
    /// Immutable reference to the rectified raster image buffer.
    #[inline]
    pub fn image(&self) -> &ImageBuffer {
        self.rectified_image.image()
    }

    /// Immutable reference to the validated alignment transform.
    #[inline]
    pub fn transform(&self) -> &AlignmentTransform {
        &self.transform
    }

    /// Immutable reference to the selected fiducial group.
    #[inline]
    pub fn selected_group(&self) -> &SelectedFiducialGroup {
        &self.selected_group
    }

    /// Immutable reference to the registration quality metrics.
    #[inline]
    pub fn quality(&self) -> &AlignmentQualityMetrics {
        &self.transform.quality
    }

    /// Immutable reference to the rectification diagnostics.
    #[inline]
    pub fn rectification_diagnostics(&self) -> &RectificationDiagnostics {
        self.rectified_image.diagnostics()
    }

    /// Immutable reference to the pipeline execution diagnostics.
    #[inline]
    pub fn diagnostics(&self) -> &PipelineDiagnostics {
        &self.diagnostics
    }

    /// Consumes the result and yields the rectified [`ImageBuffer`].
    #[inline]
    pub fn into_image(self) -> ImageBuffer {
        self.rectified_image.into_image()
    }
}

/// Result of an alignment pipeline execution on a dedicated [`BinaryImage`].
#[derive(Debug, Clone, PartialEq)]
pub struct BinaryAlignmentPipelineResult {
    /// Perspective-rectified binary image in canonical sheet dimensions.
    pub rectified_image: BinaryImage,
    /// Validated projective transformation mapping scan pixels to canonical pixels.
    pub transform: AlignmentTransform,
    /// The winning 4-fiducial candidate group selected by the grouping engine.
    pub selected_group: SelectedFiducialGroup,
    /// Comprehensive pipeline diagnostics and stage telemetry.
    pub diagnostics: PipelineDiagnostics,
}

impl BinaryAlignmentPipelineResult {
    /// Immutable reference to the rectified binary image buffer.
    #[inline]
    pub fn image(&self) -> &BinaryImage {
        &self.rectified_image
    }

    /// Immutable reference to the validated alignment transform.
    #[inline]
    pub fn transform(&self) -> &AlignmentTransform {
        &self.transform
    }

    /// Immutable reference to the selected fiducial group.
    #[inline]
    pub fn selected_group(&self) -> &SelectedFiducialGroup {
        &self.selected_group
    }

    /// Immutable reference to the registration quality metrics.
    #[inline]
    pub fn quality(&self) -> &AlignmentQualityMetrics {
        &self.transform.quality
    }

    /// Immutable reference to the pipeline execution diagnostics.
    #[inline]
    pub fn diagnostics(&self) -> &PipelineDiagnostics {
        &self.diagnostics
    }

    /// Consumes the result and yields the rectified [`BinaryImage`].
    #[inline]
    pub fn into_image(self) -> BinaryImage {
        self.rectified_image
    }
}

/// Validates input dimensions, template reference layout, and marker declarations.
fn validate_pipeline_inputs(
    scan_width: u32,
    scan_height: u32,
    template: &Template,
    config: &AlignmentPipelineConfig,
) -> Result<(), AlignmentPipelineError> {
    // 1. Scan image dimensions
    if scan_width == 0 || scan_height == 0 {
        return Err(AlignmentPipelineError::Image(
            ImageError::InvalidDimensions {
                width: scan_width,
                height: scan_height,
                max: MAX_IMAGE_DIMENSION,
            },
        ));
    }
    if scan_width > MAX_IMAGE_DIMENSION || scan_height > MAX_IMAGE_DIMENSION {
        return Err(AlignmentPipelineError::Image(
            ImageError::InvalidDimensions {
                width: scan_width,
                height: scan_height,
                max: MAX_IMAGE_DIMENSION,
            },
        ));
    }

    // 2. Scan image allocation safety
    let total_pixels = (scan_width as usize)
        .checked_mul(scan_height as usize)
        .ok_or(ImageError::DimensionOverflow {
            width: scan_width,
            height: scan_height,
            channels: 1,
        })?;
    if total_pixels > MAX_IMAGE_PIXEL_BYTES {
        return Err(AlignmentPipelineError::Image(
            ImageError::AllocationTooLarge {
                bytes: total_pixels,
                max: MAX_IMAGE_PIXEL_BYTES,
            },
        ));
    }

    // 3. Template reference dimensions
    let ref_w = template.page.reference_width;
    let ref_h = template.page.reference_height;
    if ref_w == 0 || ref_h == 0 || ref_w > MAX_IMAGE_DIMENSION || ref_h > MAX_IMAGE_DIMENSION {
        return Err(AlignmentPipelineError::InvalidConfig(format!(
            "Template reference dimensions {ref_w}x{ref_h} are invalid"
        )));
    }

    // 4. Template fiducial marker declarations
    let required_markers = [
        CanonicalCorner::TopLeft.id(),
        CanonicalCorner::TopRight.id(),
        CanonicalCorner::BottomRight.id(),
        CanonicalCorner::BottomLeft.id(),
    ];
    for req in &required_markers {
        if !template
            .registration
            .markers
            .iter()
            .any(|m| m.id.as_str() == *req)
        {
            return Err(AlignmentPipelineError::Alignment(
                AlignmentError::InvalidTemplateRegistration(format!(
                    "Template missing required registration marker '{req}'"
                )),
            ));
        }
    }

    // 5. Grouping configuration parameters
    config
        .grouping
        .validate()
        .map_err(AlignmentPipelineError::Alignment)?;

    Ok(())
}

/// Executes the core alignment pipeline on a pre-existing binary scan representation.
///
/// Returns the selected fiducial group, validated projective transform,
/// candidate counts, and partial stage timings (stages 1 through 6).
fn execute_alignment_core(
    binary: &BinaryImage,
    scan_dimensions: (u32, u32),
    template: &Template,
    config: &AlignmentPipelineConfig,
    validation_latency_us: u64,
    binarization_latency_us: u64,
) -> Result<
    (
        SelectedFiducialGroup,
        AlignmentTransform,
        usize,
        usize,
        PipelineStageTimings,
    ),
    AlignmentPipelineError,
> {
    let (scan_width, scan_height) = scan_dimensions;

    // Stage 2: Candidate Detection
    let start_detect = Instant::now();
    let candidates = detect_fiducial_candidates_with_config(binary, &config.detector)?;
    let detection_us = start_detect.elapsed().as_micros() as u64;

    let candidate_count = candidates.len();
    if candidate_count < 4 {
        return Err(AlignmentPipelineError::Alignment(
            AlignmentError::InsufficientCandidates {
                found: candidate_count,
            },
        ));
    }
    if candidate_count > config.grouping.max_candidates {
        return Err(AlignmentPipelineError::Alignment(
            AlignmentError::ExcessiveCandidates {
                found: candidate_count,
                max: config.grouping.max_candidates,
            },
        ));
    }

    // Stage 3: Candidate Grouping & Selection
    let start_group = Instant::now();
    let evaluated_group_count = CombinationIterator::total_combinations(candidate_count);
    let selected_group =
        select_fiducial_group_with_config(&candidates, scan_width, scan_height, &config.grouping)?;
    let grouping_us = start_group.elapsed().as_micros() as u64;

    // Stage 4: Semantic Correspondence
    let start_corr = Instant::now();
    let ordered_pts = [
        selected_group.candidates[0].center,
        selected_group.candidates[1].center,
        selected_group.candidates[2].center,
        selected_group.candidates[3].center,
    ];
    let correspondence = establish_correspondence(&ordered_pts, template)?;
    let correspondence_us = start_corr.elapsed().as_micros() as u64;

    // Stage 5: Homography Estimation
    let start_homography = Instant::now();
    let homography = estimate_homography(&correspondence.point_pairs())?;
    let homography_us = start_homography.elapsed().as_micros() as u64;

    // Stage 6: Sequential Validation
    let start_verify = Instant::now();
    let transform = validate_and_build_transform(
        homography,
        correspondence,
        selected_group.score,
        (scan_width, scan_height),
        (
            template.page.reference_width,
            template.page.reference_height,
        ),
    )?;
    let verification_us = start_verify.elapsed().as_micros() as u64;

    let timings = PipelineStageTimings {
        validation_us: validation_latency_us,
        binarization_us: binarization_latency_us,
        detection_us,
        grouping_us,
        correspondence_us,
        homography_us,
        verification_us,
        rectification_us: 0,
        total_us: 0,
    };

    Ok((
        selected_group,
        transform,
        candidate_count,
        evaluated_group_count,
        timings,
    ))
}

/// Executes the end-to-end alignment and perspective rectification pipeline on an [`ImageBuffer`].
///
/// Binarizes the input raster using `config.binarization` (if non-binary), extracts and groups
/// fiducial markers, estimates and validates the homography, and rectifies the source image
/// into canonical coordinates.
///
/// The input `source` remains completely unmodified.
///
/// # Errors
/// Returns an [`AlignmentPipelineError`] if:
/// - Source or template dimensions are zero or exceed safety limits.
/// - Fewer than 4 fiducial candidates are detected.
/// - Candidate grouping fails Gate 1-4 or minimum score $J_{min}$.
/// - Competing candidate groups produce ambiguous scoring.
/// - Page orientation is landscape or ambiguous.
/// - Homography is singular, ill-conditioned, or invalid.
/// - Rectification destination bounds or allocation exceeds limits.
pub fn align_and_rectify(
    source: &ImageBuffer,
    template: &Template,
    config: &AlignmentPipelineConfig,
) -> Result<AlignmentPipelineResult, AlignmentPipelineError> {
    let total_start = Instant::now();

    // Stage 1: Input Validation
    let val_start = Instant::now();
    validate_pipeline_inputs(source.width(), source.height(), template, config)?;
    let validation_us = val_start.elapsed().as_micros() as u64;

    // Stage 2: Binarization Preprocessing
    let bin_start = Instant::now();
    let gray_image = match source.format() {
        PixelFormat::Gray8 => {
            GrayImage::new(source.width(), source.height(), source.as_slice().to_vec())
                .map_err(|e| ImageError::PreprocessingFailed(e.to_string()))?
        }
        PixelFormat::Rgb8 | PixelFormat::Bgr8 => to_grayscale(source)?,
    };

    let binary = match config.binarization {
        BinarizationStrategy::Otsu => otsu_threshold(&gray_image)?,
        BinarizationStrategy::Adaptive(params) => {
            adaptive_gaussian_threshold(&gray_image, &params)?
        }
    };
    let binarization_us = bin_start.elapsed().as_micros() as u64;

    // Execute Stages 2 through 6
    let (selected_group, transform, candidate_count, evaluated_group_count, mut timings) =
        execute_alignment_core(
            &binary,
            (source.width(), source.height()),
            template,
            config,
            validation_us,
            binarization_us,
        )?;

    // Stage 7: Perspective Rectification
    let rect_start = Instant::now();
    let rectified_image = rectify_image(source, &transform, &config.rectification)?;
    let rectification_us = rect_start.elapsed().as_micros() as u64;

    timings.rectification_us = rectification_us;
    timings.total_us = total_start.elapsed().as_micros() as u64;

    let diagnostics = PipelineDiagnostics {
        candidate_count,
        evaluated_group_count,
        selected_group_score: selected_group.score,
        orientation: transform.orientation,
        condition_number: transform.quality.condition_number,
        fiducial_residual_rmse: transform.quality.fiducial_residual_rmse,
        destination_dimensions: (
            config.rectification.destination_width,
            config.rectification.destination_height,
        ),
        rectification: rectified_image.diagnostics.clone(),
        stage_timings: timings,
        total_latency_us: timings.total_us,
    };

    Ok(AlignmentPipelineResult {
        rectified_image,
        transform,
        selected_group,
        diagnostics,
    })
}

/// Executes alignment and rectification on an [`ImageBuffer`] using a precomputed [`BinaryImage`].
///
/// Bypasses the binarization preprocessing step, using `binary` directly for fiducial candidate
/// detection while rectifying `source`.
pub fn align_and_rectify_with_binary(
    source: &ImageBuffer,
    binary: &BinaryImage,
    template: &Template,
    config: &AlignmentPipelineConfig,
) -> Result<AlignmentPipelineResult, AlignmentPipelineError> {
    let total_start = Instant::now();

    // Stage 1: Input Validation
    let val_start = Instant::now();
    validate_pipeline_inputs(source.width(), source.height(), template, config)?;
    if binary.width() != source.width() || binary.height() != source.height() {
        return Err(AlignmentPipelineError::InvalidConfig(format!(
            "Binary image dimensions {}x{} do not match source dimensions {}x{}",
            binary.width(),
            binary.height(),
            source.width(),
            source.height()
        )));
    }
    let validation_us = val_start.elapsed().as_micros() as u64;

    // Execute Stages 2 through 6
    let (selected_group, transform, candidate_count, evaluated_group_count, mut timings) =
        execute_alignment_core(
            binary,
            (source.width(), source.height()),
            template,
            config,
            validation_us,
            0,
        )?;

    // Stage 7: Perspective Rectification
    let rect_start = Instant::now();
    let rectified_image = rectify_image(source, &transform, &config.rectification)?;
    let rectification_us = rect_start.elapsed().as_micros() as u64;

    timings.rectification_us = rectification_us;
    timings.total_us = total_start.elapsed().as_micros() as u64;

    let diagnostics = PipelineDiagnostics {
        candidate_count,
        evaluated_group_count,
        selected_group_score: selected_group.score,
        orientation: transform.orientation,
        condition_number: transform.quality.condition_number,
        fiducial_residual_rmse: transform.quality.fiducial_residual_rmse,
        destination_dimensions: (
            config.rectification.destination_width,
            config.rectification.destination_height,
        ),
        rectification: rectified_image.diagnostics.clone(),
        stage_timings: timings,
        total_latency_us: timings.total_us,
    };

    Ok(AlignmentPipelineResult {
        rectified_image,
        transform,
        selected_group,
        diagnostics,
    })
}

/// Executes the alignment and perspective rectification pipeline on a dedicated [`BinaryImage`].
///
/// Directly detects fiducials on `source` and produces a rectified canonical [`BinaryImage`],
/// avoiding any conversions to `ImageBuffer`.
pub fn align_and_rectify_binary(
    source: &BinaryImage,
    template: &Template,
    config: &AlignmentPipelineConfig,
) -> Result<BinaryAlignmentPipelineResult, AlignmentPipelineError> {
    let total_start = Instant::now();

    // Stage 1: Input Validation
    let val_start = Instant::now();
    validate_pipeline_inputs(source.width(), source.height(), template, config)?;
    let validation_us = val_start.elapsed().as_micros() as u64;

    // Execute Stages 2 through 6
    let (selected_group, transform, candidate_count, evaluated_group_count, mut timings) =
        execute_alignment_core(
            source,
            (source.width(), source.height()),
            template,
            config,
            validation_us,
            0,
        )?;

    // Stage 7: Binary Perspective Rectification
    let rect_start = Instant::now();
    let (rectified_image, rect_diag) =
        rectify_binary_image(source, &transform, &config.rectification)?;
    let rectification_us = rect_start.elapsed().as_micros() as u64;

    timings.rectification_us = rectification_us;
    timings.total_us = total_start.elapsed().as_micros() as u64;

    let diagnostics = PipelineDiagnostics {
        candidate_count,
        evaluated_group_count,
        selected_group_score: selected_group.score,
        orientation: transform.orientation,
        condition_number: transform.quality.condition_number,
        fiducial_residual_rmse: transform.quality.fiducial_residual_rmse,
        destination_dimensions: (
            config.rectification.destination_width,
            config.rectification.destination_height,
        ),
        rectification: rect_diag,
        stage_timings: timings,
        total_latency_us: timings.total_us,
    };

    Ok(BinaryAlignmentPipelineResult {
        rectified_image,
        transform,
        selected_group,
        diagnostics,
    })
}

// ============================================================================
// CLI Process Alignment Integration & Diagnostics Serialization
// ============================================================================

/// Current schema version string for sheet alignment diagnostics reports.
pub const ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION: &str = "omniscan-alignment-diagnostics-v1";

/// Structured diagnostic telemetry record for an end-to-end sheet alignment run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessAlignmentDiagnostics {
    /// Schema version for schema verification and forward/backward compatibility.
    pub schema_version: String,
    /// Path or reference to the ingested input scan image.
    pub input_image_path: String,
    /// Unique template identifier declared in the validated template.
    pub template_id: String,
    /// Path to the template configuration JSON file.
    pub template_path: String,
    /// Path where the rectified canonical image was written.
    pub rectified_image_path: Option<String>,
    /// Processing outcome status: "success" or "failure".
    pub outcome: String,
    /// Source scan image dimensions (width, height).
    pub source_dimensions: (u32, u32),
    /// Destination canonical sheet dimensions (width, height).
    pub destination_dimensions: (u32, u32),
    /// Total number of fiducial candidate shapes detected in Stage 2.
    pub candidate_count: usize,
    /// Total number of 4-candidate combinations evaluated during Stage 3 grouping.
    pub evaluated_group_count: usize,
    /// Joint geometric confidence score J(Q) of the selected winning group.
    pub selected_group_score: f64,
    /// Resolved page orientation status (e.g. "UprightPresumed").
    pub orientation_resolution: String,
    /// Hartley-normalized DLT system condition number kappa(A) = sigma_1 / sigma_8.
    pub condition_number: f64,
    /// Solver reprojection residual RMSE on the 4 fiducials in canonical pixels.
    pub fiducial_residual_rmse: f64,
    /// Minimum Euclidean distance in scan pixels from physical sheet boundary to vanishing horizon.
    pub min_sheet_vanishing_distance_px: f64,
    /// Minimum signed Euclidean distance from outer scan frame corners to vanishing horizon.
    pub min_scan_corner_vanishing_distance_px: f64,
    /// Whether the projective vanishing horizon intersects the scanner margin.
    pub horizon_crosses_scan_margin: bool,
    /// Whether projected physical page corners extend outside the source scan frame.
    pub page_corners_outside_scan: bool,
    /// Number of canonical corners mapped outside the source scan frame during warp.
    pub out_of_bounds_corners: usize,
    /// Whether any part of the canonical sheet boundary extends beyond the source scan frame.
    pub sheet_extends_outside_source: bool,
    /// Interpolation algorithm used for perspective rectification.
    pub interpolation_mode: String,
    /// Border fill mode used for perspective rectification.
    pub border_mode: String,
    /// Microsecond timing breakdown across all sequential pipeline stages.
    pub stage_timings: PipelineStageTimings,
    /// Total processing latency in microseconds.
    pub total_latency_us: u64,
    /// Total processing latency in milliseconds.
    pub total_latency_ms: f64,
}

/// Complete execution report returned by the CLI process workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessCommandResult {
    /// Telemetry and registration quality record from the alignment stage.
    pub alignment: ProcessAlignmentDiagnostics,
    /// Detailed question-level responses and diagnostics (None if 0 questions in template or recognition not triggered).
    pub recognition: Option<SheetRecognitionReport>,
    /// Path where the recognition results JSON was written (if generated).
    pub results_path: Option<String>,
    /// Path where the visual debug overlay image was written (if generated).
    pub overlay_path: Option<String>,
    /// Assessment evaluation result against answer key (None if answer key was not supplied).
    pub evaluation: Option<AssessmentEvaluation>,
    /// Path where the evaluation report JSON was written (if generated).
    pub evaluation_path: Option<String>,
}

impl Deref for ProcessCommandResult {
    type Target = ProcessAlignmentDiagnostics;

    fn deref(&self) -> &Self::Target {
        &self.alignment
    }
}

/// Configuration parameters for the CLI `process` command execution.
#[derive(Debug, Clone)]
pub struct ProcessCommandConfig {
    pub image_path: PathBuf,
    pub template_path: PathBuf,
    pub output_dir: Option<PathBuf>,
    pub rectified_output: Option<PathBuf>,
    pub diagnostics_output: Option<PathBuf>,
    pub results_output: Option<PathBuf>,
    pub overlay_output: Option<PathBuf>,
    pub binarization: BinarizationChoice,
    pub interpolation: InterpolationChoice,
    pub border_mode: BorderChoice,
    pub answer_key: Option<PathBuf>,
    pub allow_partial_key: bool,
    pub evaluation_output: Option<PathBuf>,
    pub overwrite: bool,
    pub candidate_mapping: Option<PathBuf>,
}

/// Executes the end-to-end alignment and recognition workflow from CLI configuration.
///
/// 1. Validates input and output file paths.
/// 2. Loads and validates the template.
/// 3. Decodes the source scan image.
/// 4. Builds alignment and rectification configurations.
/// 5. Executes the complete alignment pipeline.
/// 6. Encodes and writes the rectified image (if requested).
/// 7. Serializes the structured JSON diagnostics record (if requested).
/// 8. Executes M4 recognition and renders debug overlay if requested.
///
/// # Errors
/// Returns an [`OmniscanError`] if any validation, decode, alignment, or I/O step fails.
pub fn execute_process_command(
    config: &ProcessCommandConfig,
) -> Result<ProcessCommandResult, OmniscanError> {
    // 1. Validate template path & load template
    if !config.template_path.exists() {
        return Err(OmniscanError::Template(format!(
            "Template file not found: '{}'",
            config.template_path.display()
        )));
    }
    let template = Template::from_file(&config.template_path)?;

    // 2. Load and validate candidate mapping, then validate candidate-grid availability
    let candidate_mapping = match &config.candidate_mapping {
        Some(mapping_path) => {
            let mapping = CandidateMapping::from_path(mapping_path).map_err(|e| {
                OmniscanError::Config(format!(
                    "Failed to load candidate mapping from '{}': {e}",
                    mapping_path.display()
                ))
            })?;
            if template.candidate_id.is_none() {
                return Err(OmniscanError::Config(format!(
                    "Candidate mapping '{}' was supplied, but template '{}' does not define a candidate ID layout",
                    mapping_path.display(),
                    template.template_id
                )));
            }
            Some(mapping)
        }
        None => None,
    };

    // 2b. Early answer-key validation (fail-fast before image decoding per ADR-013)
    let answer_key_opt = if let Some(ref key_path) = config.answer_key {
        let key = crate::cli::load_answer_key(key_path, Some(&template.template_id))?;
        let validation_opts = crate::evaluation::ValidationOptions {
            require_all_questions: !config.allow_partial_key,
            strict_template_id: true,
            allow_alternative_keys: false,
        };
        key.validate_against_template(&template, &validation_opts)?;
        Some(key)
    } else {
        None
    };

    // 3. Validate input image path
    if !config.image_path.exists() {
        return Err(ImageError::FileNotFound {
            path: config.image_path.display().to_string(),
        }
        .into());
    }
    if !config.image_path.is_file() {
        return Err(ImageError::IoError {
            path: config.image_path.display().to_string(),
            message: "Input image path is not a regular file".to_string(),
        }
        .into());
    }
    if !is_supported_format(&config.image_path) {
        let ext = config
            .image_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("<none>")
            .to_string();
        return Err(ImageError::UnsupportedFormat {
            path: config.image_path.display().to_string(),
            format: ext,
        }
        .into());
    }

    // 3. Resolve output destinations
    if config.output_dir.is_none()
        && config.rectified_output.is_none()
        && config.diagnostics_output.is_none()
        && config.results_output.is_none()
        && config.overlay_output.is_none()
        && config.evaluation_output.is_none()
    {
        return Err(OmniscanError::Config(
            "Missing output location: please provide --output <DIR> or --rectified-output <FILE> / --diagnostics-output <FILE>".to_string(),
        ));
    }

    if let Some(ref out_dir) = config.output_dir {
        if out_dir.exists() && !out_dir.is_dir() {
            return Err(OmniscanError::Config(format!(
                "Output destination '{}' exists but is not a directory",
                out_dir.display()
            )));
        }
        fs::create_dir_all(out_dir).map_err(|e| ImageError::IoError {
            path: out_dir.display().to_string(),
            message: format!("Failed to create output directory: {e}"),
        })?;
    }

    let rectified_path: Option<PathBuf> = match (&config.rectified_output, &config.output_dir) {
        (Some(r), _) => Some(r.clone()),
        (None, Some(out_dir)) => Some(out_dir.join("rectified.png")),
        (None, None) => config.diagnostics_output.as_ref().map(|d| {
            d.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.join("rectified.png"))
                .unwrap_or_else(|| PathBuf::from("rectified.png"))
        }),
    };

    let diagnostics_path: Option<PathBuf> = match (&config.diagnostics_output, &config.output_dir) {
        (Some(d), _) => Some(d.clone()),
        (None, Some(out_dir)) => Some(out_dir.join("diagnostics.json")),
        (None, None) => config.rectified_output.as_ref().map(|r| {
            r.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.join("diagnostics.json"))
                .unwrap_or_else(|| PathBuf::from("diagnostics.json"))
        }),
    };

    let results_path: Option<PathBuf> = match (&config.results_output, &config.output_dir) {
        (Some(r), _) => Some(r.clone()),
        (None, Some(out_dir))
            if template.total_questions() > 0 || template.candidate_id.is_some() =>
        {
            Some(out_dir.join("results.json"))
        }
        _ => None,
    };

    let overlay_path: Option<PathBuf> = match (&config.overlay_output, &config.output_dir) {
        (Some(o), _) => Some(o.clone()),
        (None, Some(out_dir))
            if template.total_questions() > 0 || template.candidate_id.is_some() =>
        {
            Some(out_dir.join("overlay.png"))
        }
        _ => None,
    };

    let evaluation_path: Option<PathBuf> = match (
        &config.evaluation_output,
        &config.output_dir,
        &config.answer_key,
    ) {
        (Some(e), _, _) => Some(e.clone()),
        (None, Some(out_dir), Some(_))
            if template.total_questions() > 0 || template.candidate_id.is_some() =>
        {
            Some(out_dir.join("evaluation.json"))
        }
        _ => None,
    };

    // Validate rectified image output format if specified
    if let Some(ref rp) = rectified_path {
        if !is_supported_format(rp) {
            let ext = rp
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("<none>")
                .to_string();
            return Err(ImageError::UnsupportedFormat {
                path: rp.display().to_string(),
                format: ext,
            }
            .into());
        }
    }

    // Validate diagnostics output format (.json) if specified
    if let Some(ref dp) = diagnostics_path {
        let diag_ext = dp
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        if diag_ext != Some("json".to_string()) {
            return Err(OmniscanError::Config(format!(
                "Diagnostics output file '{}' must have a .json extension",
                dp.display()
            )));
        }
    }

    // Validate results output format (.json) if specified
    if let Some(ref resp) = results_path {
        let res_ext = resp
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        if res_ext != Some("json".to_string()) {
            return Err(OmniscanError::Config(format!(
                "Results output file '{}' must have a .json extension",
                resp.display()
            )));
        }
    }

    // Validate overlay output format if specified
    if let Some(ref ovp) = overlay_path {
        if !is_supported_format(ovp) {
            let ext = ovp
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("<none>")
                .to_string();
            return Err(ImageError::UnsupportedFormat {
                path: ovp.display().to_string(),
                format: ext,
            }
            .into());
        }
    }

    // Ensure output parent directories exist
    let all_paths: [&Option<PathBuf>; 5] = [
        &rectified_path,
        &diagnostics_path,
        &results_path,
        &overlay_path,
        &evaluation_path,
    ];
    for p in all_paths.into_iter().flatten() {
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| ImageError::IoError {
                    path: parent.display().to_string(),
                    message: format!(
                        "Failed to create parent directory for '{}': {e}",
                        p.display()
                    ),
                })?;
            }
        }
    }

    // 4. Protection against overwriting inputs or candidate mapping / answer key (even with --overwrite)
    let paths_conflict = |p1: &PathBuf, p2: &PathBuf| -> bool {
        if p1 == p2 {
            return true;
        }
        if let (Ok(c1), Ok(c2)) = (p1.canonicalize(), p2.canonicalize()) {
            return c1 == c2;
        }
        if let (Ok(c1), Some(p2_parent)) = (p1.canonicalize(), p2.parent()) {
            if let Ok(c2_parent) = p2_parent.canonicalize() {
                if let (Some(f1), Some(f2)) = (p1.file_name(), p2.file_name()) {
                    if c1.parent() == Some(&c2_parent)
                        && f1
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&f2.to_string_lossy())
                    {
                        return true;
                    }
                }
            }
        }
        false
    };

    if let Some(ref rp) = rectified_path {
        if paths_conflict(&config.image_path, rp) {
            return Err(OmniscanError::Config(format!(
                "Refusing to overwrite input image '{}' with rectified output",
                config.image_path.display()
            )));
        }
    }
    if let Some(ref dp) = diagnostics_path {
        if paths_conflict(&config.image_path, dp) {
            return Err(OmniscanError::Config(format!(
                "Refusing to overwrite input image '{}' with diagnostics output",
                config.image_path.display()
            )));
        }
    }
    if let Some(ref resp) = results_path {
        if paths_conflict(&config.image_path, resp) {
            return Err(OmniscanError::Config(format!(
                "Refusing to overwrite input image '{}' with results output",
                config.image_path.display()
            )));
        }
    }
    if let Some(ref ovp) = overlay_path {
        if paths_conflict(&config.image_path, ovp) {
            return Err(OmniscanError::Config(format!(
                "Refusing to overwrite input image '{}' with overlay output",
                config.image_path.display()
            )));
        }
    }
    if let Some(ref ep) = evaluation_path {
        if paths_conflict(&config.image_path, ep) {
            return Err(OmniscanError::Config(format!(
                "Refusing to overwrite input image '{}' with evaluation output",
                config.image_path.display()
            )));
        }
    }

    if let Some(ref map_path) = config.candidate_mapping {
        if let Some(ref rp) = rectified_path {
            if paths_conflict(map_path, rp) {
                return Err(OmniscanError::Config(format!(
                    "Refusing to overwrite candidate mapping file '{}' with rectified output",
                    map_path.display()
                )));
            }
        }
        if let Some(ref dp) = diagnostics_path {
            if paths_conflict(map_path, dp) {
                return Err(OmniscanError::Config(format!(
                    "Refusing to overwrite candidate mapping file '{}' with diagnostics output",
                    map_path.display()
                )));
            }
        }
        if let Some(ref resp) = results_path {
            if paths_conflict(map_path, resp) {
                return Err(OmniscanError::Config(format!(
                    "Refusing to overwrite candidate mapping file '{}' with results output",
                    map_path.display()
                )));
            }
        }
        if let Some(ref ovp) = overlay_path {
            if paths_conflict(map_path, ovp) {
                return Err(OmniscanError::Config(format!(
                    "Refusing to overwrite candidate mapping file '{}' with overlay output",
                    map_path.display()
                )));
            }
        }
        if let Some(ref ep) = evaluation_path {
            if paths_conflict(map_path, ep) {
                return Err(OmniscanError::Config(format!(
                    "Refusing to overwrite candidate mapping file '{}' with evaluation output",
                    map_path.display()
                )));
            }
        }
    }

    if let Some(ref key_path) = config.answer_key {
        for (out_name, out_opt) in [
            ("rectified output", &rectified_path),
            ("diagnostics output", &diagnostics_path),
            ("results output", &results_path),
            ("overlay output", &overlay_path),
            ("evaluation output", &evaluation_path),
        ] {
            if let Some(out_p) = out_opt {
                if paths_conflict(key_path, out_p) {
                    return Err(OmniscanError::Config(format!(
                        "Refusing to overwrite answer key '{}' with {out_name}",
                        key_path.display()
                    )));
                }
            }
        }
    }

    // 5. Overwrite protection
    if !config.overwrite {
        for p in all_paths.into_iter().flatten() {
            if p.exists() {
                return Err(OmniscanError::Config(format!(
                    "Output file '{}' already exists. Use --overwrite to overwrite.",
                    p.display()
                )));
            }
        }
    }

    // 6. Decode input scan
    let source_image = decode_image(&config.image_path)?;

    // 7. Configure alignment pipeline
    let binarization = match config.binarization {
        BinarizationChoice::Otsu => BinarizationStrategy::Otsu,
        BinarizationChoice::Adaptive => {
            BinarizationStrategy::Adaptive(AdaptiveGaussianParams::default())
        }
    };
    let interpolation = match config.interpolation {
        InterpolationChoice::Nearest => InterpolationMode::Nearest,
        InterpolationChoice::Bilinear => InterpolationMode::Bilinear,
        InterpolationChoice::Bicubic => InterpolationMode::Bicubic,
    };
    let border_mode = match config.border_mode {
        BorderChoice::White => BorderMode::Constant(255),
        BorderChoice::Replicate => BorderMode::Replicate,
    };

    let rect_config = RectificationConfig::from_template(&template)?
        .with_interpolation(interpolation)
        .with_border_mode(border_mode);

    let pipeline_config = AlignmentPipelineConfig::from_template(&template)?
        .with_binarization(binarization)
        .with_rectification(rect_config);

    // 8. Execute pipeline
    let result = align_and_rectify(&source_image, &template, &pipeline_config)
        .map_err(OmniscanError::from)?;

    // 9. Encode and write rectified image if path resolved
    if let Some(ref rp) = rectified_path {
        save_image(rp, result.rectified_image.image())?;
    }

    // 10. Assemble and write diagnostics report if path resolved
    let total_us = result.diagnostics.total_latency_us;
    let diagnostics_report = ProcessAlignmentDiagnostics {
        schema_version: ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION.to_string(),
        input_image_path: config.image_path.display().to_string(),
        template_id: template.template_id.clone(),
        template_path: config.template_path.display().to_string(),
        rectified_image_path: rectified_path.as_ref().map(|p| p.display().to_string()),
        outcome: "success".to_string(),
        source_dimensions: result.diagnostics.rectification.source_size,
        destination_dimensions: result.diagnostics.destination_dimensions,
        candidate_count: result.diagnostics.candidate_count,
        evaluated_group_count: result.diagnostics.evaluated_group_count,
        selected_group_score: result.diagnostics.selected_group_score,
        orientation_resolution: format!("{:?}", result.diagnostics.orientation),
        condition_number: result.diagnostics.condition_number,
        fiducial_residual_rmse: result.diagnostics.fiducial_residual_rmse,
        min_sheet_vanishing_distance_px: result.transform.quality.min_sheet_vanishing_distance_px,
        min_scan_corner_vanishing_distance_px: result
            .transform
            .quality
            .min_scan_corner_vanishing_distance_px,
        horizon_crosses_scan_margin: result.transform.quality.horizon_crosses_scan_margin,
        page_corners_outside_scan: result.transform.quality.page_corners_outside_scan,
        out_of_bounds_corners: result.diagnostics.rectification.out_of_bounds_corners,
        sheet_extends_outside_source: result
            .diagnostics
            .rectification
            .sheet_extends_outside_source,
        interpolation_mode: format!("{:?}", result.diagnostics.rectification.interpolation),
        border_mode: format!("{:?}", result.diagnostics.rectification.border_mode),
        stage_timings: result.diagnostics.stage_timings,
        total_latency_us: total_us,
        total_latency_ms: (total_us as f64) / 1000.0,
    };

    if let Some(ref dp) = diagnostics_path {
        let json_bytes = serde_json::to_string_pretty(&diagnostics_report).map_err(|e| {
            OmniscanError::Config(format!("Failed to serialize diagnostics JSON: {e}"))
        })?;

        if let Err(e) = fs::write(dp, json_bytes) {
            if let Some(ref rp) = rectified_path {
                let _ = fs::remove_file(rp);
            }
            return Err(ImageError::IoError {
                path: dp.display().to_string(),
                message: format!("Failed to write diagnostics JSON: {e}"),
            }
            .into());
        }
    }

    // 11. Execute recognition pipeline if template contains questions or candidate ID, and results/overlay are requested
    let (recognition_report, results_str, overlay_str, eval_res, eval_str) = if (template
        .total_questions()
        > 0
        || template.candidate_id.is_some())
        && (results_path.is_some() || overlay_path.is_some())
    {
        let canonical_image = result.rectified_image.image();
        let gray_canonical = match canonical_image.format() {
            PixelFormat::Gray8 => GrayImage::new(
                canonical_image.width(),
                canonical_image.height(),
                canonical_image.as_slice().to_vec(),
            )
            .map_err(|e| OmniscanError::from(ImageError::PreprocessingFailed(e.to_string())))?,
            PixelFormat::Rgb8 | PixelFormat::Bgr8 => to_grayscale(canonical_image)?,
        };

        let binary_canonical = otsu_threshold(&gray_canonical)?;

        let recog_result = analyze_sheet_responses(&gray_canonical, &binary_canonical, &template)
            .map_err(OmniscanError::from)?;

        let mut timings = recog_result.stage_timings;

        // Candidate ID decoding and identity resolution (M5)
        let (candidate_id_decoding, candidate_identity, candidate_decoding_result) =
            if let Some(ref cand_m) = recog_result.measurement.candidate_id {
                let agg_start = Instant::now();
                let full_decoding = decode_candidate_id_full(cand_m, &ClassifierConfig::default())?;
                let identity =
                    resolve_candidate_identity(&full_decoding.decoded, candidate_mapping.as_ref());
                let agg_us = agg_start.elapsed().as_micros() as u64;
                timings.aggregation_us += agg_us;
                timings.total_recognition_us += agg_us;

                (
                    Some(full_decoding.decoded.clone()),
                    Some(identity),
                    Some(full_decoding),
                )
            } else {
                (None, None, None)
            };

        let ov_written = if let Some(ref ovp) = overlay_path {
            let ov_start = Instant::now();
            let overlay_buf = render_debug_overlay_with_candidate(
                canonical_image,
                &recog_result.geometry,
                &recog_result.responses,
                candidate_decoding_result.as_ref(),
            )?;
            let ov_us = ov_start.elapsed().as_micros() as u64;
            timings.overlay_rendering_us = ov_us;
            timings.total_recognition_us += ov_us;

            save_image(ovp, &overlay_buf)?;
            Some(ovp.display().to_string())
        } else {
            None
        };

        let report = generate_recognition_report_with_candidate_id(
            &template.template_id,
            &config.image_path.display().to_string(),
            &recog_result.responses,
            timings,
            candidate_id_decoding,
            candidate_identity,
        );

        let (final_report, eval_res, eval_written) = if let Some(ref key) = answer_key_opt {
            let assessment_eval = crate::evaluation::evaluate_recognition_report(&report, key)?;
            let written_str = if let Some(ref ep) = evaluation_path {
                let json = serde_json::to_string_pretty(&assessment_eval).map_err(|e| {
                    OmniscanError::Config(format!(
                        "Failed to serialize evaluation report JSON: {e}"
                    ))
                })?;
                fs::write(ep, json).map_err(|e| ImageError::IoError {
                    path: ep.display().to_string(),
                    message: format!("Failed to write evaluation report JSON: {e}"),
                })?;
                Some(ep.display().to_string())
            } else {
                None
            };
            (
                report.with_evaluation(assessment_eval.clone()),
                Some(assessment_eval),
                written_str,
            )
        } else {
            (report, None, None)
        };

        let res_written = if let Some(ref resp) = results_path {
            let json = final_report.to_json_pretty().map_err(|e| {
                OmniscanError::Config(format!("Failed to serialize recognition JSON: {e}"))
            })?;
            fs::write(resp, json).map_err(|e| ImageError::IoError {
                path: resp.display().to_string(),
                message: format!("Failed to write recognition results JSON: {e}"),
            })?;
            Some(resp.display().to_string())
        } else {
            None
        };

        (
            Some(final_report),
            res_written,
            ov_written,
            eval_res,
            eval_written,
        )
    } else {
        (None, None, None, None, None)
    };

    Ok(ProcessCommandResult {
        alignment: diagnostics_report,
        recognition: recognition_report,
        results_path: results_str,
        overlay_path: overlay_str,
        evaluation: eval_res,
        evaluation_path: eval_str,
    })
}
