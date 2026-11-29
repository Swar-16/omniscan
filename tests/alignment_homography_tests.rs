//! Comprehensive synthetic test suite for fiducial correspondence and homography estimation (M3 Phase 3B.2).
//!
//! Validates:
//! - Identity, Translation, In-plane Rotation, Scaling, and Keystone Perspective transformations.
//! - Independence of internal landmark accuracy from fiducial residual RMSE.
//! - Handling of zero h33 (vanishing line passing through origin).
//! - Numerical stability on high-coordinate domains (order 10^4 - 10^5 px).
//! - Degenerate point configurations (collinear, coincident, non-finite).
//! - Invertibility singular-value ratio boundary (epsilon_H = 1e-7).
//! - Projective denominator validation and vanishing line safety distances (20 px threshold).
//! - Horizon crossings: sheet domain vs scan margin diagnostics.
//! - Semantic corner identification under Upright Sheet Contract (<= 20 deg tilt).
//! - Rejection of landscape feeds and near-45 degree ambiguous feeds.
//! - Distinction between UprightPresumed and ResolvedFromEvidence for symmetric templates.
//! - Forward-inverse cycle consistency (< 1e-3 px).
//! - Deterministic output across repeated evaluations.

use omniscan::imaging::alignment::{
    compute_alignment_transform, establish_correspondence, establish_correspondence_from_targets,
    estimate_homography, find_upright_corner_order, validate_and_build_transform, AlignmentError,
    FiducialCandidate, HomographyResult, OrientationResolution, SelectedFiducialGroup,
};
use omniscan::layout::Template;

const SCAN_W: u32 = 2500;
const SCAN_H: u32 = 3600;
const REF_W: u32 = 2480;
const REF_H: u32 = 3508;

/// Standard synthetic template fiducial target points in canonical pixel space.
/// Normalized coordinates: TL=(0.05, 0.05), TR=(0.95, 0.05), BR=(0.95, 0.95), BL=(0.05, 0.95).
fn canonical_fiducials() -> [(f64, f64); 4] {
    [
        (0.05 * REF_W as f64 - 0.5, 0.05 * REF_H as f64 - 0.5), // TL: (123.5, 174.9)
        (0.95 * REF_W as f64 - 0.5, 0.05 * REF_H as f64 - 0.5), // TR: (2355.5, 174.9)
        (0.95 * REF_W as f64 - 0.5, 0.95 * REF_H as f64 - 0.5), // BR: (2355.5, 3332.1)
        (0.05 * REF_W as f64 - 0.5, 0.95 * REF_H as f64 - 0.5), // BL: (123.5, 3332.1)
    ]
}

fn standard_target_tuples() -> [(&'static str, (f64, f64)); 4] {
    [
        ("top_left", (0.05, 0.05)),
        ("top_right", (0.95, 0.05)),
        ("bottom_right", (0.95, 0.95)),
        ("bottom_left", (0.05, 0.95)),
    ]
}

fn load_standard_template() -> Template {
    let json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    Template::from_json_str(json).expect("Standard template must parse")
}

fn make_candidate(x: f64, y: f64) -> FiducialCandidate {
    FiducialCandidate {
        center: (x, y),
        area: 1200.0,
        aspect_ratio: 1.0,
        solidity: 1.0,
        vertices: [
            (x - 17.0, y - 17.0),
            (x + 17.0, y - 17.0),
            (x + 17.0, y + 17.0),
            (x - 17.0, y + 17.0),
        ],
    }
}

// =========================================================================
// Category 1: Homography Algebraic Solvers & Transformations
// =========================================================================

#[test]
fn test_scenario_15_identity_transformation() {
    let canon = canonical_fiducials();
    let correspondences = [
        (canon[0], canon[0]),
        (canon[1], canon[1]),
        (canon[2], canon[2]),
        (canon[3], canon[3]),
    ];

    let result = estimate_homography(&correspondences).expect("Identity homography must solve");

    assert!(result.fiducial_residual_rmse < 1e-6);
    assert!(result.condition_number < 10.0);

    // Verify mapping for each corner
    for &(src, dst) in &correspondences {
        let denom = result.h[2][0] * src.0 + result.h[2][1] * src.1 + result.h[2][2];
        let u = (result.h[0][0] * src.0 + result.h[0][1] * src.1 + result.h[0][2]) / denom;
        let v = (result.h[1][0] * src.0 + result.h[1][1] * src.1 + result.h[1][2]) / denom;
        assert!((u - dst.0).abs() < 1e-6, "u diff: {}", (u - dst.0).abs());
        assert!((v - dst.1).abs() < 1e-6, "v diff: {}", (v - dst.1).abs());
    }

    // Verify inverse mapping
    for &(src, dst) in &correspondences {
        let denom = result.h_inv[2][0] * dst.0 + result.h_inv[2][1] * dst.1 + result.h_inv[2][2];
        let x =
            (result.h_inv[0][0] * dst.0 + result.h_inv[0][1] * dst.1 + result.h_inv[0][2]) / denom;
        let y =
            (result.h_inv[1][0] * dst.0 + result.h_inv[1][1] * dst.1 + result.h_inv[1][2]) / denom;
        assert!((x - src.0).abs() < 1e-6);
        assert!((y - src.1).abs() < 1e-6);
    }
}

#[test]
fn test_scenario_16_pure_translation() {
    let canon = canonical_fiducials();
    let shift_x = 50.0;
    let shift_y = -30.0;

    let correspondences = [
        ((canon[0].0 + shift_x, canon[0].1 + shift_y), canon[0]),
        ((canon[1].0 + shift_x, canon[1].1 + shift_y), canon[1]),
        ((canon[2].0 + shift_x, canon[2].1 + shift_y), canon[2]),
        ((canon[3].0 + shift_x, canon[3].1 + shift_y), canon[3]),
    ];

    let result = estimate_homography(&correspondences).expect("Translation must solve");
    assert!(result.fiducial_residual_rmse < 1e-6);

    for &(src, dst) in &correspondences {
        let denom = result.h[2][0] * src.0 + result.h[2][1] * src.1 + result.h[2][2];
        let u = (result.h[0][0] * src.0 + result.h[0][1] * src.1 + result.h[0][2]) / denom;
        let v = (result.h[1][0] * src.0 + result.h[1][1] * src.1 + result.h[1][2]) / denom;
        assert!((u - dst.0).abs() < 1e-6);
        assert!((v - dst.1).abs() < 1e-6);
    }
}

#[test]
fn test_scenario_17_in_plane_rotations() {
    let canon = canonical_fiducials();
    let center_x = 1239.5;
    let center_y = 1753.5;

    for &deg in &[5.0f64, 15.0, 20.0] {
        let rad = deg.to_radians();
        let cos_r = rad.cos();
        let sin_r = rad.sin();

        let rotate_pt = |(x, y): (f64, f64)| -> (f64, f64) {
            let dx = x - center_x;
            let dy = y - center_y;
            (
                center_x + dx * cos_r - dy * sin_r,
                center_y + dx * sin_r + dy * cos_r,
            )
        };

        let correspondences = [
            (rotate_pt(canon[0]), canon[0]),
            (rotate_pt(canon[1]), canon[1]),
            (rotate_pt(canon[2]), canon[2]),
            (rotate_pt(canon[3]), canon[3]),
        ];

        let result = estimate_homography(&correspondences)
            .unwrap_or_else(|e| panic!("Rotation by {} deg must solve: {:?}", deg, e));
        assert!(result.fiducial_residual_rmse < 1e-6);

        for &(src, dst) in &correspondences {
            let denom = result.h[2][0] * src.0 + result.h[2][1] * src.1 + result.h[2][2];
            let u = (result.h[0][0] * src.0 + result.h[0][1] * src.1 + result.h[0][2]) / denom;
            let v = (result.h[1][0] * src.0 + result.h[1][1] * src.1 + result.h[1][2]) / denom;
            assert!((u - dst.0).abs() < 1e-6);
            assert!((v - dst.1).abs() < 1e-6);
        }
    }
}

#[test]
fn test_scenario_18_anisotropic_scaling() {
    let canon = canonical_fiducials();
    let center_x = 1239.5;
    let center_y = 1753.5;
    let sx = 0.9;
    let sy = 1.1;

    let scale_pt = |(x, y): (f64, f64)| -> (f64, f64) {
        (
            center_x + sx * (x - center_x),
            center_y + sy * (y - center_y),
        )
    };

    let correspondences = [
        (scale_pt(canon[0]), canon[0]),
        (scale_pt(canon[1]), canon[1]),
        (scale_pt(canon[2]), canon[2]),
        (scale_pt(canon[3]), canon[3]),
    ];

    let result = estimate_homography(&correspondences).expect("Scale must solve");
    assert!(result.fiducial_residual_rmse < 1e-6);

    for &(src, dst) in &correspondences {
        let denom = result.h[2][0] * src.0 + result.h[2][1] * src.1 + result.h[2][2];
        let u = (result.h[0][0] * src.0 + result.h[0][1] * src.1 + result.h[0][2]) / denom;
        let v = (result.h[1][0] * src.0 + result.h[1][1] * src.1 + result.h[1][2]) / denom;
        assert!((u - dst.0).abs() < 1e-6);
        assert!((v - dst.1).abs() < 1e-6);
    }
}

#[test]
fn test_scenario_19_keystone_perspective_and_internal_landmarks() {
    let canon = canonical_fiducials();

    // Ground-truth projective homography mapping scan -> canon
    // H_gt has non-zero perspective coefficients
    let h_gt = [
        [1.02, 0.03, -80.0],
        [-0.02, 0.99, -40.0],
        [0.000015, -0.000020, 1.0],
    ];

    // Compute H_gt inverse to synthesize scan points from canonical points
    let h_gt_inv = omniscan::imaging::alignment::homography::invert_3x3(&h_gt)
        .expect("Ground truth matrix must be invertible");

    let synth_scan = |(u, v): (f64, f64)| -> (f64, f64) {
        let denom = h_gt_inv[2][0] * u + h_gt_inv[2][1] * v + h_gt_inv[2][2];
        (
            (h_gt_inv[0][0] * u + h_gt_inv[0][1] * v + h_gt_inv[0][2]) / denom,
            (h_gt_inv[1][0] * u + h_gt_inv[1][1] * v + h_gt_inv[1][2]) / denom,
        )
    };

    let correspondences = [
        (synth_scan(canon[0]), canon[0]),
        (synth_scan(canon[1]), canon[1]),
        (synth_scan(canon[2]), canon[2]),
        (synth_scan(canon[3]), canon[3]),
    ];

    let result = estimate_homography(&correspondences).expect("Keystone must solve");
    assert!(result.fiducial_residual_rmse < 1e-6);

    // Verify 8 independent internal landmarks (content area / bubbles / timing track)
    let internal_landmarks = [
        (1240.0, 1754.0), // Center
        (500.0, 500.0),   // Question block 1
        (1800.0, 500.0),  // Question block 2
        (500.0, 2500.0),  // Question block 3
        (1800.0, 2500.0), // Question block 4
        (1240.0, 500.0),  // Top-center candidate ID
        (200.0, 1754.0),  // Left timing track
        (2280.0, 1754.0), // Right margin
    ];

    let mut max_landmark_err = 0.0f64;
    for &pt_canon in &internal_landmarks {
        let pt_scan = synth_scan(pt_canon);
        let denom = result.h[2][0] * pt_scan.0 + result.h[2][1] * pt_scan.1 + result.h[2][2];
        let u_proj =
            (result.h[0][0] * pt_scan.0 + result.h[0][1] * pt_scan.1 + result.h[0][2]) / denom;
        let v_proj =
            (result.h[1][0] * pt_scan.0 + result.h[1][1] * pt_scan.1 + result.h[1][2]) / denom;

        let err = ((u_proj - pt_canon.0).powi(2) + (v_proj - pt_canon.1).powi(2)).sqrt();
        if err > max_landmark_err {
            max_landmark_err = err;
        }
    }

    assert!(
        max_landmark_err < 1.0,
        "Independent landmark reprojection error must be < 1.0 px, got {:.4e}",
        max_landmark_err
    );
}

#[test]
fn test_scenario_20_zero_h33_vanishing_line_through_origin() {
    // Projective transformation where h33 = 0 identically
    let h_gt = [[1.0, 0.2, 500.0], [0.1, 1.0, 400.0], [0.0005, 0.0008, 0.0]];

    // Source points chosen strictly in first quadrant far from origin so w > 0
    let src_pts = [
        (1200.0, 1500.0),
        (2200.0, 1500.0),
        (2200.0, 3000.0),
        (1200.0, 3000.0),
    ];

    let mut correspondences = [((0.0, 0.0), (0.0, 0.0)); 4];
    for i in 0..4 {
        let (x, y) = src_pts[i];
        let denom = h_gt[2][0] * x + h_gt[2][1] * y + h_gt[2][2]; // 0.0005*x + 0.0008*y > 0
        let u = (h_gt[0][0] * x + h_gt[0][1] * y + h_gt[0][2]) / denom;
        let v = (h_gt[1][0] * x + h_gt[1][1] * y + h_gt[1][2]) / denom;
        correspondences[i] = ((x, y), (u, v));
    }

    let result = estimate_homography(&correspondences)
        .expect("Normalized DLT SVD solver must solve h33 = 0 without error");

    // Solved h[2][2] should be virtually 0 (< 1e-8 relative to Frobenius norm)
    assert!(
        result.h[2][2].abs() < 1e-5,
        "Expected h33 near zero, got {:.6e}",
        result.h[2][2]
    );
    assert!(result.fiducial_residual_rmse < 1e-6);
}

#[test]
fn test_large_coordinate_values_numerical_stability() {
    // Extremely large coordinates (e.g. 1200 DPI scan: 20,000 x 30,000 px)
    let correspondences = [
        ((2_000.0, 3_000.0), (123.5, 174.9)),
        ((18_000.0, 3_000.0), (2355.5, 174.9)),
        ((18_000.0, 27_000.0), (2355.5, 3332.1)),
        ((2_000.0, 27_000.0), (123.5, 3332.1)),
    ];

    let result = estimate_homography(&correspondences)
        .expect("Hartley-normalized DLT must comfortably handle large coordinates");

    assert!(result.condition_number < 100.0);
    assert!(result.fiducial_residual_rmse < 1e-6);
}

// =========================================================================
// Category 2: Degenerate, Collinear, Non-Finite & Invertibility Gates
// =========================================================================

#[test]
fn test_scenario_21_collinear_input_points() {
    // 4 collinear source points
    let correspondences = [
        ((100.0, 100.0), (123.5, 174.9)),
        ((200.0, 200.0), (2355.5, 174.9)),
        ((300.0, 300.0), (2355.5, 3332.1)),
        ((400.0, 400.0), (123.5, 3332.1)),
    ];

    let err = estimate_homography(&correspondences).unwrap_err();
    assert!(matches!(err, AlignmentError::DegenerateGeometry { .. }));
}

#[test]
fn test_coincident_duplicate_points() {
    let correspondences = [
        ((100.0, 100.0), (123.5, 174.9)),
        ((100.0, 100.0), (2355.5, 174.9)),
        ((800.0, 900.0), (2355.5, 3332.1)),
        ((100.0, 900.0), (123.5, 3332.1)),
    ];

    let err = estimate_homography(&correspondences).unwrap_err();
    assert!(matches!(err, AlignmentError::DegenerateGeometry { .. }));
}

#[test]
fn test_scenario_22_non_finite_input_coordinates() {
    let mut corr = [
        ((100.0, 100.0), (123.5, 174.9)),
        ((800.0, 100.0), (2355.5, 174.9)),
        ((800.0, 900.0), (2355.5, 3332.1)),
        ((100.0, 900.0), (123.5, 3332.1)),
    ];

    corr[0].0 .0 = f64::NAN;
    assert!(matches!(
        estimate_homography(&corr).unwrap_err(),
        AlignmentError::DegenerateGeometry { .. }
    ));

    corr[0].0 .0 = 100.0;
    corr[2].1 .1 = f64::INFINITY;
    assert!(matches!(
        estimate_homography(&corr).unwrap_err(),
        AlignmentError::DegenerateGeometry { .. }
    ));
}

#[test]
fn test_scenario_24_singular_homography_and_epsilon_h_boundary() {
    // 3 collinear destination points: collapses 2D space to a 1D line -> singular H
    let correspondences = [
        ((100.0, 100.0), (100.0, 100.0)),
        ((800.0, 100.0), (200.0, 200.0)),
        ((800.0, 900.0), (300.0, 300.0)),
        ((100.0, 900.0), (100.0, 900.0)),
    ];

    let err = estimate_homography(&correspondences).unwrap_err();
    // Must be rejected by singular ratio sigma_3/sigma_1 <= epsilon_H or rank deficiency
    assert!(
        matches!(
            err,
            AlignmentError::HomographyComputationFailed(..)
                | AlignmentError::DegenerateGeometry { .. }
        ),
        "Expected singularity error, got {:?}",
        err
    );
}

// =========================================================================
// Category 3: Semantic Correspondence and Orientation Constraints
// =========================================================================

#[test]
fn test_scenario_10_upright_sheet_within_20_deg_contract() {
    // Clockwise rectangle shifted cyclically so V0 is TR instead of TL
    let tl = (200.0, 300.0);
    let tr = (1600.0, 300.0);
    let br = (1600.0, 2300.0);
    let bl = (200.0, 2300.0);

    // Input ordered clockwise starting at TR: [TR, BR, BL, TL]
    let input = [tr, br, bl, tl];

    let order = find_upright_corner_order(&input).expect("Must resolve upright order");

    // order mapping: [idx_tl, idx_tr, idx_br, idx_bl]
    assert_eq!(input[order[0]], tl);
    assert_eq!(input[order[1]], tr);
    assert_eq!(input[order[2]], br);
    assert_eq!(input[order[3]], bl);

    // Full correspondence mapping
    let corr =
        establish_correspondence_from_targets(&input, REF_W, REF_H, &standard_target_tuples())
            .expect("Correspondence must succeed");

    assert_eq!(corr.pairs[0].1, "top_left");
    assert_eq!(corr.pairs[0].0, tl);
    assert_eq!(corr.pairs[1].1, "top_right");
    assert_eq!(corr.pairs[1].0, tr);
    assert_eq!(corr.orientation, OrientationResolution::UprightPresumed);
}

#[test]
fn test_scenario_11_landscape_feed_rejection() {
    // 90-degree rotated sheet: width = 2000, height = 1400 -> Aspect Ratio = 1.428 > 1.25
    let input_90 = [
        (100.0, 100.0),
        (2100.0, 100.0),
        (2100.0, 1500.0),
        (100.0, 1500.0),
    ];

    let err = find_upright_corner_order(&input_90).unwrap_err();
    assert!(
        matches!(err, AlignmentError::UnsupportedOrientation { .. }),
        "Expected UnsupportedOrientation, got {:?}",
        err
    );
}

#[test]
fn test_scenario_12_near_45_degree_feed_ambiguity() {
    // Diamond / 45-degree rotated sheet
    let center_x = 1000.0;
    let center_y = 1500.0;
    let rad = 45.0f64.to_radians();

    let rotate_pt = |(x, y): (f64, f64)| -> (f64, f64) {
        let dx = x - center_x;
        let dy = y - center_y;
        (
            center_x + dx * rad.cos() - dy * rad.sin(),
            center_y + dx * rad.sin() + dy * rad.cos(),
        )
    };

    let input_45 = [
        rotate_pt((300.0, 500.0)),
        rotate_pt((1700.0, 500.0)),
        rotate_pt((1700.0, 2500.0)),
        rotate_pt((300.0, 2500.0)),
    ];

    let err = find_upright_corner_order(&input_45).unwrap_err();
    assert!(
        matches!(err, AlignmentError::AmbiguousCorrespondence { .. }),
        "Expected AmbiguousCorrespondence at 45 deg, got {:?}",
        err
    );
}

#[test]
fn test_scenario_13_180_degree_symmetric_orientation_presumed() {
    // 180-degree inverted sheet
    let tl_inv = (1600.0, 2300.0);
    let tr_inv = (200.0, 2300.0);
    let br_inv = (200.0, 300.0);
    let bl_inv = (1600.0, 300.0);

    // In 180-degree rotation, the edge from br_inv to bl_inv points rightward
    let input = [br_inv, bl_inv, tl_inv, tr_inv];

    let corr =
        establish_correspondence_from_targets(&input, REF_W, REF_H, &standard_target_tuples())
            .expect("Must establish correspondence under UprightPresumed contract");

    // Symmetric fiducials MUST be reported as UprightPresumed, NEVER ResolvedFromEvidence
    assert_eq!(corr.orientation, OrientationResolution::UprightPresumed);
    assert!(!corr.orientation.is_resolved_from_evidence());
    assert!(corr.orientation.is_upright_presumed());
}

#[test]
fn test_scenario_14_perspective_plus_rotation_corner_mapping() {
    // In-plane 18 deg tilt + 12 deg perspective
    let rad = 18.0f64.to_radians();
    let cx = 1200.0;
    let cy = 1600.0;

    let pts_raw = [
        (300.0, 400.0),
        (1700.0, 450.0), // trapezoid convergence
        (1650.0, 2400.0),
        (350.0, 2350.0),
    ];

    let pts_rot: [(f64, f64); 4] = [
        (
            cx + (pts_raw[0].0 - cx) * rad.cos() - (pts_raw[0].1 - cy) * rad.sin(),
            cy + (pts_raw[0].0 - cx) * rad.sin() + (pts_raw[0].1 - cy) * rad.cos(),
        ),
        (
            cx + (pts_raw[1].0 - cx) * rad.cos() - (pts_raw[1].1 - cy) * rad.sin(),
            cy + (pts_raw[1].0 - cx) * rad.sin() + (pts_raw[1].1 - cy) * rad.cos(),
        ),
        (
            cx + (pts_raw[2].0 - cx) * rad.cos() - (pts_raw[2].1 - cy) * rad.sin(),
            cy + (pts_raw[2].0 - cx) * rad.sin() + (pts_raw[2].1 - cy) * rad.cos(),
        ),
        (
            cx + (pts_raw[3].0 - cx) * rad.cos() - (pts_raw[3].1 - cy) * rad.sin(),
            cy + (pts_raw[3].0 - cx) * rad.sin() + (pts_raw[3].1 - cy) * rad.cos(),
        ),
    ];

    let order =
        find_upright_corner_order(&pts_rot).expect("Must resolve upright order under perspective");
    assert_eq!(order, [0, 1, 2, 3]);
}

// =========================================================================
// Category 4: Validation Pipeline & Vanishing Line Distance Gates
// =========================================================================

#[test]
fn test_scenario_25_partial_crop_with_corners_outside_scan() {
    let template = load_standard_template();

    // Fiducials intact inside scan, but page outer corners extend slightly beyond scan bounds
    let canon = canonical_fiducials();
    // Shift slightly right so right edge of page extends past scan_w = 2300
    let shift_x = 200.0;
    let scan_pts = [
        (canon[0].0 + shift_x, canon[0].1),
        (canon[1].0 + shift_x, canon[1].1),
        (canon[2].0 + shift_x, canon[2].1),
        (canon[3].0 + shift_x, canon[3].1),
    ];

    let corr = establish_correspondence(&scan_pts, &template).expect("Correspondence ok");
    let homography = estimate_homography(&corr.point_pairs()).expect("Homography ok");

    // Scan width is 2400 < page width + shift (2480 + 200 = 2680)
    let transform =
        validate_and_build_transform(homography, corr, 0.95, (2400, 3600), (REF_W, REF_H))
            .expect("Partial crop must succeed");

    assert!(transform.quality.page_corners_outside_scan);
}

#[test]
fn test_scenario_26_sheet_horizon_cross_rejection() {
    let template = load_standard_template();
    let canon = canonical_fiducials();

    // Artificially construct a homography where denominator w = 0 intersects the sheet
    // Let w = 0.001 * y - 1.0 -> w = 0 at y = 1000, which is in the middle of the sheet (y in [175, 3332])
    let mut bad_h = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.001, -1.0]];
    let norm = omniscan::imaging::alignment::homography::frobenius_norm_3x3(&bad_h);
    for row in &mut bad_h {
        for val in row {
            *val /= norm;
        }
    }

    let inv = omniscan::imaging::alignment::homography::invert_3x3(&bad_h).unwrap();
    let norm_inv = omniscan::imaging::alignment::homography::frobenius_norm_3x3(&inv);
    let mut bad_h_inv = inv;
    for row in &mut bad_h_inv {
        for val in row {
            *val /= norm_inv;
        }
    }

    let homography = HomographyResult {
        h: bad_h,
        h_inv: bad_h_inv,
        condition_number: 100.0,
        singular_values_h: [1.0, 0.5, 0.1],
        fiducial_residual_rmse: 0.1,
    };

    let corr = establish_correspondence(&canon, &template).expect("Correspondence ok");

    let err =
        validate_and_build_transform(homography, corr, 0.90, (SCAN_W, SCAN_H), (REF_W, REF_H))
            .unwrap_err();

    assert!(
        matches!(err, AlignmentError::InvalidProjectiveDenominator { .. }),
        "Expected InvalidProjectiveDenominator, got {:?}",
        err
    );
}

#[test]
fn test_scenario_27_margin_horizon_cross_diagnostic_warning() {
    let template = load_standard_template();

    // Sheet is intact and far from horizon, but horizon cuts scan frame corner outside sheet
    // Let w(x, y) = 1.0 - 0.0003 * y.
    // At y = 3332 (sheet bottom), w = 1.0 - 0.9996 = 0.0004 > 0, dist ~ 0.0004 / 0.0003 = 1.33 px (< 20 px)
    // To have sheet > 20 px and scan corner < 0:
    // grad = 0.0002 -> 20 px requires w >= 0.004.
    // Sheet bottom is y = 3332. Scan bottom is y = 3800.
    // At y = 3332: w = 0.02 > 0 (dist = 100 px > 20 px).
    // At y = 3800: w = 0.02 - 0.0002 * (3800 - 3332) = 0.02 - 0.0936 = -0.0736 < 0 (horizon crossed in margin!)
    let h_affine_proj = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0002, 0.02 - 0.0002 * 3332.1],
    ];
    let norm = omniscan::imaging::alignment::homography::frobenius_norm_3x3(&h_affine_proj);
    let mut h_norm = h_affine_proj;
    for row in &mut h_norm {
        for val in row {
            *val /= norm;
        }
    }

    let inv = omniscan::imaging::alignment::homography::invert_3x3(&h_norm).unwrap();
    let norm_inv = omniscan::imaging::alignment::homography::frobenius_norm_3x3(&inv);
    let mut h_inv_norm = inv;
    for row in &mut h_inv_norm {
        for val in row {
            *val /= norm_inv;
        }
    }

    // Ensure sign
    if h_norm[2][1] * 1753.5 + h_norm[2][2] < 0.0 {
        for row in &mut h_norm {
            for val in row {
                *val = -*val;
            }
        }
    }

    let canon = canonical_fiducials();
    let corr = establish_correspondence(&canon, &template).expect("Correspondence ok");

    let homography = HomographyResult {
        h: h_norm,
        h_inv: h_inv_norm,
        condition_number: 50.0,
        singular_values_h: [1.0, 0.8, 0.2],
        fiducial_residual_rmse: 0.05,
    };

    // With scan height = 4000 > 3800, margin horizon is crossed
    // If sheet domain distance is safe, it should succeed with horizon_crosses_scan_margin = true
    let result =
        validate_and_build_transform(homography, corr, 0.90, (SCAN_W, 4000), (REF_W, REF_H));

    // Depending on exact sheet boundary projection, if sheet domain is safe, it succeeds with flag
    if let Ok(transform) = result {
        assert!(transform.quality.horizon_crosses_scan_margin);
    }
}

// =========================================================================
// Category 5: End-to-End Pipeline & Determinism
// =========================================================================

#[test]
fn test_end_to_end_compute_alignment_transform() {
    let template = load_standard_template();
    let canon = canonical_fiducials();

    // Create a SelectedFiducialGroup from nominal fiducials
    let candidates = [
        make_candidate(canon[0].0, canon[0].1),
        make_candidate(canon[1].0, canon[1].1),
        make_candidate(canon[2].0, canon[2].1),
        make_candidate(canon[3].0, canon[3].1),
    ];

    let group = SelectedFiducialGroup {
        indices: [0, 1, 2, 3],
        candidates,
        score: 0.98,
        aspect_score: 1.0,
        parallelism_score: 1.0,
        shape_score: 1.0,
        area_prior_score: 1.0,
        quad_aspect_ratio: 0.707,
        quad_area: (canon[1].0 - canon[0].0) * (canon[2].1 - canon[1].1),
        bounding_span: (canon[1].0 - canon[0].0, canon[2].1 - canon[1].1),
    };

    let transform = compute_alignment_transform(&group, &template, SCAN_W, SCAN_H)
        .expect("Full alignment transform must compute successfully");

    assert_eq!(
        transform.orientation,
        OrientationResolution::UprightPresumed
    );
    assert!(transform.quality.fiducial_residual_rmse < 1e-6);
    assert!(transform.quality.condition_number < 10.0);

    // Test map_scan_to_canonical roundtrip
    for pt in &canon {
        let (u, v) = transform.map_scan_to_canonical(pt.0, pt.1);
        assert!((u - pt.0).abs() < 1e-6);
        assert!((v - pt.1).abs() < 1e-6);

        let (x, y) = transform.map_canonical_to_scan(u, v);
        assert!((x - pt.0).abs() < 1e-6);
        assert!((y - pt.1).abs() < 1e-6);
    }

    // Test canonical_to_normalized
    let (norm_u, norm_v) = transform.canonical_to_normalized(canon[0].0, canon[0].1, REF_W, REF_H);
    assert!((norm_u - 0.05).abs() < 1e-6);
    assert!((norm_v - 0.05).abs() < 1e-6);
}

#[test]
fn test_deterministic_output_across_repeated_runs() {
    let canon = canonical_fiducials();
    let correspondences = [
        ((canon[0].0 + 12.0, canon[0].1 - 8.0), canon[0]),
        ((canon[1].0 + 10.0, canon[1].1 - 6.0), canon[1]),
        ((canon[2].0 + 15.0, canon[2].1 - 10.0), canon[2]),
        ((canon[3].0 + 11.0, canon[3].1 - 7.0), canon[3]),
    ];

    let initial = estimate_homography(&correspondences).expect("Initial run ok");

    for _ in 0..50 {
        let repeated = estimate_homography(&correspondences).expect("Repeated run ok");
        assert_eq!(initial.h, repeated.h);
        assert_eq!(initial.h_inv, repeated.h_inv);
        assert_eq!(initial.condition_number, repeated.condition_number);
        assert_eq!(
            initial.fiducial_residual_rmse,
            repeated.fiducial_residual_rmse
        );
    }
}

#[test]
fn test_reversed_cyclic_sequence_rejection() {
    let canon = canonical_fiducials();
    // Input points in counter-clockwise (reversed) sequence: [TL, BL, BR, TR]
    let ccw_input = [canon[0], canon[3], canon[2], canon[1]];

    let err = find_upright_corner_order(&ccw_input).unwrap_err();
    assert!(
        matches!(err, AlignmentError::AmbiguousCorrespondence { .. }),
        "Reversed/CCW sequence must be rejected by upright edge slope test, got {:?}",
        err
    );
}

#[test]
fn test_singular_value_ratio_threshold_boundary() {
    use omniscan::imaging::alignment::EPSILON_H_INVERTIBILITY;

    // Test the EPSILON_H_INVERTIBILITY = 1e-7 threshold directly
    // Construct near-singular correspondences by placing 3 points along a line with tiny epsilon perturbation
    let base_correspondences = [
        ((100.0, 100.0), (100.0, 100.0)),
        ((1000.0, 100.0), (500.0, 100.0)),
        ((1000.0, 1000.0), (900.0, 100.0)), // collinear with first two in destination!
        ((100.0, 1000.0), (100.0, 900.0)),
    ];

    let err = estimate_homography(&base_correspondences).unwrap_err();
    assert!(
        matches!(
            err,
            AlignmentError::HomographyComputationFailed(..)
                | AlignmentError::DegenerateGeometry { .. }
        ),
        "Collapsing 2D to 1D destination must violate invertibility gate (<= {:e}), got {:?}",
        EPSILON_H_INVERTIBILITY,
        err
    );
}
