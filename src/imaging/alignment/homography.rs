//! Projective homography estimation subsystem via scale-invariant normalized DLT.
//!
//! Implements Hartley coordinate pre-normalization, 8x9 algebraic constraint matrix
//! formulation, nullspace extraction via OpenCV SVD with FULL_UV, Frobenius scale
//! normalization, sign orientation convention, and scale-aware numerical invertibility
//! validation using the relative singular-value ratio sigma_3(H)/sigma_1(H) > 1e-7.

use crate::imaging::alignment::correspondence::PointPair;
use crate::imaging::alignment::error::AlignmentError;
use opencv::core::{Mat, Scalar, CV_64FC1, SVD, SVD_FULL_UV};
use opencv::prelude::*;

/// Provisional relative singular-value ratio threshold for homography numerical invertibility.
pub const EPSILON_H_INVERTIBILITY: f64 = 1.0e-7;

/// Maximum allowable condition number for the normalized DLT system A.
pub const MAX_DLT_CONDITION_NUMBER: f64 = 1.0e4;

/// Result of homography estimation and algebraic validation.
#[derive(Debug, Clone, PartialEq)]
pub struct HomographyResult {
    /// Normalized 3x3 homography matrix mapping scan pixels to canonical pixels.
    pub h: [[f64; 3]; 3],
    /// Normalized inverse 3x3 homography matrix mapping canonical pixels to scan pixels.
    pub h_inv: [[f64; 3]; 3],
    /// Hartley-normalized DLT system condition number kappa(A) = sigma_1(A) / sigma_8(A).
    pub condition_number: f64,
    /// Singular values of the 3x3 homography matrix H: [sigma_1, sigma_2, sigma_3].
    pub singular_values_h: [f64; 3],
    /// Root-mean-square solver-fit residual on the 4 fiducial correspondences in canonical pixels.
    pub fiducial_residual_rmse: f64,
}

/// Computes analytic 3x3 matrix multiplication C = A * B.
#[inline]
pub fn mat_mul_3x3(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

/// Computes analytic 3x3 matrix inversion via adjugate and determinant.
///
/// Returns `None` if the determinant is non-finite, zero, or if any inverse element is non-finite.
pub fn invert_3x3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];

    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);

    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][2] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];

    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    if !det.is_finite() || det.abs() == 0.0 {
        return None;
    }

    let inv_det = 1.0 / det;
    let inv = [
        [c00 * inv_det, c10 * inv_det, c20 * inv_det],
        [c01 * inv_det, c11 * inv_det, c21 * inv_det],
        [c02 * inv_det, c12 * inv_det, c22 * inv_det],
    ];

    for row in &inv {
        for &val in row {
            if !val.is_finite() {
                return None;
            }
        }
    }
    Some(inv)
}

/// Frobenius norm of a 3x3 matrix.
#[inline]
pub fn frobenius_norm_3x3(m: &[[f64; 3]; 3]) -> f64 {
    m.iter()
        .flat_map(|r| r.iter())
        .map(|x| x * x)
        .sum::<f64>()
        .sqrt()
}

/// Estimates a projective homography matrix mapping continuous scan coordinates (x, y)
/// to canonical coordinates (u, v) using scale-invariant Hartley-normalized DLT via SVD.
///
/// # Arguments
/// * `correspondences` - Exactly 4 correspondence pairs: `[PointPair; 4]`.
///
/// # Errors
/// Returns [`AlignmentError`] if:
/// - Any input coordinate is non-finite (`DegenerateGeometry`).
/// - Source or destination points have zero/near-zero spatial dispersion (`DegenerateGeometry`).
/// - DLT system constraint matrix is rank-deficient: $\sigma_8(A) < 10^{-7}$ (`DegenerateGeometry`).
/// - DLT system condition number $\kappa(A) > 10^4$ (`NumericallyUnstableEstimation`).
/// - SVD decomposition fails (`HomographyComputationFailed`).
/// - Singular values of $H$ are non-finite (`ValidationFailed`).
/// - Homography is numerically singular: $\sigma_3(H) / \sigma_1(H) \le 10^{-7}$ (`HomographyComputationFailed`).
/// - Matrix inversion produces non-finite coefficients (`HomographyComputationFailed`).
pub fn estimate_homography(
    correspondences: &[PointPair; 4],
) -> Result<HomographyResult, AlignmentError> {
    // 1. Validate all input coordinates for finite numbers
    for (i, (src, dst)) in correspondences.iter().enumerate() {
        if !src.0.is_finite() || !src.1.is_finite() || !dst.0.is_finite() || !dst.1.is_finite() {
            return Err(AlignmentError::DegenerateGeometry {
                reason: format!(
                    "Correspondence {} contains non-finite coordinates: src=({:?}, {:?}), dst=({:?}, {:?})",
                    i, src.0, src.1, dst.0, dst.1
                ),
            });
        }
    }

    let src_pts = [
        correspondences[0].0,
        correspondences[1].0,
        correspondences[2].0,
        correspondences[3].0,
    ];
    let dst_pts = [
        correspondences[0].1,
        correspondences[1].1,
        correspondences[2].1,
        correspondences[3].1,
    ];

    // 2. Step 1: Hartley Coordinate Pre-Normalization
    let src_mean_x = 0.25 * (src_pts[0].0 + src_pts[1].0 + src_pts[2].0 + src_pts[3].0);
    let src_mean_y = 0.25 * (src_pts[0].1 + src_pts[1].1 + src_pts[2].1 + src_pts[3].1);

    let dst_mean_u = 0.25 * (dst_pts[0].0 + dst_pts[1].0 + dst_pts[2].0 + dst_pts[3].0);
    let dst_mean_v = 0.25 * (dst_pts[0].1 + dst_pts[1].1 + dst_pts[2].1 + dst_pts[3].1);

    let mut src_dist_sum = 0.0;
    for p in &src_pts {
        let dx = p.0 - src_mean_x;
        let dy = p.1 - src_mean_y;
        src_dist_sum += (dx * dx + dy * dy).sqrt();
    }
    let src_mean_dist = 0.25 * src_dist_sum;

    let mut dst_dist_sum = 0.0;
    for p in &dst_pts {
        let du = p.0 - dst_mean_u;
        let dv = p.1 - dst_mean_v;
        dst_dist_sum += (du * du + dv * dv).sqrt();
    }
    let dst_mean_dist = 0.25 * dst_dist_sum;

    if src_mean_dist <= 1e-7 || dst_mean_dist <= 1e-7 {
        return Err(AlignmentError::DegenerateGeometry {
            reason: "Fiducial point dispersion is degenerate (points are coincident)".to_string(),
        });
    }

    let sqrt_2 = std::f64::consts::SQRT_2;
    let s_x = sqrt_2 / src_mean_dist;
    let s_u = sqrt_2 / dst_mean_dist;

    let t_src = [
        [s_x, 0.0, -s_x * src_mean_x],
        [0.0, s_x, -s_x * src_mean_y],
        [0.0, 0.0, 1.0],
    ];

    let t_dst_inv = [
        [1.0 / s_u, 0.0, dst_mean_u],
        [0.0, 1.0 / s_u, dst_mean_v],
        [0.0, 0.0, 1.0],
    ];

    let norm_src: [(f64, f64); 4] = [
        (
            s_x * (src_pts[0].0 - src_mean_x),
            s_x * (src_pts[0].1 - src_mean_y),
        ),
        (
            s_x * (src_pts[1].0 - src_mean_x),
            s_x * (src_pts[1].1 - src_mean_y),
        ),
        (
            s_x * (src_pts[2].0 - src_mean_x),
            s_x * (src_pts[2].1 - src_mean_y),
        ),
        (
            s_x * (src_pts[3].0 - src_mean_x),
            s_x * (src_pts[3].1 - src_mean_y),
        ),
    ];

    let norm_dst: [(f64, f64); 4] = [
        (
            s_u * (dst_pts[0].0 - dst_mean_u),
            s_u * (dst_pts[0].1 - dst_mean_v),
        ),
        (
            s_u * (dst_pts[1].0 - dst_mean_u),
            s_u * (dst_pts[1].1 - dst_mean_v),
        ),
        (
            s_u * (dst_pts[2].0 - dst_mean_u),
            s_u * (dst_pts[2].1 - dst_mean_v),
        ),
        (
            s_u * (dst_pts[3].0 - dst_mean_u),
            s_u * (dst_pts[3].1 - dst_mean_v),
        ),
    ];

    // 3. Step 2: Form 8x9 Constraint Matrix A
    let mut a_mat = Mat::new_rows_cols_with_default(8, 9, CV_64FC1, Scalar::all(0.0))
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;

    for i in 0..4 {
        let (xi, yi) = norm_src[i];
        let (ui, vi) = norm_dst[i];

        // Row 2i: [0, 0, 0, -xi, -yi, -1, vi*xi, vi*yi, vi]
        let r0 = (2 * i) as i32;
        *a_mat
            .at_2d_mut::<f64>(r0, 0)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 0.0;
        *a_mat
            .at_2d_mut::<f64>(r0, 1)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 0.0;
        *a_mat
            .at_2d_mut::<f64>(r0, 2)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 0.0;
        *a_mat
            .at_2d_mut::<f64>(r0, 3)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = -xi;
        *a_mat
            .at_2d_mut::<f64>(r0, 4)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = -yi;
        *a_mat
            .at_2d_mut::<f64>(r0, 5)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = -1.0;
        *a_mat
            .at_2d_mut::<f64>(r0, 6)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = vi * xi;
        *a_mat
            .at_2d_mut::<f64>(r0, 7)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = vi * yi;
        *a_mat
            .at_2d_mut::<f64>(r0, 8)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = vi;

        // Row 2i+1: [xi, yi, 1, 0, 0, 0, -ui*xi, -ui*yi, -ui]
        let r1 = (2 * i + 1) as i32;
        *a_mat
            .at_2d_mut::<f64>(r1, 0)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = xi;
        *a_mat
            .at_2d_mut::<f64>(r1, 1)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = yi;
        *a_mat
            .at_2d_mut::<f64>(r1, 2)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 1.0;
        *a_mat
            .at_2d_mut::<f64>(r1, 3)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 0.0;
        *a_mat
            .at_2d_mut::<f64>(r1, 4)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 0.0;
        *a_mat
            .at_2d_mut::<f64>(r1, 5)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = 0.0;
        *a_mat
            .at_2d_mut::<f64>(r1, 6)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = -ui * xi;
        *a_mat
            .at_2d_mut::<f64>(r1, 7)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = -ui * yi;
        *a_mat
            .at_2d_mut::<f64>(r1, 8)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = -ui;
    }

    // 4. Step 3: Exact SVD Call with FULL_UV
    let mut w = Mat::default();
    let mut u = Mat::default();
    let mut vt = Mat::default();

    SVD::compute_ext(&a_mat, &mut w, &mut u, &mut vt, SVD_FULL_UV)
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;

    let sigma_1 = *w
        .at_2d::<f64>(0, 0)
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;
    let sigma_8 = *w
        .at_2d::<f64>(7, 0)
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;

    if !sigma_8.is_finite() || sigma_8 < 1.0e-7 {
        return Err(AlignmentError::DegenerateGeometry {
            reason: "Estimation matrix A is rank-deficient (sigma_8 near zero)".to_string(),
        });
    }

    let kappa_a = sigma_1 / sigma_8;
    if kappa_a > MAX_DLT_CONDITION_NUMBER {
        return Err(AlignmentError::NumericallyUnstableEstimation {
            condition_number: kappa_a,
        });
    }

    // Extract 9th right-singular vector from 9th row (row index 8) of 9x9 Vt
    let mut h_vec = [0.0; 9];
    for (col, val) in h_vec.iter_mut().enumerate() {
        *val = *vt
            .at_2d::<f64>(8, col as i32)
            .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;
    }

    let h_tilde = [
        [h_vec[0], h_vec[1], h_vec[2]],
        [h_vec[3], h_vec[4], h_vec[5]],
        [h_vec[6], h_vec[7], h_vec[8]],
    ];

    // 5. Step 4: Denormalization: H = T_dst^-1 * H_tilde * T_src
    let h_denorm = mat_mul_3x3(&t_dst_inv, &mat_mul_3x3(&h_tilde, &t_src));

    // 6. Step 5: Frobenius Normalization & Sign Convention
    let norm_h = frobenius_norm_3x3(&h_denorm);
    if norm_h <= 1.0e-15 || !norm_h.is_finite() {
        return Err(AlignmentError::DegenerateGeometry {
            reason: "Homography Frobenius norm is degenerate".to_string(),
        });
    }

    let mut h = [
        [
            h_denorm[0][0] / norm_h,
            h_denorm[0][1] / norm_h,
            h_denorm[0][2] / norm_h,
        ],
        [
            h_denorm[1][0] / norm_h,
            h_denorm[1][1] / norm_h,
            h_denorm[1][2] / norm_h,
        ],
        [
            h_denorm[2][0] / norm_h,
            h_denorm[2][1] / norm_h,
            h_denorm[2][2] / norm_h,
        ],
    ];

    // Evaluate denominator at physical sheet centroid
    let w_center = h[2][0] * src_mean_x + h[2][1] * src_mean_y + h[2][2];
    if w_center < 0.0 {
        for row in &mut h {
            for val in row {
                *val = -*val;
            }
        }
    }

    // Verify all coefficients of H are finite
    for row in &h {
        for &val in row {
            if !val.is_finite() {
                return Err(AlignmentError::DegenerateGeometry {
                    reason: "Non-finite coefficient in homography matrix H".to_string(),
                });
            }
        }
    }

    // 7. Step 6: Scale-Aware Invertibility Validation on H
    let mut h_mat = Mat::new_rows_cols_with_default(3, 3, CV_64FC1, Scalar::all(0.0))
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;
    for (r, row) in h.iter().enumerate() {
        for (c, &val) in row.iter().enumerate() {
            *h_mat
                .at_2d_mut::<f64>(r as i32, c as i32)
                .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))? = val;
        }
    }

    let mut w_h = Mat::default();
    SVD::compute_def(&h_mat, &mut w_h).map_err(|e| {
        AlignmentError::HomographyComputationFailed(format!(
            "SVD decomposition of H failed during invertibility validation: {}",
            e
        ))
    })?;

    let s1_h = *w_h
        .at_2d::<f64>(0, 0)
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;
    let s2_h = *w_h
        .at_2d::<f64>(1, 0)
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;
    let s3_h = *w_h
        .at_2d::<f64>(2, 0)
        .map_err(|e| AlignmentError::HomographyComputationFailed(e.to_string()))?;

    if !s1_h.is_finite() || !s2_h.is_finite() || !s3_h.is_finite() {
        return Err(AlignmentError::ValidationFailed {
            reason: "Non-finite singular values encountered in homography matrix H".to_string(),
        });
    }

    let r_inv = if s1_h > 1.0e-15 { s3_h / s1_h } else { 0.0 };
    if r_inv <= EPSILON_H_INVERTIBILITY {
        return Err(AlignmentError::HomographyComputationFailed(format!(
            "Homography matrix H is numerically singular: relative singular ratio sigma_3/sigma_1 = {:.2e} <= epsilon_H",
            r_inv
        )));
    }

    // 8. Step 7: Inverse Computation and Finite Verification
    let inv_raw = invert_3x3(&h).ok_or_else(|| {
        AlignmentError::HomographyComputationFailed(
            "Inversion produced non-finite coefficients in H_inv".to_string(),
        )
    })?;

    let norm_h_inv = frobenius_norm_3x3(&inv_raw);
    if norm_h_inv <= 1.0e-15 || !norm_h_inv.is_finite() {
        return Err(AlignmentError::HomographyComputationFailed(
            "Inverse matrix norm is degenerate".to_string(),
        ));
    }

    let mut h_inv = [
        [
            inv_raw[0][0] / norm_h_inv,
            inv_raw[0][1] / norm_h_inv,
            inv_raw[0][2] / norm_h_inv,
        ],
        [
            inv_raw[1][0] / norm_h_inv,
            inv_raw[1][1] / norm_h_inv,
            inv_raw[1][2] / norm_h_inv,
        ],
        [
            inv_raw[2][0] / norm_h_inv,
            inv_raw[2][1] / norm_h_inv,
            inv_raw[2][2] / norm_h_inv,
        ],
    ];

    // Ensure w_inv_center > 0 at canonical centroid
    let w_inv_center = h_inv[2][0] * dst_mean_u + h_inv[2][1] * dst_mean_v + h_inv[2][2];
    if w_inv_center < 0.0 {
        for row in &mut h_inv {
            for val in row {
                *val = -*val;
            }
        }
    }

    // 9. Step 8: Compute fiducial residual RMSE
    let mut residual_sum_sq = 0.0;
    for i in 0..4 {
        let (x, y) = src_pts[i];
        let (u_target, v_target) = dst_pts[i];

        let denom = h[2][0] * x + h[2][1] * y + h[2][2];
        if denom.abs() <= 1.0e-12 {
            return Err(AlignmentError::InvalidProjectiveDenominator {
                domain: "fiducial_correspondence".to_string(),
                min_distance_px: 0.0,
            });
        }

        let u_proj = (h[0][0] * x + h[0][1] * y + h[0][2]) / denom;
        let v_proj = (h[1][0] * x + h[1][1] * y + h[1][2]) / denom;

        let du = u_proj - u_target;
        let dv = v_proj - v_target;
        residual_sum_sq += du * du + dv * dv;
    }
    let fiducial_residual_rmse = (0.25 * residual_sum_sq).sqrt();

    Ok(HomographyResult {
        h,
        h_inv,
        condition_number: kappa_a,
        singular_values_h: [s1_h, s2_h, s3_h],
        fiducial_residual_rmse,
    })
}
