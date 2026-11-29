//! Sequential numerical stability, conditioning, and geometric validation pipeline.
//!
//! Implements strict sequential validation of the estimated homography matrix:
//! - Canonical domain denominator check (w_inv > 0, d >= 20 px)
//! - Physical page corner projection and convexity preservation
//! - Physical sheet area fraction bounds ([0.15, 1.20] of scan area)
//! - Physical sheet domain denominator check (w > 0, d >= 20 px)
//! - Scan frame horizon crossing and margin diagnostic detection
//! - Scale-invariant DLT condition number check (kappa(A) <= 1e4)
//! - Forward-inverse cycle consistency (< 1e-3 px)

use crate::imaging::alignment::correspondence::{
    CorrespondenceEntry, OrderedCorrespondence, OrientationResolution,
};
use crate::imaging::alignment::error::AlignmentError;
use crate::imaging::alignment::homography::{HomographyResult, MAX_DLT_CONDITION_NUMBER};

/// Minimum safe Euclidean distance from domain boundaries to the projective vanishing line.
pub const MIN_SAFE_VANISHING_DISTANCE_PX: f64 = 20.0;

/// Maximum allowable round-trip cycle consistency reprojection error in pixels.
pub const MAX_CYCLE_CONSISTENCY_ERROR_PX: f64 = 1.0e-3;

/// Minimum allowable area fraction of the projected physical sheet relative to scan area.
pub const MIN_SHEET_AREA_FRACTION: f64 = 0.15;

/// Maximum allowable area fraction of the projected physical sheet relative to scan area.
pub const MAX_SHEET_AREA_FRACTION: f64 = 1.20;

/// Diagnostic quality indicators for registered transformation.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentQualityMetrics {
    /// Hartley-normalized DLT system condition number kappa(A) = sigma_1(A) / sigma_8(A).
    pub condition_number: f64,
    /// Root-mean-square solver-fit residual on the 4 fiducials in canonical pixels.
    /// NOTE: Numerical solver-fit diagnostic only; does not provide independent evidence
    /// of geometric registration accuracy.
    pub fiducial_residual_rmse: f64,
    /// Joint geometric confidence score J(Q) of the selected candidate group.
    pub group_confidence_score: f64,
    /// Minimum Euclidean distance in scan pixels from physical sheet boundary to vanishing line.
    pub min_sheet_vanishing_distance_px: f64,
    /// Minimum signed Euclidean distance in scan pixels from outer scan frame corners to vanishing line.
    pub min_scan_corner_vanishing_distance_px: f64,
    /// Whether the vanishing horizon intersects the scan margin outside the sheet.
    pub horizon_crosses_scan_margin: bool,
    /// Whether the projected physical page corners extend outside the scan frame.
    pub page_corners_outside_scan: bool,
}

/// A validated projective geometric transformation mapping scan pixels to canonical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentTransform {
    /// Normalized 3x3 homography matrix mapping scan pixels to canonical pixels.
    pub matrix: [[f64; 3]; 3],
    /// Inverse 3x3 homography matrix mapping canonical pixels to scan pixels.
    pub inverse_matrix: [[f64; 3]; 3],
    /// Resolved page orientation status (never claims an assumption as verified).
    pub orientation: OrientationResolution,
    /// Ordered 4-point correspondence mapping: [(P_scan, MarkerLayout.id, P_canon); 4].
    pub correspondences: [CorrespondenceEntry; 4],
    /// Diagnostic registration quality metrics.
    pub quality: AlignmentQualityMetrics,
}

impl AlignmentTransform {
    /// Maps continuous scan pixel point (x, y) to canonical pixel point (u, v).
    #[inline]
    pub fn map_scan_to_canonical(&self, x: f64, y: f64) -> (f64, f64) {
        let u_num = self.matrix[0][0] * x + self.matrix[0][1] * y + self.matrix[0][2];
        let v_num = self.matrix[1][0] * x + self.matrix[1][1] * y + self.matrix[1][2];
        let denom = self.matrix[2][0] * x + self.matrix[2][1] * y + self.matrix[2][2];
        (u_num / denom, v_num / denom)
    }

    /// Safely maps continuous scan pixel point (x, y) to canonical pixel point (u, v).
    /// Returns `None` if input coordinates are non-finite, or if the denominator is near-zero / non-finite.
    pub fn try_map_scan_to_canonical(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let denom = self.matrix[2][0] * x + self.matrix[2][1] * y + self.matrix[2][2];
        if !denom.is_finite() || denom.abs() <= 1.0e-12 {
            None
        } else {
            let u_num = self.matrix[0][0] * x + self.matrix[0][1] * y + self.matrix[0][2];
            let v_num = self.matrix[1][0] * x + self.matrix[1][1] * y + self.matrix[1][2];
            let u = u_num / denom;
            let v = v_num / denom;
            if u.is_finite() && v.is_finite() {
                Some((u, v))
            } else {
                None
            }
        }
    }

    /// Maps continuous canonical pixel point (u, v) back to scan pixel point (x, y).
    #[inline]
    pub fn map_canonical_to_scan(&self, u: f64, v: f64) -> (f64, f64) {
        let x_num = self.inverse_matrix[0][0] * u
            + self.inverse_matrix[0][1] * v
            + self.inverse_matrix[0][2];
        let y_num = self.inverse_matrix[1][0] * u
            + self.inverse_matrix[1][1] * v
            + self.inverse_matrix[1][2];
        let denom = self.inverse_matrix[2][0] * u
            + self.inverse_matrix[2][1] * v
            + self.inverse_matrix[2][2];
        (x_num / denom, y_num / denom)
    }

    /// Safely maps continuous canonical pixel point (u, v) back to scan pixel point (x, y).
    /// Returns `None` if input coordinates are non-finite, or if the denominator is near-zero / non-finite.
    pub fn try_map_canonical_to_scan(&self, u: f64, v: f64) -> Option<(f64, f64)> {
        if !u.is_finite() || !v.is_finite() {
            return None;
        }
        let denom = self.inverse_matrix[2][0] * u
            + self.inverse_matrix[2][1] * v
            + self.inverse_matrix[2][2];
        if !denom.is_finite() || denom.abs() <= 1.0e-12 {
            None
        } else {
            let x_num = self.inverse_matrix[0][0] * u
                + self.inverse_matrix[0][1] * v
                + self.inverse_matrix[0][2];
            let y_num = self.inverse_matrix[1][0] * u
                + self.inverse_matrix[1][1] * v
                + self.inverse_matrix[1][2];
            let x = x_num / denom;
            let y = y_num / denom;
            if x.is_finite() && y.is_finite() {
                Some((x, y))
            } else {
                None
            }
        }
    }

    /// Converts canonical pixel coordinate (u, v) to normalized template coordinate [0.0, 1.0].
    #[inline]
    pub fn canonical_to_normalized(&self, u: f64, v: f64, ref_w: u32, ref_h: u32) -> (f64, f64) {
        ((u + 0.5) / (ref_w as f64), (v + 0.5) / (ref_h as f64))
    }
}

/// Executes the 9-step sequential validation pipeline and constructs a validated [`AlignmentTransform`].
pub fn validate_and_build_transform(
    homography: HomographyResult,
    correspondence: OrderedCorrespondence,
    group_confidence_score: f64,
    scan_size: (u32, u32),
    ref_size: (u32, u32),
) -> Result<AlignmentTransform, AlignmentError> {
    let (scan_width, scan_height) = scan_size;
    let (ref_width, ref_height) = ref_size;
    let correspondences = correspondence.pairs;
    let orientation = correspondence.orientation;
    let h = homography.h;
    let h_inv = homography.h_inv;

    // Step 1: Finite Coefficient Check on H and H_inv
    for row in &h {
        for &val in row {
            if !val.is_finite() {
                return Err(AlignmentError::DegenerateGeometry {
                    reason: "Non-finite coefficient in homography matrix H".to_string(),
                });
            }
        }
    }
    for row in &h_inv {
        for &val in row {
            if !val.is_finite() {
                return Err(AlignmentError::DegenerateGeometry {
                    reason: "Non-finite coefficient in inverse homography matrix H_inv".to_string(),
                });
            }
        }
    }

    // Step 3: Canonical Domain Denominator Check
    // Outer canonical corners: [TL, TR, BR, BL]
    let canon_w = ref_width as f64;
    let canon_h = ref_height as f64;
    let c_canon = [
        (-0.5, -0.5),
        (canon_w - 0.5, -0.5),
        (canon_w - 0.5, canon_h - 0.5),
        (-0.5, canon_h - 0.5),
    ];

    let grad_inv = (h_inv[2][0] * h_inv[2][0] + h_inv[2][1] * h_inv[2][1]).sqrt();
    let mut min_canon_dist = f64::INFINITY;

    for &(u, v) in &c_canon {
        let w_inv = h_inv[2][0] * u + h_inv[2][1] * v + h_inv[2][2];
        if !w_inv.is_finite() {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "canonical_domain".to_string(),
                min_distance_px: 0.0,
            });
        }
        let d = if grad_inv <= 1.0e-12 {
            // Affine transformation: denominator is constant and horizon is at infinity
            if w_inv <= 0.0 {
                0.0
            } else {
                1.0e9
            }
        } else {
            w_inv / grad_inv
        };

        if w_inv <= 0.0 || d < MIN_SAFE_VANISHING_DISTANCE_PX {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "canonical_domain".to_string(),
                min_distance_px: d,
            });
        }
        if d < min_canon_dist {
            min_canon_dist = d;
        }
    }

    // Step 4: Physical Page Corner Projection via H_inv
    let mut p_page = [(0.0, 0.0); 4];
    for (i, &(u, v)) in c_canon.iter().enumerate() {
        let w_inv = h_inv[2][0] * u + h_inv[2][1] * v + h_inv[2][2];
        if !w_inv.is_finite() || w_inv.abs() <= 1.0e-12 {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "canonical_domain".to_string(),
                min_distance_px: 0.0,
            });
        }
        let x = (h_inv[0][0] * u + h_inv[0][1] * v + h_inv[0][2]) / w_inv;
        let y = (h_inv[1][0] * u + h_inv[1][1] * v + h_inv[1][2]) / w_inv;
        if !x.is_finite() || !y.is_finite() {
            return Err(AlignmentError::DegenerateGeometry {
                reason: "Non-finite coordinates encountered in projected physical sheet corners"
                    .to_string(),
            });
        }
        p_page[i] = (x, y);
    }

    // Step 5: Physical Sheet Geometry Check (Convexity, Orientation Preservation, and Area Bounds)
    let e_page = [
        (p_page[1].0 - p_page[0].0, p_page[1].1 - p_page[0].1),
        (p_page[2].0 - p_page[1].0, p_page[2].1 - p_page[1].1),
        (p_page[3].0 - p_page[2].0, p_page[3].1 - p_page[2].1),
        (p_page[0].0 - p_page[3].0, p_page[0].1 - p_page[3].1),
    ];

    let z_page = [
        e_page[0].0 * e_page[1].1 - e_page[0].1 * e_page[1].0,
        e_page[1].0 * e_page[2].1 - e_page[1].1 * e_page[2].0,
        e_page[2].0 * e_page[3].1 - e_page[2].1 * e_page[3].0,
        e_page[3].0 * e_page[0].1 - e_page[3].1 * e_page[0].0,
    ];

    let all_pos = z_page[0] > 0.0 && z_page[1] > 0.0 && z_page[2] > 0.0 && z_page[3] > 0.0;
    let all_neg = z_page[0] < 0.0 && z_page[1] < 0.0 && z_page[2] < 0.0 && z_page[3] < 0.0;
    if all_neg {
        return Err(AlignmentError::DegenerateGeometry {
            reason:
                "Projected physical sheet quadrilateral has inverted vertex ordering (reflection/parity inversion)"
                    .to_string(),
        });
    }
    if !all_pos {
        return Err(AlignmentError::DegenerateGeometry {
            reason:
                "Projected physical sheet quadrilateral is not strictly convex (self-intersecting or concave)"
                    .to_string(),
        });
    }

    let sheet_area = 0.5
        * ((p_page[0].0 * p_page[1].1 - p_page[0].1 * p_page[1].0)
            + (p_page[1].0 * p_page[2].1 - p_page[1].1 * p_page[2].0)
            + (p_page[2].0 * p_page[3].1 - p_page[2].1 * p_page[3].0)
            + (p_page[3].0 * p_page[0].1 - p_page[3].1 * p_page[0].0))
            .abs();

    let scan_area = (scan_width as f64) * (scan_height as f64);
    let area_fraction = sheet_area / scan_area;

    if area_fraction < MIN_SHEET_AREA_FRACTION || area_fraction > MAX_SHEET_AREA_FRACTION {
        return Err(AlignmentError::ValidationFailed {
            reason: format!(
                "Projected physical sheet area fraction {:.3} is outside [{:.2}, {:.2}] of scan area",
                area_fraction, MIN_SHEET_AREA_FRACTION, MAX_SHEET_AREA_FRACTION
            ),
        });
    }

    // Step 6: Physical Sheet Denominator Check (w > 0 and d >= 20 px on Q_sheet)
    let grad_h = (h[2][0] * h[2][0] + h[2][1] * h[2][1]).sqrt();
    let mut min_sheet_dist = f64::INFINITY;

    for &(x, y) in &p_page {
        let w = h[2][0] * x + h[2][1] * y + h[2][2];
        if !w.is_finite() {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "physical_sheet".to_string(),
                min_distance_px: 0.0,
            });
        }
        let d = if grad_h <= 1.0e-12 {
            if w <= 0.0 {
                0.0
            } else {
                1.0e9
            }
        } else {
            w / grad_h
        };

        if w <= 0.0 || d < MIN_SAFE_VANISHING_DISTANCE_PX {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "physical_sheet".to_string(),
                min_distance_px: d,
            });
        }
        if d < min_sheet_dist {
            min_sheet_dist = d;
        }
    }

    // Step 7: Scan Corner Horizon Check
    let scan_w = scan_width as f64;
    let scan_h = scan_height as f64;
    let s_corners = [
        (-0.5, -0.5),
        (scan_w - 0.5, -0.5),
        (scan_w - 0.5, scan_h - 0.5),
        (-0.5, scan_h - 0.5),
    ];

    let mut min_scan_corner_dist = f64::INFINITY;
    for &(x, y) in &s_corners {
        let w = h[2][0] * x + h[2][1] * y + h[2][2];
        if !w.is_finite() {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "scan_frame".to_string(),
                min_distance_px: 0.0,
            });
        }
        let d = if grad_h <= 1.0e-12 {
            if w <= 0.0 {
                -1.0
            } else {
                1.0e9
            }
        } else {
            w / grad_h
        };
        if d < min_scan_corner_dist {
            min_scan_corner_dist = d;
        }
    }

    let horizon_crosses_scan_margin = min_scan_corner_dist <= 0.0;

    let page_corners_outside_scan = p_page
        .iter()
        .any(|&(x, y)| x < -0.5 || x > scan_w - 0.5 || y < -0.5 || y > scan_h - 0.5);

    // Step 8: Scale-Invariant DLT Condition Number Check
    if homography.condition_number > MAX_DLT_CONDITION_NUMBER {
        return Err(AlignmentError::NumericallyUnstableEstimation {
            condition_number: homography.condition_number,
        });
    }

    // Step 9: Forward-Inverse Cycle Consistency Check (< 1e-3 px)
    for (src_pt, _, _) in &correspondences {
        let denom_fwd = h[2][0] * src_pt.0 + h[2][1] * src_pt.1 + h[2][2];
        if !denom_fwd.is_finite() || denom_fwd.abs() <= 1.0e-12 {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "cycle_consistency".to_string(),
                min_distance_px: 0.0,
            });
        }
        let u_fwd = (h[0][0] * src_pt.0 + h[0][1] * src_pt.1 + h[0][2]) / denom_fwd;
        let v_fwd = (h[1][0] * src_pt.0 + h[1][1] * src_pt.1 + h[1][2]) / denom_fwd;

        let denom_rev = h_inv[2][0] * u_fwd + h_inv[2][1] * v_fwd + h_inv[2][2];
        if !denom_rev.is_finite() || denom_rev.abs() <= 1.0e-12 {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "cycle_consistency".to_string(),
                min_distance_px: 0.0,
            });
        }
        let x_rev = (h_inv[0][0] * u_fwd + h_inv[0][1] * v_fwd + h_inv[0][2]) / denom_rev;
        let y_rev = (h_inv[1][0] * u_fwd + h_inv[1][1] * v_fwd + h_inv[1][2]) / denom_rev;

        let err_x = x_rev - src_pt.0;
        let err_y = y_rev - src_pt.1;
        let err_dist = (err_x * err_x + err_y * err_y).sqrt();

        if !err_dist.is_finite() || err_dist >= MAX_CYCLE_CONSISTENCY_ERROR_PX {
            return Err(AlignmentError::ValidationFailed {
                reason: format!(
                    "Cycle consistency check failed: roundtrip error {:.4e} px exceeds threshold {:.4e} px",
                    err_dist, MAX_CYCLE_CONSISTENCY_ERROR_PX
                ),
            });
        }
    }

    let quality = AlignmentQualityMetrics {
        condition_number: homography.condition_number,
        fiducial_residual_rmse: homography.fiducial_residual_rmse,
        group_confidence_score,
        min_sheet_vanishing_distance_px: min_sheet_dist,
        min_scan_corner_vanishing_distance_px: min_scan_corner_dist,
        horizon_crosses_scan_margin,
        page_corners_outside_scan,
    };

    Ok(AlignmentTransform {
        matrix: h,
        inverse_matrix: h_inv,
        orientation,
        correspondences,
        quality,
    })
}
