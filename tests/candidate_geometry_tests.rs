//! Comprehensive test suite for OMNISCAN Milestone M5 Phase 5A:
//! Candidate ID Geometry Integration.
//!
//! Validates coordinate transformations, 6x10 grid resolution, subpixel centers,
//! isotropic radius scaling, discrete bounding boxes, boundary containment,
//! error rejection, and sheet geometry integration with and without candidate ID layouts.

use omniscan::core::Point2D;
use omniscan::layout::{CandidateIdLayout, OptionShape, Template};
use omniscan::recognition::{
    resolve_bubble_geometry_core, resolve_candidate_id_geometry, resolve_sheet_geometry,
    BoundaryContainment, GeometryConfig, RecognitionError, ShapeSamplingGeometry,
    MAX_RASTER_DIMENSION,
};

fn standard_candidate_layout() -> CandidateIdLayout {
    CandidateIdLayout {
        id: "candidate_id".to_string(),
        digit_columns: 6,
        digits_per_column: 10,
        origin: Point2D::new(0.58, 0.12),
        column_spacing: 0.045,
        row_spacing: 0.012,
        bubble_radius: 0.005,
    }
}

// =========================================================================
// 1. Grid Resolution and Dimensions
// =========================================================================

#[test]
fn test_01_candidate_id_geometry_grid_dimensions() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let resolved = resolve_candidate_id_geometry(&layout, 2000, 3000, &config)
        .expect("Resolution should succeed");

    assert_eq!(resolved.id, "candidate_id");
    assert_eq!(resolved.column_count(), 6);
    assert_eq!(resolved.columns.len(), 6);
    assert_eq!(resolved.total_bubbles(), 60);

    for (col_idx, col) in resolved.columns.iter().enumerate() {
        assert_eq!(col.column_index, col_idx);
        assert_eq!(col.digits.len(), 10);
        for (digit_idx, digit_bubble) in col.digits.iter().enumerate() {
            assert_eq!(digit_bubble.column_index, col_idx);
            assert_eq!(digit_bubble.digit_value, digit_idx as u8);
            assert_eq!(digit_bubble.geometry.label, digit_idx.to_string());
            assert_eq!(digit_bubble.geometry.shape, OptionShape::Circle);
        }
    }
}

// =========================================================================
// 2. Coordinate Mapping, Indexing, and Ordering
// =========================================================================

#[test]
fn test_02_coordinate_mapping_and_ordering() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let w = 2480;
    let h = 3508;
    let resolved =
        resolve_candidate_id_geometry(&layout, w, h, &config).expect("Resolution should succeed");

    // Column 0 is leftmost (most significant digit)
    let col0 = &resolved.columns[0];
    let col5 = &resolved.columns[5];

    let expected_x0 = 0.58 * (w as f64);
    let expected_x5 = (0.58 + 5.0 * 0.045) * (w as f64);

    assert!((col0.digits[0].geometry.center.x - expected_x0).abs() < 1e-6);
    assert!((col5.digits[0].geometry.center.x - expected_x5).abs() < 1e-6);
    assert!(col0.digits[0].geometry.center.x < col5.digits[0].geometry.center.x);

    // Row 0 is digit '0' at top; Row 9 is digit '9' at bottom
    for col in &resolved.columns {
        let expected_col_x =
            (layout.origin.x + (col.column_index as f64) * layout.column_spacing) * (w as f64);
        for row in 0..10 {
            let digit = &col.digits[row];
            let expected_row_y = (layout.origin.y + (row as f64) * layout.row_spacing) * (h as f64);

            assert!((digit.geometry.center.x - expected_col_x).abs() < 1e-6);
            assert!((digit.geometry.center.y - expected_row_y).abs() < 1e-6);
            assert_eq!(digit.digit_value, row as u8);
            assert_eq!(digit.geometry.label, row.to_string());
        }
    }
}

// =========================================================================
// 3. Isotropic Radius Scaling and Bounding Boxes
// =========================================================================

#[test]
fn test_03_radius_scaling_and_bounding_boxes() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let w = 2000;
    let h = 4000;
    let resolved =
        resolve_candidate_id_geometry(&layout, w, h, &config).expect("Resolution should succeed");

    // Isotropic scaling to width
    let expected_radius_px = 0.005 * 2000.0; // 10.0 px
    for b in resolved.all_bubbles() {
        assert!((b.radius_px - expected_radius_px).abs() < 1e-9);

        // Bounding box must contain sampling extents
        assert!(
            b.bounding_box.width()
                >= (2.0 * b.radius_px * config.bg_annulus_outer_factor).floor() as u32
        );
        assert!(
            b.bounding_box.height()
                >= (2.0 * b.radius_px * config.bg_annulus_outer_factor).floor() as u32
        );

        // Overall grid bounding box must encompass each bubble
        assert!(resolved.bounding_box.u_min <= b.bounding_box.u_min);
        assert!(resolved.bounding_box.u_max >= b.bounding_box.u_max);
        assert!(resolved.bounding_box.v_min <= b.bounding_box.v_min);
        assert!(resolved.bounding_box.v_max >= b.bounding_box.v_max);
    }
}

// =========================================================================
// 4. Boundary Containment: Safe, Annulus Clipped, Interior Clipped
// =========================================================================

#[test]
fn test_04_boundary_containment_safe() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let resolved = resolve_candidate_id_geometry(&layout, 2480, 3508, &config)
        .expect("Resolution should succeed");

    assert!(resolved.is_valid_for_measurement());
    for b in resolved.all_bubbles() {
        assert_eq!(b.containment, BoundaryContainment::Safe);
        assert!(b.is_valid_for_measurement());
        assert!(!b.is_clipped());
    }
}

#[test]
fn test_05_annulus_clipping_is_recoverable() {
    // Bubble whose background annulus clips raster edge, but interior disk is safe
    // At w=1000, radius_px=10.0, bg_outer_radius = 16.0 px.
    // If center.x is 8.0 px, interior (center.x - 7.5 = 0.5) is >= -0.5 (safe),
    // but annulus (center.x - 16.0 = -8.0) is < -0.5 (annulus clipped).
    let layout = CandidateIdLayout {
        id: "candidate_edge".to_string(),
        digit_columns: 1,
        digits_per_column: 1,
        origin: Point2D::new(0.008, 0.5), // x_c = 8.0 px
        column_spacing: 0.05,
        row_spacing: 0.05,
        bubble_radius: 0.010, // radius_px = 10.0 px
    };
    let config = GeometryConfig::default();
    let resolved = resolve_candidate_id_geometry(&layout, 1000, 1000, &config)
        .expect("Resolution should succeed");

    let bubble = resolved.get_bubble(0, 0).expect("Bubble must exist");
    assert_eq!(bubble.containment, BoundaryContainment::AnnulusClipped);
    assert!(
        bubble.is_valid_for_measurement(),
        "Annulus clipped bubble must remain valid for measurement"
    );
    assert!(bubble.is_clipped());
    assert!(resolved.is_valid_for_measurement());
}

#[test]
fn test_06_interior_clipping_is_invalid() {
    // Bubble whose interior extends outside sheet boundary
    // At w=1000, radius_px=10.0, interior radius = 7.5 px.
    // If center.x is 3.0 px, interior min x = 3.0 - 7.5 = -4.5 < -0.5 (interior clipped).
    let layout = CandidateIdLayout {
        id: "candidate_clipped".to_string(),
        digit_columns: 1,
        digits_per_column: 1,
        origin: Point2D::new(0.003, 0.5), // x_c = 3.0 px
        column_spacing: 0.05,
        row_spacing: 0.05,
        bubble_radius: 0.010,
    };
    let config = GeometryConfig::default();
    let resolved = resolve_candidate_id_geometry(&layout, 1000, 1000, &config)
        .expect("Resolution should succeed");

    let bubble = resolved.get_bubble(0, 0).expect("Bubble must exist");
    assert_eq!(bubble.containment, BoundaryContainment::InteriorClipped);
    assert!(
        !bubble.is_valid_for_measurement(),
        "Interior clipped bubble is not valid for measurement"
    );
    assert!(!resolved.is_valid_for_measurement());
}

// =========================================================================
// 5. Rejection of Invalid Geometry
// =========================================================================

#[test]
fn test_07_insufficient_resolution_rejected() {
    let mut layout = standard_candidate_layout();
    layout.bubble_radius = 0.0005; // radius_px = 0.5 px at w=1000 (below 3.0 px minimum)
    let config = GeometryConfig::default();

    let err = resolve_candidate_id_geometry(&layout, 1000, 1000, &config)
        .expect_err("Insufficient resolution must be rejected");

    assert!(matches!(
        err,
        RecognitionError::InsufficientSamplingResolution { .. }
    ));
}

#[test]
fn test_08_non_finite_coordinates_rejected() {
    let config = GeometryConfig::default();

    let mut layout_nan_x = standard_candidate_layout();
    layout_nan_x.origin.x = f64::NAN;
    assert!(matches!(
        resolve_candidate_id_geometry(&layout_nan_x, 1000, 1000, &config),
        Err(RecognitionError::NonFiniteGeometry { .. })
    ));

    let mut layout_inf_y = standard_candidate_layout();
    layout_inf_y.origin.y = f64::INFINITY;
    assert!(matches!(
        resolve_candidate_id_geometry(&layout_inf_y, 1000, 1000, &config),
        Err(RecognitionError::NonFiniteGeometry { .. })
    ));

    let mut layout_nan_radius = standard_candidate_layout();
    layout_nan_radius.bubble_radius = f64::NAN;
    assert!(matches!(
        resolve_candidate_id_geometry(&layout_nan_radius, 1000, 1000, &config),
        Err(RecognitionError::NonFiniteGeometry { .. })
    ));
}

#[test]
fn test_09_invalid_normalized_coordinates_rejected() {
    let config = GeometryConfig::default();

    let mut layout_negative_x = standard_candidate_layout();
    layout_negative_x.origin.x = -0.05;
    assert!(matches!(
        resolve_candidate_id_geometry(&layout_negative_x, 1000, 1000, &config),
        Err(RecognitionError::InvalidNormalizedCoordinate { .. })
    ));

    let mut layout_overflow_y = standard_candidate_layout();
    layout_overflow_y.origin.y = 1.05;
    assert!(matches!(
        resolve_candidate_id_geometry(&layout_overflow_y, 1000, 1000, &config),
        Err(RecognitionError::InvalidNormalizedCoordinate { .. })
    ));
}

#[test]
fn test_10_invalid_raster_dimensions_rejected() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();

    assert!(matches!(
        resolve_candidate_id_geometry(&layout, 0, 1000, &config),
        Err(RecognitionError::InvalidRasterDimensions { .. })
    ));
    assert!(matches!(
        resolve_candidate_id_geometry(&layout, 1000, 0, &config),
        Err(RecognitionError::InvalidRasterDimensions { .. })
    ));
    assert!(matches!(
        resolve_candidate_id_geometry(&layout, MAX_RASTER_DIMENSION + 1, 1000, &config),
        Err(RecognitionError::InvalidRasterDimensions { .. })
    ));
}

#[test]
fn test_11_corner_boundary_intersection_clamping() {
    // When a candidate bubble center is right on the raster boundary (1.0, 1.0),
    // its continuous geometry is InteriorClipped, and integer ROI intersection
    // clamps safely to the corner pixel without crashing or empty ROI errors.
    let config = GeometryConfig::default();

    let bubble = resolve_bubble_geometry_core(
        "candidate_corner",
        "0",
        Point2D::new(1.0, 1.0),
        0.010,
        OptionShape::Circle,
        1000,
        1000,
        &config,
    )
    .expect("Corner bubble must clamp to raster boundary safely");

    assert_eq!(bubble.containment, BoundaryContainment::InteriorClipped);
    assert_eq!(bubble.bounding_box.u_max, 999);
    assert_eq!(bubble.bounding_box.v_max, 999);
}

// =========================================================================
// 6. Sheet Integration: With and Without Candidate ID
// =========================================================================

#[test]
fn test_12_sheet_resolution_with_candidate_id() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");

    assert!(template.candidate_id.is_some());

    let resolved =
        resolve_sheet_geometry(&template, 2480, 3508).expect("Sheet geometry must resolve");

    assert_eq!(resolved.total_questions(), 30);
    assert_eq!(resolved.total_bubbles(), 120);
    assert_eq!(resolved.total_candidate_bubbles(), 60);

    let cid = resolved
        .candidate_id
        .as_ref()
        .expect("Candidate ID must be resolved");
    assert_eq!(cid.column_count(), 6);
    assert_eq!(cid.total_bubbles(), 60);
    assert!(cid.is_valid_for_measurement());

    // Check specific column/digit lookups
    let b_0_0 = cid.get_bubble(0, 0).expect("Col 0 Digit 0 must exist");
    assert_eq!(b_0_0.label, "0");

    let b_5_9 = cid.get_bubble(5, 9).expect("Col 5 Digit 9 must exist");
    assert_eq!(b_5_9.label, "9");
}

#[test]
fn test_13_sheet_resolution_without_candidate_id() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let mut template =
        Template::from_json_str(template_json).expect("Template parsing must succeed");
    template.candidate_id = None;

    let resolved =
        resolve_sheet_geometry(&template, 2480, 3508).expect("Sheet geometry must resolve");

    assert!(resolved.candidate_id.is_none());
    assert_eq!(resolved.total_candidate_bubbles(), 0);
    assert_eq!(resolved.total_questions(), 30);
    assert_eq!(resolved.total_bubbles(), 120);
    assert!(resolved.is_valid_for_measurement());
}

// =========================================================================
// 7. Generic Primitive Core Direct Tests
// =========================================================================

#[test]
fn test_14_generic_bubble_geometry_core_shapes() {
    let config = GeometryConfig::default();

    // Circle
    let circle_res = resolve_bubble_geometry_core(
        "ctx_circle",
        "0",
        Point2D::new(0.5, 0.5),
        0.01,
        OptionShape::Circle,
        1000,
        1000,
        &config,
    )
    .expect("Circle resolution must succeed");
    assert!(matches!(
        circle_res.shape_geometry,
        ShapeSamplingGeometry::Circle { .. }
    ));

    // Oval
    let oval_res = resolve_bubble_geometry_core(
        "ctx_oval",
        "A",
        Point2D::new(0.5, 0.5),
        0.01,
        OptionShape::Oval,
        1000,
        1000,
        &config,
    )
    .expect("Oval resolution must succeed");
    assert!(matches!(
        oval_res.shape_geometry,
        ShapeSamplingGeometry::Oval { .. }
    ));

    // Rectangle
    let rect_res = resolve_bubble_geometry_core(
        "ctx_rect",
        "B",
        Point2D::new(0.5, 0.5),
        0.01,
        OptionShape::Rectangle,
        1000,
        1000,
        &config,
    )
    .expect("Rectangle resolution must succeed");
    assert!(matches!(
        rect_res.shape_geometry,
        ShapeSamplingGeometry::Rectangle { .. }
    ));
}
