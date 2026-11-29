//! Unit and integration test suite for Milestone M4 Phase 4A: Bubble Geometry Resolution.

use omniscan::core::Point2D;
use omniscan::layout::{OptionLayout, OptionShape, QuestionType, Template};
use omniscan::recognition::{
    resolve_bubble_geometry, resolve_sheet_geometry, resolve_sheet_geometry_with_config,
    BoundaryContainment, GeometryConfig, PixelRect, PixelSamplingZone, RecognitionError,
    ShapeSamplingGeometry, MAX_RASTER_DIMENSION,
};

fn sample_option(label: &str, x: f64, y: f64, radius: f64, shape: OptionShape) -> OptionLayout {
    OptionLayout {
        label: label.to_string(),
        center: Point2D::new(x, y),
        radius,
        shape,
    }
}

// =========================================================================
// Category 1: Coordinate Transformation & Pixel-Center Conventions
// =========================================================================

#[test]
fn test_coordinate_transformation_origin() {
    let opt = sample_option("A", 0.0, 0.0, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 2000, 3000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert!((resolved.center.x - 0.0).abs() < 1e-9);
    assert!((resolved.center.y - 0.0).abs() < 1e-9);
    assert!((resolved.radius_px - 20.0).abs() < 1e-9);
    // Origin bubble extends outside left/top bounds
    assert_eq!(resolved.containment, BoundaryContainment::InteriorClipped);
}

#[test]
fn test_coordinate_transformation_page_center() {
    let opt = sample_option("B", 0.5, 0.5, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 2480, 3508, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert!((resolved.center.x - 1240.0).abs() < 1e-9);
    assert!((resolved.center.y - 1754.0).abs() < 1e-9);
    assert!((resolved.radius_px - 24.8).abs() < 1e-9);
    assert_eq!(resolved.containment, BoundaryContainment::Safe);
    assert!(resolved.is_valid_for_measurement());
}

#[test]
fn test_coordinate_transformation_near_bottom_right() {
    let opt = sample_option("C", 0.95, 0.95, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 2000, 3000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert!((resolved.center.x - 1900.0).abs() < 1e-9);
    assert!((resolved.center.y - 2850.0).abs() < 1e-9);
    assert!((resolved.radius_px - 20.0).abs() < 1e-9);
    assert_eq!(resolved.containment, BoundaryContainment::Safe);
}

#[test]
fn test_coordinate_transformation_non_square_raster() {
    let opt = sample_option("D", 0.25, 0.75, 0.008, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 4000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert!((resolved.center.x - 250.0).abs() < 1e-9);
    assert!((resolved.center.y - 3000.0).abs() < 1e-9);
    // Radius scaled isotropic to width
    assert!((resolved.radius_px - 8.0).abs() < 1e-9);
}

#[test]
fn test_coordinate_transformation_fractional_centers() {
    let opt = sample_option("A", 0.123456, 0.654321, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert!((resolved.center.x - 123.456).abs() < 1e-9);
    assert!((resolved.center.y - 654.321).abs() < 1e-9);
}

#[test]
fn test_pixel_center_sampling_convention() {
    // A circle centered exactly at (100.0, 100.0) with radius 10.0
    // Interior radius = 7.5, Background inner = 12.5, Background outer = 16.0
    let opt = sample_option("A", 0.1, 0.1, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    // Pixel at exact center (100, 100): distance = 0.0 <= 7.5 -> Interior
    assert_eq!(
        resolved.classify_pixel(100, 100),
        PixelSamplingZone::Interior
    );
    assert!(resolved.is_interior(100, 100));

    // Pixel at (107, 100): distance = 7.0 <= 7.5 -> Interior
    assert_eq!(
        resolved.classify_pixel(107, 100),
        PixelSamplingZone::Interior
    );

    // Pixel at (108, 100): distance = 8.0 in (7.5, 12.5) -> Deadband (printed boundary exclusion)
    assert_eq!(
        resolved.classify_pixel(108, 100),
        PixelSamplingZone::Deadband
    );
    assert!(resolved.is_deadband(108, 100));

    // Pixel at (110, 100): distance = 10.0 (nominal boundary) -> Deadband
    assert_eq!(
        resolved.classify_pixel(110, 100),
        PixelSamplingZone::Deadband
    );

    // Pixel at (113, 100): distance = 13.0 in [12.5, 16.0] -> Background
    assert_eq!(
        resolved.classify_pixel(113, 100),
        PixelSamplingZone::Background
    );
    assert!(resolved.is_background(113, 100));

    // Pixel at (116, 100): distance = 16.0 <= 16.0 -> Background (inclusive upper boundary)
    assert_eq!(
        resolved.classify_pixel(116, 100),
        PixelSamplingZone::Background
    );

    // Pixel at (117, 100): distance = 17.0 > 16.0 -> Outside
    assert_eq!(
        resolved.classify_pixel(117, 100),
        PixelSamplingZone::Outside
    );
}

// =========================================================================
// Category 2: Shape Geometry (Circle, Oval, Rectangle)
// =========================================================================

#[test]
fn test_shape_geometry_circle() {
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    match &resolved.shape_geometry {
        ShapeSamplingGeometry::Circle {
            nominal_radius_px,
            interior_radius_px,
            bg_inner_radius_px,
            bg_outer_radius_px,
        } => {
            assert!((nominal_radius_px - 10.0).abs() < 1e-9);
            assert!((interior_radius_px - 7.5).abs() < 1e-9);
            assert!((bg_inner_radius_px - 12.5).abs() < 1e-9);
            assert!((bg_outer_radius_px - 16.0).abs() < 1e-9);
        }
        _ => panic!("Expected Circle shape geometry"),
    }

    assert!(resolved.shape_geometry.interior_area_px() > 170.0);
    assert!(resolved.shape_geometry.background_area_px() > 300.0);
}

#[test]
fn test_shape_geometry_oval() {
    let config = GeometryConfig {
        oval_aspect_ratio: 1.5,
        ..Default::default()
    };
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Oval);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &config)
        .expect("Resolution should succeed");

    match &resolved.shape_geometry {
        ShapeSamplingGeometry::Oval {
            nominal_semi_major_px,
            nominal_semi_minor_px,
            interior_semi_major_px,
            interior_semi_minor_px,
            bg_inner_semi_major_px,
            bg_inner_semi_minor_px,
            bg_outer_semi_major_px,
            bg_outer_semi_minor_px,
        } => {
            assert!((nominal_semi_major_px - 10.0).abs() < 1e-9);
            assert!((nominal_semi_minor_px - 15.0).abs() < 1e-9);
            assert!((interior_semi_major_px - 7.5).abs() < 1e-9);
            assert!((interior_semi_minor_px - 11.25).abs() < 1e-9);
            assert!((bg_inner_semi_major_px - 12.5).abs() < 1e-9);
            assert!((bg_inner_semi_minor_px - 18.75).abs() < 1e-9);
            assert!((bg_outer_semi_major_px - 16.0).abs() < 1e-9);
            assert!((bg_outer_semi_minor_px - 24.0).abs() < 1e-9);
        }
        _ => panic!("Expected Oval shape geometry"),
    }

    // Point at (500, 510): dx = 0, dy = 10 -> dy/b = 10/15 = 0.666 <= 0.75 -> Interior
    assert_eq!(
        resolved.classify_pixel(500, 510),
        PixelSamplingZone::Interior
    );

    // Point at (508, 500): dx = 8, dy = 0 -> dx/a = 8/10 = 0.8 in [0.75, 1.25) -> Deadband
    assert_eq!(
        resolved.classify_pixel(508, 500),
        PixelSamplingZone::Deadband
    );
}

#[test]
fn test_shape_geometry_rectangle() {
    let config = GeometryConfig {
        rectangle_aspect_ratio: 0.8,
        ..Default::default()
    };
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Rectangle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &config)
        .expect("Resolution should succeed");

    match &resolved.shape_geometry {
        ShapeSamplingGeometry::Rectangle {
            nominal_half_width_px,
            nominal_half_height_px,
            interior_half_width_px,
            interior_half_height_px,
            bg_inner_half_width_px,
            bg_inner_half_height_px,
            bg_outer_half_width_px,
            bg_outer_half_height_px,
        } => {
            assert!((nominal_half_width_px - 10.0).abs() < 1e-9);
            assert!((nominal_half_height_px - 8.0).abs() < 1e-9);
            assert!((interior_half_width_px - 7.5).abs() < 1e-9);
            assert!((interior_half_height_px - 6.0).abs() < 1e-9);
            assert!((bg_inner_half_width_px - 12.5).abs() < 1e-9);
            assert!((bg_inner_half_height_px - 10.0).abs() < 1e-9);
            assert!((bg_outer_half_width_px - 16.0).abs() < 1e-9);
            assert!((bg_outer_half_height_px - 12.8).abs() < 1e-9);
        }
        _ => panic!("Expected Rectangle shape geometry"),
    }

    // Inside interior rectangle: dx = 6 <= 7.5, dy = 5 <= 6.0 -> Interior
    assert_eq!(
        resolved.classify_pixel(506, 505),
        PixelSamplingZone::Interior
    );

    // In deadband: dx = 9 in (7.5, 12.5), dy = 2 -> Deadband
    assert_eq!(
        resolved.classify_pixel(509, 502),
        PixelSamplingZone::Deadband
    );

    // In background: dx = 14 in [12.5, 16.0], dy = 5 <= 12.8 -> Background
    assert_eq!(
        resolved.classify_pixel(514, 505),
        PixelSamplingZone::Background
    );
}

#[test]
fn test_degenerate_shape_parameters_rejection() {
    let opt_zero_rad = sample_option("A", 0.5, 0.5, 0.0, OptionShape::Circle);
    let err_zero =
        resolve_bubble_geometry("Q1", &opt_zero_rad, 1000, 1000, &GeometryConfig::default())
            .unwrap_err();
    assert!(matches!(err_zero, RecognitionError::InvalidRadius { .. }));

    let opt_neg_rad = sample_option("A", 0.5, 0.5, -0.01, OptionShape::Circle);
    let err_neg =
        resolve_bubble_geometry("Q1", &opt_neg_rad, 1000, 1000, &GeometryConfig::default())
            .unwrap_err();
    assert!(matches!(err_neg, RecognitionError::InvalidRadius { .. }));

    let opt_nan = sample_option("A", f64::NAN, 0.5, 0.01, OptionShape::Circle);
    let err_nan = resolve_bubble_geometry("Q1", &opt_nan, 1000, 1000, &GeometryConfig::default())
        .unwrap_err();
    assert!(matches!(
        err_nan,
        RecognitionError::NonFiniteGeometry { .. }
    ));

    let opt_inf = sample_option("A", 0.5, f64::INFINITY, 0.01, OptionShape::Circle);
    let err_inf = resolve_bubble_geometry("Q1", &opt_inf, 1000, 1000, &GeometryConfig::default())
        .unwrap_err();
    assert!(matches!(
        err_inf,
        RecognitionError::NonFiniteGeometry { .. }
    ));
}

#[test]
fn test_invalid_config_rejection() {
    let invalid_erosion = GeometryConfig {
        interior_erosion_factor: 1.2, // must be < 1.0
        ..Default::default()
    };
    assert!(invalid_erosion.validate().is_err());

    let inverted_annulus = GeometryConfig {
        bg_annulus_inner_factor: 1.5,
        bg_annulus_outer_factor: 1.2, // must be > inner
        ..Default::default()
    };
    assert!(inverted_annulus.validate().is_err());

    let invalid_area = GeometryConfig {
        min_interior_area_px: 0.0,
        ..Default::default()
    };
    assert!(invalid_area.validate().is_err());
}

// =========================================================================
// Category 3: ROI Conversion & Bounding Box Invariants
// =========================================================================

#[test]
fn test_roi_exact_integer_bounds() {
    let rect = PixelRect::new(10, 20, 30, 40);
    assert_eq!(rect.width(), 21);
    assert_eq!(rect.height(), 21);
    assert_eq!(rect.area(), 441);
    assert!(rect.contains(10, 20));
    assert!(rect.contains(30, 40));
    assert!(!rect.contains(9, 20));
    assert!(!rect.contains(31, 40));
}

#[test]
fn test_roi_fractional_snapping() {
    // Bubble centered at (100.5, 100.5) with radius 10.0, bg_outer = 16.0
    // bg bounds: [84.5, 116.5] x [84.5, 116.5]
    // floor -> 84, ceil -> 117
    let opt = sample_option("A", 0.1005, 0.1005, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert_eq!(resolved.bounding_box.u_min, 84);
    assert_eq!(resolved.bounding_box.u_max, 117);
    assert_eq!(resolved.bounding_box.v_min, 84);
    assert_eq!(resolved.bounding_box.v_max, 117);
}

#[test]
fn test_roi_clamping_to_raster() {
    let rect = PixelRect::new(950, 950, 1050, 1050);
    let clamped = rect
        .clamp_to_raster(1000, 1000)
        .expect("Clamp should succeed");
    assert_eq!(clamped.u_min, 950);
    assert_eq!(clamped.u_max, 999);
    assert_eq!(clamped.v_min, 950);
    assert_eq!(clamped.v_max, 999);

    let completely_outside = PixelRect::new(1050, 1050, 1100, 1100);
    assert!(completely_outside.clamp_to_raster(1000, 1000).is_none());
}

#[test]
fn test_invalid_raster_dimensions_rejection() {
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Circle);

    let err_zero_w =
        resolve_bubble_geometry("Q1", &opt, 0, 1000, &GeometryConfig::default()).unwrap_err();
    assert!(matches!(
        err_zero_w,
        RecognitionError::InvalidRasterDimensions { width: 0, .. }
    ));

    let err_zero_h =
        resolve_bubble_geometry("Q1", &opt, 1000, 0, &GeometryConfig::default()).unwrap_err();
    assert!(matches!(
        err_zero_h,
        RecognitionError::InvalidRasterDimensions { height: 0, .. }
    ));

    let err_huge = resolve_bubble_geometry(
        "Q1",
        &opt,
        MAX_RASTER_DIMENSION + 1,
        1000,
        &GeometryConfig::default(),
    )
    .unwrap_err();
    assert!(matches!(
        err_huge,
        RecognitionError::InvalidRasterDimensions { .. }
    ));
}

// =========================================================================
// Category 4: Clipping Taxonomy (Safe vs AnnulusClipped vs InteriorClipped)
// =========================================================================

#[test]
fn test_clipping_safe_interior_and_annulus() {
    // Safely in the middle of page
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert_eq!(resolved.containment, BoundaryContainment::Safe);
    assert!(!resolved.is_clipped());
    assert!(resolved.is_valid_for_measurement());
}

#[test]
fn test_clipping_annulus_clipped_left() {
    // Center at x = 12.0. Radius = 10.0.
    // Interior: [12 - 7.5, 12 + 7.5] = [4.5, 19.5] >= -0.5 -> interior safe!
    // Background: [12 - 16, 12 + 16] = [-4.0, 28.0] -> crosses -0.5 -> annulus clipped!
    let opt = sample_option("A", 0.012, 0.5, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert_eq!(resolved.containment, BoundaryContainment::AnnulusClipped);
    assert!(resolved.is_clipped());
    assert!(resolved.is_valid_for_measurement());
    assert_eq!(resolved.bounding_box.u_min, 0); // clamped to raster left
}

#[test]
fn test_clipping_annulus_clipped_right() {
    // Center at x = 988.0 in 1000 px raster.
    // Interior: [988 - 7.5, 988 + 7.5] = [980.5, 995.5] <= 999.5 -> interior safe!
    // Background: [988 - 16, 988 + 16] = [972.0, 1004.0] -> crosses 999.5 -> annulus clipped!
    let opt = sample_option("A", 0.988, 0.5, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert_eq!(resolved.containment, BoundaryContainment::AnnulusClipped);
    assert!(resolved.is_valid_for_measurement());
    assert_eq!(resolved.bounding_box.u_max, 999);
}

#[test]
fn test_clipping_interior_clipped_top() {
    // Center at y = 5.0 in 1000 px raster. Radius = 10.0, interior = 7.5.
    // Interior min y = 5.0 - 7.5 = -2.5 < -0.5 -> interior clipped!
    let opt = sample_option("A", 0.5, 0.005, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert_eq!(resolved.containment, BoundaryContainment::InteriorClipped);
    assert!(resolved.is_clipped());
    assert!(!resolved.is_valid_for_measurement()); // Must be invalid for measurement!
}

#[test]
fn test_clipping_interior_clipped_bottom() {
    // Center at y = 995.0. Radius = 10.0, interior = 7.5.
    // Interior max y = 995.0 + 7.5 = 1002.5 > 999.5 -> interior clipped!
    let opt = sample_option("A", 0.5, 0.995, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert_eq!(resolved.containment, BoundaryContainment::InteriorClipped);
    assert!(!resolved.is_valid_for_measurement());
}

#[test]
fn test_clipping_all_four_sides_interior_clipped() {
    let sides = [
        ("left", 0.001, 0.5),
        ("right", 0.999, 0.5),
        ("top", 0.5, 0.001),
        ("bottom", 0.5, 0.999),
    ];

    for (side, x, y) in sides {
        let opt = sample_option("A", x, y, 0.01, OptionShape::Circle);
        let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
            .unwrap_or_else(|_| panic!("Resolution on side {side} should succeed"));

        assert_eq!(
            resolved.containment,
            BoundaryContainment::InteriorClipped,
            "Side {side} should be InteriorClipped"
        );
        assert!(!resolved.is_valid_for_measurement());
    }
}

// =========================================================================
// Category 5: Resolution Validation
// =========================================================================

#[test]
fn test_insufficient_resolution_radius_too_small() {
    // At W = 100, radius = 0.003 -> radius_px = 0.3 px -> interior = 0.225 px < 3.0 px
    let opt = sample_option("A", 0.5, 0.5, 0.003, OptionShape::Circle);
    let err =
        resolve_bubble_geometry("Q1", &opt, 100, 100, &GeometryConfig::default()).unwrap_err();

    assert!(matches!(
        err,
        RecognitionError::InsufficientSamplingResolution { .. }
    ));
}

#[test]
fn test_insufficient_resolution_area_too_small() {
    // Custom config requiring min area 50 px^2
    let config = GeometryConfig {
        min_interior_radius_px: 2.0,
        min_interior_area_px: 50.0,
        ..Default::default()
    };
    // Radius_px = 4.0, interior = 3.0 px >= 2.0. But area = pi * 9 = 28.27 < 50.0 px^2
    let opt = sample_option("A", 0.5, 0.5, 0.004, OptionShape::Circle);
    let err = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &config).unwrap_err();

    assert!(matches!(
        err,
        RecognitionError::InsufficientSamplingResolution { .. }
    ));
}

#[test]
fn test_minimum_acceptable_sampling_geometry() {
    // Radius_px = 4.0 px, interior = 3.0 px, area = 28.27 px^2 >= 28.0 px^2 -> passes!
    let opt = sample_option("A", 0.5, 0.5, 0.004, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default())
        .expect("Should pass minimum resolution gate");

    assert!((resolved.shape_geometry.min_interior_extent_px() - 3.0).abs() < 1e-9);
    assert!(resolved.shape_geometry.interior_area_px() >= 28.0);
}

// =========================================================================
// Category 6: Zone Pixel Counts & Pixel Iteration Invariants
// =========================================================================

#[test]
fn test_zone_pixel_counts_concentric_disk() {
    // Bubble centered at (50, 50) with radius 10.0, interior 7.5, outer 16.0
    let opt = sample_option("A", 0.5, 0.5, 0.1, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 100, 100, &GeometryConfig::default())
        .expect("Resolution should succeed");

    let counts = resolved.count_pixels_in_zones();
    assert!(
        counts.interior_count > 160 && counts.interior_count < 190,
        "Interior count should be near pi * 7.5^2 ~= 176, got {}",
        counts.interior_count
    );
    assert!(
        counts.deadband_count > 280 && counts.deadband_count < 340,
        "Deadband count should be near pi * (12.5^2 - 7.5^2) ~= 314, got {}",
        counts.deadband_count
    );
    assert!(
        counts.background_count > 280 && counts.background_count < 340,
        "Background count should be near pi * (16^2 - 12.5^2) ~= 313, got {}",
        counts.background_count
    );
    assert_eq!(
        counts.interior_count
            + counts.deadband_count
            + counts.background_count
            + counts.outside_count,
        resolved.bounding_box.area() as usize
    );
}

// =========================================================================
// Category 7: Integration with Synthetic Standard Template
// =========================================================================

#[test]
fn test_integration_synthetic_standard_template() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let resolved = resolve_sheet_geometry(
        &template,
        template.page.reference_width,
        template.page.reference_height,
    )
    .expect("Sheet geometry resolution must succeed");

    assert_eq!(resolved.template_id, "synthetic-standard-30q-v1");
    assert_eq!(resolved.canonical_dimensions, (2480, 3508));
    assert_eq!(resolved.total_questions(), 30);
    assert_eq!(resolved.total_bubbles(), 120);

    // Verify question ordering and properties
    for (idx, q) in resolved.questions.iter().enumerate() {
        let expected_num = (idx + 1) as u32;
        assert_eq!(q.question_number, expected_num);
        let expected_id = format!("Q{:02}", expected_num);
        assert_eq!(q.question_id, expected_id);
        assert_eq!(q.question_type, QuestionType::SingleChoice);
        assert_eq!(q.section_id, "main_assessment");
        assert_eq!(q.options.len(), 4);

        // Verify options A, B, C, D
        let labels: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, vec!["A", "B", "C", "D"]);

        for opt in &q.options {
            assert_eq!(opt.containment, BoundaryContainment::Safe);
            assert!(opt.is_valid_for_measurement());
            assert!(!opt.is_clipped());
            assert_eq!(opt.shape, OptionShape::Circle);

            // Radius in template is 0.008 -> 0.008 * 2480 = 19.84 px
            assert!((opt.radius_px - 19.84).abs() < 1e-6);

            // Bounding box must be strictly within canonical raster
            assert!(opt.bounding_box.u_max < 2480);
            assert!(opt.bounding_box.v_max < 3508);
            assert!(opt.bounding_box.area() > 3000);
        }
    }

    assert_eq!(resolved.clipped_interior_count(), 0);
    assert_eq!(resolved.clipped_annulus_count(), 0);
    assert!(resolved.is_valid_for_measurement());
}

#[test]
fn test_integration_repeated_resolution_determinism() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let res1 = resolve_sheet_geometry(&template, 2480, 3508).unwrap();
    let res2 = resolve_sheet_geometry(&template, 2480, 3508).unwrap();

    assert_eq!(res1, res2);
}

#[test]
fn test_integration_lookup_helpers() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let sheet = resolve_sheet_geometry(&template, 2480, 3508).unwrap();

    assert!(sheet.get_question("Q01").is_some());
    assert!(sheet.get_question("Q30").is_some());
    assert!(sheet.get_question("Q99").is_none());

    assert!(sheet.get_bubble("Q01", "A").is_some());
    assert!(sheet.get_bubble("Q01", "D").is_some());
    assert!(sheet.get_bubble("Q01", "Z").is_none());

    let all_bubbles: Vec<(&str, &str)> = sheet
        .all_bubbles()
        .map(|(qid, b)| (qid, b.label.as_str()))
        .collect();
    assert_eq!(all_bubbles.len(), 120);
    assert_eq!(all_bubbles[0], ("Q01", "A"));
    assert_eq!(all_bubbles[119], ("Q30", "D"));
}

#[test]
fn test_integration_resolve_sheet_geometry_with_custom_config() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let custom_config = GeometryConfig {
        interior_erosion_factor: 0.70,
        bg_annulus_inner_factor: 1.30,
        bg_annulus_outer_factor: 1.70,
        ..Default::default()
    };

    let sheet = resolve_sheet_geometry_with_config(&template, 2480, 3508, &custom_config)
        .expect("Sheet resolution with custom config should succeed");

    assert_eq!(sheet.total_questions(), 30);
    let bubble = sheet.get_bubble("Q01", "A").unwrap();
    if let ShapeSamplingGeometry::Circle {
        nominal_radius_px,
        interior_radius_px,
        ..
    } = &bubble.shape_geometry
    {
        assert!((interior_radius_px / nominal_radius_px - 0.70).abs() < 1e-9);
    } else {
        panic!("Expected circle geometry");
    }

    // Test rejection of excessive dimensions exceeding MAX_RASTER_DIMENSION
    let err = resolve_sheet_geometry_with_config(
        &template,
        MAX_RASTER_DIMENSION + 1,
        3508,
        &custom_config,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RecognitionError::InvalidRasterDimensions { .. }
    ));
}

// =========================================================================
// Category 8: Phase 4A Correctness Hardening & Edge-Case Regressions
// =========================================================================

#[test]
fn test_config_validation_rejects_nan_and_infinities() {
    let non_finite_values = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];

    for &val in &non_finite_values {
        // 1. interior_erosion_factor
        let cfg = GeometryConfig {
            interior_erosion_factor: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));

        // 2. bg_annulus_inner_factor
        let cfg = GeometryConfig {
            bg_annulus_inner_factor: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));

        // 3. bg_annulus_outer_factor
        let cfg = GeometryConfig {
            bg_annulus_outer_factor: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));

        // 4. oval_aspect_ratio
        let cfg = GeometryConfig {
            oval_aspect_ratio: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));

        // 5. rectangle_aspect_ratio
        let cfg = GeometryConfig {
            rectangle_aspect_ratio: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));

        // 6. min_interior_radius_px
        let cfg = GeometryConfig {
            min_interior_radius_px: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));

        // 7. min_interior_area_px
        let cfg = GeometryConfig {
            min_interior_area_px: val,
            ..Default::default()
        };
        let err = cfg.validate().unwrap_err();
        assert!(matches!(err, RecognitionError::InvalidConfig(_)));
    }
}

#[test]
fn test_config_validation_boundary_conditions() {
    // Valid defaults
    assert!(GeometryConfig::default().validate().is_ok());

    // interior_erosion_factor: must be in (0.0, 1.0)
    assert!(GeometryConfig {
        interior_erosion_factor: 0.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        interior_erosion_factor: -0.1,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        interior_erosion_factor: 1.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        interior_erosion_factor: 1.1,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        interior_erosion_factor: 0.0001,
        ..Default::default()
    }
    .validate()
    .is_ok());
    assert!(GeometryConfig {
        interior_erosion_factor: 0.9999,
        ..Default::default()
    }
    .validate()
    .is_ok());

    // bg_annulus_inner_factor: must be > 1.0
    assert!(GeometryConfig {
        bg_annulus_inner_factor: 1.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        bg_annulus_inner_factor: 0.9,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        bg_annulus_inner_factor: -1.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        bg_annulus_inner_factor: 1.0001,
        ..Default::default()
    }
    .validate()
    .is_ok());

    // bg_annulus_outer_factor: must be > bg_annulus_inner_factor
    assert!(GeometryConfig {
        bg_annulus_inner_factor: 1.5,
        bg_annulus_outer_factor: 1.5,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        bg_annulus_inner_factor: 1.5,
        bg_annulus_outer_factor: 1.4,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        bg_annulus_inner_factor: 1.5,
        bg_annulus_outer_factor: 1.5001,
        ..Default::default()
    }
    .validate()
    .is_ok());

    // aspect ratios and min thresholds: must be > 0.0
    assert!(GeometryConfig {
        oval_aspect_ratio: 0.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        oval_aspect_ratio: -0.5,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        rectangle_aspect_ratio: 0.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        rectangle_aspect_ratio: -0.5,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        min_interior_radius_px: 0.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        min_interior_radius_px: -1.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        min_interior_area_px: 0.0,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(GeometryConfig {
        min_interior_area_px: -10.0,
        ..Default::default()
    }
    .validate()
    .is_err());
}

#[test]
fn test_pixel_rect_safety_and_boundaries() {
    // 1. PixelRect::new should sort coordinates safely without panicking
    let rect_sorted = PixelRect::new(50, 100, 10, 20);
    assert_eq!(rect_sorted.u_min, 10);
    assert_eq!(rect_sorted.u_max, 50);
    assert_eq!(rect_sorted.v_min, 20);
    assert_eq!(rect_sorted.v_max, 100);

    // 2. PixelRect::try_new validates correctly
    let valid_try = PixelRect::try_new(10, 20, 50, 100);
    assert!(valid_try.is_ok());
    let rect = valid_try.unwrap();
    assert_eq!(rect.width(), 41);
    assert_eq!(rect.height(), 81);
    assert_eq!(rect.area(), 41 * 81);

    let err_u = PixelRect::try_new(50, 20, 10, 100).unwrap_err();
    assert!(matches!(err_u, RecognitionError::InvalidPixelRect { .. }));
    let err_v = PixelRect::try_new(10, 100, 50, 20).unwrap_err();
    assert!(matches!(err_v, RecognitionError::InvalidPixelRect { .. }));

    // 3. Overflow resistance with maximum coordinates
    let max_rect = PixelRect::new(0, 0, u32::MAX, u32::MAX);
    assert_eq!(max_rect.width(), u32::MAX);
    assert_eq!(max_rect.height(), u32::MAX);
    assert_eq!(max_rect.area(), u64::MAX);

    // Also test large non-saturating area
    let large_rect = PixelRect::new(0, 0, 100_000, 100_000);
    assert_eq!(large_rect.area(), 100_001 * 100_001);
}

#[test]
fn test_pixel_rect_clamping_empty_and_contact() {
    // Completely to right
    let rect_right = PixelRect::new(1000, 100, 1050, 200);
    assert!(rect_right.clamp_to_raster(1000, 1000).is_none());

    // Completely to bottom
    let rect_bottom = PixelRect::new(100, 1000, 200, 1050);
    assert!(rect_bottom.clamp_to_raster(1000, 1000).is_none());

    // Both right and bottom
    let rect_diag = PixelRect::new(2000, 2000, 3000, 3000);
    assert!(rect_diag.clamp_to_raster(1000, 1000).is_none());

    // Zero-sized rasters
    let normal_rect = PixelRect::new(10, 10, 20, 20);
    assert!(normal_rect.clamp_to_raster(0, 1000).is_none());
    assert!(normal_rect.clamp_to_raster(1000, 0).is_none());
    assert!(normal_rect.clamp_to_raster(0, 0).is_none());

    // Single-pixel boundary contact at (0, 0)
    let origin_single = PixelRect::new(0, 0, 0, 0);
    let clamped_origin = origin_single.clamp_to_raster(1000, 1000).unwrap();
    assert_eq!(clamped_origin.u_min, 0);
    assert_eq!(clamped_origin.u_max, 0);
    assert_eq!(clamped_origin.v_min, 0);
    assert_eq!(clamped_origin.v_max, 0);
    assert_eq!(clamped_origin.width(), 1);
    assert_eq!(clamped_origin.height(), 1);
    assert_eq!(clamped_origin.area(), 1);

    // Single-pixel boundary contact at bottom-right corner (999, 999)
    let br_overlap = PixelRect::new(999, 999, 1050, 1050);
    let clamped_br = br_overlap.clamp_to_raster(1000, 1000).unwrap();
    assert_eq!(clamped_br.u_min, 999);
    assert_eq!(clamped_br.u_max, 999);
    assert_eq!(clamped_br.v_min, 999);
    assert_eq!(clamped_br.v_max, 999);
    assert_eq!(clamped_br.width(), 1);
    assert_eq!(clamped_br.height(), 1);
    assert_eq!(clamped_br.area(), 1);
}

#[test]
fn test_normalized_coordinate_validation_endpoints_and_out_of_bounds() {
    let cfg = GeometryConfig::default();

    // 1. Exact valid endpoints [0.0, 1.0] must be accepted and NOT rejected as invalid coordinates
    let endpoints = [
        ("TL", 0.0, 0.0),
        ("TR", 1.0, 0.0),
        ("BL", 0.0, 1.0),
        ("BR", 1.0, 1.0),
    ];
    for (lbl, x, y) in endpoints {
        let opt = sample_option(lbl, x, y, 0.01, OptionShape::Circle);
        let res = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &cfg);
        assert!(
            res.is_ok(),
            "Endpoint ({x}, {y}) should resolve successfully"
        );
        let b = res.unwrap();
        // Corners must be classified as InteriorClipped due to boundary crossing
        assert_eq!(b.containment, BoundaryContainment::InteriorClipped);
        assert!(!b.is_valid_for_measurement());
    }

    // 2. Out-of-bounds coordinates must be rejected with InvalidNormalizedCoordinate
    let oob_cases = [
        (-0.0001, 0.5, "Negative X"),
        (1.0001, 0.5, "Excessive X"),
        (0.5, -0.0001, "Negative Y"),
        (0.5, 1.0001, "Excessive Y"),
        (-10.0, 0.5, "Far negative X"),
        (0.5, 10.0, "Far positive Y"),
    ];
    for (x, y, desc) in oob_cases {
        let opt = sample_option("A", x, y, 0.01, OptionShape::Circle);
        let err = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &cfg).unwrap_err();
        match err {
            RecognitionError::InvalidNormalizedCoordinate {
                ref question,
                ref option,
                x: err_x,
                y: err_y,
            } => {
                assert_eq!(question, "Q1");
                assert_eq!(option, "A");
                assert!(
                    (err_x - x).abs() < 1e-9,
                    "{desc}: expected x {x}, got {err_x}"
                );
                assert!(
                    (err_y - y).abs() < 1e-9,
                    "{desc}: expected y {y}, got {err_y}"
                );
            }
            other => panic!("{desc}: expected InvalidNormalizedCoordinate, got {other:?}"),
        }
    }
}

#[test]
fn test_non_finite_coordinates_and_radii() {
    let cfg = GeometryConfig::default();
    let non_finites = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];

    for &val in &non_finites {
        // Non-finite X
        let opt_x = sample_option("A", val, 0.5, 0.01, OptionShape::Circle);
        assert!(matches!(
            resolve_bubble_geometry("Q1", &opt_x, 1000, 1000, &cfg).unwrap_err(),
            RecognitionError::NonFiniteGeometry { .. }
        ));

        // Non-finite Y
        let opt_y = sample_option("A", 0.5, val, 0.01, OptionShape::Circle);
        assert!(matches!(
            resolve_bubble_geometry("Q1", &opt_y, 1000, 1000, &cfg).unwrap_err(),
            RecognitionError::NonFiniteGeometry { .. }
        ));

        // Non-finite radius
        let opt_r = sample_option("A", 0.5, 0.5, val, OptionShape::Circle);
        assert!(matches!(
            resolve_bubble_geometry("Q1", &opt_r, 1000, 1000, &cfg).unwrap_err(),
            RecognitionError::NonFiniteGeometry { .. }
        ));
    }
}

#[test]
fn test_exact_sampling_metric_boundaries() {
    // Center at (500.0, 500.0), nominal radius = 100.0 px (W = 10_000, radius = 0.01)
    // Default config: alpha_in = 0.75, beta_in = 1.25, beta_out = 1.60
    let opt = sample_option("A", 0.05, 0.05, 0.01, OptionShape::Circle);
    let resolved = resolve_bubble_geometry("Q1", &opt, 10_000, 10_000, &GeometryConfig::default())
        .expect("Resolution should succeed");

    assert!((resolved.center.x - 500.0).abs() < 1e-9);
    assert!((resolved.center.y - 500.0).abs() < 1e-9);
    assert!((resolved.radius_px - 100.0).abs() < 1e-9);

    // dx = 75 px -> mu = 75 / 100 = 0.75 <= alpha_in -> Interior
    assert_eq!(
        resolved.classify_pixel(575, 500),
        PixelSamplingZone::Interior
    );
    assert!(resolved.is_interior(575, 500));

    // dx = 76 px -> mu = 0.76 in (0.75, 1.25) -> Deadband
    assert_eq!(
        resolved.classify_pixel(576, 500),
        PixelSamplingZone::Deadband
    );
    assert!(resolved.is_deadband(576, 500));

    // dx = 124 px -> mu = 1.24 < beta_in -> Deadband
    assert_eq!(
        resolved.classify_pixel(624, 500),
        PixelSamplingZone::Deadband
    );

    // dx = 125 px -> mu = 1.25 in [1.25, 1.60] -> Background
    assert_eq!(
        resolved.classify_pixel(625, 500),
        PixelSamplingZone::Background
    );
    assert!(resolved.is_background(625, 500));

    // dx = 160 px -> mu = 1.60 <= beta_out -> Background
    assert_eq!(
        resolved.classify_pixel(660, 500),
        PixelSamplingZone::Background
    );
    assert!(resolved.is_background(660, 500));

    // dx = 161 px -> mu = 1.61 > beta_out -> Outside
    assert_eq!(
        resolved.classify_pixel(661, 500),
        PixelSamplingZone::Outside
    );

    // Also test along Y axis (dy)
    assert_eq!(
        resolved.classify_pixel(500, 575),
        PixelSamplingZone::Interior
    );
    assert_eq!(
        resolved.classify_pixel(500, 576),
        PixelSamplingZone::Deadband
    );
    assert_eq!(
        resolved.classify_pixel(500, 625),
        PixelSamplingZone::Background
    );
    assert_eq!(
        resolved.classify_pixel(500, 660),
        PixelSamplingZone::Background
    );
    assert_eq!(
        resolved.classify_pixel(500, 661),
        PixelSamplingZone::Outside
    );
}
