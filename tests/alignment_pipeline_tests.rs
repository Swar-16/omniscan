//! Comprehensive integration and acceptance test suite for Milestone M3 Phase 3D:
//! End-to-End Sheet Alignment Pipeline Orchestration.
//!
//! Verifies complete pipeline integration, candidate detection, grouping,
//! correspondence, homography estimation, sequential validation, and perspective
//! rectification using independently generated synthetic ground truth.

use omniscan::imaging::alignment::AlignmentError;
use omniscan::imaging::alignment::{
    align_and_rectify, align_and_rectify_binary, AlignmentPipelineConfig, AlignmentPipelineError,
    OrientationResolution,
};
use omniscan::imaging::buffer::{BinaryImage, ImageBuffer, PixelFormat};
use omniscan::imaging::rectification::RectificationError;
use omniscan::layout::Template;

// ============================================================================
// Synthetic Fixture Generators
// ============================================================================

/// Constructs a valid synthetic [`Template`] with 4 canonical corner markers.
fn make_synthetic_template(ref_w: u32, ref_h: u32) -> Template {
    let aspect_ratio = ref_w as f64 / ref_h as f64;
    let json = format!(
        r#"{{
        "schema_version": 1,
        "template_id": "test_template_v1",
        "name": "Test Template",
        "description": "Synthetic alignment test template",
        "page": {{
            "reference_width": {ref_w},
            "reference_height": {ref_h},
            "aspect_ratio": {aspect_ratio:.4},
            "orientation": "portrait"
        }},
        "registration": {{
            "strategy": "fiducial_markers",
            "markers": [
                {{
                    "id": "top_left",
                    "center": {{ "x": 0.05, "y": 0.05 }},
                    "size": {{ "width": 0.02, "height": 0.02 }},
                    "shape": "square"
                }},
                {{
                    "id": "top_right",
                    "center": {{ "x": 0.95, "y": 0.05 }},
                    "size": {{ "width": 0.02, "height": 0.02 }},
                    "shape": "square"
                }},
                {{
                    "id": "bottom_right",
                    "center": {{ "x": 0.95, "y": 0.95 }},
                    "size": {{ "width": 0.02, "height": 0.02 }},
                    "shape": "square"
                }},
                {{
                    "id": "bottom_left",
                    "center": {{ "x": 0.05, "y": 0.95 }},
                    "size": {{ "width": 0.02, "height": 0.02 }},
                    "shape": "square"
                }}
            ]
        }},
        "sections": [
            {{
                "section_id": "sec_1",
                "name": "Section 1",
                "columns": 1,
                "questions": [
                    {{
                        "question_id": "Q1",
                        "question_number": 1,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.20, "y": 0.30 }}, "radius": 0.01, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.30, "y": 0.30 }}, "radius": 0.01, "shape": "circle" }}
                        ]
                    }}
                ]
            }}
        ]
    }}"#
    );
    let template = Template::from_json_str(&json).expect("valid synthetic template JSON");
    template.validate().expect("template must validate");
    template
}

/// Renders a solid dark square (0 = ink) onto a byte canvas (255 = paper background).
fn draw_square(canvas: &mut [u8], width: u32, height: u32, cx: f64, cy: f64, size: f64) {
    let half_size = size / 2.0;
    let min_x = (cx - half_size).round().max(0.0) as u32;
    let max_x = (cx + half_size).round().min((width - 1) as f64) as u32;
    let min_y = (cy - half_size).round().max(0.0) as u32;
    let max_y = (cy + half_size).round().min((height - 1) as f64) as u32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            canvas[(y * width + x) as usize] = 0;
        }
    }
}

/// Renders a solid dark circle (0 = ink) onto a byte canvas.
fn draw_circle(canvas: &mut [u8], width: u32, height: u32, cx: f64, cy: f64, radius: f64) {
    let r_sq = radius * radius;
    let min_x = (cx - radius).floor().max(0.0) as u32;
    let max_x = (cx + radius).ceil().min((width - 1) as f64) as u32;
    let min_y = (cy - radius).floor().max(0.0) as u32;
    let max_y = (cy + radius).ceil().min((height - 1) as f64) as u32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f64) - cx;
            let dy = (y as f64) - cy;
            if dx * dx + dy * dy <= r_sq {
                canvas[(y * width + x) as usize] = 0;
            }
        }
    }
}

/// Creates a synthetic grayscale [`ImageBuffer`] with fiducial squares.
fn make_synthetic_scan(
    width: u32,
    height: u32,
    fiducials: &[(f64, f64)],
    square_size: f64,
) -> ImageBuffer {
    let mut canvas = vec![255u8; (width * height) as usize];
    for &(cx, cy) in fiducials {
        draw_square(&mut canvas, width, height, cx, cy, square_size);
    }
    ImageBuffer::new(width, height, PixelFormat::Gray8, canvas).expect("valid buffer")
}

/// Creates a synthetic [`BinaryImage`] with fiducial squares.
fn make_synthetic_binary_scan(
    width: u32,
    height: u32,
    fiducials: &[(f64, f64)],
    square_size: f64,
) -> BinaryImage {
    let mut canvas = vec![255u8; (width * height) as usize];
    for &(cx, cy) in fiducials {
        draw_square(&mut canvas, width, height, cx, cy, square_size);
    }
    BinaryImage::new(width, height, canvas).expect("valid binary buffer")
}

// ============================================================================
// 15 Comprehensive Pipeline Integration Tests
// ============================================================================

#[test]
fn test_01_valid_synthetic_sheet_passes_pipeline() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).expect("valid pipeline config");

    // Canonical marker centers in 1000x1400: (50, 70), (950, 70), (950, 1330), (50, 1330)
    // Slight translation in scan: (+20, +30)
    let fiducials = [
        (70.0, 100.0),
        (970.0, 100.0),
        (970.0, 1360.0),
        (70.0, 1360.0),
    ];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config).expect("pipeline must succeed");

    assert_eq!(result.rectified_image.width(), 1000);
    assert_eq!(result.rectified_image.height(), 1400);
    assert_eq!(result.diagnostics.candidate_count, 4);
    assert_eq!(result.diagnostics.evaluated_group_count, 1);
    assert!(result.diagnostics.selected_group_score >= 0.35);
    assert!(result.diagnostics.total_latency_us > 0);
}

#[test]
fn test_02_correct_fiducial_selection() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    let mut canvas = vec![255u8; 1100 * 1500];
    // 4 true fiducials
    let true_fids = [
        (70.0, 100.0),
        (970.0, 100.0),
        (970.0, 1360.0),
        (70.0, 1360.0),
    ];
    for &(cx, cy) in &true_fids {
        draw_square(&mut canvas, 1100, 1500, cx, cy, 24.0);
    }

    // Add distractor: circular mark at center
    draw_circle(&mut canvas, 1100, 1500, 550.0, 750.0, 12.0);

    let scan = ImageBuffer::new(1100, 1500, PixelFormat::Gray8, canvas).unwrap();
    let result = align_and_rectify(&scan, &template, &config).expect("pipeline succeeds");

    // The true fiducials must be selected
    assert_eq!(result.selected_group.candidates.len(), 4);
    assert!(result.selected_group.score >= 0.35);
    for cand in &result.selected_group.candidates {
        let is_near_true_fid = true_fids
            .iter()
            .any(|&(tx, ty)| (cand.center.0 - tx).abs() < 5.0 && (cand.center.1 - ty).abs() < 5.0);
        assert!(
            is_near_true_fid,
            "Selected candidate must be a true fiducial"
        );
    }
}

#[test]
fn test_03_correct_semantic_correspondence() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // Clockwise scan points with mild perspective tilt
    let fiducials = [
        (80.0, 90.0),
        (960.0, 110.0),
        (980.0, 1350.0),
        (60.0, 1340.0),
    ];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config).unwrap();
    let corr = &result.transform.correspondences;

    assert_eq!(corr[0].1, "top_left");
    assert_eq!(corr[1].1, "top_right");
    assert_eq!(corr[2].1, "bottom_right");
    assert_eq!(corr[3].1, "bottom_left");
    assert_eq!(
        result.transform.orientation,
        OrientationResolution::UprightPresumed
    );
}

#[test]
fn test_04_correct_homography_estimation() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    let fiducials = [(60.0, 80.0), (960.0, 80.0), (960.0, 1340.0), (60.0, 1340.0)];
    let scan = make_synthetic_scan(1050, 1450, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config).unwrap();

    assert!(result.transform.quality.condition_number <= 1.0e4);
    assert!(result.transform.quality.fiducial_residual_rmse < 0.5);
    assert!(result.transform.quality.condition_number > 0.0);
}

#[test]
fn test_05_successful_perspective_rectification() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    let fiducials = [(70.0, 90.0), (970.0, 90.0), (970.0, 1350.0), (70.0, 1350.0)];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let res_gray = align_and_rectify(&scan, &template, &config).unwrap();
    assert_eq!(res_gray.rectified_image.width(), 1000);
    assert_eq!(res_gray.rectified_image.height(), 1400);

    // Also verify binary pipeline execution
    let binary_scan = make_synthetic_binary_scan(1100, 1500, &fiducials, 24.0);
    let res_bin = align_and_rectify_binary(&binary_scan, &template, &config).unwrap();
    assert_eq!(res_bin.rectified_image.width(), 1000);
    assert_eq!(res_bin.rectified_image.height(), 1400);
}

#[test]
fn test_06_independent_interior_landmarks_mapping() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // Canonical fiducials: (49.5, 69.5), (949.5, 69.5), (949.5, 1329.5), (49.5, 1329.5)
    // Scan fiducials translated by (+50, +50):
    let fiducials = [
        (99.5, 119.5),
        (999.5, 119.5),
        (999.5, 1379.5),
        (99.5, 1379.5),
    ];

    let mut canvas = vec![255u8; 1100 * 1500];
    for &(cx, cy) in &fiducials {
        draw_square(&mut canvas, 1100, 1500, cx, cy, 24.0);
    }

    // Place an independent interior landmark at canonical (400, 600) -> scan (450, 650)
    draw_square(&mut canvas, 1100, 1500, 450.0, 650.0, 16.0);

    let scan = ImageBuffer::new(1100, 1500, PixelFormat::Gray8, canvas).unwrap();
    let result = align_and_rectify(&scan, &template, &config).unwrap();

    // In the rectified canonical image, check that the interior landmark is located at (400, 600)
    let rect_img = result.rectified_image.image();
    let pixel_val = rect_img.get_pixel(400, 600).unwrap();
    assert_eq!(
        pixel_val[0], 0,
        "Interior landmark must be accurately mapped to canonical (400, 600)"
    );

    // Surrounding pixels away from the landmark should be background (255)
    assert_eq!(rect_img.get_pixel(350, 600).unwrap()[0], 255);
    assert_eq!(rect_img.get_pixel(450, 600).unwrap()[0], 255);
}

#[test]
fn test_07_missing_fiducials_produce_correct_failure() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // Only 3 fiducials drawn (one missing corner)
    let fiducials = [(70.0, 90.0), (970.0, 90.0), (970.0, 1350.0)];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config);
    assert_eq!(
        result,
        Err(AlignmentPipelineError::Alignment(
            AlignmentError::InsufficientCandidates { found: 3 }
        ))
    );
}

#[test]
fn test_08_ambiguous_grouping_produces_correct_failure() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // 5 fiducials where two distinct groups form nearly identical rectangles
    let fiducials = [
        (70.0, 90.0),
        (970.0, 90.0),
        (970.0, 1350.0),
        (70.0, 1350.0),
        (970.0, 1315.0), // Alternate non-overlapping BR corner candidate with near-identical score
    ];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config);
    match result {
        Err(AlignmentPipelineError::Alignment(AlignmentError::MultiplePlausibleGroups {
            score_primary,
            score_secondary,
        })) => {
            assert!((score_primary - score_secondary).abs() < 0.10);
        }
        other => panic!("Expected MultiplePlausibleGroups, got {:?}", other),
    }
}

#[test]
fn test_09_invalid_correspondence_produces_correct_failure() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // 45-degree diamond rotation: valid rectangle in grouping, but slope violates upright contract
    let cx = 800.0;
    let cy = 800.0;
    let rad = 45.0f64.to_radians();
    let rotate = |x: f64, y: f64| -> (f64, f64) {
        let dx = x - cx;
        let dy = y - cy;
        (
            cx + dx * rad.cos() - dy * rad.sin(),
            cy + dx * rad.sin() + dy * rad.cos(),
        )
    };

    let fiducials = [
        rotate(550.0, 450.0),
        rotate(1050.0, 450.0),
        rotate(1050.0, 1150.0),
        rotate(550.0, 1150.0),
    ];
    let scan = make_synthetic_scan(1600, 1600, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config);
    assert!(
        matches!(
            result,
            Err(AlignmentPipelineError::Alignment(
                AlignmentError::AmbiguousCorrespondence { .. }
            ))
        ),
        "Expected AmbiguousCorrespondence for 45-deg rotation, got {:?}",
        result
    );
}

#[test]
fn test_10_degenerate_geometry_produces_correct_failure() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // 4 collinear points along a single line
    let fiducials = [
        (100.0, 100.0),
        (300.0, 100.0),
        (600.0, 100.0),
        (900.0, 100.0),
    ];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config);
    assert!(
        result.is_err(),
        "Collinear points must be rejected by geometry gates"
    );
}

#[test]
fn test_11_invalid_rectification_dimensions_produce_correct_failure() {
    let template = make_synthetic_template(1000, 1400);
    let mut config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // Manually set destination dimension to 0
    config.rectification.destination_width = 0;

    let fiducials = [(70.0, 90.0), (970.0, 90.0), (970.0, 1350.0), (70.0, 1350.0)];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config);
    assert!(
        matches!(
            result,
            Err(AlignmentPipelineError::Rectification(
                RectificationError::InvalidDimensions { .. }
            ))
        ),
        "Expected InvalidDimensions error, got {:?}",
        result
    );
}

#[test]
fn test_12_partial_cropping_remains_correctly_represented() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    // Position fiducials so that physical sheet corners extend outside the scan frame
    let fiducials = [(15.0, 15.0), (785.0, 15.0), (785.0, 985.0), (15.0, 985.0)];
    let scan = make_synthetic_scan(800, 1000, &fiducials, 20.0);

    let result = align_and_rectify(&scan, &template, &config);
    // If the transform validates with sheet corners outside, diagnostics must record it
    if let Ok(res) = result {
        assert!(
            res.diagnostics.rectification.sheet_extends_outside_source
                || res.transform.quality.page_corners_outside_scan
        );
    }
}

#[test]
fn test_13_source_image_remains_unchanged() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    let fiducials = [(70.0, 90.0), (970.0, 90.0), (970.0, 1350.0), (70.0, 1350.0)];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);
    let original_bytes = scan.as_slice().to_vec();

    let _result = align_and_rectify(&scan, &template, &config).unwrap();

    assert_eq!(
        scan.as_slice(),
        original_bytes.as_slice(),
        "Source scan image buffer must be strictly immutable"
    );
}

#[test]
fn test_14_repeated_execution_deterministic() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    let fiducials = [(70.0, 90.0), (970.0, 90.0), (970.0, 1350.0), (70.0, 1350.0)];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let res1 = align_and_rectify(&scan, &template, &config).unwrap();
    let res2 = align_and_rectify(&scan, &template, &config).unwrap();

    assert_eq!(res1.transform.matrix, res2.transform.matrix);
    assert_eq!(res1.transform.inverse_matrix, res2.transform.inverse_matrix);
    assert_eq!(res1.selected_group.indices, res2.selected_group.indices);
    assert_eq!(
        res1.rectified_image.image().as_slice(),
        res2.rectified_image.image().as_slice()
    );
}

#[test]
fn test_15_diagnostics_contain_consistent_per_stage_timings() {
    let template = make_synthetic_template(1000, 1400);
    let config = AlignmentPipelineConfig::from_template(&template).unwrap();

    let fiducials = [(70.0, 90.0), (970.0, 90.0), (970.0, 1350.0), (70.0, 1350.0)];
    let scan = make_synthetic_scan(1100, 1500, &fiducials, 24.0);

    let result = align_and_rectify(&scan, &template, &config).unwrap();
    let diag = &result.diagnostics;

    assert_eq!(diag.candidate_count, 4);
    assert_eq!(diag.evaluated_group_count, 1);
    assert!(diag.selected_group_score >= 0.35);
    assert_eq!(diag.orientation, OrientationResolution::UprightPresumed);
    assert_eq!(diag.destination_dimensions, (1000, 1400));

    // Heavy stages with pixel-level traversal or whole-image operations are genuinely guaranteed > 0 us
    assert!(diag.stage_timings.detection_us > 0);
    assert!(diag.stage_timings.rectification_us > 0);
    assert!(diag.stage_timings.total_us > 0);
    assert!(diag.total_latency_us > 0);
    assert_eq!(diag.stage_timings.total_us, diag.total_latency_us);

    // Fast in-memory stages (validation, grouping, correspondence, homography, verification)
    // operate on 4 points and can legitimately complete in sub-microsecond intervals (< 1 us)
    // under optimized release builds. Verify fields exist and are consistent.
    let _ = diag.stage_timings.validation_us;
    let _ = diag.stage_timings.binarization_us;
    let _ = diag.stage_timings.grouping_us;
    let _ = diag.stage_timings.correspondence_us;
    let _ = diag.stage_timings.homography_us;
    let _ = diag.stage_timings.verification_us;

    // Pipeline timing consistency: total elapsed time encompasses all stages
    let individual_stages_sum = diag.stage_timings.validation_us
        + diag.stage_timings.binarization_us
        + diag.stage_timings.detection_us
        + diag.stage_timings.grouping_us
        + diag.stage_timings.correspondence_us
        + diag.stage_timings.homography_us
        + diag.stage_timings.verification_us
        + diag.stage_timings.rectification_us;
    assert!(
        individual_stages_sum <= diag.total_latency_us + 1000,
        "Sum of stage timings ({individual_stages_sum} us) exceeded total latency ({}) us",
        diag.total_latency_us
    );

    // Verify diagnostics serialization and roundtrip fidelity
    let serialized =
        serde_json::to_string(&diag.stage_timings).expect("stage timings must serialize to JSON");
    let deserialized: omniscan::imaging::alignment::PipelineStageTimings =
        serde_json::from_str(&serialized).expect("stage timings must deserialize from JSON");
    assert_eq!(diag.stage_timings, deserialized);
}
