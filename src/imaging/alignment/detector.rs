//! Fiducial candidate detection and subpixel centroid localization.
//!
//! In accordance with ADR-002 and ADR-005, all native OpenCV types (`Mat`, `Point`, `Moments`)
//! are strictly encapsulated within this module and never leak into domain models or public APIs.

use opencv::core::{Mat, Point, Scalar, Vector, CV_8UC1};
use opencv::imgproc::{
    approx_poly_dp, arc_length, contour_area, find_contours_def, is_contour_convex, min_area_rect,
    moments, CHAIN_APPROX_SIMPLE, RETR_EXTERNAL,
};
use opencv::prelude::*;

use crate::imaging::alignment::error::FiducialError;
use crate::imaging::buffer::BinaryImage;

/// Maximum number of surviving candidates permitted before rejecting as pathological noise.
pub const MAX_SURVIVING_CANDIDATES: usize = 32;

/// A detected fiducial candidate shape.
#[derive(Debug, Clone, PartialEq)]
pub struct FiducialCandidate {
    /// Subpixel centroid coordinates `(x, y)` in continuous image pixel space.
    pub center: (f64, f64),
    /// Contour area in pixels.
    pub area: f64,
    /// Bounding rectangle aspect ratio (`width / height`).
    pub aspect_ratio: f64,
    /// Ratio of contour area to oriented bounding box area (solidity).
    pub solidity: f64,
    /// Four approximated polygon corner vertices in continuous image pixel space.
    pub vertices: [(f64, f64); 4],
}

impl FiducialCandidate {
    /// Subpixel X coordinate of the candidate centroid.
    #[inline]
    pub fn center_x(&self) -> f64 {
        self.center.0
    }

    /// Subpixel Y coordinate of the candidate centroid.
    #[inline]
    pub fn center_y(&self) -> f64 {
        self.center.1
    }
}

/// Configuration parameters for individual fiducial candidate filtering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectorConfig {
    /// Minimum contour area in pixels (default: 100.0).
    pub min_area_pixels: f64,
    /// Maximum contour area in pixels (default: 100_000.0).
    pub max_area_pixels: f64,
    /// Minimum bounding aspect ratio (default: 0.75).
    pub min_aspect_ratio: f64,
    /// Maximum bounding aspect ratio (default: 1.33).
    pub max_aspect_ratio: f64,
    /// Minimum solidity: contour area / oriented bounding box area (default: 0.70).
    pub min_solidity: f64,
    /// Douglas-Peucker approximation factor epsilon = factor * perimeter (default: 0.04).
    pub approx_epsilon_factor: f64,
}

impl Default for DetectorConfig {
    fn default() -> Self {
        Self {
            min_area_pixels: 100.0,
            max_area_pixels: 100_000.0,
            min_aspect_ratio: 0.75,
            max_aspect_ratio: 1.33,
            min_solidity: 0.70,
            approx_epsilon_factor: 0.04,
        }
    }
}

/// Extracts fiducial candidates from a binary image using default detector configuration.
pub fn detect_fiducial_candidates(
    binary: &BinaryImage,
) -> Result<Vec<FiducialCandidate>, FiducialError> {
    detect_fiducial_candidates_with_config(binary, &DetectorConfig::default())
}

/// Extracts fiducial candidates from a binary image using custom detector configuration.
///
/// # Polarity Adaptation
/// OMNISCAN domain contract: `0` = foreground ink, `255` = background paper.
/// Native OpenCV contour detection expects non-zero pixels as foreground.
/// The polarity is inverted strictly inside an internal temporary `Mat` without mutating
/// the input `BinaryImage`.
///
/// # Candidate Count Policy
/// - `0 <= N <= 32`: Returns `Ok(Vec<FiducialCandidate>)` containing every surviving candidate.
/// - `N > 32`: Returns [`FiducialError::ExcessiveCandidates`].
pub fn detect_fiducial_candidates_with_config(
    binary: &BinaryImage,
    config: &DetectorConfig,
) -> Result<Vec<FiducialCandidate>, FiducialError> {
    let width = binary.width();
    let height = binary.height();

    if width == 0 || height == 0 {
        return Ok(Vec::new());
    }

    let width_usize = width as usize;
    let height_usize = height as usize;
    let stride = binary.stride();

    // 1. Invert polarity for OpenCV contour extraction (ink 0 -> 255, paper 255 -> 0)
    let mut inv_mat =
        Mat::new_rows_cols_with_default(height as i32, width as i32, CV_8UC1, Scalar::all(0.0))
            .map_err(|e| {
                FiducialError::ContourExtractionFailed(format!("Failed to allocate Mat: {e}"))
            })?;

    let dst_slice = inv_mat.data_bytes_mut().map_err(|e| {
        FiducialError::ContourExtractionFailed(format!("Failed to access Mat data bytes: {e}"))
    })?;

    let src = binary.as_slice();
    for r in 0..height_usize {
        let src_start = r * stride;
        let dst_start = r * width_usize;
        for c in 0..width_usize {
            let val = src[src_start + c];
            dst_slice[dst_start + c] = if val == 0 { 255 } else { 0 };
        }
    }

    // 2. Extract external contours
    let mut contours = Vector::<Vector<Point>>::new();
    find_contours_def(&inv_mat, &mut contours, RETR_EXTERNAL, CHAIN_APPROX_SIMPLE)
        .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;

    // 3. Filter individual candidate shapes
    let mut candidates = Vec::new();

    for contour in contours.iter() {
        // Area gate
        let area = contour_area(&contour, false)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        if area < config.min_area_pixels || area > config.max_area_pixels {
            continue;
        }

        // Perimeter
        let peri = arc_length(&contour, true)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        if peri <= 0.0 {
            continue;
        }

        // Douglas-Peucker polygon approximation
        let mut approx = Vector::<Point>::new();
        approx_poly_dp(
            &contour,
            &mut approx,
            config.approx_epsilon_factor * peri,
            true,
        )
        .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;

        // Require exactly 4 vertices
        if approx.len() != 4 {
            continue;
        }

        // Require convexity
        if !is_contour_convex(&approx)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?
        {
            continue;
        }

        // Oriented bounding box, aspect ratio, and solidity
        let rr = min_area_rect(&approx)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        let rw = rr.size.width as f64;
        let rh = rr.size.height as f64;
        if rw <= 0.0 || rh <= 0.0 {
            continue;
        }

        let aspect = rw / rh;
        if aspect < config.min_aspect_ratio || aspect > config.max_aspect_ratio {
            continue;
        }

        let box_area = rw * rh;
        let solidity = area / box_area;
        if solidity < config.min_solidity {
            continue;
        }

        // Subpixel centroid from spatial moments
        let m = moments(&contour, true)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        if m.m00.abs() < 1e-9 {
            return Err(FiducialError::ZeroAreaMoments);
        }

        let cx = m.m10 / m.m00;
        let cy = m.m01 / m.m00;

        // Verify solid interior fill at candidate centroid (rejects hollow frames/boundaries)
        let cx_u32 = cx.round() as u32;
        let cy_u32 = cy.round() as u32;
        let mut center_ink_count = 0;
        let mut total_samples = 0;
        for dy in -1i32..=1i32 {
            for dx in -1i32..=1i32 {
                let sx = cx_u32 as i32 + dx;
                let sy = cy_u32 as i32 + dy;
                if sx >= 0 && sx < width as i32 && sy >= 0 && sy < height as i32 {
                    total_samples += 1;
                    if binary.get_pixel(sx as u32, sy as u32) == Some(0) {
                        center_ink_count += 1;
                    }
                }
            }
        }
        if total_samples > 0 && (center_ink_count as f64 / total_samples as f64) < 0.50 {
            continue;
        }

        // Extract 4 polygon vertices
        let v0 = approx
            .get(0)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        let v1 = approx
            .get(1)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        let v2 = approx
            .get(2)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;
        let v3 = approx
            .get(3)
            .map_err(|e| FiducialError::ContourExtractionFailed(e.to_string()))?;

        let vertices = [
            (v0.x as f64, v0.y as f64),
            (v1.x as f64, v1.y as f64),
            (v2.x as f64, v2.y as f64),
            (v3.x as f64, v3.y as f64),
        ];

        candidates.push(FiducialCandidate {
            center: (cx, cy),
            area,
            aspect_ratio: aspect,
            solidity,
            vertices,
        });
    }

    // 4. Candidate count policy: 0..=32 returns Ok; > 32 returns ExcessiveCandidates
    if candidates.len() > MAX_SURVIVING_CANDIDATES {
        return Err(FiducialError::ExcessiveCandidates {
            found: candidates.len(),
            max: MAX_SURVIVING_CANDIDATES,
        });
    }

    Ok(candidates)
}
