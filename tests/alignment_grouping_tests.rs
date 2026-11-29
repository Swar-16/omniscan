//! Integration tests for fiducial candidate grouping, geometric pruning, and joint scoring (M3 Phase 3B.1).

use std::time::Instant;

use omniscan::imaging::alignment::grouping::{
    check_aspect_ratio_bound, check_convexity_and_collinearity, check_spatial_spread,
    compute_joint_score, order_points_clockwise, select_fiducial_group,
    select_fiducial_group_with_config, CombinationIterator, GroupingConfig,
};
use omniscan::imaging::alignment::{AlignmentError, FiducialCandidate};

const SCAN_W: u32 = 2480;
const SCAN_H: u32 = 3508;

/// Helper to construct a synthetic fiducial candidate with ideal square geometry.
fn make_candidate(x: f64, y: f64) -> FiducialCandidate {
    let half_size = 31.0;
    FiducialCandidate {
        center: (x, y),
        area: 3844.0,
        aspect_ratio: 1.0,
        solidity: 1.0,
        vertices: [
            (x - half_size, y - half_size),
            (x + half_size, y - half_size),
            (x + half_size, y + half_size),
            (x - half_size, y + half_size),
        ],
    }
}

/// Helper to construct a synthetic candidate with custom geometric properties.
fn make_candidate_with_shape(
    x: f64,
    y: f64,
    area: f64,
    aspect_ratio: f64,
    solidity: f64,
) -> FiducialCandidate {
    let half_w = (area.sqrt() * aspect_ratio.sqrt()) / 2.0;
    let half_h = (area.sqrt() / aspect_ratio.sqrt()) / 2.0;
    FiducialCandidate {
        center: (x, y),
        area,
        aspect_ratio,
        solidity,
        vertices: [
            (x - half_w, y - half_h),
            (x + half_w, y - half_h),
            (x + half_w, y + half_h),
            (x - half_w, y + half_h),
        ],
    }
}

/// Four nominal fiducials matching the 5% margin standard A4 layout.
fn nominal_fiducials() -> [FiducialCandidate; 4] {
    let tl = make_candidate(0.05 * SCAN_W as f64, 0.05 * SCAN_H as f64);
    let tr = make_candidate(0.95 * SCAN_W as f64, 0.05 * SCAN_H as f64);
    let br = make_candidate(0.95 * SCAN_W as f64, 0.95 * SCAN_H as f64);
    let bl = make_candidate(0.05 * SCAN_W as f64, 0.95 * SCAN_H as f64);
    [tl, tr, br, bl]
}

// =========================================================================
// Category 1: Streaming Combination Iterator
// =========================================================================

#[test]
fn test_combination_iterator_empty_and_insufficient() {
    assert_eq!(CombinationIterator::new(0).count(), 0);
    assert_eq!(CombinationIterator::new(1).count(), 0);
    assert_eq!(CombinationIterator::new(2).count(), 0);
    assert_eq!(CombinationIterator::new(3).count(), 0);
}

#[test]
fn test_combination_iterator_exact_counts_and_order() {
    // C(4, 4) = 1
    let mut iter4 = CombinationIterator::new(4);
    assert_eq!(iter4.len(), 1);
    assert_eq!(iter4.next(), Some([0, 1, 2, 3]));
    assert_eq!(iter4.next(), None);
    assert_eq!(iter4.len(), 0);

    // C(5, 4) = 5
    let iter5 = CombinationIterator::new(5);
    let combos5: Vec<[usize; 4]> = iter5.collect();
    assert_eq!(combos5.len(), 5);
    assert_eq!(
        combos5,
        vec![
            [0, 1, 2, 3],
            [0, 1, 2, 4],
            [0, 1, 3, 4],
            [0, 2, 3, 4],
            [1, 2, 3, 4],
        ]
    );

    // C(6, 4) = 15
    assert_eq!(CombinationIterator::new(6).count(), 15);

    // C(32, 4) = 35,960
    let iter32 = CombinationIterator::new(32);
    assert_eq!(iter32.len(), 35_960);
    assert_eq!(CombinationIterator::total_combinations(32), 35_960);
}

#[test]
fn test_combination_iterator_latency_budget() {
    let start = Instant::now();
    let count = CombinationIterator::new(32).count();
    let elapsed = start.elapsed();

    assert_eq!(count, 35_960);
    // Latency target: comfortably below budget
    let budget_ms = if cfg!(debug_assertions) { 50 } else { 10 };
    assert!(
        elapsed.as_millis() < budget_ms,
        "Streaming 35,960 combinations took {:?}, exceeding {} ms budget",
        elapsed,
        budget_ms
    );
}

// =========================================================================
// Category 2: Core Selection Scenarios
// =========================================================================

#[test]
fn test_scenario_01_exactly_four_valid_fiducials() {
    let cands = nominal_fiducials();
    let result =
        select_fiducial_group(&cands, SCAN_W, SCAN_H).expect("Must succeed on clean fiducials");

    assert_eq!(result.indices, [0, 1, 2, 3]);
    assert!(
        result.score > 0.90,
        "Score should be near 1.0, got {}",
        result.score
    );
    assert_eq!(result.parallelism_score, 1.0);
    assert_eq!(result.shape_score, 1.0);
    assert_eq!(result.area_prior_score, 1.0);
    assert!((result.quad_aspect_ratio - 0.707).abs() < 0.005);
}

#[test]
fn test_scenario_02_more_than_four_valid_candidates_clear_winner() {
    let mut cands = nominal_fiducials().to_vec();
    // Add 4 interior distractor candidates in the center body of the sheet
    cands.push(make_candidate(1000.0, 1500.0));
    cands.push(make_candidate(1200.0, 1500.0));
    cands.push(make_candidate(1200.0, 1800.0));
    cands.push(make_candidate(1000.0, 1800.0));

    let result = select_fiducial_group(&cands, SCAN_W, SCAN_H)
        .expect("Must isolate the 4 true fiducials from center distractors");

    assert_eq!(result.indices, [0, 1, 2, 3]);
    assert!(result.score > 0.90);
}

#[test]
fn test_scenario_03_distractor_candidates_with_degraded_shapes() {
    let mut cands = nominal_fiducials().to_vec();
    // Add 3 distractor shapes with poor aspect ratios and solidities
    cands.push(make_candidate_with_shape(1000.0, 1000.0, 4000.0, 2.2, 0.65));
    cands.push(make_candidate_with_shape(1500.0, 1000.0, 3000.0, 0.4, 0.55));
    cands.push(make_candidate_with_shape(1000.0, 2000.0, 2000.0, 1.8, 0.70));

    let result = select_fiducial_group(&cands, SCAN_W, SCAN_H)
        .expect("Must reject distractors and select the true fiducials");

    assert_eq!(result.indices, [0, 1, 2, 3]);
}

#[test]
fn test_scenario_04_fewer_than_four_candidates() {
    for n in 0..4 {
        let cands: Vec<FiducialCandidate> = (0..n)
            .map(|i| make_candidate(100.0 * (i + 1) as f64, 100.0 * (i + 1) as f64))
            .collect();
        let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
        assert_eq!(err, AlignmentError::InsufficientCandidates { found: n });
    }
}

#[test]
fn test_scenario_05_no_geometrically_valid_quadrilateral() {
    // 4 points clustered tightly in a 20x20 box (fails Gate 1 spatial spread)
    let cands = vec![
        make_candidate(500.0, 500.0),
        make_candidate(520.0, 500.0),
        make_candidate(520.0, 520.0),
        make_candidate(500.0, 520.0),
    ];

    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    assert_eq!(
        err,
        AlignmentError::NoValidFiducialGroup {
            candidates_evaluated: 4
        }
    );
}

#[test]
fn test_scenario_06_collinear_candidates() {
    // 4 points lying along a single horizontal line
    let cands = vec![
        make_candidate(200.0, 1000.0),
        make_candidate(600.0, 1000.0),
        make_candidate(1200.0, 1000.0),
        make_candidate(1800.0, 1000.0),
    ];

    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    assert_eq!(
        err,
        AlignmentError::NoValidFiducialGroup {
            candidates_evaluated: 4
        }
    );
}

#[test]
fn test_scenario_07_non_convex_candidate_arrangement() {
    // Re-entrant arrowhead: 3 corners form a large triangle, 4th point is concave indented
    let cands = vec![
        make_candidate(200.0, 200.0),
        make_candidate(2200.0, 200.0),
        make_candidate(1200.0, 1000.0), // deeply indented center vertex
        make_candidate(1200.0, 3000.0),
    ];

    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    assert_eq!(
        err,
        AlignmentError::NoValidFiducialGroup {
            candidates_evaluated: 4
        }
    );
}

#[test]
fn test_scenario_08_duplicate_coincident_candidate_centers() {
    let mut cands = nominal_fiducials().to_vec();
    // Overwrite bottom-right to be identical to top-left
    cands[2] = make_candidate(cands[0].center.0, cands[0].center.1);

    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    assert_eq!(
        err,
        AlignmentError::NoValidFiducialGroup {
            candidates_evaluated: 4
        }
    );
}

#[test]
fn test_scenario_09_competing_valid_groups_ambiguity() {
    // 4 true fiducials
    let mut cands = nominal_fiducials().to_vec();
    // Add a 5th candidate very close to bottom-right (alternate 4th corner, k = 3)
    // with near-identical geometry (offset by 2 pixels)
    cands.push(make_candidate(
        cands[2].center.0 + 2.0,
        cands[2].center.1 - 2.0,
    ));

    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    match err {
        AlignmentError::MultiplePlausibleGroups {
            score_primary,
            score_secondary,
        } => {
            assert!(score_primary >= 0.35);
            assert!(score_secondary >= 0.35);
            assert!((score_primary - score_secondary).abs() < 0.10);
        }
        other => panic!("Expected MultiplePlausibleGroups, got {:?}", other),
    }
}

#[test]
fn test_scenario_10_winning_score_below_j_min_with_runner_up() {
    // Construct candidates that pass Gates 1-3 but have very low shape quality and aspect deviation
    // such that J_1 < 0.35
    let config = GroupingConfig {
        min_group_score: 0.80, // elevate threshold to test Step 1 rejection
        ..Default::default()
    };

    let mut cands = nominal_fiducials().to_vec();
    // Degrade all candidates to low solidity and poor aspect ratio
    for c in &mut cands {
        c.solidity = 0.40;
        c.aspect_ratio = 1.6;
    }
    // Add a 5th candidate to create a runner-up group
    cands.push(make_candidate_with_shape(
        cands[2].center.0 + 50.0,
        cands[2].center.1 - 50.0,
        3800.0,
        1.5,
        0.45,
    ));

    let err = select_fiducial_group_with_config(&cands, SCAN_W, SCAN_H, &config).unwrap_err();
    assert_eq!(
        err,
        AlignmentError::NoValidFiducialGroup {
            candidates_evaluated: 5
        }
    );
}

#[test]
fn test_scenario_11_clear_winner_satisfies_acceptance() {
    let mut cands = nominal_fiducials().to_vec();
    // Add 4 interior candidates forming a valid smaller rectangle with non-ideal aspect ratio
    // Span: width = 1100 px, height = 1300 px -> AR = 0.846
    // Area = 1,430,000 px^2 / (2480 * 3508) = 16.4% -> area prior ramps linearly (f_area - 0.10) / 0.10 = 0.64
    // S_aspect = exp(-0.5 * ((0.846 - 0.707)/0.15)^2) = exp(-0.43) = 0.65
    // J_2 ~= 0.65 * 1.0 * 1.0 * 0.64 = 0.416 >= 0.35
    // Primary score J_1 ~= 1.000 -> Gap = 1.000 - 0.416 = 0.584 >= 0.10
    cands.push(make_candidate(600.0, 1000.0));
    cands.push(make_candidate(1700.0, 1000.0));
    cands.push(make_candidate(1700.0, 2300.0));
    cands.push(make_candidate(600.0, 2300.0));

    let result = select_fiducial_group(&cands, SCAN_W, SCAN_H).expect("Must accept primary group");
    assert_eq!(result.indices, [0, 1, 2, 3]);
    assert!(result.score >= 0.35);
}

#[test]
fn test_scenario_12_candidate_count_at_configured_maximum() {
    let mut cands = nominal_fiducials().to_vec();
    // Pad up to exactly 32 candidates with distractors
    for i in 0..28 {
        let x = 300.0 + (i % 7) as f64 * 250.0;
        let y = 300.0 + (i / 7) as f64 * 700.0;
        cands.push(make_candidate_with_shape(x, y, 1500.0, 1.8, 0.60));
    }
    assert_eq!(cands.len(), 32);

    let start = Instant::now();
    let result = select_fiducial_group(&cands, SCAN_W, SCAN_H)
        .expect("Must isolate true fiducials from 28 distractors");
    let elapsed = start.elapsed();

    assert_eq!(result.indices, [0, 1, 2, 3]);
    // Full search over 35,960 combinations must complete in reasonable time
    let budget_ms = if cfg!(debug_assertions) { 200 } else { 20 };
    assert!(
        elapsed.as_millis() < budget_ms,
        "Exhaustive search took {:?}, should be within budget of {} ms",
        elapsed,
        budget_ms
    );
}

#[test]
fn test_scenario_13_candidate_count_exceeding_maximum() {
    let mut cands = nominal_fiducials().to_vec();
    for i in 0..29 {
        cands.push(make_candidate(
            200.0 + i as f64 * 50.0,
            200.0 + i as f64 * 50.0,
        ));
    }
    assert_eq!(cands.len(), 33);

    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    assert_eq!(
        err,
        AlignmentError::ExcessiveCandidates { found: 33, max: 32 }
    );
}

#[test]
fn test_scenario_14_non_finite_candidate_geometry() {
    // Center NaN
    let mut cands = nominal_fiducials().to_vec();
    cands[0].center.0 = f64::NAN;
    let err = select_fiducial_group(&cands, SCAN_W, SCAN_H).unwrap_err();
    assert!(matches!(err, AlignmentError::DegenerateGeometry { .. }));

    // Center Infinity
    let mut cands2 = nominal_fiducials().to_vec();
    cands2[1].center.1 = f64::INFINITY;
    let err2 = select_fiducial_group(&cands2, SCAN_W, SCAN_H).unwrap_err();
    assert!(matches!(err2, AlignmentError::DegenerateGeometry { .. }));

    // Negative area
    let mut cands3 = nominal_fiducials().to_vec();
    cands3[2].area = -50.0;
    let err3 = select_fiducial_group(&cands3, SCAN_W, SCAN_H).unwrap_err();
    assert!(matches!(err3, AlignmentError::DegenerateGeometry { .. }));
}

#[test]
fn test_scenario_15_invalid_configuration_values() {
    // Invalid min_span_fraction
    let config = GroupingConfig {
        min_span_fraction: 0.0,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));
    let config = GroupingConfig {
        min_span_fraction: -0.1,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));
    let config = GroupingConfig {
        min_span_fraction: 1.5,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));
    let config = GroupingConfig {
        min_span_fraction: f64::NAN,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));

    // Invalid min_triangle_area
    let config = GroupingConfig {
        min_triangle_area: -1.0,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));

    // Inverted aspect ratio range
    let config = GroupingConfig {
        min_quad_aspect_ratio: 1.5,
        max_quad_aspect_ratio: 1.0,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));

    // Invalid area prior thresholds
    let config = GroupingConfig {
        area_prior_min_zero: 0.50,
        area_prior_min_full: 0.30,
        ..GroupingConfig::default()
    };
    assert!(matches!(
        config.validate(),
        Err(AlignmentError::InvalidConfig(..))
    ));

    // Zero image dimensions
    let cands = nominal_fiducials();
    let err_w = select_fiducial_group(&cands, 0, SCAN_H).unwrap_err();
    assert!(matches!(err_w, AlignmentError::InvalidConfig(..)));
    let err_h = select_fiducial_group(&cands, SCAN_W, 0).unwrap_err();
    assert!(matches!(err_h, AlignmentError::InvalidConfig(..)));
}

#[test]
fn test_scenario_16_deterministic_output_across_repeated_runs() {
    let mut cands = nominal_fiducials().to_vec();
    for i in 0..10 {
        cands.push(make_candidate_with_shape(
            1000.0 + (i % 3) as f64 * 150.0,
            1500.0 + (i / 3) as f64 * 300.0,
            1200.0,
            2.0,
            0.55,
        ));
    }

    let initial = select_fiducial_group(&cands, SCAN_W, SCAN_H).expect("Must succeed");

    for _ in 0..50 {
        let repeated = select_fiducial_group(&cands, SCAN_W, SCAN_H).expect("Must succeed");
        assert_eq!(initial.indices, repeated.indices);
        assert_eq!(initial.score, repeated.score);
        assert_eq!(initial.candidates[0].center, repeated.candidates[0].center);
    }
}

// =========================================================================
// Category 3: Detailed Gate Boundaries
// =========================================================================

#[test]
fn test_boundary_gate1_spatial_spread() {
    let img_w = 1000.0;
    let img_h = 1000.0;
    let min_span = 0.20;

    // Spans 199 px (19.9% < 20%) -> Rejected
    let pts_sub = [
        (400.0, 400.0),
        (599.0, 400.0),
        (599.0, 599.0),
        (400.0, 599.0),
    ];
    assert!(check_spatial_spread(&pts_sub, img_w, img_h, min_span).is_none());

    // Spans 200 px (20.0% == 20%) -> Accepted
    let pts_at = [
        (400.0, 400.0),
        (600.0, 400.0),
        (600.0, 600.0),
        (400.0, 600.0),
    ];
    assert!(check_spatial_spread(&pts_at, img_w, img_h, min_span).is_some());
}

#[test]
fn test_boundary_gate2_convexity_and_triangle_area() {
    // Degenerate triangle area: 3 points collinear, triangle area = 0
    let pts_flat = [
        (100.0, 100.0),
        (500.0, 100.0),
        (900.0, 100.0), // collinear with previous two
        (500.0, 800.0),
    ];
    assert!(check_convexity_and_collinearity(&pts_flat, 100.0).is_none());

    // Triangle area just under 100 px^2: base = 400, height = 0.4 -> area = 80 px^2
    let pts_skinny = [
        (100.0, 100.0),
        (500.0, 100.0),
        (500.0, 100.4),
        (100.0, 800.0),
    ];
    assert!(check_convexity_and_collinearity(&pts_skinny, 100.0).is_none());
}

#[test]
fn test_boundary_gate3_aspect_ratio_bounds() {
    let min_ar = 0.40;
    let max_ar = 1.40;

    // Width = 390, Height = 1000 -> AR = 0.39 < 0.40 -> Rejected
    let pts_narrow = [
        (300.0, 100.0),
        (690.0, 100.0),
        (690.0, 1100.0),
        (300.0, 1100.0),
    ];
    assert!(check_aspect_ratio_bound(&pts_narrow, min_ar, max_ar).is_none());

    // Width = 410, Height = 1000 -> AR = 0.41 in [0.40, 1.40] -> Accepted
    let pts_ok = [
        (300.0, 100.0),
        (710.0, 100.0),
        (710.0, 1100.0),
        (300.0, 1100.0),
    ];
    assert!(check_aspect_ratio_bound(&pts_ok, min_ar, max_ar).is_some());

    // Width = 1410, Height = 1000 -> AR = 1.41 > 1.40 -> Rejected (e.g. landscape sheet)
    let pts_wide = [
        (100.0, 300.0),
        (1510.0, 300.0),
        (1510.0, 1300.0),
        (100.0, 1300.0),
    ];
    assert!(check_aspect_ratio_bound(&pts_wide, min_ar, max_ar).is_none());
}

#[test]
fn test_boundary_gate4_area_prior_border_frame_rejection() {
    let config = GroupingConfig::default();
    let img_w = 2000.0;
    let img_h = 3000.0;
    let img_area = img_w * img_h;

    let pts = [
        (20.0, 20.0),
        (1980.0, 20.0),
        (1980.0, 2980.0),
        (20.0, 2980.0),
    ];
    let cands_ref = [
        &make_candidate(20.0, 20.0),
        &make_candidate(1980.0, 20.0),
        &make_candidate(1980.0, 2980.0),
        &make_candidate(20.0, 2980.0),
    ];

    // Area fraction = (1960 * 2960) / (2000 * 3000) = 5,801,600 / 6,000,000 = 0.9669 > 0.96
    let border_area = 1960.0 * 2960.0;
    assert!(border_area / img_area > 0.96);

    let (score, _, _, _, s_area) =
        compute_joint_score(&pts, &cands_ref, 0.707, border_area, img_w, img_h, &config);

    // Area prior must be 0.0, causing the total score to be 0.0
    assert_eq!(s_area, 0.0);
    assert_eq!(score, 0.0);
}

#[test]
fn test_clockwise_polar_ordering() {
    // Input points shuffled in counter-clockwise / arbitrary order:
    // (BL, TR, TL, BR)
    let input = [
        (100.0, 900.0), // BL
        (800.0, 100.0), // TR
        (100.0, 100.0), // TL
        (800.0, 900.0), // BR
    ];

    let (ordered, perm) = order_points_clockwise(input);

    // In screen coordinates (+Y down):
    // Clockwise sequence starting from smallest polar angle (top-left) is:
    // TL -> TR -> BR -> BL
    assert_eq!(ordered[0], (100.0, 100.0)); // TL
    assert_eq!(ordered[1], (800.0, 100.0)); // TR
    assert_eq!(ordered[2], (800.0, 900.0)); // BR
    assert_eq!(ordered[3], (100.0, 900.0)); // BL

    // Check permutation mapping
    assert_eq!(input[perm[0]], ordered[0]);
    assert_eq!(input[perm[1]], ordered[1]);
    assert_eq!(input[perm[2]], ordered[2]);
    assert_eq!(input[perm[3]], ordered[3]);
}
