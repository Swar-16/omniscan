//! Perspective rectification engine and canonical sheet generation.
//!
//! Applies a validated [`AlignmentTransform`] to transform a raw, perspective-distorted
//! scan image into a project-owned, canonical examination sheet raster.
//!
//! # Coordinate Convention & Sampling Behavior
//! In accordance with the OMNISCAN domain contracts (ADR-002, ADR-005):
//! - **Pixel Centers:** Integer coordinate `(x, y)` denotes the exact physical center of pixel `(x, y)`.
//! - **Continuous Extent:** An image of dimension $W \times H$ spans the continuous bounding box
//!   `[-0.5, W - 0.5] × [-0.5, H - 0.5]`.
//! - **Canonical Destination Grid:** Destination pixels `(u, v)` are sampled at discrete lattice points
//!   $u \in \{0, 1, \dots, W_{ref}-1\}$, $v \in \{0, 1, \dots, H_{ref}-1\}$.
//! - **Backward Mapping:** To determine the color/intensity at canonical pixel `(u, v)`, the
//!   backward transformation $H^{-1}$ maps canonical continuous coordinate `(u, v)` to continuous
//!   scan coordinate `(x, y)`:
//!   $$x = \frac{h_{inv,11} u + h_{inv,12} v + h_{inv,13}}{h_{inv,31} u + h_{inv,32} v + h_{inv,33}}, \quad
//!   y = \frac{h_{inv,21} u + h_{inv,22} v + h_{inv,23}}{h_{inv,31} u + h_{inv,32} v + h_{inv,33}}$$
//! - **Zero Offset Requirement:** Because both OpenCV and OMNISCAN define `(0, 0)` as the center of
//!   the top-left pixel and `[-0.5, W-0.5] × [-0.5, H-0.5]` as the continuous bounds, **no artificial
//!   half-pixel translation is introduced**.
//!
//! # Encapsulation & Memory Safety
//! Native OpenCV `Mat` structures and FFI primitives are strictly encapsulated inside this module.
//! Destination buffers are validated against `MAX_IMAGE_DIMENSION` (15,000 px) and `MAX_IMAGE_PIXEL_BYTES`
//! (120 MiB). The input source image remains completely immutable.

use std::time::Instant;

use opencv::core::{
    Mat, Scalar, Size, BORDER_CONSTANT, BORDER_REPLICATE, CV_64FC1, CV_8UC1, CV_8UC3,
};
use opencv::imgproc::{
    warp_perspective, INTER_CUBIC, INTER_LINEAR, INTER_NEAREST, WARP_INVERSE_MAP,
};
use opencv::prelude::*;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ImageError;
use crate::imaging::alignment::validation::AlignmentTransform;
use crate::imaging::buffer::{
    BinaryImage, GrayImage, ImageBuffer, PixelFormat, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXEL_BYTES,
};
use crate::layout::Template;

/// Errors produced during perspective rectification.
#[derive(Debug, Error, PartialEq)]
pub enum RectificationError {
    #[error(
        "Invalid destination dimensions {width}x{height}: dimensions must be > 0 and <= {max}"
    )]
    InvalidDimensions { width: u32, height: u32, max: u32 },

    #[error("Destination dimension arithmetic overflow ({width}x{height}x{channels})")]
    DimensionOverflow {
        width: u32,
        height: u32,
        channels: usize,
    },

    #[error("Rectified image allocation ({bytes} bytes) exceeds maximum limit ({max} bytes)")]
    AllocationTooLarge { bytes: usize, max: usize },

    #[error("Transformation matrix contains non-finite coefficient: {0}")]
    InvalidTransform(String),

    #[error("OpenCV warp_perspective execution failed: {0}")]
    WarpExecutionFailed(String),

    #[error("Unsupported pixel format for rectification: {0:?}")]
    UnsupportedFormat(PixelFormat),

    #[error("Image error: {0}")]
    Image(#[from] ImageError),
}

/// Supported interpolation algorithms for perspective rectification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InterpolationMode {
    /// Nearest-neighbor interpolation (fastest, preserves discrete binary values 0 and 255).
    Nearest,
    /// Bilinear interpolation (standard default for continuous grayscale and color imagery).
    #[default]
    Bilinear,
    /// Bicubic interpolation over an 8x8 pixel neighborhood (smoother, higher compute cost).
    Bicubic,
}

impl InterpolationMode {
    fn to_opencv_flag(self) -> i32 {
        match self {
            Self::Nearest => INTER_NEAREST,
            Self::Bilinear => INTER_LINEAR,
            Self::Bicubic => INTER_CUBIC,
        }
    }
}

/// Border handling policy for pixels mapped outside the source image frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BorderMode {
    /// Fills out-of-bounds pixels with a constant intensity value (default 255 = paper white).
    Constant(u8),
    /// Replicates the nearest boundary pixel value.
    Replicate,
}

impl Default for BorderMode {
    fn default() -> Self {
        Self::Constant(255)
    }
}

/// Configuration parameters for perspective rectification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectificationConfig {
    /// Destination canonical width in pixels (must match template.page.reference_width).
    pub destination_width: u32,
    /// Destination canonical height in pixels (must match template.page.reference_height).
    pub destination_height: u32,
    /// Interpolation algorithm to use.
    pub interpolation: InterpolationMode,
    /// Border handling mode for regions extending outside the scan image.
    pub border_mode: BorderMode,
}

impl RectificationConfig {
    /// Constructs a `RectificationConfig` with default bilinear interpolation and white paper border (255).
    ///
    /// # Errors
    /// Returns [`RectificationError::InvalidDimensions`] if width or height is zero or exceeds `MAX_IMAGE_DIMENSION`.
    pub fn new(
        destination_width: u32,
        destination_height: u32,
    ) -> Result<Self, RectificationError> {
        validate_dimensions(destination_width, destination_height)?;
        Ok(Self {
            destination_width,
            destination_height,
            interpolation: InterpolationMode::default(),
            border_mode: BorderMode::default(),
        })
    }

    /// Constructs a `RectificationConfig` sized directly from a [`Template`]'s reference dimensions.
    pub fn from_template(template: &Template) -> Result<Self, RectificationError> {
        Self::new(
            template.page.reference_width,
            template.page.reference_height,
        )
    }

    /// Builder method to set the interpolation mode.
    #[must_use]
    pub fn with_interpolation(mut self, interpolation: InterpolationMode) -> Self {
        self.interpolation = interpolation;
        self
    }

    /// Builder method to set the border mode.
    #[must_use]
    pub fn with_border_mode(mut self, border_mode: BorderMode) -> Self {
        self.border_mode = border_mode;
        self
    }
}

/// Diagnostic metrics recorded during sheet perspective rectification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RectificationDiagnostics {
    /// Input scan image dimensions `(width, height)`.
    pub source_size: (u32, u32),
    /// Output canonical sheet dimensions `(width, height)`.
    pub destination_size: (u32, u32),
    /// Interpolation mode used for rectification.
    pub interpolation: InterpolationMode,
    /// Border mode applied.
    pub border_mode: BorderMode,
    /// Number of canonical sheet corners (out of 4) that mapped outside the source scan bounds.
    pub out_of_bounds_corners: usize,
    /// Whether any part of the canonical sheet boundary extends beyond the source scan frame.
    pub sheet_extends_outside_source: bool,
    /// Execution time in microseconds.
    pub execution_time_us: u64,
    /// Alignment condition number $\kappa(A)$ of the underlying transformation.
    pub condition_number: f64,
    /// Fiducial residual RMSE in canonical pixels from the alignment estimation.
    pub fiducial_residual_rmse: f64,
}

/// A perspective-rectified sheet in canonical coordinate space.
#[derive(Debug, Clone, PartialEq)]
pub struct RectifiedImage {
    /// The project-owned rectified raster buffer in canonical dimensions.
    pub image: ImageBuffer,
    /// Diagnostic telemetry describing the rectification operation.
    pub diagnostics: RectificationDiagnostics,
}

impl RectifiedImage {
    /// Immutable reference to the rectified image buffer.
    #[inline]
    pub fn image(&self) -> &ImageBuffer {
        &self.image
    }

    /// Width of the rectified sheet in pixels.
    #[inline]
    pub fn width(&self) -> u32 {
        self.image.width()
    }

    /// Height of the rectified sheet in pixels.
    #[inline]
    pub fn height(&self) -> u32 {
        self.image.height()
    }

    /// Pixel format of the rectified sheet.
    #[inline]
    pub fn format(&self) -> PixelFormat {
        self.image.format()
    }

    /// Diagnostics of the rectification operation.
    #[inline]
    pub fn diagnostics(&self) -> &RectificationDiagnostics {
        &self.diagnostics
    }

    /// Converts the rectified image buffer into a [`GrayImage`].
    pub fn to_grayscale(&self) -> Result<GrayImage, ImageError> {
        crate::imaging::preprocessing::to_grayscale(&self.image)
    }

    /// Consumes the container and returns ownership of the rectified [`ImageBuffer`].
    #[inline]
    pub fn into_image(self) -> ImageBuffer {
        self.image
    }
}

/// Validates output dimensions and checked capacity against system safety limits.
fn validate_dimensions(width: u32, height: u32) -> Result<(), RectificationError> {
    if width == 0 || height == 0 || width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(RectificationError::InvalidDimensions {
            width,
            height,
            max: MAX_IMAGE_DIMENSION,
        });
    }
    Ok(())
}

/// Validates total allocation size with checked arithmetic.
fn validate_allocation(
    width: u32,
    height: u32,
    channels: usize,
) -> Result<usize, RectificationError> {
    let row_bytes =
        (width as usize)
            .checked_mul(channels)
            .ok_or(RectificationError::DimensionOverflow {
                width,
                height,
                channels,
            })?;

    let total_bytes =
        row_bytes
            .checked_mul(height as usize)
            .ok_or(RectificationError::DimensionOverflow {
                width,
                height,
                channels,
            })?;

    if total_bytes > MAX_IMAGE_PIXEL_BYTES {
        return Err(RectificationError::AllocationTooLarge {
            bytes: total_bytes,
            max: MAX_IMAGE_PIXEL_BYTES,
        });
    }

    Ok(total_bytes)
}

/// Validates that all matrix coefficients in the alignment transform are finite.
fn validate_transform(transform: &AlignmentTransform) -> Result<(), RectificationError> {
    for row in &transform.inverse_matrix {
        for &val in row {
            if !val.is_finite() {
                return Err(RectificationError::InvalidTransform(
                    "Non-finite coefficient in inverse homography matrix".to_string(),
                ));
            }
        }
    }
    for row in &transform.matrix {
        for &val in row {
            if !val.is_finite() {
                return Err(RectificationError::InvalidTransform(
                    "Non-finite coefficient in homography matrix".to_string(),
                ));
            }
        }
    }
    Ok(())
}

/// Low-level internal OpenCV perspective warp execution.
///
/// Encapsulates all OpenCV FFI interactions. Constructs source matrix, fills 3x3 CV_64FC1
/// transformation matrix with `transform.inverse_matrix`, executes `warp_perspective`,
/// and extracts tightly-packed pixel bytes into a project-owned `Vec<u8>`.
fn execute_opencv_warp(
    src_bytes: &[u8],
    src_size: (u32, u32),
    channels: usize,
    dst_size: (u32, u32),
    h_inv: &[[f64; 3]; 3],
    config: &RectificationConfig,
) -> Result<Vec<u8>, RectificationError> {
    let (src_width, src_height) = src_size;
    let (dst_width, dst_height) = dst_size;
    let cv_type = match channels {
        1 => CV_8UC1,
        3 => CV_8UC3,
        _ => return Err(RectificationError::UnsupportedFormat(PixelFormat::Gray8)),
    };

    // 1. Wrap source pixel buffer in an OpenCV Mat
    let mut src_mat = Mat::new_rows_cols_with_default(
        src_height as i32,
        src_width as i32,
        cv_type,
        Scalar::all(0.0),
    )
    .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    src_mat
        .data_bytes_mut()
        .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?
        .copy_from_slice(src_bytes);

    // 2. Form 3x3 CV_64FC1 transformation matrix M = H_inv
    // In OpenCV warpPerspective, M maps destination coordinates (u, v) to source coordinates (x, y).
    let mut m_mat = Mat::new_rows_cols_with_default(3, 3, CV_64FC1, Scalar::all(0.0))
        .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    for r in 0..3 {
        for c in 0..3 {
            *m_mat
                .at_2d_mut::<f64>(r, c)
                .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))? =
                h_inv[r as usize][c as usize];
        }
    }

    // 3. Prepare destination Mat
    let mut dst_mat = Mat::default();
    let dsize = Size::new(dst_width as i32, dst_height as i32);

    let (cv_border_mode, cv_border_value) = match config.border_mode {
        BorderMode::Constant(val) => (BORDER_CONSTANT, Scalar::all(val as f64)),
        BorderMode::Replicate => (BORDER_REPLICATE, Scalar::all(0.0)),
    };

    let flags = config.interpolation.to_opencv_flag() | WARP_INVERSE_MAP;

    // 4. Execute perspective warp
    warp_perspective(
        &src_mat,
        &mut dst_mat,
        &m_mat,
        dsize,
        flags,
        cv_border_mode,
        cv_border_value,
    )
    .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    // 5. Extract output bytes into tightly-packed storage
    let out_slice = dst_mat
        .data_bytes()
        .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    Ok(out_slice.to_vec())
}

/// Computes diagnostic metrics for the rectification operation.
fn compute_diagnostics(
    src_width: u32,
    src_height: u32,
    dst_width: u32,
    dst_height: u32,
    transform: &AlignmentTransform,
    config: &RectificationConfig,
    duration: std::time::Duration,
) -> RectificationDiagnostics {
    let max_x = src_width as f64 - 0.5;
    let max_y = src_height as f64 - 0.5;

    let dst_corners = [
        (-0.5, -0.5),
        (dst_width as f64 - 0.5, -0.5),
        (dst_width as f64 - 0.5, dst_height as f64 - 0.5),
        (-0.5, dst_height as f64 - 0.5),
    ];

    let mut out_of_bounds_corners = 0;
    for &(u, v) in &dst_corners {
        let (x, y) = transform.map_canonical_to_scan(u, v);
        if x < -0.5 || x > max_x || y < -0.5 || y > max_y {
            out_of_bounds_corners += 1;
        }
    }

    let sheet_extends_outside_source =
        out_of_bounds_corners > 0 || transform.quality.page_corners_outside_scan;

    RectificationDiagnostics {
        source_size: (src_width, src_height),
        destination_size: (dst_width, dst_height),
        interpolation: config.interpolation,
        border_mode: config.border_mode,
        out_of_bounds_corners,
        sheet_extends_outside_source,
        execution_time_us: duration.as_micros() as u64,
        condition_number: transform.quality.condition_number,
        fiducial_residual_rmse: transform.quality.fiducial_residual_rmse,
    }
}

/// Performs perspective rectification on an immutable [`ImageBuffer`].
///
/// Produces a newly allocated, project-owned [`RectifiedImage`] mapped to the canonical sheet dimensions
/// specified in `config`. The input buffer remains completely unchanged.
///
/// # Errors
/// Returns [`RectificationError`] if:
/// - Destination dimensions are 0 or exceed `MAX_IMAGE_DIMENSION`.
/// - Output buffer exceeds `MAX_IMAGE_PIXEL_BYTES`.
/// - Transformation matrix contains non-finite coefficients.
/// - OpenCV warp execution fails.
pub fn rectify_image(
    source: &ImageBuffer,
    transform: &AlignmentTransform,
    config: &RectificationConfig,
) -> Result<RectifiedImage, RectificationError> {
    let start_time = Instant::now();

    validate_dimensions(config.destination_width, config.destination_height)?;
    validate_allocation(
        config.destination_width,
        config.destination_height,
        source.channels(),
    )?;
    validate_transform(transform)?;

    let out_data = execute_opencv_warp(
        source.as_slice(),
        (source.width(), source.height()),
        source.channels(),
        (config.destination_width, config.destination_height),
        &transform.inverse_matrix,
        config,
    )?;

    let rectified_buffer = ImageBuffer::new(
        config.destination_width,
        config.destination_height,
        source.format(),
        out_data,
    )
    .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    let elapsed = start_time.elapsed();
    let diagnostics = compute_diagnostics(
        source.width(),
        source.height(),
        config.destination_width,
        config.destination_height,
        transform,
        config,
        elapsed,
    );

    Ok(RectifiedImage {
        image: rectified_buffer,
        diagnostics,
    })
}

/// Convenience function to rectify a dedicated [`GrayImage`].
///
/// Returns the rectified grayscale buffer and diagnostic telemetry.
pub fn rectify_gray_image(
    source: &GrayImage,
    transform: &AlignmentTransform,
    config: &RectificationConfig,
) -> Result<(GrayImage, RectificationDiagnostics), RectificationError> {
    let start_time = Instant::now();

    validate_dimensions(config.destination_width, config.destination_height)?;
    validate_allocation(config.destination_width, config.destination_height, 1)?;
    validate_transform(transform)?;

    let out_data = execute_opencv_warp(
        source.as_slice(),
        (source.width(), source.height()),
        1,
        (config.destination_width, config.destination_height),
        &transform.inverse_matrix,
        config,
    )?;

    let rectified_gray = GrayImage::new(
        config.destination_width,
        config.destination_height,
        out_data,
    )
    .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    let elapsed = start_time.elapsed();
    let diagnostics = compute_diagnostics(
        source.width(),
        source.height(),
        config.destination_width,
        config.destination_height,
        transform,
        config,
        elapsed,
    );

    Ok((rectified_gray, diagnostics))
}

/// Performs perspective rectification on a [`BinaryImage`].
///
/// **Binary Invariant Preservation:**
/// In accordance with OMNISCAN domain contracts, every byte in a [`BinaryImage`] must be
/// strictly `0` (ink) or `255` (paper). If linear or cubic interpolation introduces
/// intermediate values, pixels are strictly re-binarized at threshold level 127:
/// - $\text{intensity} \le 127 \implies 0$ (foreground mark)
/// - $\text{intensity} > 127 \implies 255$ (background paper)
pub fn rectify_binary_image(
    source: &BinaryImage,
    transform: &AlignmentTransform,
    config: &RectificationConfig,
) -> Result<(BinaryImage, RectificationDiagnostics), RectificationError> {
    let start_time = Instant::now();

    validate_dimensions(config.destination_width, config.destination_height)?;
    validate_allocation(config.destination_width, config.destination_height, 1)?;
    validate_transform(transform)?;

    let mut out_data = execute_opencv_warp(
        source.as_slice(),
        (source.width(), source.height()),
        1,
        (config.destination_width, config.destination_height),
        &transform.inverse_matrix,
        config,
    )?;

    // Ensure 0 / 255 binary pixel invariant
    for byte in &mut out_data {
        if *byte <= 127 {
            *byte = 0;
        } else {
            *byte = 255;
        }
    }

    let rectified_binary = BinaryImage::new(
        config.destination_width,
        config.destination_height,
        out_data,
    )
    .map_err(|e| RectificationError::WarpExecutionFailed(e.to_string()))?;

    let elapsed = start_time.elapsed();
    let diagnostics = compute_diagnostics(
        source.width(),
        source.height(),
        config.destination_width,
        config.destination_height,
        transform,
        config,
        elapsed,
    );

    Ok((rectified_binary, diagnostics))
}
