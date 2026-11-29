//! Integration and unit test suite for Milestone M4 Phase 4B: Bubble Sampling & Feature Extraction.

use omniscan::core::Point2D;
use omniscan::imaging::buffer::{BinaryImage, GrayImage};
use omniscan::layout::{OptionLayout, OptionShape, QuestionType, Template};
use omniscan::recognition::{
    measure_bubble, measure_sheet, measure_sheet_with_config, resolve_bubble_geometry,
    resolve_sheet_geometry, BackgroundStatus, BoundaryContainment, GeometryConfig,
    MeasurementStatus, RecognitionError, ResolvedQuestionGeometry, ResolvedSheetGeometry,
    SamplingConfig,
};

// ---------------------------------------------------------------------------
// Synthetic Test Helpers
// ---------------------------------------------------------------------------

fn sample_option(label: &str, x: f64, y: f64, radius: f64, shape: OptionShape) -> OptionLayout {
    OptionLayout {
        label: label.to_string(),
        center: Point2D::new(x, y),
        radius,
        shape,
    }
}

fn create_gray(w: u32, h: u32, fill: u8) -> GrayImage {
    GrayImage::new(w, h, vec![fill; (w as usize) * (h as usize)]).unwrap()
}

fn create_binary(w: u32, h: u32, fill: u8) -> BinaryImage {
    BinaryImage::new(w, h, vec![fill; (w as usize) * (h as usize)]).unwrap()
}

fn draw_disk_gray(gray: &mut GrayImage, cx: f64, cy: f64, radius: f64, val: u8) {
    let w = gray.width();
    let h = gray.height();
    let r2 = radius * radius;
    let u_min = (cx - radius).floor().max(0.0) as u32;
    let u_max = (cx + radius).ceil().min((w - 1) as f64) as u32;
    let v_min = (cy - radius).floor().max(0.0) as u32;
    let v_max = (cy + radius).ceil().min((h - 1) as f64) as u32;

    let mut data = gray.clone().into_vec();
    for v in v_min..=v_max {
        for u in u_min..=u_max {
            let dx = (u as f64) - cx;
            let dy = (v as f64) - cy;
            if dx * dx + dy * dy <= r2 {
                let idx = (v as usize) * (w as usize) + (u as usize);
                data[idx] = val;
            }
        }
    }
    *gray = GrayImage::new(w, h, data).unwrap();
}

fn draw_disk_binary(bin: &mut BinaryImage, cx: f64, cy: f64, radius: f64, val: u8) {
    let w = bin.width();
    let h = bin.height();
    let r2 = radius * radius;
    let u_min = (cx - radius).floor().max(0.0) as u32;
    let u_max = (cx + radius).ceil().min((w - 1) as f64) as u32;
    let v_min = (cy - radius).floor().max(0.0) as u32;
    let v_max = (cy + radius).ceil().min((h - 1) as f64) as u32;

    let mut data = bin.clone().into_vec();
    for v in v_min..=v_max {
        for u in u_min..=u_max {
            let dx = (u as f64) - cx;
            let dy = (v as f64) - cy;
            if dx * dx + dy * dy <= r2 {
                let idx = (v as usize) * (w as usize) + (u as usize);
                data[idx] = val;
            }
        }
    }
    *bin = BinaryImage::new(w, h, data).unwrap();
}

// =========================================================================
// Category 1: Basic Measurements
// =========================================================================

#[test]
fn test_01_uniform_blank_bubble() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();

    assert_eq!(m.label, "A");
    assert_eq!(m.status, MeasurementStatus::Valid);
    assert!(m.is_valid());

    let f = m.features.as_ref().unwrap();
    assert!((f.interior_mean - 255.0).abs() < 1e-6);
    assert!((f.background_mean - 255.0).abs() < 1e-6);
    assert_eq!(f.background_status, BackgroundStatus::LocalClean);
    assert!((f.optical_contrast - 0.0).abs() < 1e-6);
    assert!((f.contrast_fill_ratio - 0.0).abs() < 1e-6);
    assert!((f.binary_fill_ratio - 0.0).abs() < 1e-6);
    assert!((f.interior_variance - 0.0).abs() < 1e-6);
    assert_eq!(
        f.quadrant_symmetry, None,
        "Unmarked bubble symmetry is None"
    );
    assert_eq!(
        f.centroid_shift_px, None,
        "Unmarked bubble centroid is None"
    );
    assert!((f.composite_fill - 0.0).abs() < 1e-6);
    assert!(f.interior_sample_count > 100);
    assert!(f.background_sample_count > 100);
}

#[test]
fn test_02_clearly_filled_bubble() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Fill the interior with dark ink (radius = 20.0 px)
    draw_disk_gray(&mut gray, 500.0, 500.0, 20.0, 0);
    draw_disk_binary(&mut bin, 500.0, 500.0, 20.0, 0);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();

    assert_eq!(m.status, MeasurementStatus::Valid);
    let f = m.features.as_ref().unwrap();
    assert!((f.interior_mean - 0.0).abs() < 1e-6);
    assert!((f.background_mean - 255.0).abs() < 1e-6);
    assert!((f.optical_contrast - 255.0).abs() < 1e-6);
    assert!((f.contrast_fill_ratio - 1.0).abs() < 1e-6);
    assert!((f.binary_fill_ratio - 1.0).abs() < 1e-6);
    assert!((f.interior_variance - 0.0).abs() < 1e-6);
    assert_eq!(f.quadrant_symmetry, Some(1.0));
    assert!(
        f.centroid_shift_px.unwrap() < 0.5,
        "Centered fill should have shift < 0.5 px"
    );
    assert!((f.composite_fill - 1.0).abs() < 1e-6);
}

#[test]
fn test_03_partially_filled_bubble() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Fill left half (u < 500) within the interior
    let mut gray_data = gray.into_vec();
    let mut bin_data = bin.into_vec();
    for v in 480..=520 {
        for u in 480..=499 {
            let dx = (u as f64) - 500.0;
            let dy = (v as f64) - 500.0;
            if dx * dx + dy * dy <= 15.0 * 15.0 {
                let idx = v * 1000 + u;
                gray_data[idx] = 0;
                bin_data[idx] = 0;
            }
        }
    }
    gray = GrayImage::new(1000, 1000, gray_data).unwrap();
    bin = BinaryImage::new(1000, 1000, bin_data).unwrap();

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.as_ref().unwrap();

    assert!(f.binary_fill_ratio > 0.40 && f.binary_fill_ratio < 0.60);
    assert!(f.interior_mean > 100.0 && f.interior_mean < 150.0);
    assert!(f.optical_contrast > 100.0);
    assert!(
        f.interior_variance > 5000.0,
        "High variance across half-filled bubble"
    );
    assert_eq!(
        f.quadrant_symmetry,
        Some(0.0),
        "Right quadrants have 0 fill"
    );
    assert!(
        f.centroid_shift_px.unwrap() > 2.0,
        "Centroid shift should pull left"
    );
}

#[test]
fn test_04_different_interior_and_background_intensities() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    // Paper background luminance 240, faint pencil stroke luminance 180
    let mut gray = create_gray(1000, 1000, 240);
    let bin = create_binary(1000, 1000, 255);

    draw_disk_gray(&mut gray, 500.0, 500.0, 15.0, 180);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.as_ref().unwrap();

    assert!((f.background_mean - 240.0).abs() < 1.0);
    assert!((f.interior_mean - 180.0).abs() < 1.0);
    assert!((f.optical_contrast - 60.0).abs() < 1.0);
    // Relative contrast: 60 / 240 = 0.25
    assert!((f.contrast_fill_ratio - 0.25).abs() < 0.02);
}

#[test]
fn test_05_correct_binary_foreground_convention() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Set 0 in binary for ink foreground
    draw_disk_binary(&mut bin, 500.0, 500.0, 15.0, 0);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.as_ref().unwrap();

    assert!((f.binary_fill_ratio - 1.0).abs() < 1e-6);
    assert_eq!(f.interior_mean, 255.0); // Grayscale remains white
}

// =========================================================================
// Category 2: Geometry (Circle, Oval, Rectangle)
// =========================================================================

#[test]
fn test_06_circle_sampling() {
    let opt = sample_option("A", 0.5, 0.5, 0.015, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);
    draw_disk_gray(&mut gray, 500.0, 500.0, 11.25, 0);
    draw_disk_binary(&mut bin, 500.0, 500.0, 11.25, 0);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.as_ref().unwrap();

    assert!((f.binary_fill_ratio - 1.0).abs() < 1e-6);
    assert!(f.interior_sample_count > 350 && f.interior_sample_count < 420);
}

#[test]
fn test_07_oval_sampling() {
    let opt = sample_option("A", 0.5, 0.5, 0.015, OptionShape::Oval);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    assert_eq!(m.status, MeasurementStatus::Valid);
    let f = m.features.as_ref().unwrap();
    assert!(f.interior_sample_count > 450);
}

#[test]
fn test_08_rectangle_sampling() {
    let opt = sample_option("A", 0.5, 0.5, 0.015, OptionShape::Rectangle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    assert_eq!(m.status, MeasurementStatus::Valid);
    let f = m.features.as_ref().unwrap();
    assert!(f.interior_sample_count > 350 && f.interior_sample_count < 420);
}

#[test]
fn test_09_pixel_membership_at_boundaries() {
    // Bubble at (500.0, 500.0), nominal radius = 100.0 px (W = 10_000, r = 0.01)
    // alpha_in = 0.75 -> 75 px, beta_in = 1.25 -> 125 px, beta_out = 1.60 -> 160 px
    let opt = sample_option("A", 0.05, 0.05, 0.01, OptionShape::Circle);
    let geom =
        resolve_bubble_geometry("Q1", &opt, 10_000, 10_000, &GeometryConfig::default()).unwrap();

    // Verify deadband pixels are excluded from both interior and background
    assert!(geom.is_interior(575, 500));
    assert!(geom.is_deadband(576, 500));
    assert!(!geom.is_interior(576, 500));
    assert!(!geom.is_background(576, 500));
    assert!(geom.is_deadband(624, 500));
    assert!(geom.is_background(625, 500));
    assert!(geom.is_background(660, 500));
    assert!(!geom.is_background(661, 500));
}

#[test]
fn test_10_multiple_bubbles_in_same_image() {
    let opt_a = sample_option("A", 0.20, 0.5, 0.01, OptionShape::Circle);
    let opt_b = sample_option("B", 0.40, 0.5, 0.01, OptionShape::Circle);
    let geom_a =
        resolve_bubble_geometry("Q1", &opt_a, 1000, 1000, &GeometryConfig::default()).unwrap();
    let geom_b =
        resolve_bubble_geometry("Q1", &opt_b, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Option A is filled, Option B is blank
    draw_disk_gray(&mut gray, 200.0, 500.0, 10.0, 0);
    draw_disk_binary(&mut bin, 200.0, 500.0, 10.0, 0);

    let m_a = measure_bubble(
        &geom_a,
        &gray,
        &bin,
        &[&geom_b],
        None,
        &SamplingConfig::default(),
    )
    .unwrap();
    let m_b = measure_bubble(
        &geom_b,
        &gray,
        &bin,
        &[&geom_a],
        None,
        &SamplingConfig::default(),
    )
    .unwrap();

    assert!((m_a.features.unwrap().binary_fill_ratio - 1.0).abs() < 1e-6);
    assert!((m_b.features.unwrap().binary_fill_ratio - 0.0).abs() < 1e-6);
}

// =========================================================================
// Category 3: Background Estimation & Defense
// =========================================================================

#[test]
fn test_11_neighboring_bubble_exclusion() {
    // Bubble A at (200, 200), radius 20 px -> background annulus extends to 200 + 32 = 232 px
    // Bubble B at (230, 200), radius 20 px -> overlaps Bubble A's background annulus!
    let opt_a = sample_option("A", 0.20, 0.20, 0.02, OptionShape::Circle);
    let opt_b = sample_option("B", 0.23, 0.20, 0.02, OptionShape::Circle);
    let geom_a =
        resolve_bubble_geometry("Q1", &opt_a, 1000, 1000, &GeometryConfig::default()).unwrap();
    let geom_b =
        resolve_bubble_geometry("Q1", &opt_b, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Bubble B is solid dark ink (0)
    draw_disk_gray(&mut gray, 230.0, 200.0, 20.0, 0);
    draw_disk_binary(&mut bin, 230.0, 200.0, 20.0, 0);

    // Measure Bubble A with Bubble B in the neighbor list
    let m_a = measure_bubble(
        &geom_a,
        &gray,
        &bin,
        &[&geom_b],
        None,
        &SamplingConfig::default(),
    )
    .unwrap();
    let f_a = m_a.features.unwrap();

    // Geometric masking must filter adjacent ink from Bubble B: background remains clean paper
    assert!(
        f_a.background_mean > 240.0,
        "Background should remain clean paper, got {}",
        f_a.background_mean
    );
    assert_eq!(f_a.background_status, BackgroundStatus::LocalClean);
}

#[test]
fn test_12_lower_tail_filtering() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    // Corrupt ~15% of the background annulus with dark ink lines (0)
    // Background annulus spans [500 + 25, 500 + 32] = [525, 532]
    let mut gray_data = gray.into_vec();
    for v in 495..=505 {
        for u in 525..=532 {
            gray_data[v * 1000 + u] = 0;
        }
    }
    gray = GrayImage::new(1000, 1000, gray_data).unwrap();

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    // Lower-tail 30% trim must discard the 15% dark pixels, preserving clean paper reflectance
    assert!(
        f.background_mean > 250.0,
        "Lower-tail trim should keep background > 250, got {}",
        f.background_mean
    );
    assert_eq!(f.background_status, BackgroundStatus::LocalClean);
}

#[test]
fn test_13_insufficient_background_samples() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    // Config requiring excessive background samples
    let strict_config = SamplingConfig {
        min_background_samples: 10_000, // impossible to satisfy
        ..Default::default()
    };

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &strict_config).unwrap();
    let f = m.features.unwrap();

    assert_eq!(f.background_status, BackgroundStatus::Unreliable);
    assert_eq!(m.status, MeasurementStatus::UnreliableBackground);
}

#[test]
fn test_14_high_background_variance() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    // Alternate pixel values in background between 50 and 255 (huge variance)
    let mut gray_data = vec![255u8; 1000 * 1000];
    for v in 460..=540 {
        for u in 460..=540 {
            if (u + v) % 2 == 0 {
                gray_data[v * 1000 + u] = 50;
            }
        }
    }
    let gray = GrayImage::new(1000, 1000, gray_data).unwrap();
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert_eq!(f.background_status, BackgroundStatus::Unreliable);
    assert_eq!(m.status, MeasurementStatus::UnreliableBackground);
}

#[test]
fn test_15_reliable_section_fallback() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let strict_config = SamplingConfig {
        min_background_samples: 10_000,
        ..Default::default()
    };

    // Provide section baseline of 245.0
    let m = measure_bubble(&geom, &gray, &bin, &[], Some(245.0), &strict_config).unwrap();
    let f = m.features.unwrap();

    assert_eq!(f.background_status, BackgroundStatus::SectionFallback);
    assert!((f.background_mean - 245.0).abs() < 1e-6);
    assert_eq!(m.status, MeasurementStatus::Valid);
}

#[test]
fn test_16_unreliable_section_fallback() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let strict_config = SamplingConfig {
        min_background_samples: 10_000,
        ..Default::default()
    };

    // No section baseline available (None)
    let m = measure_bubble(&geom, &gray, &bin, &[], None, &strict_config).unwrap();
    let f = m.features.unwrap();

    assert_eq!(f.background_status, BackgroundStatus::Unreliable);
    assert_eq!(m.status, MeasurementStatus::UnreliableBackground);
}

// =========================================================================
// Category 4: Clipping and Robustness
// =========================================================================

#[test]
fn test_17_interior_clipped_bubble() {
    // Bubble centered at (1.0, 500.0) -> interior crosses left image border
    let opt = sample_option("A", 0.001, 0.5, 0.01, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    assert_eq!(geom.containment, BoundaryContainment::InteriorClipped);

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();

    assert_eq!(m.status, MeasurementStatus::InteriorClipped);
    assert!(!m.is_valid());
    assert!(m.features.is_none());
    assert!(m.warning.is_some());
}

#[test]
fn test_18_annulus_clipped_bubble_with_sufficient_samples() {
    // Bubble at x = 12.0 in 1000 px raster. Radius = 10 px.
    // Interior is in [4.5, 19.5] >= 0 -> Safe!
    // Background is in [-4.0, 28.0] -> AnnulusClipped!
    let opt = sample_option("A", 0.012, 0.5, 0.01, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    assert_eq!(geom.containment, BoundaryContainment::AnnulusClipped);

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();

    assert_eq!(m.status, MeasurementStatus::AnnulusClippedRecovered);
    assert!(m.is_valid());
    assert!(m.features.is_some());
}

#[test]
fn test_19_annulus_clipped_bubble_with_insufficient_samples() {
    let opt = sample_option("A", 0.012, 0.5, 0.01, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let strict_config = SamplingConfig {
        min_background_samples: 10_000,
        ..Default::default()
    };

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &strict_config).unwrap();

    assert_eq!(m.status, MeasurementStatus::UnreliableBackground);
    assert!(!m.is_valid());
}

#[test]
fn test_20_empty_sampling_region() {
    // Create tiny image where bounding box is clipped to 0 interior pixels
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(10, 10, 255);
    let bin = create_binary(10, 10, 255);

    // Measuring against smaller raster dimension returns InteriorClipped or empty
    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    assert_eq!(m.status, MeasurementStatus::InteriorClipped);
}

#[test]
fn test_21_no_division_by_zero() {
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 0);
    let bin = create_binary(1000, 1000, 0);

    // Measurement on all-zero image should not divide by zero
    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    assert_eq!(m.status, MeasurementStatus::Valid);

    let invalid_config = SamplingConfig {
        contrast_weight: 0.0,
        binary_weight: 0.0,
        ..Default::default()
    };

    // If config validate fails, it returns Err
    assert!(invalid_config.validate().is_err());
}

#[test]
fn test_22_no_nan_or_infinity_in_returned_numerical_features() {
    let opt = sample_option("A", 0.5, 0.5, 0.01, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let test_cases = [
        (create_gray(1000, 1000, 0), create_binary(1000, 1000, 0)),
        (create_gray(1000, 1000, 255), create_binary(1000, 1000, 255)),
        (create_gray(1000, 1000, 128), create_binary(1000, 1000, 0)),
        (create_gray(1000, 1000, 128), create_binary(1000, 1000, 255)),
    ];

    for (gray, bin) in test_cases {
        let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
        let f = m.features.unwrap();

        assert!(f.interior_mean.is_finite());
        assert!(f.background_mean.is_finite());
        assert!(f.optical_contrast.is_finite());
        assert!(f.contrast_fill_ratio.is_finite());
        assert!(f.binary_fill_ratio.is_finite());
        assert!(f.interior_variance.is_finite());
        assert!(f.composite_fill.is_finite());
        if let Some(qs) = f.quadrant_symmetry {
            assert!(qs.is_finite());
        }
        if let Some(cs) = f.centroid_shift_px {
            assert!(cs.is_finite());
        }
    }
}

// =========================================================================
// Category 5: Feature Extraction Details
// =========================================================================

#[test]
fn test_23_quadrant_symmetry_for_uniform_marks() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Solid uniform fill centered at (500, 500)
    draw_disk_gray(&mut gray, 500.0, 500.0, 15.0, 0);
    draw_disk_binary(&mut bin, 500.0, 500.0, 15.0, 0);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert!(
        f.quadrant_symmetry.unwrap() >= 0.95,
        "Uniform fill should have symmetry >= 0.95"
    );
}

#[test]
fn test_24_quadrant_symmetry_for_asymmetric_marks() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Fill only top-right quadrant (Q1: dx >= 0, dy <= 0 -> u >= 500, v <= 500)
    let mut gray_data = gray.into_vec();
    let mut bin_data = bin.into_vec();
    for v in 485..=500 {
        for u in 500..=515 {
            let dx = (u as f64) - 500.0;
            let dy = (v as f64) - 500.0;
            if dx * dx + dy * dy <= 15.0 * 15.0 {
                let idx = v * 1000 + u;
                gray_data[idx] = 0;
                bin_data[idx] = 0;
            }
        }
    }
    gray = GrayImage::new(1000, 1000, gray_data).unwrap();
    bin = BinaryImage::new(1000, 1000, bin_data).unwrap();

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert_eq!(
        f.quadrant_symmetry,
        Some(0.0),
        "Asymmetric mark with empty opposing quadrants has symmetry 0.0"
    );
}

#[test]
fn test_25_zero_denominator_handling() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert_eq!(
        f.quadrant_symmetry, None,
        "Zero fill returns None rather than NaN or divide by zero"
    );
}

#[test]
fn test_26_optical_centroid_for_symmetric_mark() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    draw_disk_gray(&mut gray, 500.0, 500.0, 15.0, 20);
    draw_disk_binary(&mut bin, 500.0, 500.0, 15.0, 0);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert!(f.centroid_shift_px.is_some());
    assert!(
        f.centroid_shift_px.unwrap() < 0.25,
        "Symmetric mark should have shift near zero"
    );
}

#[test]
fn test_27_optical_centroid_for_asymmetric_mark() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Dark spot shifted into top-right at (506.0, 494.0)
    draw_disk_gray(&mut gray, 506.0, 494.0, 6.0, 0);
    draw_disk_binary(&mut bin, 506.0, 494.0, 6.0, 0);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert!(f.centroid_shift_px.is_some());
    let shift = f.centroid_shift_px.unwrap();
    // Euclidean distance ~ sqrt(6^2 + 6^2) ~ 8.48 px
    assert!(
        shift > 5.0 && shift < 12.0,
        "Expected shift ~8.5 px, got {}",
        shift
    );
}

#[test]
fn test_28_unavailable_centroid_for_insufficient_contrast() {
    let opt = sample_option("A", 0.5, 0.5, 0.02, OptionShape::Circle);
    let geom = resolve_bubble_geometry("Q1", &opt, 1000, 1000, &GeometryConfig::default()).unwrap();

    // Very faint darkening (only 2 grayscale levels below paper 255: 253)
    let mut gray = create_gray(1000, 1000, 255);
    let bin = create_binary(1000, 1000, 255);

    draw_disk_gray(&mut gray, 500.0, 500.0, 15.0, 253);

    let m = measure_bubble(&geom, &gray, &bin, &[], None, &SamplingConfig::default()).unwrap();
    let f = m.features.unwrap();

    assert_eq!(
        f.centroid_shift_px, None,
        "Insufficient contrast should return None for centroid shift"
    );
}

// =========================================================================
// Category 6: End-to-End Synthetic Sheet Integration
// =========================================================================

#[test]
fn test_29_measure_synthetic_sheet_determinism() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let (w, h) = (
        template.page.reference_width,
        template.page.reference_height,
    );
    let sheet_geom = resolve_sheet_geometry(&template, w, h).unwrap();

    let gray = create_gray(w, h, 255);
    let bin = create_binary(w, h, 255);

    let measurement1 = measure_sheet(&sheet_geom, &gray, &bin).expect("Measurement 1 must succeed");
    let measurement2 = measure_sheet(&sheet_geom, &gray, &bin).expect("Measurement 2 must succeed");

    assert_eq!(
        measurement1, measurement2,
        "Sheet measurement must be strictly deterministic"
    );
    assert_eq!(measurement1.total_questions(), 30);
    assert_eq!(measurement1.total_bubbles(), 120);
    assert!(measurement1.is_valid());

    for q in &measurement1.questions {
        assert_eq!(q.options.len(), 4);
        for opt in &q.options {
            assert!(opt.is_valid());
            let f = opt.features.as_ref().unwrap();
            assert!((f.background_mean - 255.0).abs() < 1e-6);
            assert_eq!(f.background_status, BackgroundStatus::LocalClean);
            assert!((f.binary_fill_ratio - 0.0).abs() < 1e-6);
        }
    }
}

#[test]
fn test_30_measure_sheet_dimensions_mismatch() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let sheet_geom = resolve_sheet_geometry(&template, 2480, 3508).unwrap();

    let gray = create_gray(1000, 1000, 255); // mismatch with 2480x3508
    let bin = create_binary(1000, 1000, 255);

    let err = measure_sheet(&sheet_geom, &gray, &bin).unwrap_err();
    assert!(matches!(
        err,
        RecognitionError::ImageDimensionsMismatch { .. }
    ));
}

#[test]
fn test_31_measure_sheet_with_custom_config() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template = Template::from_file(template_path).expect("Template must load cleanly");

    let (w, h) = (
        template.page.reference_width,
        template.page.reference_height,
    );
    let sheet_geom = resolve_sheet_geometry(&template, w, h).unwrap();

    let gray = create_gray(w, h, 255);
    let bin = create_binary(w, h, 255);

    let custom_cfg = SamplingConfig {
        contrast_weight: 0.50,
        binary_weight: 0.50,
        ..Default::default()
    };

    let measurement = measure_sheet_with_config(&sheet_geom, &gray, &bin, &custom_cfg)
        .expect("Measurement with custom config must succeed");

    assert_eq!(measurement.total_questions(), 30);
    assert_eq!(measurement.total_bubbles(), 120);
    assert!(measurement.is_valid());
}

#[test]
fn test_32_neighbor_annulus_contamination_excluded() {
    // Bubble A at (200, 200), Bubble B at (255, 200), both radius = 20 px in 1000x1000 raster.
    // For Bubble A:
    //   nominal radius = 20, interior eroded to 15, background annulus is [25.0, 32.0] px.
    // For Bubble B:
    //   nominal radius = 20, outer sampling boundary beta_out = 1.60 -> 32.0 px.
    // Point at (228, 200):
    //   Distance to A is 28 px (in A's background annulus: 25 <= 28 <= 32).
    //   Distance to B is 27 px (in B's outer sampling region: mu_B = 27/20 = 1.35 <= 1.60).
    // Contamination placed around (228, 200) falls in B's background region.
    // With mu <= 1.60 neighbor exclusion, B masks this contamination from entering A's background.

    let opt_a = sample_option("A", 0.200, 0.200, 0.020, OptionShape::Circle);
    let opt_b = sample_option("B", 0.255, 0.200, 0.020, OptionShape::Circle);

    let geom_a =
        resolve_bubble_geometry("Q1", &opt_a, 1000, 1000, &GeometryConfig::default()).unwrap();
    let geom_b =
        resolve_bubble_geometry("Q1", &opt_b, 1000, 1000, &GeometryConfig::default()).unwrap();

    let mut gray = create_gray(1000, 1000, 255);
    let mut bin = create_binary(1000, 1000, 255);

    // Place dark ink contamination at (228.0, 200.0) with radius 2.0
    draw_disk_gray(&mut gray, 228.0, 200.0, 2.0, 0);
    draw_disk_binary(&mut bin, 228.0, 200.0, 2.0, 0);

    // 1. Measure Bubble A WITH neighbor Bubble B present under config with neighbor_exclusion_factor = 1.60
    // and background_trim_percentile = 0.0 to verify exact sample exclusion without trimming masking it.
    let config = SamplingConfig {
        neighbor_exclusion_factor: 1.60,
        background_trim_percentile: 0.0,
        ..Default::default()
    };

    let m_with_b = measure_bubble(&geom_a, &gray, &bin, &[&geom_b], None, &config).unwrap();
    let f_with_b = m_with_b.features.expect("Features must exist");

    assert_eq!(
        f_with_b.background_status,
        BackgroundStatus::LocalClean,
        "Background should remain clean because neighbor B masks contamination"
    );
    assert!(
        (f_with_b.background_mean - 255.0).abs() < 1e-6,
        "Contamination must be completely excluded from A's background samples, got mean {}",
        f_with_b.background_mean
    );

    // 2. Counter-factual verification: if neighbor exclusion factor is restricted to nominal boundary (1.0),
    // contamination in neighbor's background annulus is NOT masked and corrupts A's background.
    let loose_config = SamplingConfig {
        neighbor_exclusion_factor: 1.0,
        background_trim_percentile: 0.0,
        ..Default::default()
    };
    let m_loose = measure_bubble(&geom_a, &gray, &bin, &[&geom_b], None, &loose_config).unwrap();
    let f_loose = m_loose.features.expect("Features must exist");
    assert!(
        f_loose.background_mean < 255.0,
        "With 1.0 exclusion and no trimming, contamination enters background and lowers mean below 255"
    );
    assert!(
        f_with_b.background_sample_count < f_loose.background_sample_count,
        "B's 1.60 exclusion zone excludes pixels from A's background sampling count"
    );

    // 3. Also verify default configuration (with 0.30 trimming and 1.60 exclusion) succeeds cleanly
    let m_default = measure_bubble(
        &geom_a,
        &gray,
        &bin,
        &[&geom_b],
        None,
        &SamplingConfig::default(),
    )
    .unwrap();
    let f_default = m_default.features.expect("Features must exist");
    assert_eq!(f_default.background_status, BackgroundStatus::LocalClean);
    assert!((f_default.background_mean - 255.0).abs() < 1e-6);
}

#[test]
fn test_33_section_fallback_order_independence() {
    // Two questions in the same section "SEC1".
    // Q1: Option A has center x = 0.010, radius 0.010. Interior in [2.5, 17.5] is safe,
    //     but background annulus outer radius 16 px extends to x = -6.0 (AnnulusClipped, ~240 px in raster).
    // Q2: Option A is well inside raster (x = 0.500, radius 0.020) -> clean paper at 240 (~1250 px).
    // With min_background_samples: 300, Q1 cannot establish local clean background and must
    // fall back to section baseline (derived from Q2).
    // The two-pass architecture guarantees that Q1 and Q2 produce identical measurements
    // regardless of the order they appear in the sheet geometry.

    let opt_q1_a = sample_option("A", 0.010, 0.200, 0.010, OptionShape::Circle);
    let opt_q2_a = sample_option("A", 0.500, 0.500, 0.020, OptionShape::Circle);

    let geom_q1_a =
        resolve_bubble_geometry("Q1", &opt_q1_a, 1000, 1000, &GeometryConfig::default()).unwrap();
    let geom_q2_a =
        resolve_bubble_geometry("Q2", &opt_q2_a, 1000, 1000, &GeometryConfig::default()).unwrap();

    let q1 = ResolvedQuestionGeometry {
        question_id: "Q1".to_string(),
        question_number: 1,
        question_type: QuestionType::SingleChoice,
        section_id: "SEC1".to_string(),
        options: vec![geom_q1_a],
    };

    let q2 = ResolvedQuestionGeometry {
        question_id: "Q2".to_string(),
        question_number: 2,
        question_type: QuestionType::SingleChoice,
        section_id: "SEC1".to_string(),
        options: vec![geom_q2_a],
    };

    let gray = create_gray(1000, 1000, 240);
    let bin = create_binary(1000, 1000, 255);

    let strict_config = SamplingConfig {
        min_background_samples: 300, // exceeds Q1's clipped background sample count (~240 px), but Q2 has ~1250 px
        ..Default::default()
    };

    // Forward order: [Q1, Q2]
    let sheet_forward = ResolvedSheetGeometry {
        template_id: "sheet_forward".to_string(),
        canonical_dimensions: (1000, 1000),
        candidate_id: None,
        questions: vec![q1.clone(), q2.clone()],
    };
    let m_forward = measure_sheet_with_config(&sheet_forward, &gray, &bin, &strict_config).unwrap();

    // Reversed order: [Q2, Q1]
    let sheet_reversed = ResolvedSheetGeometry {
        template_id: "sheet_reversed".to_string(),
        canonical_dimensions: (1000, 1000),
        candidate_id: None,
        questions: vec![q2.clone(), q1.clone()],
    };
    let m_reversed =
        measure_sheet_with_config(&sheet_reversed, &gray, &bin, &strict_config).unwrap();

    // Verify Q1 option A in forward (idx 0) vs reversed (idx 1)
    let q1_fwd_opt = &m_forward.questions[0].options[0];
    let q1_rev_opt = &m_reversed.questions[1].options[0];

    assert_eq!(
        q1_fwd_opt.status,
        MeasurementStatus::AnnulusClippedRecovered
    );
    assert_eq!(
        q1_rev_opt.status,
        MeasurementStatus::AnnulusClippedRecovered
    );

    let f_q1_fwd = q1_fwd_opt.features.as_ref().unwrap();
    let f_q1_rev = q1_rev_opt.features.as_ref().unwrap();

    assert_eq!(
        f_q1_fwd.background_status,
        BackgroundStatus::SectionFallback
    );
    assert_eq!(
        f_q1_rev.background_status,
        BackgroundStatus::SectionFallback
    );
    assert_eq!(f_q1_fwd.background_mean, 240.0);
    assert_eq!(f_q1_rev.background_mean, 240.0);

    // Exact equality of measurements between forward and reversed evaluation
    assert_eq!(
        q1_fwd_opt, q1_rev_opt,
        "Q1 measurement must be strictly order-independent"
    );
    assert_eq!(
        &m_forward.questions[1].options[0], &m_reversed.questions[0].options[0],
        "Q2 measurement must be strictly order-independent"
    );
}
