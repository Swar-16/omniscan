//! Bubble geometry, coordinate normalization, and sampling ROI mapping.
//!
//! Maps normalized template layout definitions into continuous subpixel coordinates and
//! discrete integer pixel bounding boxes on the canonical rectified sheet raster.
//!
//! # Coordinate Conventions & Sampling Invariants
//! In accordance with the OMNISCAN domain contracts (ADR-002, ADR-005) and M3 rectification:
//! - **Pixel Centers:** Integer lattice coordinates `(u, v)` represent sample points at `(u, v)`.
//! - **Continuous Extent:** An image of dimension `W x H` spans `[-0.5, W - 0.5] x [-0.5, H - 0.5]`.
//! - **Zero Translation Offset:** Continuous canonical centroid `(x_c, y_c)` is computed directly as
//!   `x_c = u_norm * W` and `y_c = v_norm * H` without arbitrary half-pixel translation.
//! - **Isotropic Radius Scaling:** To preserve physical circularity on square-pixel rasters,
//!   `radius_px = radius_norm * W`.
//! - **Boundary Inclusion Convention:** A pixel at `(u, v)` is evaluated at its center against
//!   normalized distance metrics using inclusive upper bounds (`<=`).
//!
//! # Shape Aspect Ratio Documentation
//! The M1 template contract (`src/layout/mod.rs`) defines a single isotropic scalar `radius: f64`
//! for all `OptionShape` variants. For non-circular shapes (`OptionShape::Oval` and
//! `OptionShape::Rectangle`), the template schema does not currently define shape-specific widths,
//! heights, or aspect ratios. Therefore, `oval_aspect_ratio` and `rectangle_aspect_ratio` in
//! [`GeometryConfig`] serve as provisional engineering defaults to derive semi-minor / vertical
//! extents from `radius`. Downstream template schemas may introduce explicit dimensional fields.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::core::Point2D;
use crate::layout::{CandidateIdLayout, OptionLayout, OptionShape, QuestionType, Template};
use crate::recognition::error::{RecognitionError, Result};

/// Maximum permissible raster dimension (width or height) in canonical pixels.
pub const MAX_RASTER_DIMENSION: u32 = 15_000;

/// Integer pixel rectangle on the discrete canonical raster grid.
///
/// Coordinates are inclusive: bounds span `u in [u_min, u_max]` and `v in [v_min, v_max]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelRect {
    pub u_min: u32,
    pub v_min: u32,
    pub u_max: u32,
    pub v_max: u32,
}

impl PixelRect {
    /// Constructs a `PixelRect`, safely sorting coordinate pairs without panicking.
    pub const fn new(u_min: u32, v_min: u32, u_max: u32, v_max: u32) -> Self {
        let (final_u_min, final_u_max) = if u_min <= u_max {
            (u_min, u_max)
        } else {
            (u_max, u_min)
        };
        let (final_v_min, final_v_max) = if v_min <= v_max {
            (v_min, v_max)
        } else {
            (v_max, v_min)
        };
        Self {
            u_min: final_u_min,
            v_min: final_v_min,
            u_max: final_u_max,
            v_max: final_v_max,
        }
    }

    /// Constructs a `PixelRect`, validating that `u_min <= u_max` and `v_min <= v_max`.
    pub fn try_new(u_min: u32, v_min: u32, u_max: u32, v_max: u32) -> Result<Self> {
        if u_min > u_max {
            return Err(RecognitionError::InvalidPixelRect {
                u_min,
                v_min,
                u_max,
                v_max,
                reason: format!("u_min ({u_min}) must be <= u_max ({u_max})"),
            });
        }
        if v_min > v_max {
            return Err(RecognitionError::InvalidPixelRect {
                u_min,
                v_min,
                u_max,
                v_max,
                reason: format!("v_min ({v_min}) must be <= v_max ({v_max})"),
            });
        }
        Ok(Self {
            u_min,
            v_min,
            u_max,
            v_max,
        })
    }

    /// Width of the rectangle in pixels. Always `>= 1`.
    ///
    /// Uses saturating 64-bit arithmetic to prevent overflow on boundary values.
    #[inline]
    pub fn width(&self) -> u32 {
        let w = (self.u_max as u64) - (self.u_min as u64) + 1;
        w.min(u32::MAX as u64) as u32
    }

    /// Height of the rectangle in pixels. Always `>= 1`.
    ///
    /// Uses saturating 64-bit arithmetic to prevent overflow on boundary values.
    #[inline]
    pub fn height(&self) -> u32 {
        let h = (self.v_max as u64) - (self.v_min as u64) + 1;
        h.min(u32::MAX as u64) as u32
    }

    /// Area of the bounding box in pixels.
    ///
    /// Returns a 64-bit unsigned integer to guarantee multiplication never overflows.
    #[inline]
    pub fn area(&self) -> u64 {
        let w = (self.u_max as u64) - (self.u_min as u64) + 1;
        let h = (self.v_max as u64) - (self.v_min as u64) + 1;
        w.saturating_mul(h)
    }

    /// Checks if the integer coordinate `(u, v)` lies inside this bounding rectangle.
    #[inline]
    pub fn contains(&self, u: u32, v: u32) -> bool {
        u >= self.u_min && u <= self.u_max && v >= self.v_min && v <= self.v_max
    }

    /// Checks if this rectangle intersects or overlaps with another rectangle.
    #[inline]
    pub fn overlaps(&self, other: &PixelRect) -> bool {
        self.u_min <= other.u_max
            && self.u_max >= other.u_min
            && self.v_min <= other.v_max
            && self.v_max >= other.v_min
    }

    /// Clamps the rectangle to the valid raster bounds `[0, width - 1] x [0, height - 1]`.
    ///
    /// Computes the exact 2D intersection. Returns `None` if the intersection is empty.
    pub fn clamp_to_raster(&self, width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let max_u = width - 1;
        let max_v = height - 1;

        let u_min = self.u_min;
        let u_max = self.u_max.min(max_u);
        let v_min = self.v_min;
        let v_max = self.v_max.min(max_v);

        if u_min <= u_max && v_min <= v_max {
            Some(Self {
                u_min,
                v_min,
                u_max,
                v_max,
            })
        } else {
            None
        }
    }
}

/// Boundary containment classification of a resolved bubble relative to canonical sheet bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryContainment {
    /// Fully contained within sheet boundaries with intact background sampling margin.
    Safe,
    /// Interior disk is completely valid, but background annulus crosses page boundary.
    AnnulusClipped,
    /// Interior sampling disk extends outside physical raster bounds (fatal for measurement).
    InteriorClipped,
}

/// Sampling zone classification for a discrete pixel relative to a bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelSamplingZone {
    /// Pixel lies strictly within the eroded interior mark sampling region.
    Interior,
    /// Pixel lies within the printed border exclusion deadband.
    Deadband,
    /// Pixel lies within the outer background paper reference region.
    Background,
    /// Pixel lies outside the background sampling zone.
    Outside,
}

/// Continuous shape-specific sampling geometry parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum ShapeSamplingGeometry {
    /// Isotropic circular bubble.
    Circle {
        nominal_radius_px: f64,
        interior_radius_px: f64,
        bg_inner_radius_px: f64,
        bg_outer_radius_px: f64,
    },
    /// Concentric axis-aligned elliptical bubble.
    Oval {
        nominal_semi_major_px: f64,
        nominal_semi_minor_px: f64,
        interior_semi_major_px: f64,
        interior_semi_minor_px: f64,
        bg_inner_semi_major_px: f64,
        bg_inner_semi_minor_px: f64,
        bg_outer_semi_major_px: f64,
        bg_outer_semi_minor_px: f64,
    },
    /// Concentric axis-aligned rectangular bubble.
    Rectangle {
        nominal_half_width_px: f64,
        nominal_half_height_px: f64,
        interior_half_width_px: f64,
        interior_half_height_px: f64,
        bg_inner_half_width_px: f64,
        bg_inner_half_height_px: f64,
        bg_outer_half_width_px: f64,
        bg_outer_half_height_px: f64,
    },
}

impl ShapeSamplingGeometry {
    /// Computes the dimensionless normalized distance metric `mu(dx, dy)` from the bubble center.
    ///
    /// The metric is normalized such that:
    /// - `mu <= alpha_in`: inside the eroded interior.
    /// - `mu == 1.0`: on the nominal printed bubble boundary.
    /// - `beta_in <= mu <= beta_out`: within the background reference zone.
    pub fn normalized_metric(&self, dx: f64, dy: f64) -> f64 {
        match self {
            Self::Circle {
                nominal_radius_px, ..
            } => {
                let dist = (dx * dx + dy * dy).sqrt();
                dist / nominal_radius_px
            }
            Self::Oval {
                nominal_semi_major_px,
                nominal_semi_minor_px,
                ..
            } => {
                let norm_x = dx / nominal_semi_major_px;
                let norm_y = dy / nominal_semi_minor_px;
                (norm_x * norm_x + norm_y * norm_y).sqrt()
            }
            Self::Rectangle {
                nominal_half_width_px,
                nominal_half_height_px,
                ..
            } => {
                let norm_x = dx.abs() / nominal_half_width_px;
                let norm_y = dy.abs() / nominal_half_height_px;
                norm_x.max(norm_y)
            }
        }
    }

    /// Theoretical continuous area of the interior sampling zone in canonical square pixels.
    pub fn interior_area_px(&self) -> f64 {
        match self {
            Self::Circle {
                interior_radius_px, ..
            } => PI * interior_radius_px * interior_radius_px,
            Self::Oval {
                interior_semi_major_px,
                interior_semi_minor_px,
                ..
            } => PI * interior_semi_major_px * interior_semi_minor_px,
            Self::Rectangle {
                interior_half_width_px,
                interior_half_height_px,
                ..
            } => 4.0 * interior_half_width_px * interior_half_height_px,
        }
    }

    /// Theoretical continuous area of the background sampling zone in canonical square pixels.
    pub fn background_area_px(&self) -> f64 {
        match self {
            Self::Circle {
                bg_inner_radius_px,
                bg_outer_radius_px,
                ..
            } => PI * (bg_outer_radius_px.powi(2) - bg_inner_radius_px.powi(2)),
            Self::Oval {
                bg_inner_semi_major_px,
                bg_inner_semi_minor_px,
                bg_outer_semi_major_px,
                bg_outer_semi_minor_px,
                ..
            } => {
                PI * (bg_outer_semi_major_px * bg_outer_semi_minor_px
                    - bg_inner_semi_major_px * bg_inner_semi_minor_px)
            }
            Self::Rectangle {
                bg_inner_half_width_px,
                bg_inner_half_height_px,
                bg_outer_half_width_px,
                bg_outer_half_height_px,
                ..
            } => {
                4.0 * (bg_outer_half_width_px * bg_outer_half_height_px
                    - bg_inner_half_width_px * bg_inner_half_height_px)
            }
        }
    }

    /// Continuous half-extents `(extent_x, extent_y)` of the interior sampling zone.
    pub fn interior_extent_px(&self) -> (f64, f64) {
        match self {
            Self::Circle {
                interior_radius_px, ..
            } => (*interior_radius_px, *interior_radius_px),
            Self::Oval {
                interior_semi_major_px,
                interior_semi_minor_px,
                ..
            } => (*interior_semi_major_px, *interior_semi_minor_px),
            Self::Rectangle {
                interior_half_width_px,
                interior_half_height_px,
                ..
            } => (*interior_half_width_px, *interior_half_height_px),
        }
    }

    /// Continuous half-extents `(extent_x, extent_y)` of the outer background sampling zone.
    pub fn background_extent_px(&self) -> (f64, f64) {
        match self {
            Self::Circle {
                bg_outer_radius_px, ..
            } => (*bg_outer_radius_px, *bg_outer_radius_px),
            Self::Oval {
                bg_outer_semi_major_px,
                bg_outer_semi_minor_px,
                ..
            } => (*bg_outer_semi_major_px, *bg_outer_semi_minor_px),
            Self::Rectangle {
                bg_outer_half_width_px,
                bg_outer_half_height_px,
                ..
            } => (*bg_outer_half_width_px, *bg_outer_half_height_px),
        }
    }

    /// Minimum dimension of the interior sampling zone (e.g. semi-minor axis or half-dimension).
    pub fn min_interior_extent_px(&self) -> f64 {
        let (ex, ey) = self.interior_extent_px();
        ex.min(ey)
    }
}

/// Pixel counts accumulated across zones inside a bubble's bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ZonePixelCounts {
    pub interior_count: usize,
    pub deadband_count: usize,
    pub background_count: usize,
    pub outside_count: usize,
}

/// Fully resolved, pixel-space geometry for a single option bubble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedBubbleGeometry {
    pub label: String,
    pub shape: OptionShape,
    /// Continuous subpixel centroid in canonical coordinates `(x_c, y_c)`.
    pub center: Point2D,
    /// Nominal radius / primary characteristic extent in canonical pixels.
    pub radius_px: f64,
    /// Shape-specific sampling geometry parameters.
    pub shape_geometry: ShapeSamplingGeometry,
    /// Integer raster bounding box encompassing the entire valid sampling zone.
    pub bounding_box: PixelRect,
    /// Spatial boundary containment status.
    pub containment: BoundaryContainment,
}

impl ResolvedBubbleGeometry {
    /// Classifies an integer pixel lattice point `(u, v)` into a sampling zone.
    ///
    /// Evaluates `(u as f64, v as f64)` against continuous geometry using inclusive upper bounds.
    pub fn classify_pixel(&self, u: u32, v: u32) -> PixelSamplingZone {
        let dx = (u as f64) - self.center.x;
        let dy = (v as f64) - self.center.y;
        let mu = self.shape_geometry.normalized_metric(dx, dy);

        // Retrieve erosion and annulus factors from shape geometry
        let (alpha_in, beta_in, beta_out) = match &self.shape_geometry {
            ShapeSamplingGeometry::Circle {
                nominal_radius_px,
                interior_radius_px,
                bg_inner_radius_px,
                bg_outer_radius_px,
            } => (
                interior_radius_px / nominal_radius_px,
                bg_inner_radius_px / nominal_radius_px,
                bg_outer_radius_px / nominal_radius_px,
            ),
            ShapeSamplingGeometry::Oval {
                nominal_semi_major_px,
                interior_semi_major_px,
                bg_inner_semi_major_px,
                bg_outer_semi_major_px,
                ..
            } => (
                interior_semi_major_px / nominal_semi_major_px,
                bg_inner_semi_major_px / nominal_semi_major_px,
                bg_outer_semi_major_px / nominal_semi_major_px,
            ),
            ShapeSamplingGeometry::Rectangle {
                nominal_half_width_px,
                interior_half_width_px,
                bg_inner_half_width_px,
                bg_outer_half_width_px,
                ..
            } => (
                interior_half_width_px / nominal_half_width_px,
                bg_inner_half_width_px / nominal_half_width_px,
                bg_outer_half_width_px / nominal_half_width_px,
            ),
        };

        if mu <= alpha_in {
            PixelSamplingZone::Interior
        } else if mu < beta_in {
            PixelSamplingZone::Deadband
        } else if mu <= beta_out {
            PixelSamplingZone::Background
        } else {
            PixelSamplingZone::Outside
        }
    }

    /// Normalized dimensionless distance `mu(u, v)` of a pixel from the bubble center.
    #[inline]
    pub fn normalized_distance(&self, u: u32, v: u32) -> f64 {
        let dx = (u as f64) - self.center.x;
        let dy = (v as f64) - self.center.y;
        self.shape_geometry.normalized_metric(dx, dy)
    }

    /// Checks if a pixel belongs to the interior mark sampling zone.
    #[inline]
    pub fn is_interior(&self, u: u32, v: u32) -> bool {
        self.classify_pixel(u, v) == PixelSamplingZone::Interior
    }

    /// Checks if a pixel belongs to the background paper sampling zone.
    #[inline]
    pub fn is_background(&self, u: u32, v: u32) -> bool {
        self.classify_pixel(u, v) == PixelSamplingZone::Background
    }

    /// Checks if a pixel belongs to the printed border deadband.
    #[inline]
    pub fn is_deadband(&self, u: u32, v: u32) -> bool {
        self.classify_pixel(u, v) == PixelSamplingZone::Deadband
    }

    /// Whether this bubble's interior is valid and safe for mark measurement.
    ///
    /// False if the interior sampling zone is clipped by raster boundaries.
    #[inline]
    pub fn is_valid_for_measurement(&self) -> bool {
        self.containment != BoundaryContainment::InteriorClipped
    }

    /// Whether this bubble has any boundary clipping (interior or annulus).
    #[inline]
    pub fn is_clipped(&self) -> bool {
        self.containment != BoundaryContainment::Safe
    }

    /// Counts the discrete pixels falling into each sampling zone inside `self.bounding_box`.
    pub fn count_pixels_in_zones(&self) -> ZonePixelCounts {
        let mut counts = ZonePixelCounts::default();
        for v in self.bounding_box.v_min..=self.bounding_box.v_max {
            for u in self.bounding_box.u_min..=self.bounding_box.u_max {
                match self.classify_pixel(u, v) {
                    PixelSamplingZone::Interior => counts.interior_count += 1,
                    PixelSamplingZone::Deadband => counts.deadband_count += 1,
                    PixelSamplingZone::Background => counts.background_count += 1,
                    PixelSamplingZone::Outside => counts.outside_count += 1,
                }
            }
        }
        counts
    }
}

/// Fully resolved pixel-space geometry for an assessment question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedQuestionGeometry {
    pub question_id: String,
    pub question_number: u32,
    pub question_type: QuestionType,
    pub section_id: String,
    pub options: Vec<ResolvedBubbleGeometry>,
}

impl ResolvedQuestionGeometry {
    /// Retrieves the resolved geometry of an option by its label (e.g. "A").
    pub fn get_option(&self, label: &str) -> Option<&ResolvedBubbleGeometry> {
        self.options.iter().find(|o| o.label == label)
    }

    /// Whether all options in this question have valid, unclipped interior geometry.
    pub fn is_valid_for_measurement(&self) -> bool {
        self.options.iter().all(|o| o.is_valid_for_measurement())
    }
}

/// Resolved geometry for a single digit bubble in the candidate ID matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedDigitBubbleGeometry {
    pub column_index: usize,
    pub digit_value: u8,
    pub geometry: ResolvedBubbleGeometry,
}

/// Resolved geometry for one vertical digit column (10 digits).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedDigitColumnGeometry {
    pub column_index: usize,
    pub digits: Vec<ResolvedDigitBubbleGeometry>,
}

impl ResolvedDigitColumnGeometry {
    /// Retrieves a digit bubble geometry by digit value (0..=9).
    pub fn get_digit(&self, digit: u8) -> Option<&ResolvedBubbleGeometry> {
        self.digits
            .iter()
            .find(|d| d.digit_value == digit)
            .map(|d| &d.geometry)
    }

    /// Whether all digit options in this column have valid, unclipped interior geometry.
    pub fn is_valid_for_measurement(&self) -> bool {
        self.digits
            .iter()
            .all(|d| d.geometry.is_valid_for_measurement())
    }
}

/// Resolved geometry for the complete candidate ID grid (e.g. 6x10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedCandidateIdGeometry {
    pub id: String,
    pub columns: Vec<ResolvedDigitColumnGeometry>,
    pub bounding_box: PixelRect,
}

impl ResolvedCandidateIdGeometry {
    /// Total number of digit columns.
    #[inline]
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Total number of resolved bubbles in the candidate ID grid.
    #[inline]
    pub fn total_bubbles(&self) -> usize {
        self.columns.iter().map(|col| col.digits.len()).sum()
    }

    /// Iterates over all resolved bubble geometries in column-major order.
    pub fn all_bubbles(&self) -> impl Iterator<Item = &ResolvedBubbleGeometry> {
        self.columns
            .iter()
            .flat_map(|col| col.digits.iter().map(|d| &d.geometry))
    }

    /// Retrieves the bubble geometry for a specific column and digit value.
    pub fn get_bubble(
        &self,
        column_index: usize,
        digit_value: u8,
    ) -> Option<&ResolvedBubbleGeometry> {
        self.columns.get(column_index)?.get_digit(digit_value)
    }

    /// Whether all candidate bubbles have valid, unclipped interior geometry.
    pub fn is_valid_for_measurement(&self) -> bool {
        self.all_bubbles().all(|b| b.is_valid_for_measurement())
    }
}

/// Resolved sheet geometry collection encompassing questions and optional candidate ID grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSheetGeometry {
    pub template_id: String,
    pub canonical_dimensions: (u32, u32),
    #[serde(default)]
    pub candidate_id: Option<ResolvedCandidateIdGeometry>,
    pub questions: Vec<ResolvedQuestionGeometry>,
}

impl ResolvedSheetGeometry {
    /// Total number of assessment questions.
    #[inline]
    pub fn total_questions(&self) -> usize {
        self.questions.len()
    }

    /// Total number of individual option bubbles across all questions.
    #[inline]
    pub fn total_bubbles(&self) -> usize {
        self.questions.iter().map(|q| q.options.len()).sum()
    }

    /// Total number of candidate ID bubbles, if present.
    #[inline]
    pub fn total_candidate_bubbles(&self) -> usize {
        self.candidate_id.as_ref().map_or(0, |c| c.total_bubbles())
    }

    /// Retrieves a question by its unique `question_id`.
    pub fn get_question(&self, question_id: &str) -> Option<&ResolvedQuestionGeometry> {
        self.questions.iter().find(|q| q.question_id == question_id)
    }

    /// Retrieves an individual option bubble by question ID and option label.
    pub fn get_bubble(&self, question_id: &str, label: &str) -> Option<&ResolvedBubbleGeometry> {
        self.get_question(question_id)?.get_option(label)
    }

    /// Iterates over all bubbles yielding `(question_id, bubble_geometry)`.
    pub fn all_bubbles(&self) -> impl Iterator<Item = (&str, &ResolvedBubbleGeometry)> {
        self.questions
            .iter()
            .flat_map(|q| q.options.iter().map(move |b| (q.question_id.as_str(), b)))
    }

    /// Counts how many bubbles have `InteriorClipped` geometry.
    pub fn clipped_interior_count(&self) -> usize {
        self.all_bubbles()
            .filter(|(_, b)| b.containment == BoundaryContainment::InteriorClipped)
            .count()
    }

    /// Counts how many bubbles have `AnnulusClipped` geometry.
    pub fn clipped_annulus_count(&self) -> usize {
        self.all_bubbles()
            .filter(|(_, b)| b.containment == BoundaryContainment::AnnulusClipped)
            .count()
    }

    /// Returns `true` if every bubble across questions and candidate ID grid has a valid interior.
    pub fn is_valid_for_measurement(&self) -> bool {
        self.clipped_interior_count() == 0
            && self
                .candidate_id
                .as_ref()
                .is_none_or(|c| c.is_valid_for_measurement())
    }
}

/// Configuration parameters governing geometry resolution and concentric sampling regions.
///
/// # Aspect Ratio Semantics
/// The M1 template specification (`src/layout/mod.rs`) defines a single normalized `radius: f64`
/// scalar for all shapes. `oval_aspect_ratio` and `rectangle_aspect_ratio` provide provisional
/// engineering defaults to establish secondary extents until downstream schema revisions introduce
/// explicit shape dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeometryConfig {
    /// Interior erosion factor `alpha_in` (default: 0.75).
    pub interior_erosion_factor: f64,
    /// Background annulus inner boundary factor `beta_in` (default: 1.25).
    pub bg_annulus_inner_factor: f64,
    /// Background annulus outer boundary factor `beta_out` (default: 1.60).
    pub bg_annulus_outer_factor: f64,
    /// Provisional vertical aspect ratio elongation for `OptionShape::Oval` (default: 1.35).
    pub oval_aspect_ratio: f64,
    /// Provisional height-to-width ratio for `OptionShape::Rectangle` (default: 0.75).
    pub rectangle_aspect_ratio: f64,
    /// Minimum interior radius / semi-minor dimension in canonical pixels (default: 3.0 px).
    pub min_interior_radius_px: f64,
    /// Minimum interior sampling area in canonical square pixels (default: 28.0 px²).
    pub min_interior_area_px: f64,
}

impl Default for GeometryConfig {
    fn default() -> Self {
        Self {
            interior_erosion_factor: 0.75,
            bg_annulus_inner_factor: 1.25,
            bg_annulus_outer_factor: 1.60,
            oval_aspect_ratio: 1.35,
            rectangle_aspect_ratio: 0.75,
            min_interior_radius_px: 3.0,
            min_interior_area_px: 28.0,
        }
    }
}

impl GeometryConfig {
    /// Validates all parameters of this configuration against finite numbers and valid bounds.
    pub fn validate(&self) -> Result<()> {
        if !self.interior_erosion_factor.is_finite()
            || self.interior_erosion_factor <= 0.0
            || self.interior_erosion_factor >= 1.0
        {
            return Err(RecognitionError::InvalidConfig(format!(
                "interior_erosion_factor must be a finite float in (0.0, 1.0), found {:.3}",
                self.interior_erosion_factor
            )));
        }
        if !self.bg_annulus_inner_factor.is_finite() || self.bg_annulus_inner_factor <= 1.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "bg_annulus_inner_factor must be a finite float > 1.0, found {:.3}",
                self.bg_annulus_inner_factor
            )));
        }
        if !self.bg_annulus_outer_factor.is_finite()
            || self.bg_annulus_outer_factor <= self.bg_annulus_inner_factor
        {
            return Err(RecognitionError::InvalidConfig(format!(
                "bg_annulus_outer_factor ({:.3}) must be a finite float > bg_annulus_inner_factor ({:.3})",
                self.bg_annulus_outer_factor, self.bg_annulus_inner_factor
            )));
        }
        if !self.oval_aspect_ratio.is_finite() || self.oval_aspect_ratio <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "oval_aspect_ratio must be a finite float > 0.0, found {:.3}",
                self.oval_aspect_ratio
            )));
        }
        if !self.rectangle_aspect_ratio.is_finite() || self.rectangle_aspect_ratio <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "rectangle_aspect_ratio must be a finite float > 0.0, found {:.3}",
                self.rectangle_aspect_ratio
            )));
        }
        if !self.min_interior_radius_px.is_finite() || self.min_interior_radius_px <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "min_interior_radius_px must be a finite float > 0.0, found {:.3}",
                self.min_interior_radius_px
            )));
        }
        if !self.min_interior_area_px.is_finite() || self.min_interior_area_px <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "min_interior_area_px must be a finite float > 0.0, found {:.3}",
                self.min_interior_area_px
            )));
        }
        Ok(())
    }
}

/// Core generic resolution primitive mapping normalized bubble coordinates to canonical pixel geometry.
///
/// Validates raster dimensions, finite coordinates, normalized boundaries [0.0, 1.0], positive radius,
/// derives shape-specific concentric sampling geometry, verifies sampling resolution, determines
/// continuous boundary containment, and calculates discrete raster ROI intersection.
#[allow(clippy::too_many_arguments)]
pub fn resolve_bubble_geometry_core(
    context_id: &str,
    label: &str,
    center: Point2D,
    radius: f64,
    shape: OptionShape,
    canonical_width: u32,
    canonical_height: u32,
    config: &GeometryConfig,
) -> Result<ResolvedBubbleGeometry> {
    config.validate()?;

    // 1. Validate raster dimensions
    if canonical_width == 0
        || canonical_height == 0
        || canonical_width > MAX_RASTER_DIMENSION
        || canonical_height > MAX_RASTER_DIMENSION
    {
        return Err(RecognitionError::InvalidRasterDimensions {
            width: canonical_width,
            height: canonical_height,
            max: MAX_RASTER_DIMENSION,
        });
    }

    // 2. Validate finite coordinates
    if center.x.is_nan()
        || center.x.is_infinite()
        || center.y.is_nan()
        || center.y.is_infinite()
        || radius.is_nan()
        || radius.is_infinite()
    {
        return Err(RecognitionError::NonFiniteGeometry {
            question: context_id.to_string(),
            option: label.to_string(),
            x: center.x,
            y: center.y,
            radius,
        });
    }

    // 3. Validate normalized center coordinates within [0.0, 1.0]
    if !(0.0..=1.0).contains(&center.x) || !(0.0..=1.0).contains(&center.y) {
        return Err(RecognitionError::InvalidNormalizedCoordinate {
            question: context_id.to_string(),
            option: label.to_string(),
            x: center.x,
            y: center.y,
        });
    }

    // 4. Validate positive radius
    if radius <= 0.0 {
        return Err(RecognitionError::InvalidRadius {
            question: context_id.to_string(),
            option: label.to_string(),
            radius,
        });
    }

    // 5. Compute continuous canonical center (zero offset convention)
    let w_f64 = canonical_width as f64;
    let h_f64 = canonical_height as f64;
    let x_c = center.x * w_f64;
    let y_c = center.y * h_f64;
    let radius_px = radius * w_f64;

    if !x_c.is_finite() || !y_c.is_finite() || !radius_px.is_finite() {
        return Err(RecognitionError::CoordinateOverflow(format!(
            "Derived pixel center ({x_c}, {y_c}) or radius {radius_px} is not finite for option '{label}'",
        )));
    }

    let center_px = Point2D::new(x_c, y_c);

    // 6. Construct shape-specific sampling geometry
    let shape_geometry = match shape {
        OptionShape::Circle => {
            let interior_radius_px = radius_px * config.interior_erosion_factor;
            let bg_inner_radius_px = radius_px * config.bg_annulus_inner_factor;
            let bg_outer_radius_px = radius_px * config.bg_annulus_outer_factor;

            ShapeSamplingGeometry::Circle {
                nominal_radius_px: radius_px,
                interior_radius_px,
                bg_inner_radius_px,
                bg_outer_radius_px,
            }
        }
        OptionShape::Oval => {
            let nominal_semi_major_px = radius_px;
            let nominal_semi_minor_px = radius_px * config.oval_aspect_ratio;
            let interior_semi_major_px = nominal_semi_major_px * config.interior_erosion_factor;
            let interior_semi_minor_px = nominal_semi_minor_px * config.interior_erosion_factor;
            let bg_inner_semi_major_px = nominal_semi_major_px * config.bg_annulus_inner_factor;
            let bg_inner_semi_minor_px = nominal_semi_minor_px * config.bg_annulus_inner_factor;
            let bg_outer_semi_major_px = nominal_semi_major_px * config.bg_annulus_outer_factor;
            let bg_outer_semi_minor_px = nominal_semi_minor_px * config.bg_annulus_outer_factor;

            ShapeSamplingGeometry::Oval {
                nominal_semi_major_px,
                nominal_semi_minor_px,
                interior_semi_major_px,
                interior_semi_minor_px,
                bg_inner_semi_major_px,
                bg_inner_semi_minor_px,
                bg_outer_semi_major_px,
                bg_outer_semi_minor_px,
            }
        }
        OptionShape::Rectangle => {
            let nominal_half_width_px = radius_px;
            let nominal_half_height_px = radius_px * config.rectangle_aspect_ratio;
            let interior_half_width_px = nominal_half_width_px * config.interior_erosion_factor;
            let interior_half_height_px = nominal_half_height_px * config.interior_erosion_factor;
            let bg_inner_half_width_px = nominal_half_width_px * config.bg_annulus_inner_factor;
            let bg_inner_half_height_px = nominal_half_height_px * config.bg_annulus_inner_factor;
            let bg_outer_half_width_px = nominal_half_width_px * config.bg_annulus_outer_factor;
            let bg_outer_half_height_px = nominal_half_height_px * config.bg_annulus_outer_factor;

            ShapeSamplingGeometry::Rectangle {
                nominal_half_width_px,
                nominal_half_height_px,
                interior_half_width_px,
                interior_half_height_px,
                bg_inner_half_width_px,
                bg_inner_half_height_px,
                bg_outer_half_width_px,
                bg_outer_half_height_px,
            }
        }
    };

    // 7. Validate derived shape geometry finiteness
    let (int_ex, int_ey) = shape_geometry.interior_extent_px();
    let (bg_ex, bg_ey) = shape_geometry.background_extent_px();
    let min_interior_extent = shape_geometry.min_interior_extent_px();
    let interior_area = shape_geometry.interior_area_px();
    let background_area = shape_geometry.background_area_px();

    if !int_ex.is_finite()
        || !int_ey.is_finite()
        || !bg_ex.is_finite()
        || !bg_ey.is_finite()
        || !interior_area.is_finite()
        || !background_area.is_finite()
    {
        return Err(RecognitionError::CoordinateOverflow(format!(
            "Derived sampling extents are not finite for option '{label}'",
        )));
    }

    // 8. Validate minimum interior sampling resolution
    if min_interior_extent < config.min_interior_radius_px
        || interior_area < config.min_interior_area_px
    {
        return Err(RecognitionError::InsufficientSamplingResolution {
            question: context_id.to_string(),
            option: label.to_string(),
            interior_extent_px: min_interior_extent,
            min_extent_px: config.min_interior_radius_px,
            interior_area_px: interior_area,
            min_area_px: config.min_interior_area_px,
        });
    }

    // 9. Evaluate boundary containment on continuous geometry
    // Continuous raster bounds: [-0.5, W - 0.5] x [-0.5, H - 0.5]
    let eps = 1e-9;
    let min_bound_x = -0.5 - eps;
    let max_bound_x = w_f64 - 0.5 + eps;
    let min_bound_y = -0.5 - eps;
    let max_bound_y = h_f64 - 0.5 + eps;

    let interior_min_x = x_c - int_ex;
    let interior_max_x = x_c + int_ex;
    let interior_min_y = y_c - int_ey;
    let interior_max_y = y_c + int_ey;

    let bg_min_x = x_c - bg_ex;
    let bg_max_x = x_c + bg_ex;
    let bg_min_y = y_c - bg_ey;
    let bg_max_y = y_c + bg_ey;

    let interior_clipped = interior_min_x < min_bound_x
        || interior_max_x > max_bound_x
        || interior_min_y < min_bound_y
        || interior_max_y > max_bound_y;

    let annulus_clipped = bg_min_x < min_bound_x
        || bg_max_x > max_bound_x
        || bg_min_y < min_bound_y
        || bg_max_y > max_bound_y;

    let containment = if interior_clipped {
        BoundaryContainment::InteriorClipped
    } else if annulus_clipped {
        BoundaryContainment::AnnulusClipped
    } else {
        BoundaryContainment::Safe
    };

    // 10. Check floating-point bounds before integer conversion
    const MIN_SAFE_CONVERSION_FLOAT: f64 = -9_000_000_000_000_000.0;
    const MAX_SAFE_CONVERSION_FLOAT: f64 = 9_000_000_000_000_000.0;

    if bg_min_x < MIN_SAFE_CONVERSION_FLOAT
        || bg_max_x > MAX_SAFE_CONVERSION_FLOAT
        || bg_min_y < MIN_SAFE_CONVERSION_FLOAT
        || bg_max_y > MAX_SAFE_CONVERSION_FLOAT
    {
        return Err(RecognitionError::CoordinateOverflow(format!(
            "Derived bounding coordinates [{bg_min_x}, {bg_max_x}] x [{bg_min_y}, {bg_max_y}] exceed safe integer conversion limits for option '{label}'",
        )));
    }

    let u_min_raw = bg_min_x.floor() as i64;
    let u_max_raw = bg_max_x.ceil() as i64;
    let v_min_raw = bg_min_y.floor() as i64;
    let v_max_raw = bg_max_y.ceil() as i64;

    // 11. Compute exact 2D intersection with discrete raster bounds [0, W - 1] x [0, H - 1]
    let raster_max_u = (canonical_width - 1) as i64;
    let raster_max_v = (canonical_height - 1) as i64;

    let intersect_u_min = u_min_raw.max(0);
    let intersect_u_max = u_max_raw.min(raster_max_u);
    let intersect_v_min = v_min_raw.max(0);
    let intersect_v_max = v_max_raw.min(raster_max_v);

    if intersect_u_min > intersect_u_max || intersect_v_min > intersect_v_max {
        return Err(RecognitionError::EmptyRoiIntersection {
            question: context_id.to_string(),
            option: label.to_string(),
            raw_u_min: u_min_raw,
            raw_u_max: u_max_raw,
            raw_v_min: v_min_raw,
            raw_v_max: v_max_raw,
            raster_width: canonical_width,
            raster_height: canonical_height,
        });
    }

    let bounding_box = PixelRect::try_new(
        intersect_u_min as u32,
        intersect_v_min as u32,
        intersect_u_max as u32,
        intersect_v_max as u32,
    )?;

    Ok(ResolvedBubbleGeometry {
        label: label.to_string(),
        shape,
        center: center_px,
        radius_px,
        shape_geometry,
        bounding_box,
        containment,
    })
}

/// Resolves pixel-space geometry for a single option bubble.
///
/// Maps normalized template coordinates `(center, radius, shape)` into continuous canonical
/// pixel coordinates and integer bounding boxes, validating normalized coordinate bounds,
/// sampling resolution, and boundary containment.
pub fn resolve_bubble_geometry(
    question_id: &str,
    option: &OptionLayout,
    canonical_width: u32,
    canonical_height: u32,
    config: &GeometryConfig,
) -> Result<ResolvedBubbleGeometry> {
    resolve_bubble_geometry_core(
        question_id,
        &option.label,
        option.center,
        option.radius,
        option.shape,
        canonical_width,
        canonical_height,
        config,
    )
}

/// Resolves pixel-space geometry for a candidate ID bubble grid from its normalized layout.
///
/// Resolves `layout.digit_columns` columns x `layout.digits_per_column` rows of circular bubbles,
/// deriving continuous pixel coordinates, discrete integer bounding boxes, and an overall grid
/// bounding box.
pub fn resolve_candidate_id_geometry(
    layout: &CandidateIdLayout,
    canonical_width: u32,
    canonical_height: u32,
    config: &GeometryConfig,
) -> Result<ResolvedCandidateIdGeometry> {
    config.validate()?;

    if canonical_width == 0
        || canonical_height == 0
        || canonical_width > MAX_RASTER_DIMENSION
        || canonical_height > MAX_RASTER_DIMENSION
    {
        return Err(RecognitionError::InvalidRasterDimensions {
            width: canonical_width,
            height: canonical_height,
            max: MAX_RASTER_DIMENSION,
        });
    }

    let mut columns = Vec::with_capacity(layout.digit_columns);

    let mut overall_u_min = u32::MAX;
    let mut overall_v_min = u32::MAX;
    let mut overall_u_max = 0;
    let mut overall_v_max = 0;

    for col in 0..layout.digit_columns {
        let mut digits = Vec::with_capacity(layout.digits_per_column);
        let col_context = format!("{}_col_{col}", layout.id);

        for row in 0..layout.digits_per_column {
            let u_norm = layout.origin.x + (col as f64) * layout.column_spacing;
            let v_norm = layout.origin.y + (row as f64) * layout.row_spacing;
            let digit_label = row.to_string();

            let bubble_geom = resolve_bubble_geometry_core(
                &col_context,
                &digit_label,
                Point2D::new(u_norm, v_norm),
                layout.bubble_radius,
                OptionShape::Circle,
                canonical_width,
                canonical_height,
                config,
            )?;

            overall_u_min = overall_u_min.min(bubble_geom.bounding_box.u_min);
            overall_v_min = overall_v_min.min(bubble_geom.bounding_box.v_min);
            overall_u_max = overall_u_max.max(bubble_geom.bounding_box.u_max);
            overall_v_max = overall_v_max.max(bubble_geom.bounding_box.v_max);

            digits.push(ResolvedDigitBubbleGeometry {
                column_index: col,
                digit_value: row as u8,
                geometry: bubble_geom,
            });
        }

        columns.push(ResolvedDigitColumnGeometry {
            column_index: col,
            digits,
        });
    }

    let bounding_box = if overall_u_min <= overall_u_max && overall_v_min <= overall_v_max {
        PixelRect::new(overall_u_min, overall_v_min, overall_u_max, overall_v_max)
    } else {
        PixelRect::new(0, 0, 0, 0)
    };

    Ok(ResolvedCandidateIdGeometry {
        id: layout.id.clone(),
        columns,
        bounding_box,
    })
}

/// Resolves pixel-space geometry for an entire assessment sheet using default configuration.
pub fn resolve_sheet_geometry(
    template: &Template,
    canonical_width: u32,
    canonical_height: u32,
) -> Result<ResolvedSheetGeometry> {
    resolve_sheet_geometry_with_config(
        template,
        canonical_width,
        canonical_height,
        &GeometryConfig::default(),
    )
}

/// Resolves pixel-space geometry for an entire assessment sheet with custom configuration.
pub fn resolve_sheet_geometry_with_config(
    template: &Template,
    canonical_width: u32,
    canonical_height: u32,
    config: &GeometryConfig,
) -> Result<ResolvedSheetGeometry> {
    config.validate()?;

    if canonical_width == 0
        || canonical_height == 0
        || canonical_width > MAX_RASTER_DIMENSION
        || canonical_height > MAX_RASTER_DIMENSION
    {
        return Err(RecognitionError::InvalidRasterDimensions {
            width: canonical_width,
            height: canonical_height,
            max: MAX_RASTER_DIMENSION,
        });
    }

    let mut resolved_questions = Vec::new();

    for section in &template.sections {
        for question in &section.questions {
            let mut resolved_options = Vec::with_capacity(question.options.len());

            for option in &question.options {
                let resolved_bubble = resolve_bubble_geometry(
                    &question.question_id,
                    option,
                    canonical_width,
                    canonical_height,
                    config,
                )?;
                resolved_options.push(resolved_bubble);
            }

            resolved_questions.push(ResolvedQuestionGeometry {
                question_id: question.question_id.clone(),
                question_number: question.question_number,
                question_type: question.question_type,
                section_id: section.section_id.clone(),
                options: resolved_options,
            });
        }
    }

    let resolved_candidate_id = match &template.candidate_id {
        Some(cid_layout) => Some(resolve_candidate_id_geometry(
            cid_layout,
            canonical_width,
            canonical_height,
            config,
        )?),
        None => None,
    };

    Ok(ResolvedSheetGeometry {
        template_id: template.template_id.clone(),
        canonical_dimensions: (canonical_width, canonical_height),
        candidate_id: resolved_candidate_id,
        questions: resolved_questions,
    })
}
