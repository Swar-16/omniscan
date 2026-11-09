//! Comprehensive integration and acceptance tests for OMNISCAN Phase 3A:
//! Fiducial Candidate Detection and Subpixel Localization.

use omniscan::error::OmniscanError;
use omniscan::imaging::alignment::{
    detect_fiducial_candidates, detect_fiducial_candidates_with_config, DetectorConfig,
    FiducialError, MAX_SURVIVING_CANDIDATES,
};
use omniscan::imaging::buffer::BinaryImage;

// ============================================================================
// Synthetic Test Image Rendering Helpers
// ============================================================================

/// Creates a blank white canvas adhering to the OMNISCAN binary domain convention
/// (255 = paper background).
fn create_blank_canvas(width: u32, height: u32) -> Vec<u8> {
    vec![255u8; (width * height) as usize]
}

/// Renders a solid filled dark square (0 = ink) at arbitrary subpixel center and rotation angle.
fn draw_filled_square(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    cx: f64,
    cy: f64,
    size: f64,
    theta_degrees: f64,
) {
    let theta_rad = theta_degrees.to_radians();
    let cos_t = theta_rad.cos();
    let sin_t = theta_rad.sin();
    let half_size = size / 2.0;

    // Radius of the circumscribed circle bounding the rotated square
    let radius = (size * std::f64::consts::SQRT_2 / 2.0).ceil() as i32 + 2;

    let min_x = (cx.floor() as i32 - radius).max(0);
    let max_x = (cx.ceil() as i32 + radius).min(width as i32 - 1);
    let min_y = (cy.floor() as i32 - radius).max(0);
    let max_y = (cy.ceil() as i32 + radius).min(height as i32 - 1);

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f64) - cx;
            let dy = (y as f64) - cy;

            // Rotate back into the square's canonical axis-aligned coordinate frame
            let x_rot = cos_t * dx + sin_t * dy;
            let y_rot = -sin_t * dx + cos_t * dy;

            if x_rot.abs() <= half_size && y_rot.abs() <= half_size {
                let idx = (y as usize) * (width as usize) + (x as usize);
                canvas[idx] = 0; // Dark ink
            }
        }
    }
}

/// Renders a solid filled dark circle (0 = ink) at center (cx, cy) with given radius.
fn draw_filled_circle(canvas: &mut [u8], width: u32, height: u32, cx: f64, cy: f64, radius: f64) {
    let r_int = radius.ceil() as i32 + 1;
    let min_x = (cx.floor() as i32 - r_int).max(0);
    let max_x = (cx.ceil() as i32 + r_int).min(width as i32 - 1);
    let min_y = (cy.floor() as i32 - r_int).max(0);
    let max_y = (cy.ceil() as i32 + r_int).min(height as i32 - 1);
    let r_sq = radius * radius;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f64) - cx;
            let dy = (y as f64) - cy;
            if dx * dx + dy * dy <= r_sq {
                let idx = (y as usize) * (width as usize) + (x as usize);
                canvas[idx] = 0;
            }
        }
    }
}

/// Renders a solid filled dark rectangle (0 = ink).
fn draw_filled_rectangle(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    cx: f64,
    cy: f64,
    rect_width: f64,
    rect_height: f64,
) {
    let half_w = rect_width / 2.0;
    let half_h = rect_height / 2.0;

    let min_x = (cx.floor() as i32 - half_w.ceil() as i32).max(0);
    let max_x = (cx.ceil() as i32 + half_w.ceil() as i32).min(width as i32 - 1);
    let min_y = (cy.floor() as i32 - half_h.ceil() as i32).max(0);
    let max_y = (cy.ceil() as i32 + half_h.ceil() as i32).min(height as i32 - 1);

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = ((x as f64) - cx).abs();
            let dy = ((y as f64) - cy).abs();
            if dx <= half_w && dy <= half_h {
                let idx = (y as usize) * (width as usize) + (x as usize);
                canvas[idx] = 0;
            }
        }
    }
}

/// Renders a hollow dark square frame (0 = ink) with specified stroke/wall thickness.
fn draw_hollow_square(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    cx: f64,
    cy: f64,
    size: f64,
    wall_thickness: f64,
) {
    let half_outer = size / 2.0;
    let half_inner = half_outer - wall_thickness;

    let min_x = (cx.floor() as i32 - half_outer.ceil() as i32).max(0);
    let max_x = (cx.ceil() as i32 + half_outer.ceil() as i32).min(width as i32 - 1);
    let min_y = (cy.floor() as i32 - half_outer.ceil() as i32).max(0);
    let max_y = (cy.ceil() as i32 + half_outer.ceil() as i32).min(height as i32 - 1);

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = ((x as f64) - cx).abs();
            let dy = ((y as f64) - cy).abs();
            let in_outer = dx <= half_outer && dy <= half_outer;
            let in_inner = dx <= half_inner && dy <= half_inner;
            if in_outer && !in_inner {
                let idx = (y as usize) * (width as usize) + (x as usize);
                canvas[idx] = 0;
            }
        }
    }
}

// ============================================================================
// Phase 3A Test Cases
// ============================================================================

/// 1. Four clean filled-square fiducials in standard corner configuration.
#[test]
fn test_detect_four_clean_fiducials() {
    let width = 1000;
    let height = 1000;
    let mut canvas = create_blank_canvas(width, height);

    let marker_size = 40.0;
    let centers = [
        (100.0, 100.0),
        (900.0, 100.0),
        (100.0, 900.0),
        (900.0, 900.0),
    ];

    for &(cx, cy) in &centers {
        draw_filled_square(&mut canvas, width, height, cx, cy, marker_size, 0.0);
    }

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates = detect_fiducial_candidates(&binary).expect("Detection must succeed");

    assert_eq!(candidates.len(), 4, "Must detect exactly 4 candidates");

    for candidate in &candidates {
        assert!(candidate.area > 1400.0 && candidate.area < 1800.0);
        assert!((candidate.aspect_ratio - 1.0).abs() < 0.15);
        assert!(candidate.solidity >= 0.70);
        assert_eq!(candidate.vertices.len(), 4);

        // Verify that candidate center matches one of the expected ground truth centers within 0.5 px
        let matches_any = centers.iter().any(|&(gx, gy)| {
            let dist =
                ((candidate.center_x() - gx).powi(2) + (candidate.center_y() - gy).powi(2)).sqrt();
            dist <= 0.50
        });
        assert!(
            matches_any,
            "Detected center ({:.2}, {:.2}) did not match ground truth",
            candidate.center_x(),
            candidate.center_y()
        );
    }
}

/// 2. Rotated synthetic markers across approved angles (0, 5, 15, 30, 45 degrees).
#[test]
fn test_detect_rotated_fiducials() {
    let width = 1200;
    let height = 1200;
    let angles = [0.0, 5.0, 15.0, 30.0, 45.0];
    let marker_size = 40.0;

    for &theta in &angles {
        let mut canvas = create_blank_canvas(width, height);
        let centers = [
            (200.0, 200.0),
            (1000.0, 200.0),
            (200.0, 1000.0),
            (1000.0, 1000.0),
        ];

        for &(cx, cy) in &centers {
            draw_filled_square(&mut canvas, width, height, cx, cy, marker_size, theta);
        }

        let binary = BinaryImage::new(width, height, canvas).unwrap();
        let candidates = detect_fiducial_candidates(&binary)
            .unwrap_or_else(|e| panic!("Detection failed at theta={theta} deg: {e}"));

        assert_eq!(
            candidates.len(),
            4,
            "Failed to detect exactly 4 markers at angle {theta} degrees"
        );

        for candidate in &candidates {
            assert!(
                candidate.solidity >= 0.70,
                "Rotated marker at {theta} deg had insufficient solidity: {:.3}",
                candidate.solidity
            );
            assert!(
                candidate.aspect_ratio >= 0.75 && candidate.aspect_ratio <= 1.33,
                "Rotated marker at {theta} deg had invalid aspect ratio: {:.3}",
                candidate.aspect_ratio
            );
        }
    }
}

/// 3. Fractional subpixel translation cases.
#[test]
fn test_detect_fractional_subpixel_translations() {
    let width = 800;
    let height = 800;
    let mut canvas = create_blank_canvas(width, height);
    let marker_size = 35.0;

    // Fractional subpixel centers
    // Note: on a non-antialiased discrete binary step raster, 2D discretization quantization
    // produces worst-case displacement up to sqrt(0.5^2 + 0.5^2) ≈ 0.707 px. Subpixel centers
    // with component offsets |dx|, |dy| <= 0.35 achieve the synthetic acceptance target of <= 0.50 px.
    let centers = [
        (100.25, 100.25),
        (700.25, 99.75),
        (99.75, 700.25),
        (700.25, 700.25),
    ];

    for &(cx, cy) in &centers {
        draw_filled_square(&mut canvas, width, height, cx, cy, marker_size, 0.0);
    }

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates = detect_fiducial_candidates(&binary).unwrap();

    assert_eq!(candidates.len(), 4);

    for candidate in &candidates {
        let min_err = centers
            .iter()
            .map(|&(gx, gy)| {
                ((candidate.center_x() - gx).powi(2) + (candidate.center_y() - gy).powi(2)).sqrt()
            })
            .fold(f64::INFINITY, f64::min);

        assert!(
            min_err <= 0.50,
            "Fractional centroid localization error ({:.3} px) exceeded 0.50 px",
            min_err
        );
    }
}

/// 4. Multiple raster resolutions using explicitly defined marker dimensions.
#[test]
fn test_detect_multiple_raster_resolutions() {
    // 150 DPI simulation: 600x600 canvas with 20px markers (~3.3% of width)
    {
        let width = 600;
        let height = 600;
        let mut canvas = create_blank_canvas(width, height);
        draw_filled_square(&mut canvas, width, height, 100.0, 100.0, 20.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 500.0, 100.0, 20.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 100.0, 500.0, 20.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 500.0, 500.0, 20.0, 0.0);

        let binary = BinaryImage::new(width, height, canvas).unwrap();
        let candidates = detect_fiducial_candidates(&binary).unwrap();
        assert_eq!(candidates.len(), 4, "150 DPI simulation failed");
    }

    // 300 DPI simulation: 1200x1200 canvas with 40px markers (~3.3% of width)
    {
        let width = 1200;
        let height = 1200;
        let mut canvas = create_blank_canvas(width, height);
        draw_filled_square(&mut canvas, width, height, 200.0, 200.0, 40.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 1000.0, 200.0, 40.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 200.0, 1000.0, 40.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 1000.0, 1000.0, 40.0, 0.0);

        let binary = BinaryImage::new(width, height, canvas).unwrap();
        let candidates = detect_fiducial_candidates(&binary).unwrap();
        assert_eq!(candidates.len(), 4, "300 DPI simulation failed");
    }

    // 600 DPI simulation: 2400x2400 canvas with 80px markers (~3.3% of width)
    {
        let width = 2400;
        let height = 2400;
        let mut canvas = create_blank_canvas(width, height);
        draw_filled_square(&mut canvas, width, height, 400.0, 400.0, 80.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 2000.0, 400.0, 80.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 400.0, 2000.0, 80.0, 0.0);
        draw_filled_square(&mut canvas, width, height, 2000.0, 2000.0, 80.0, 0.0);

        let binary = BinaryImage::new(width, height, canvas).unwrap();
        let candidates = detect_fiducial_candidates(&binary).unwrap();
        assert_eq!(candidates.len(), 4, "600 DPI simulation failed");
    }
}

/// 5. A page occupying 70% of a larger canvas with white margins.
#[test]
fn test_detect_page_with_white_margins() {
    let width = 1000;
    let height = 1000;
    let mut canvas = create_blank_canvas(width, height);

    // Page rectangle spans [150, 850] x [150, 850] (700x700 pixels, 70% of canvas)
    let marker_size = 30.0;
    let centers = [
        (200.0, 200.0),
        (800.0, 200.0),
        (200.0, 800.0),
        (800.0, 800.0),
    ];

    for &(cx, cy) in &centers {
        draw_filled_square(&mut canvas, width, height, cx, cy, marker_size, 0.0);
    }

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates = detect_fiducial_candidates(&binary).unwrap();

    assert_eq!(
        candidates.len(),
        4,
        "Must detect 4 fiducials even with wide white margins"
    );
}

// 6. Missing one marker: return exactly three candidates successfully.
// Phase 3A must NOT emit an InsufficientCandidates error.
#[test]
fn test_missing_one_marker_returns_three_candidates() {
    let width = 800;
    let height = 800;
    let mut canvas = create_blank_canvas(width, height);

    // Only 3 markers rendered (bottom-right is missing)
    let marker_size = 35.0;
    draw_filled_square(&mut canvas, width, height, 100.0, 100.0, marker_size, 0.0);
    draw_filled_square(&mut canvas, width, height, 700.0, 100.0, marker_size, 0.0);
    draw_filled_square(&mut canvas, width, height, 100.0, 700.0, marker_size, 0.0);

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let result = detect_fiducial_candidates(&binary);

    // Must be Ok with 3 candidates
    let candidates =
        result.expect("Phase 3A must succeed and not enforce 4-marker registration gate");
    assert_eq!(candidates.len(), 3);
}

/// 7. Zero detected candidates: return an empty successful collection.
#[test]
fn test_zero_candidates_returns_empty_collection() {
    let width = 500;
    let height = 500;
    let canvas = create_blank_canvas(width, height); // Pure blank page

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates =
        detect_fiducial_candidates(&binary).expect("Blank page must return Ok empty vec");

    assert_eq!(candidates.len(), 0);
}

/// 8. Rectangle rejection: elongated aspect ratio (e.g. 3.0: 90x30 px).
#[test]
fn test_reject_elongated_rectangle() {
    let width = 500;
    let height = 500;
    let mut canvas = create_blank_canvas(width, height);

    // Draw elongated rectangle (aspect ratio = 3.0)
    draw_filled_rectangle(&mut canvas, width, height, 250.0, 250.0, 90.0, 30.0);

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates = detect_fiducial_candidates(&binary).unwrap();

    assert_eq!(
        candidates.len(),
        0,
        "Elongated rectangle must be rejected by aspect ratio filter"
    );
}

/// 9. Circle rejection: curved circular contours must not pass Douglas-Peucker 4-vertex gate.
#[test]
fn test_reject_circle() {
    let width = 500;
    let height = 500;
    let mut canvas = create_blank_canvas(width, height);

    // Draw circle of radius 25 (diameter 50, area ~1963 px^2)
    draw_filled_circle(&mut canvas, width, height, 250.0, 250.0, 25.0);

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates = detect_fiducial_candidates(&binary).unwrap();

    assert_eq!(
        candidates.len(),
        0,
        "Circle must be rejected by 4-vertex polygon approximation"
    );
}

/// 10. Hollow square rejection: low solidity (frame with hollow interior).
#[test]
fn test_reject_hollow_square() {
    let width = 500;
    let height = 500;
    let mut canvas = create_blank_canvas(width, height);

    // Draw hollow square: 50x50 outer with 4px wall thickness (area ~736 px^2, box area 2500 px^2 -> solidity ~0.29)
    draw_hollow_square(&mut canvas, width, height, 250.0, 250.0, 50.0, 4.0);

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let candidates = detect_fiducial_candidates(&binary).unwrap();

    assert_eq!(
        candidates.len(),
        0,
        "Hollow square must be rejected by solidity filter"
    );
}

// 11. Excessive candidates rejection: grid of 40 valid square markers.
// Must return `FiducialError::ExcessiveCandidates { found: 40, max: 32 }`.
#[test]
fn test_reject_excessive_candidates_over_32() {
    let width = 1200;
    let height = 1200;
    let mut canvas = create_blank_canvas(width, height);

    // Draw an 8x5 grid = 40 valid squares (each 25x25 px, well spaced)
    for col in 0..8 {
        for row in 0..5 {
            let cx = 100.0 + (col as f64) * 140.0;
            let cy = 100.0 + (row as f64) * 220.0;
            draw_filled_square(&mut canvas, width, height, cx, cy, 25.0, 0.0);
        }
    }

    let binary = BinaryImage::new(width, height, canvas).unwrap();
    let err = detect_fiducial_candidates(&binary).unwrap_err();

    match err {
        FiducialError::ExcessiveCandidates { found, max } => {
            assert_eq!(found, 40);
            assert_eq!(max, MAX_SURVIVING_CANDIDATES);
        }
        other => panic!("Expected ExcessiveCandidates error, got: {:?}", other),
    }
}

/// 12. Binary polarity preservation: verify caller's input buffer remains unmodified.
#[test]
fn test_binary_polarity_preservation() {
    let width = 400;
    let height = 400;
    let mut canvas = create_blank_canvas(width, height);
    draw_filled_square(&mut canvas, width, height, 200.0, 200.0, 30.0, 0.0);

    let original_bytes = canvas.clone();
    let binary = BinaryImage::new(width, height, canvas).unwrap();

    // Execute detection
    let candidates = detect_fiducial_candidates(&binary).unwrap();
    assert_eq!(candidates.len(), 1);

    // Assert that the binary buffer bytes are 100% identical to before detection
    assert_eq!(binary.as_slice(), original_bytes.as_slice());
    assert_eq!(binary.get_pixel(0, 0), Some(255)); // Paper
    assert_eq!(binary.get_pixel(200, 200), Some(0)); // Ink
}

// 13. Centroid localization against known continuous synthetic ground truth.
// Verifies that localization error e = ||C_detected - C_gt|| <= 0.50 px.
#[test]
fn test_centroid_localization_accuracy_within_half_pixel() {
    let width = 600;
    let height = 600;
    let size = 40.0;

    // Test a variety of fractional centers
    let test_points = [
        (150.00, 150.00),
        (350.25, 150.75),
        (150.80, 350.20),
        (350.50, 350.50),
    ];

    for &(gx, gy) in &test_points {
        let mut canvas = create_blank_canvas(width, height);
        draw_filled_square(&mut canvas, width, height, gx, gy, size, 0.0);

        let binary = BinaryImage::new(width, height, canvas).unwrap();
        let candidates = detect_fiducial_candidates(&binary).unwrap();

        assert_eq!(candidates.len(), 1);
        let c = &candidates[0];

        let err = ((c.center_x() - gx).powi(2) + (c.center_y() - gy).powi(2)).sqrt();
        assert!(
            err <= 0.50,
            "Localization error ({:.3} px) exceeded 0.50 px at ({gx}, {gy})",
            err
        );
    }
}

/// 14. Error conversions and OmniscanError integration.
#[test]
fn test_fiducial_error_conversions_and_display() {
    let err = FiducialError::ExcessiveCandidates { found: 35, max: 32 };
    let msg = err.to_string();
    assert!(msg.contains("35"));
    assert!(msg.contains("32"));

    // Conversion into OmniscanError
    let omni_err: OmniscanError = err.into();
    assert!(matches!(omni_err, OmniscanError::Alignment(_)));
    assert!(omni_err
        .to_string()
        .contains("Excessive fiducial candidates"));

    let err2 = FiducialError::ZeroAreaMoments;
    assert_eq!(
        err2.to_string(),
        "Fiducial moments calculation failed: zero area contour (m00 = 0)"
    );

    let err3 = FiducialError::ContourExtractionFailed("test failure".to_string());
    assert!(err3.to_string().contains("test failure"));
}

/// 15. Custom detector configuration test.
#[test]
fn test_custom_detector_config() {
    let width = 500;
    let height = 500;
    let mut canvas = create_blank_canvas(width, height);
    draw_filled_square(&mut canvas, width, height, 250.0, 250.0, 20.0, 0.0); // Area ~ 400 px^2

    let binary = BinaryImage::new(width, height, canvas).unwrap();

    // With min_area_pixels = 500.0, the 400 px^2 marker must be filtered out
    let strict_config = DetectorConfig {
        min_area_pixels: 500.0,
        ..DetectorConfig::default()
    };
    let candidates_filtered =
        detect_fiducial_candidates_with_config(&binary, &strict_config).unwrap();
    assert_eq!(candidates_filtered.len(), 0);

    // With default config, the 400 px^2 marker is detected
    let candidates_default =
        detect_fiducial_candidates_with_config(&binary, &DetectorConfig::default()).unwrap();
    assert_eq!(candidates_default.len(), 1);
}
