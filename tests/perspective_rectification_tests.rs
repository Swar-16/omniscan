//! Comprehensive test suite for M3 Phase 3C:
//! Perspective Rectification & Canonical Sheet Generation.
//!
//! Validates all 15 Phase 3C requirements:
//! 1. Identity warp preserves synthetic image within interpolation tolerance.
//! 2. Translation produces expected displacement.
//! 3. Scale produces expected geometry.
//! 4. Rotation preserves known landmark positions.
//! 5. Perspective warp maps known fiducials to canonical positions.
//! 6. Pixel-center and half-pixel convention correctness.
//! 7. Border fill behavior (Constant(255), Constant(0), Replicate).
//! 8. Partially cropped source page handling.
//! 9. Invalid and non-finite transform rejection.
//! 10. Zero and excessively large output dimensions rejection.
//! 11. Output memory/dimension safety limits (MAX_IMAGE_PIXEL_BYTES).
//! 12. Grayscale, binary, and supported color image handling (Gray8, BinaryImage, Rgb8, Bgr8).
//! 13. Source image immutability verification.
//! 14. Deterministic repeated execution.
//! 15. Rectification diagnostics consistency.

use omniscan::imaging::alignment::validation::{AlignmentQualityMetrics, AlignmentTransform};
use omniscan::imaging::alignment::OrientationResolution;
use omniscan::imaging::buffer::{
    BinaryImage, GrayImage, ImageBuffer, PixelFormat, MAX_IMAGE_DIMENSION,
};
use omniscan::imaging::rectification::{
    rectify_binary_image, rectify_gray_image, rectify_image, BorderMode, InterpolationMode,
    RectificationConfig, RectificationError,
};

/// Constructs an identity AlignmentTransform for testing.
fn make_identity_transform() -> AlignmentTransform {
    let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    AlignmentTransform {
        matrix: eye,
        inverse_matrix: eye,
        orientation: OrientationResolution::UprightPresumed,
        correspondences: [
            ((0.0, 0.0), "top_left".to_string(), (0.0, 0.0)),
            ((100.0, 0.0), "top_right".to_string(), (100.0, 0.0)),
            ((100.0, 100.0), "bottom_right".to_string(), (100.0, 100.0)),
            ((0.0, 100.0), "bottom_left".to_string(), (0.0, 100.0)),
        ],
        quality: AlignmentQualityMetrics {
            condition_number: 1.0,
            fiducial_residual_rmse: 0.0,
            group_confidence_score: 1.0,
            min_sheet_vanishing_distance_px: 1e9,
            min_scan_corner_vanishing_distance_px: 1e9,
            horizon_crosses_scan_margin: false,
            page_corners_outside_scan: false,
        },
    }
}

/// Constructs a translation AlignmentTransform: scan(x, y) = canon(u + dx, v + dy).
/// H maps scan to canon: u = x - dx, v = y - dy.
/// H_inv maps canon to scan: x = u + dx, y = v + dy.
fn make_translation_transform(dx: f64, dy: f64) -> AlignmentTransform {
    let h = [[1.0, 0.0, -dx], [0.0, 1.0, -dy], [0.0, 0.0, 1.0]];
    let h_inv = [[1.0, 0.0, dx], [0.0, 1.0, dy], [0.0, 0.0, 1.0]];
    AlignmentTransform {
        matrix: h,
        inverse_matrix: h_inv,
        orientation: OrientationResolution::UprightPresumed,
        correspondences: [
            ((dx, dy), "top_left".to_string(), (0.0, 0.0)),
            ((100.0 + dx, dy), "top_right".to_string(), (100.0, 0.0)),
            (
                (100.0 + dx, 100.0 + dy),
                "bottom_right".to_string(),
                (100.0, 100.0),
            ),
            ((dx, 100.0 + dy), "bottom_left".to_string(), (0.0, 100.0)),
        ],
        quality: AlignmentQualityMetrics {
            condition_number: 1.0,
            fiducial_residual_rmse: 0.0,
            group_confidence_score: 1.0,
            min_sheet_vanishing_distance_px: 1e9,
            min_scan_corner_vanishing_distance_px: 1e9,
            horizon_crosses_scan_margin: false,
            page_corners_outside_scan: false,
        },
    }
}

/// Constructs a uniform scaling AlignmentTransform: scan(x, y) = canon(scale * u, scale * v).
/// H maps scan to canon: u = x / scale, v = y / scale.
/// H_inv maps canon to scan: x = scale * u, y = scale * v.
fn make_scale_transform(scale: f64) -> AlignmentTransform {
    let inv_scale = 1.0 / scale;
    let h = [
        [inv_scale, 0.0, 0.0],
        [0.0, inv_scale, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let h_inv = [[scale, 0.0, 0.0], [0.0, scale, 0.0], [0.0, 0.0, 1.0]];
    AlignmentTransform {
        matrix: h,
        inverse_matrix: h_inv,
        orientation: OrientationResolution::UprightPresumed,
        correspondences: [
            ((0.0, 0.0), "top_left".to_string(), (0.0, 0.0)),
            ((100.0 * scale, 0.0), "top_right".to_string(), (100.0, 0.0)),
            (
                (100.0 * scale, 100.0 * scale),
                "bottom_right".to_string(),
                (100.0, 100.0),
            ),
            (
                (0.0, 100.0 * scale),
                "bottom_left".to_string(),
                (0.0, 100.0),
            ),
        ],
        quality: AlignmentQualityMetrics {
            condition_number: 1.0,
            fiducial_residual_rmse: 0.0,
            group_confidence_score: 1.0,
            min_sheet_vanishing_distance_px: 1e9,
            min_scan_corner_vanishing_distance_px: 1e9,
            horizon_crosses_scan_margin: false,
            page_corners_outside_scan: false,
        },
    }
}

/// Creates a grayscale synthetic image filled with background (255) and a solid dark box at (x0, y0, w, h).
fn make_synthetic_test_image(
    width: u32,
    height: u32,
    box_rect: Option<(u32, u32, u32, u32)>,
) -> ImageBuffer {
    let mut data = vec![255u8; (width * height) as usize];
    if let Some((bx, by, bw, bh)) = box_rect {
        for y in by..by + bh {
            for x in bx..bx + bw {
                if x < width && y < height {
                    data[(y * width + x) as usize] = 0; // dark ink
                }
            }
        }
    }
    ImageBuffer::new(width, height, PixelFormat::Gray8, data).expect("Buffer construction succeeds")
}

// =========================================================================
// Test 1: Identity warp preserves synthetic image
// =========================================================================

#[test]
fn test_01_identity_warp_preserves_image() {
    let w = 200u32;
    let h = 200u32;
    // Create checkerboard pattern
    let mut data = vec![255u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            if (x / 20 + y / 20) % 2 == 0 {
                data[(y * w + x) as usize] = 0;
            }
        }
    }
    let src = ImageBuffer::new(w, h, PixelFormat::Gray8, data).unwrap();
    let transform = make_identity_transform();
    let config = RectificationConfig::new(w, h)
        .unwrap()
        .with_interpolation(InterpolationMode::Nearest);

    let rectified = rectify_image(&src, &transform, &config).expect("Rectification must succeed");

    assert_eq!(rectified.width(), w);
    assert_eq!(rectified.height(), h);
    assert_eq!(
        rectified.image().as_slice(),
        src.as_slice(),
        "Identity warp must match source image bit-exactly under Nearest interpolation"
    );
}

// =========================================================================
// Test 2: Translation produces expected displacement
// =========================================================================

#[test]
fn test_02_translation_produces_expected_displacement() {
    let w = 300u32;
    let h = 300u32;
    // Dark feature at scan position (150, 150) of size 20x20
    let src = make_synthetic_test_image(w, h, Some((150, 150, 20, 20)));

    // Shift: scan = canon + (50, 30) -> feature at scan (150, 150) should map to canon (100, 120)
    let dx = 50.0;
    let dy = 30.0;
    let transform = make_translation_transform(dx, dy);
    let config = RectificationConfig::new(w, h)
        .unwrap()
        .with_interpolation(InterpolationMode::Nearest);

    let rectified = rectify_image(&src, &transform, &config).expect("Rectification succeeds");

    // The feature should now be located at (100, 120) in canonical destination
    for y in 120..140 {
        for x in 100..120 {
            assert_eq!(
                rectified.image().get_pixel(x, y),
                Some(&[0u8][..]),
                "Pixel at translated position ({x}, {y}) must be dark (0)"
            );
        }
    }

    // Original position (150, 150) should now be background (255)
    assert_eq!(rectified.image().get_pixel(150, 150), Some(&[255u8][..]));
}

// =========================================================================
// Test 3: Scale produces expected geometry
// =========================================================================

#[test]
fn test_03_scale_produces_expected_geometry() {
    let w = 400u32;
    let h = 400u32;
    // Feature in scan image: 40x40 at (100, 100)
    let src = make_synthetic_test_image(w, h, Some((100, 100, 40, 40)));

    // 2x magnification: scan(x, y) = canon(2*u, 2*v)
    // Feature at scan (100..140, 100..140) maps to canon (50..70, 50..70) (size 20x20)
    let transform = make_scale_transform(2.0);
    let config = RectificationConfig::new(200, 200)
        .unwrap()
        .with_interpolation(InterpolationMode::Nearest);

    let rectified = rectify_image(&src, &transform, &config).expect("Rectification succeeds");

    // Verify center of scaled feature at (60, 60) is dark
    assert_eq!(rectified.image().get_pixel(60, 60), Some(&[0u8][..]));
    // Verify point outside scaled feature at (80, 80) is paper background
    assert_eq!(rectified.image().get_pixel(80, 80), Some(&[255u8][..]));
}

// =========================================================================
// Test 4: Rotation preserves known landmark positions
// =========================================================================

#[test]
fn test_04_rotation_preserves_landmark_positions() {
    let w = 400u32;
    let h_dim = 400u32;
    let cx = 200.0;
    let cy = 200.0;

    // Angle of rotation: +30 degrees
    let deg = 30.0f64;
    let rad = deg.to_radians();
    let cos_r = rad.cos();
    let sin_r = rad.sin();

    // Canonical landmark location (not a fiducial: an interior question mark position)
    let canon_lx = 250.0;
    let canon_ly = 200.0;

    // In scan space, rotated by +30 deg around center:
    let scan_lx = cx + (canon_lx - cx) * cos_r - (canon_ly - cy) * sin_r;
    let scan_ly = cy + (canon_lx - cx) * sin_r + (canon_ly - cy) * cos_r;

    // Put a dark landmark dot at round(scan_lx, scan_ly) of size 5x5
    let slx_int = scan_lx.round() as u32;
    let sly_int = scan_ly.round() as u32;
    let src = make_synthetic_test_image(w, h_dim, Some((slx_int - 2, sly_int - 2, 5, 5)));

    // Construct rotation homography
    // scan = R * (canon - c) + c -> H_inv
    // canon = R^T * (scan - c) + c -> H
    let h_inv = [
        [cos_r, -sin_r, cx - cx * cos_r + cy * sin_r],
        [sin_r, cos_r, cy - cx * sin_r - cy * cos_r],
        [0.0, 0.0, 1.0],
    ];
    let h = [
        [cos_r, sin_r, cx - cx * cos_r - cy * sin_r],
        [-sin_r, cos_r, cy + cx * sin_r - cy * cos_r],
        [0.0, 0.0, 1.0],
    ];

    let transform = AlignmentTransform {
        matrix: h,
        inverse_matrix: h_inv,
        orientation: OrientationResolution::UprightPresumed,
        correspondences: [
            ((0.0, 0.0), "top_left".to_string(), (0.0, 0.0)),
            ((100.0, 0.0), "top_right".to_string(), (100.0, 0.0)),
            ((100.0, 100.0), "bottom_right".to_string(), (100.0, 100.0)),
            ((0.0, 100.0), "bottom_left".to_string(), (0.0, 100.0)),
        ],
        quality: AlignmentQualityMetrics {
            condition_number: 1.0,
            fiducial_residual_rmse: 0.0,
            group_confidence_score: 1.0,
            min_sheet_vanishing_distance_px: 1e9,
            min_scan_corner_vanishing_distance_px: 1e9,
            horizon_crosses_scan_margin: false,
            page_corners_outside_scan: false,
        },
    };

    let config = RectificationConfig::new(w, h_dim)
        .unwrap()
        .with_interpolation(InterpolationMode::Bilinear);

    let rectified = rectify_image(&src, &transform, &config).expect("Rectification succeeds");

    // Landmark should be restored to canonical position (250, 200)
    let clx_int = canon_lx.round() as u32;
    let cly_int = canon_ly.round() as u32;
    let pixel_val = rectified.image().get_pixel(clx_int, cly_int).unwrap()[0];
    assert!(
        pixel_val < 50,
        "Rectified landmark at ({clx_int}, {cly_int}) must be dark, got {pixel_val}"
    );
}

// =========================================================================
// Test 5: Perspective warp maps known fiducials to canonical positions
// =========================================================================

#[test]
fn test_05_perspective_warp_maps_fiducials_to_canonical() {
    let w_canon = 1000u32;
    let h_canon = 1400u32;

    // Canonical fiducial centers: 5% margins
    let c_tl = (50.0, 70.0);
    let c_tr = (950.0, 70.0);
    let c_br = (950.0, 1330.0);
    let c_bl = (50.0, 1330.0);

    // Apply keystone perspective distortion in scan image
    let s_tl = (80.0, 100.0);
    let s_tr = (920.0, 120.0);
    let s_br = (980.0, 1300.0);
    let s_bl = (20.0, 1280.0);

    let pairs = [(s_tl, c_tl), (s_tr, c_tr), (s_br, c_br), (s_bl, c_bl)];
    let homography =
        omniscan::imaging::alignment::estimate_homography(&pairs).expect("DLT succeeds");
    let correspondence = omniscan::imaging::alignment::OrderedCorrespondence {
        pairs: [
            (s_tl, "top_left".to_string(), c_tl),
            (s_tr, "top_right".to_string(), c_tr),
            (s_br, "bottom_right".to_string(), c_br),
            (s_bl, "bottom_left".to_string(), c_bl),
        ],
        orientation: OrientationResolution::UprightPresumed,
    };
    let transform = omniscan::imaging::alignment::validate_and_build_transform(
        homography,
        correspondence,
        0.95,
        (1000, 1400),
        (w_canon, h_canon),
    )
    .expect("Transform validates");

    // Create scan image with dark marker squares at the distorted scan positions
    let mut scan_img = make_synthetic_test_image(1000, 1400, None);
    let draw_marker = |img: &mut ImageBuffer, (cx, cy): (f64, f64)| {
        let ix = cx.round() as u32;
        let iy = cy.round() as u32;
        let mut bytes = img.as_slice().to_vec();
        for y in iy.saturating_sub(5)..=(iy + 5).min(1399) {
            for x in ix.saturating_sub(5)..=(ix + 5).min(999) {
                bytes[(y * 1000 + x) as usize] = 0;
            }
        }
        *img = ImageBuffer::new(1000, 1400, PixelFormat::Gray8, bytes).unwrap();
    };

    draw_marker(&mut scan_img, s_tl);
    draw_marker(&mut scan_img, s_tr);
    draw_marker(&mut scan_img, s_br);
    draw_marker(&mut scan_img, s_bl);

    let config = RectificationConfig::new(w_canon, h_canon)
        .unwrap()
        .with_interpolation(InterpolationMode::Bilinear);

    let rectified = rectify_image(&scan_img, &transform, &config).expect("Rectification succeeds");

    // Verify all 4 fiducials are restored to canonical positions
    for &(cx, cy) in &[c_tl, c_tr, c_br, c_bl] {
        let ix = cx.round() as u32;
        let iy = cy.round() as u32;
        let val = rectified.image().get_pixel(ix, iy).unwrap()[0];
        assert!(
            val < 50,
            "Fiducial at canonical ({ix}, {iy}) must be dark, got {val}"
        );
    }
}

// =========================================================================
// Test 6: Pixel-center and half-pixel convention correctness
// =========================================================================

#[test]
fn test_06_pixel_center_sampling_correctness() {
    let w = 50u32;
    let h = 50u32;
    // Exactly 1 dark pixel at integer center (25, 25)
    let mut data = vec![255u8; (w * h) as usize];
    data[(25 * w + 25) as usize] = 0;
    let src = ImageBuffer::new(w, h, PixelFormat::Gray8, data).unwrap();

    let transform = make_identity_transform();
    let config = RectificationConfig::new(w, h)
        .unwrap()
        .with_interpolation(InterpolationMode::Bilinear);

    let rectified = rectify_image(&src, &transform, &config).expect("Rectification succeeds");

    // Under identity with bilinear interpolation at integer centers,
    // (25, 25) must retain minimum intensity (closest to 0) without subpixel blurring shift
    let val_center = rectified.image().get_pixel(25, 25).unwrap()[0];
    let val_left = rectified.image().get_pixel(24, 25).unwrap()[0];
    let val_right = rectified.image().get_pixel(26, 25).unwrap()[0];
    let val_up = rectified.image().get_pixel(25, 24).unwrap()[0];
    let val_down = rectified.image().get_pixel(25, 26).unwrap()[0];

    assert_eq!(val_center, 0, "Center pixel must remain 0");
    assert_eq!(val_left, 255, "Neighbor pixel must remain 255");
    assert_eq!(val_right, 255, "Neighbor pixel must remain 255");
    assert_eq!(val_up, 255, "Neighbor pixel must remain 255");
    assert_eq!(val_down, 255, "Neighbor pixel must remain 255");
}

// =========================================================================
// Test 7: Border fill behavior (Constant(255), Constant(0), Replicate)
// =========================================================================

#[test]
fn test_07_border_fill_behavior() {
    let w_src = 100u32;
    let h_src = 100u32;
    let src = make_synthetic_test_image(w_src, h_src, None); // All 255

    // Shift canonical window so pixels outside source are sampled:
    // scan = canon - (50, 50) -> canonical (0, 0) maps to scan (-50, -50), which is out of bounds!
    let transform = make_translation_transform(-50.0, -50.0);

    // 1. Constant(255) (default paper background)
    let config_white = RectificationConfig::new(100, 100)
        .unwrap()
        .with_border_mode(BorderMode::Constant(255));
    let rect_white = rectify_image(&src, &transform, &config_white).unwrap();
    assert_eq!(rect_white.image().get_pixel(10, 10), Some(&[255u8][..]));

    // 2. Constant(0) (dark border fill)
    let config_black = RectificationConfig::new(100, 100)
        .unwrap()
        .with_border_mode(BorderMode::Constant(0));
    let rect_black = rectify_image(&src, &transform, &config_black).unwrap();
    assert_eq!(rect_black.image().get_pixel(10, 10), Some(&[0u8][..]));

    // 3. Replicate border mode
    let config_rep = RectificationConfig::new(100, 100)
        .unwrap()
        .with_border_mode(BorderMode::Replicate);
    let rect_rep = rectify_image(&src, &transform, &config_rep).unwrap();
    assert_eq!(rect_rep.image().get_pixel(10, 10), Some(&[255u8][..]));
}

// =========================================================================
// Test 8: Partially cropped source page handling
// =========================================================================

#[test]
fn test_08_partially_cropped_source_page() {
    let w = 200u32;
    let h = 200u32;
    let src = make_synthetic_test_image(w, h, Some((50, 50, 30, 30)));

    // Shift so canonical right and bottom edges extend outside source
    let transform = make_translation_transform(80.0, 80.0);
    let config = RectificationConfig::new(w, h).unwrap();

    let rectified = rectify_image(&src, &transform, &config).expect("Rectification must succeed");

    // Diagnostics must record that sheet extends outside source
    assert!(
        rectified.diagnostics().sheet_extends_outside_source,
        "sheet_extends_outside_source must be true for partial crop"
    );
    assert!(
        rectified.diagnostics().out_of_bounds_corners > 0,
        "out_of_bounds_corners must be > 0"
    );
}

// =========================================================================
// Test 9: Invalid and non-finite transform rejection
// =========================================================================

#[test]
fn test_09_invalid_and_non_finite_transform_rejection() {
    let src = make_synthetic_test_image(100, 100, None);
    let mut transform = make_identity_transform();
    let config = RectificationConfig::new(100, 100).unwrap();

    // NaN in inverse_matrix
    transform.inverse_matrix[0][0] = f64::NAN;
    let err_nan = rectify_image(&src, &transform, &config);
    assert!(
        matches!(err_nan, Err(RectificationError::InvalidTransform(..))),
        "Must reject NaN transform: {:?}",
        err_nan
    );

    // Infinity in matrix
    transform.inverse_matrix[0][0] = 1.0;
    transform.matrix[1][1] = f64::INFINITY;
    let err_inf = rectify_image(&src, &transform, &config);
    assert!(
        matches!(err_inf, Err(RectificationError::InvalidTransform(..))),
        "Must reject Infinity transform: {:?}",
        err_inf
    );
}

// =========================================================================
// Test 10: Zero and excessively large output dimensions rejection
// =========================================================================

#[test]
fn test_10_dimension_bounds_rejection() {
    // Zero width
    let err_zero_w = RectificationConfig::new(0, 100);
    assert!(
        matches!(
            err_zero_w,
            Err(RectificationError::InvalidDimensions { width: 0, .. })
        ),
        "Zero width must fail: {:?}",
        err_zero_w
    );

    // Zero height
    let err_zero_h = RectificationConfig::new(100, 0);
    assert!(
        matches!(
            err_zero_h,
            Err(RectificationError::InvalidDimensions { height: 0, .. })
        ),
        "Zero height must fail: {:?}",
        err_zero_h
    );

    // Dimension exceeding MAX_IMAGE_DIMENSION
    let err_max = RectificationConfig::new(MAX_IMAGE_DIMENSION + 1, 100);
    assert!(
        matches!(err_max, Err(RectificationError::InvalidDimensions { .. })),
        "Width exceeding MAX_IMAGE_DIMENSION must fail: {:?}",
        err_max
    );
}

// =========================================================================
// Test 11: Output memory/dimension safety limits
// =========================================================================

#[test]
fn test_11_memory_allocation_limits() {
    // 10,000 x 10,000 with 3 channels = 300 MB > MAX_IMAGE_PIXEL_BYTES (120 MB)
    let src_color =
        ImageBuffer::new(100, 100, PixelFormat::Rgb8, vec![255u8; 100 * 100 * 3]).unwrap();

    let transform = make_identity_transform();
    let config_huge = RectificationConfig::new(10_000, 10_000).unwrap();

    let err_mem = rectify_image(&src_color, &transform, &config_huge);
    assert!(
        matches!(err_mem, Err(RectificationError::AllocationTooLarge { .. })),
        "Allocation exceeding 120 MB must be rejected: {:?}",
        err_mem
    );
}

// =========================================================================
// Test 12: Grayscale, binary, and supported color image handling
// =========================================================================

#[test]
fn test_12_pixel_format_handling() {
    let transform = make_identity_transform();
    let config = RectificationConfig::new(50, 50).unwrap();

    // 1. GrayImage
    let gray_src = GrayImage::new(50, 50, vec![128u8; 2500]).unwrap();
    let (rect_gray, diag_gray) = rectify_gray_image(&gray_src, &transform, &config).unwrap();
    assert_eq!(rect_gray.width(), 50);
    assert_eq!(rect_gray.height(), 50);
    assert_eq!(diag_gray.source_size, (50, 50));

    // 2. BinaryImage
    let bin_src = BinaryImage::new(50, 50, vec![0u8; 2500]).unwrap();
    let (rect_bin, diag_bin) = rectify_binary_image(&bin_src, &transform, &config).unwrap();
    assert_eq!(rect_bin.width(), 50);
    // Strict binary invariant: every pixel must be 0 or 255
    for &b in rect_bin.as_slice() {
        assert!(b == 0 || b == 255, "Binary pixel must be 0 or 255, got {b}");
    }
    assert_eq!(diag_bin.source_size, (50, 50));

    // 3. Rgb8 ImageBuffer
    let rgb_src = ImageBuffer::new(50, 50, PixelFormat::Rgb8, vec![200u8; 50 * 50 * 3]).unwrap();
    let rect_rgb = rectify_image(&rgb_src, &transform, &config).unwrap();
    assert_eq!(rect_rgb.format(), PixelFormat::Rgb8);
    assert_eq!(rect_rgb.image().channels(), 3);

    // 4. Bgr8 ImageBuffer
    let bgr_src = ImageBuffer::new(50, 50, PixelFormat::Bgr8, vec![150u8; 50 * 50 * 3]).unwrap();
    let rect_bgr = rectify_image(&bgr_src, &transform, &config).unwrap();
    assert_eq!(rect_bgr.format(), PixelFormat::Bgr8);
    assert_eq!(rect_bgr.image().channels(), 3);
}

// =========================================================================
// Test 13: Source image immutability
// =========================================================================

#[test]
fn test_13_source_image_immutability() {
    let src = make_synthetic_test_image(100, 100, Some((20, 20, 40, 40)));
    let original_bytes = src.as_slice().to_vec();

    let transform = make_translation_transform(15.0, -10.0);
    let config = RectificationConfig::new(100, 100).unwrap();

    let _rectified = rectify_image(&src, &transform, &config).unwrap();

    // Assert that source bytes remain 100% bit-exact identical
    assert_eq!(
        src.as_slice(),
        &original_bytes[..],
        "Source image bytes must remain completely immutable after rectification"
    );
}

// =========================================================================
// Test 14: Deterministic repeated execution
// =========================================================================

#[test]
fn test_14_deterministic_repeated_execution() {
    let src = make_synthetic_test_image(150, 150, Some((30, 40, 50, 30)));
    let transform = make_translation_transform(12.3, 8.7);
    let config = RectificationConfig::new(120, 120).unwrap();

    let baseline = rectify_image(&src, &transform, &config).unwrap();

    for run_idx in 1..=10 {
        let current = rectify_image(&src, &transform, &config).unwrap();
        assert_eq!(
            baseline.image().as_slice(),
            current.image().as_slice(),
            "Run {run_idx} pixel bytes must match baseline bit-exactly"
        );
        assert_eq!(
            baseline.diagnostics().out_of_bounds_corners,
            current.diagnostics().out_of_bounds_corners,
            "Run {run_idx} diagnostics out_of_bounds_corners must match baseline"
        );
    }
}

// =========================================================================
// Test 15: Rectification diagnostics consistency
// =========================================================================

#[test]
fn test_15_diagnostics_consistency() {
    let src = make_synthetic_test_image(120, 180, None);
    let transform = make_identity_transform();
    let config = RectificationConfig::new(200, 300)
        .unwrap()
        .with_interpolation(InterpolationMode::Bicubic)
        .with_border_mode(BorderMode::Constant(128));

    let rectified = rectify_image(&src, &transform, &config).unwrap();
    let diag = rectified.diagnostics();

    assert_eq!(diag.source_size, (120, 180));
    assert_eq!(diag.destination_size, (200, 300));
    assert_eq!(diag.interpolation, InterpolationMode::Bicubic);
    assert_eq!(diag.border_mode, BorderMode::Constant(128));
    assert!(
        diag.execution_time_us > 0,
        "Execution time must be positive"
    );
    assert_eq!(diag.condition_number, transform.quality.condition_number);
    assert_eq!(
        diag.fiducial_residual_rmse,
        transform.quality.fiducial_residual_rmse
    );
}
