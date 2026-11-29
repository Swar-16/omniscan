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

use std::time::Instant;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ImageError;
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
use crate::imaging::preprocessing::{
    adaptive_gaussian_threshold, otsu_threshold, to_grayscale, AdaptiveGaussianParams,
};
use crate::imaging::rectification::{
    rectify_binary_image, rectify_image, RectificationConfig, RectificationDiagnostics,
    RectificationError, RectifiedImage,
};
use crate::layout::Template;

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
