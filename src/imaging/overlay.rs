//! Visual debug overlay rendering on rectified canonical answer sheets.
//!
//! Milestone M4 Phase 4E: Renders color-coded diagnostic overlays onto rectified sheet rasters
//! to allow human proctors and automated audit tools to visually inspect OMR recognition decisions.
//!
//! # Subsystem Boundary & Isolation
//! In accordance with ADR-002, ADR-005, and ADR-015, all OpenCV drawing operations (`circle`,
//! `ellipse`, `rectangle`, `LINE_AA`) are strictly encapsulated within this module.
//! No OpenCV types (`cv::Mat`, `Scalar`, etc.) leak into public signatures or domain contracts.
//!
//! # Color Conventions
//! - **Solid Green (BGR [0, 200, 0]):** Confidently filled bubble.
//! - **Faint Grey (BGR [160, 160, 160]):** Blank / empty bubble.
//! - **Solid Orange (BGR [0, 140, 255]):** Uncertain / review-required mark (marginal, erasure, or smudge).
//! - **Solid Red (BGR [0, 0, 220]):** Conflicting multiple marks on a SingleChoice question.
//! - **Dashed / Thin Cyan (BGR [255, 255, 0]):** Interior sampling boundary guide (diagnostic mode).
//! - **Dashed / Thin Magenta (BGR [255, 0, 255]):** Outer background reference guide (diagnostic mode).

use opencv::core::{Mat, Point, Rect, Scalar, Size, CV_8UC1, CV_8UC3};
use opencv::imgproc::{
    circle, cvt_color, ellipse, rectangle, COLOR_GRAY2BGR, COLOR_RGB2BGR, LINE_AA,
};
use opencv::prelude::*;

use crate::error::ImageError;
use crate::imaging::buffer::{ImageBuffer, PixelFormat};
use crate::layout::QuestionType;
use crate::recognition::aggregation::{ResponseStatus, SheetResponse};
use crate::recognition::classification::ClassificationState;
use crate::recognition::geometry::{
    ResolvedBubbleGeometry, ResolvedSheetGeometry, ShapeSamplingGeometry,
};

/// Configuration parameters for visual debug overlay generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayConfig {
    /// Whether to render cyan interior and magenta background reference guide perimeters.
    pub draw_sampling_guides: bool,
    /// Line thickness in pixels for primary bubble perimeters (Filled, Uncertain, Multiple).
    pub primary_thickness: i32,
    /// Line thickness in pixels for secondary bubble perimeters (Empty).
    pub secondary_thickness: i32,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            draw_sampling_guides: false,
            primary_thickness: 2,
            secondary_thickness: 1,
        }
    }
}

/// BGR color palette for visual overlays.
struct OverlayColors {
    filled_green: Scalar,
    empty_grey: Scalar,
    uncertain_orange: Scalar,
    conflicting_red: Scalar,
    guide_cyan: Scalar,
    guide_magenta: Scalar,
}

impl Default for OverlayColors {
    fn default() -> Self {
        Self {
            // OpenCV uses BGR ordering
            filled_green: Scalar::new(0.0, 200.0, 0.0, 0.0),
            empty_grey: Scalar::new(160.0, 160.0, 160.0, 0.0),
            uncertain_orange: Scalar::new(0.0, 140.0, 255.0, 0.0),
            conflicting_red: Scalar::new(0.0, 0.0, 220.0, 0.0),
            guide_cyan: Scalar::new(255.0, 255.0, 0.0, 0.0),
            guide_magenta: Scalar::new(255.0, 0.0, 255.0, 0.0),
        }
    }
}

/// Renders a color-coded visual debug overlay onto a copy of the rectified canonical image.
///
/// Returns a new 3-channel BGR8 [`ImageBuffer`] with color-coded annotations drawn over the
/// base image. The original `base_image` remains completely unmodified.
///
/// # Errors
/// Returns [`ImageError`] if memory allocation fails or dimensions are invalid.
pub fn render_debug_overlay(
    base_image: &ImageBuffer,
    geometry: &ResolvedSheetGeometry,
    responses: &SheetResponse,
) -> Result<ImageBuffer, ImageError> {
    render_debug_overlay_with_config(base_image, geometry, responses, &OverlayConfig::default())
}

/// Renders a visual debug overlay using custom [`OverlayConfig`] options.
pub fn render_debug_overlay_with_config(
    base_image: &ImageBuffer,
    geometry: &ResolvedSheetGeometry,
    responses: &SheetResponse,
    config: &OverlayConfig,
) -> Result<ImageBuffer, ImageError> {
    let width = base_image.width();
    let height = base_image.height();

    if width == 0 || height == 0 {
        return Err(ImageError::InvalidDimensions {
            width,
            height,
            max: crate::imaging::buffer::MAX_IMAGE_DIMENSION,
        });
    }

    // 1. Convert base image into a 3-channel BGR OpenCV Mat
    let mut bgr_mat = convert_to_bgr_mat(base_image)?;

    let colors = OverlayColors::default();

    // 2. Iterate over questions and bubbles
    for q_geom in &geometry.questions {
        let q_resp = responses.get_question(&q_geom.question_id);
        let is_single_choice_multiple = q_resp
            .map(|r| {
                r.question_type == QuestionType::SingleChoice
                    && r.status == ResponseStatus::Multiple
            })
            .unwrap_or(false);

        for b_geom in &q_geom.options {
            // Find classification for this option
            let classification = q_resp.and_then(|r| {
                r.option_classifications
                    .iter()
                    .find(|c| c.label == b_geom.label)
            });

            let (color, thickness) = match classification {
                Some(c) => match c.state {
                    ClassificationState::Filled => {
                        if is_single_choice_multiple {
                            (colors.conflicting_red, config.primary_thickness)
                        } else {
                            (colors.filled_green, config.primary_thickness)
                        }
                    }
                    ClassificationState::Blank => (colors.empty_grey, config.secondary_thickness),
                    ClassificationState::Uncertain => {
                        (colors.uncertain_orange, config.primary_thickness)
                    }
                },
                None => (colors.empty_grey, config.secondary_thickness),
            };

            // Draw bubble perimeter
            draw_bubble_shape(&mut bgr_mat, b_geom, color, thickness)?;

            // Optionally draw sampling guides
            if config.draw_sampling_guides {
                draw_sampling_guides(&mut bgr_mat, b_geom, &colors)?;
            }
        }
    }

    // 3. Extract continuous pixel bytes from OpenCV Mat into project-owned ImageBuffer
    let stride = width.checked_mul(3).ok_or(ImageError::DimensionOverflow {
        width,
        height,
        channels: 3,
    })? as usize;

    let total_bytes = stride
        .checked_mul(height as usize)
        .ok_or(ImageError::DimensionOverflow {
            width,
            height,
            channels: 3,
        })?;

    let contiguous_mat = if bgr_mat.is_continuous() {
        bgr_mat
    } else {
        bgr_mat.clone()
    };

    let data = contiguous_mat.data_bytes().map_err(|e| {
        ImageError::PreprocessingFailed(format!("Failed to read overlay Mat data: {e}"))
    })?[..total_bytes]
        .to_vec();

    ImageBuffer::from_raw_parts(width, height, PixelFormat::Bgr8, stride, data).map_err(|e| {
        ImageError::PreprocessingFailed(format!("Failed to build overlay ImageBuffer: {e}"))
    })
}

/// Converts any supported [`ImageBuffer`] format into a mutable 3-channel BGR `cv::Mat`.
fn convert_to_bgr_mat(image: &ImageBuffer) -> Result<Mat, ImageError> {
    let width = image.width() as i32;
    let height = image.height() as i32;

    match image.format() {
        PixelFormat::Gray8 => {
            let mut gray_mat =
                Mat::new_rows_cols_with_default(height, width, CV_8UC1, Scalar::all(0.0)).map_err(
                    |e| ImageError::PreprocessingFailed(format!("Failed to allocate Mat: {e}")),
                )?;

            gray_mat
                .data_bytes_mut()
                .map_err(|e| {
                    ImageError::PreprocessingFailed(format!("Failed to access Mat data: {e}"))
                })?
                .copy_from_slice(image.as_slice());

            let mut bgr_mat = Mat::default();
            cvt_color(&gray_mat, &mut bgr_mat, COLOR_GRAY2BGR, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV cvt_color GRAY2BGR failed: {e}"))
            })?;
            Ok(bgr_mat)
        }
        PixelFormat::Bgr8 => {
            let mut bgr_mat =
                Mat::new_rows_cols_with_default(height, width, CV_8UC3, Scalar::all(0.0)).map_err(
                    |e| ImageError::PreprocessingFailed(format!("Failed to allocate Mat: {e}")),
                )?;

            bgr_mat
                .data_bytes_mut()
                .map_err(|e| {
                    ImageError::PreprocessingFailed(format!("Failed to access Mat data: {e}"))
                })?
                .copy_from_slice(image.as_slice());

            Ok(bgr_mat)
        }
        PixelFormat::Rgb8 => {
            let mut rgb_mat =
                Mat::new_rows_cols_with_default(height, width, CV_8UC3, Scalar::all(0.0)).map_err(
                    |e| ImageError::PreprocessingFailed(format!("Failed to allocate Mat: {e}")),
                )?;

            rgb_mat
                .data_bytes_mut()
                .map_err(|e| {
                    ImageError::PreprocessingFailed(format!("Failed to access Mat data: {e}"))
                })?
                .copy_from_slice(image.as_slice());

            let mut bgr_mat = Mat::default();
            cvt_color(&rgb_mat, &mut bgr_mat, COLOR_RGB2BGR, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV cvt_color RGB2BGR failed: {e}"))
            })?;
            Ok(bgr_mat)
        }
    }
}

/// Draws the primary nominal perimeter of a bubble onto `mat`.
fn draw_bubble_shape(
    mat: &mut Mat,
    bubble: &ResolvedBubbleGeometry,
    color: Scalar,
    thickness: i32,
) -> Result<(), ImageError> {
    let center = Point::new(
        bubble.center.x.round() as i32,
        bubble.center.y.round() as i32,
    );

    match &bubble.shape_geometry {
        ShapeSamplingGeometry::Circle {
            nominal_radius_px, ..
        } => {
            let radius = nominal_radius_px.round().max(1.0) as i32;
            circle(mat, center, radius, color, thickness, LINE_AA, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV circle failed: {e}"))
            })?;
        }
        ShapeSamplingGeometry::Oval {
            nominal_semi_major_px,
            nominal_semi_minor_px,
            ..
        } => {
            let axes = Size::new(
                nominal_semi_major_px.round().max(1.0) as i32,
                nominal_semi_minor_px.round().max(1.0) as i32,
            );
            ellipse(
                mat, center, axes, 0.0, 0.0, 360.0, color, thickness, LINE_AA, 0,
            )
            .map_err(|e| ImageError::PreprocessingFailed(format!("OpenCV ellipse failed: {e}")))?;
        }
        ShapeSamplingGeometry::Rectangle {
            nominal_half_width_px,
            nominal_half_height_px,
            ..
        } => {
            let half_w = nominal_half_width_px.round().max(1.0) as i32;
            let half_h = nominal_half_height_px.round().max(1.0) as i32;
            let rect_box = Rect::new(center.x - half_w, center.y - half_h, half_w * 2, half_h * 2);
            rectangle(mat, rect_box, color, thickness, LINE_AA, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV rectangle failed: {e}"))
            })?;
        }
    }

    Ok(())
}

/// Draws dashed/thin sampling guide perimeters (interior erosion and outer background).
fn draw_sampling_guides(
    mat: &mut Mat,
    bubble: &ResolvedBubbleGeometry,
    colors: &OverlayColors,
) -> Result<(), ImageError> {
    let center = Point::new(
        bubble.center.x.round() as i32,
        bubble.center.y.round() as i32,
    );

    match &bubble.shape_geometry {
        ShapeSamplingGeometry::Circle {
            interior_radius_px,
            bg_outer_radius_px,
            ..
        } => {
            let r_in = interior_radius_px.round().max(1.0) as i32;
            let r_out = bg_outer_radius_px.round().max(1.0) as i32;
            circle(mat, center, r_in, colors.guide_cyan, 1, LINE_AA, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV circle guide failed: {e}"))
            })?;
            circle(mat, center, r_out, colors.guide_magenta, 1, LINE_AA, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV circle guide failed: {e}"))
            })?;
        }
        ShapeSamplingGeometry::Oval {
            interior_semi_major_px,
            interior_semi_minor_px,
            bg_outer_semi_major_px,
            bg_outer_semi_minor_px,
            ..
        } => {
            let axes_in = Size::new(
                interior_semi_major_px.round().max(1.0) as i32,
                interior_semi_minor_px.round().max(1.0) as i32,
            );
            let axes_out = Size::new(
                bg_outer_semi_major_px.round().max(1.0) as i32,
                bg_outer_semi_minor_px.round().max(1.0) as i32,
            );
            ellipse(
                mat,
                center,
                axes_in,
                0.0,
                0.0,
                360.0,
                colors.guide_cyan,
                1,
                LINE_AA,
                0,
            )
            .map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV ellipse guide failed: {e}"))
            })?;
            ellipse(
                mat,
                center,
                axes_out,
                0.0,
                0.0,
                360.0,
                colors.guide_magenta,
                1,
                LINE_AA,
                0,
            )
            .map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV ellipse guide failed: {e}"))
            })?;
        }
        ShapeSamplingGeometry::Rectangle {
            interior_half_width_px,
            interior_half_height_px,
            bg_outer_half_width_px,
            bg_outer_half_height_px,
            ..
        } => {
            let hw_in = interior_half_width_px.round().max(1.0) as i32;
            let hh_in = interior_half_height_px.round().max(1.0) as i32;
            let rect_in = Rect::new(center.x - hw_in, center.y - hh_in, hw_in * 2, hh_in * 2);
            rectangle(mat, rect_in, colors.guide_cyan, 1, LINE_AA, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV rectangle guide failed: {e}"))
            })?;

            let hw_out = bg_outer_half_width_px.round().max(1.0) as i32;
            let hh_out = bg_outer_half_height_px.round().max(1.0) as i32;
            let rect_out = Rect::new(center.x - hw_out, center.y - hh_out, hw_out * 2, hh_out * 2);
            rectangle(mat, rect_out, colors.guide_magenta, 1, LINE_AA, 0).map_err(|e| {
                ImageError::PreprocessingFailed(format!("OpenCV rectangle guide failed: {e}"))
            })?;
        }
    }

    Ok(())
}
