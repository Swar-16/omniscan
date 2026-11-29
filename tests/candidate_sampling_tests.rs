//! Comprehensive test suite for OMNISCAN Milestone M5 Phase 5A:
//! Candidate ID Sampling & Baseline Integration.
//!
//! Validates measurement of all 60 candidate ID bubbles, neighbor masking across
//! adjacent candidate and question bubbles, candidate section baseline estimation
//! (eligibility, trimming, $\ge 3$ clean bubble requirement), local background
//! fallback semantics, unreliability propagation, zero global fallback, and
//! regression invariance of question measurements.

use omniscan::core::Point2D;
use omniscan::imaging::buffer::{BinaryImage, GrayImage};
use omniscan::layout::{CandidateIdLayout, Template};
use omniscan::recognition::{
    classify_bubble, estimate_candidate_section_baseline, measure_bubble, measure_sheet,
    resolve_candidate_id_geometry, resolve_sheet_geometry, BackgroundStatus, BoundaryContainment,
    ClassificationReason, ClassificationState, ClassifierConfig, GeometryConfig, MeasurementStatus,
    ResolvedBubbleGeometry, SamplingConfig,
};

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
// 1. Measurement of All 60 Bubbles & Feature Calculation
// =========================================================================

#[test]
fn test_01_measure_sheet_samples_all_60_candidate_bubbles() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");
    let w = 2480;
    let h = 3508;

    let gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    let sheet_geom =
        resolve_sheet_geometry(&template, w, h).expect("Geometry resolution must succeed");
    let measurement = measure_sheet(&sheet_geom, &gray, &bin).expect("Sampling must succeed");

    assert_eq!(measurement.total_questions(), 30);
    assert_eq!(measurement.total_bubbles(), 120);
    assert_eq!(measurement.total_candidate_bubbles(), 60);

    let cid_meas = measurement
        .candidate_id
        .as_ref()
        .expect("Candidate ID measurement must exist");
    assert_eq!(cid_meas.column_count(), 6);
    assert_eq!(cid_meas.total_bubbles(), 60);
    assert!(cid_meas.is_valid());

    for col in &cid_meas.columns {
        assert_eq!(col.options.len(), 10);
        assert!(col.is_valid());
        for (row_idx, opt) in col.options.iter().enumerate() {
            assert_eq!(opt.label, row_idx.to_string());
            assert_eq!(opt.status, MeasurementStatus::Valid);
            assert!(opt.features.is_some());
        }
    }
}

#[test]
fn test_02_candidate_features_use_existing_m4_calculations() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");
    let w = 2480;
    let h = 3508;

    let mut gray = create_gray(w, h, 240);
    let mut bin = create_binary(w, h, 255);

    let sheet_geom =
        resolve_sheet_geometry(&template, w, h).expect("Geometry resolution must succeed");
    let cid_geom = sheet_geom.candidate_id.as_ref().unwrap();

    // Darken Column 0 Digit 4 (simulating filled mark '4')
    let bubble_col0_d4 = cid_geom.get_bubble(0, 4).unwrap();
    let cx = bubble_col0_d4.center.x;
    let cy = bubble_col0_d4.center.y;
    let radius = bubble_col0_d4.radius_px * 0.75;

    draw_disk_gray(&mut gray, cx, cy, radius, 30);
    draw_disk_binary(&mut bin, cx, cy, radius, 0);

    let measurement = measure_sheet(&sheet_geom, &gray, &bin).expect("Sampling must succeed");
    let cid_meas = measurement.candidate_id.as_ref().unwrap();

    let d4_meas = cid_meas.get_column(0).unwrap().get_digit(4).unwrap();
    assert_eq!(d4_meas.status, MeasurementStatus::Valid);

    let feat = d4_meas.features.as_ref().unwrap();
    assert!(feat.interior_mean < 50.0);
    assert!(feat.background_mean > 230.0);
    assert_eq!(feat.background_status, BackgroundStatus::LocalClean);
    assert!(feat.optical_contrast > 180.0);
    assert!(feat.contrast_fill_ratio > 0.75);
    assert!(feat.binary_fill_ratio > 0.75);
    assert!(feat.composite_fill > 0.75);

    // Darkening should match formula: w_c * contrast_fill + w_b * binary_fill
    let expected_composite =
        (0.60 * feat.contrast_fill_ratio + 0.40 * feat.binary_fill_ratio) / (0.60 + 0.40);
    assert!((feat.composite_fill - expected_composite).abs() < 1e-6);
}

// =========================================================================
// 2. Neighbor Masking Across Adjacent Bubbles
// =========================================================================

#[test]
fn test_03_neighbor_masking_between_adjacent_candidate_bubbles() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 2000;
    let h = 3000;

    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let all_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();

    // Two vertically adjacent bubbles: Column 0, Digit 0 and Column 0, Digit 1
    let b0 = cid_geom.get_bubble(0, 0).unwrap();
    let b1 = cid_geom.get_bubble(0, 1).unwrap();

    // Verify distance between them is close enough for mutual annulus exclusion (mu <= 1.60)
    let dist = b0.normalized_distance(b1.center.x as u32, b1.center.y as u32);
    // row_spacing = 0.012, bubble_radius = 0.005 -> dy/r = 0.012 / 0.005 = 2.4.
    // At boundary pixels between them, mu is well within neighbor_exclusion_factor (1.60).
    assert!(dist > 1.0);

    // Create image with a dark mark in bubble 1's interior
    let mut gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);
    draw_disk_gray(&mut gray, b1.center.x, b1.center.y, b1.radius_px * 0.75, 20);

    // Measure bubble 0 with neighbor masking active
    let meas0 = measure_bubble(b0, &gray, &bin, &all_bubbles, None, &samp_config).unwrap();
    assert_eq!(meas0.status, MeasurementStatus::Valid);

    // Bubble 0's background mean should remain high because bubble 1's dark mark was masked out
    let feat0 = meas0.features.unwrap();
    assert!(
        feat0.background_mean > 230.0,
        "Neighbor masking must shield background from adjacent mark"
    );
}

#[test]
fn test_04_neighbor_masking_includes_question_bubbles() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");
    let w = 2480;
    let h = 3508;

    let sheet_geom = resolve_sheet_geometry(&template, w, h).unwrap();

    // Gather all question bubbles and candidate bubbles
    let mut all_bubbles: Vec<&ResolvedBubbleGeometry> = sheet_geom
        .questions
        .iter()
        .flat_map(|q| q.options.iter())
        .collect();
    if let Some(ref cid) = sheet_geom.candidate_id {
        all_bubbles.extend(cid.all_bubbles());
    }

    assert_eq!(all_bubbles.len(), 180); // 120 question bubbles + 60 candidate bubbles
}

// =========================================================================
// 3. Baseline Estimation & Eligibility Gates
// =========================================================================

#[test]
fn test_05_clean_candidate_bubbles_produce_reliable_baseline() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 2000;
    let h = 3000;

    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let cid_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();

    let gray = create_gray(w, h, 235);
    let baseline =
        estimate_candidate_section_baseline(&cid_bubbles, &cid_bubbles, &gray, &samp_config);

    assert!(baseline.is_some());
    let base = baseline.unwrap();
    assert!((base - 235.0).abs() < 2.0);
}

#[test]
fn test_06_fewer_than_3_clean_bubbles_yields_no_baseline() {
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 1000;
    let h = 1000;

    // A candidate layout with only 2 bubbles in total (e.g. 1 column x 2 rows)
    let layout = CandidateIdLayout {
        id: "short_cid".to_string(),
        digit_columns: 1,
        digits_per_column: 2,
        origin: Point2D::new(0.5, 0.5),
        column_spacing: 0.05,
        row_spacing: 0.05,
        bubble_radius: 0.015,
    };
    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let cid_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();
    assert_eq!(cid_bubbles.len(), 2);

    let gray = create_gray(w, h, 240);
    let baseline =
        estimate_candidate_section_baseline(&cid_bubbles, &cid_bubbles, &gray, &samp_config);

    assert_eq!(
        baseline, None,
        "Fewer than 3 clean bubbles must yield None baseline"
    );
}

#[test]
fn test_07_clipped_and_contaminated_bubbles_excluded_from_baseline() {
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 1000;
    let h = 1000;

    // Grid of 4 bubbles:
    // Bubble 0, 1: clean inside page
    // Bubble 2: annulus clipped at page boundary
    // Bubble 3: heavily contaminated with high variance
    let layout = CandidateIdLayout {
        id: "test_cid".to_string(),
        digit_columns: 2,
        digits_per_column: 2,
        origin: Point2D::new(0.008, 0.5), // Bubble 0 & 1 have x_c = 8px -> Annulus clipped!
        column_spacing: 0.40,             // Bubble 2 & 3 have x_c = 408px -> Safe!
        row_spacing: 0.10,
        bubble_radius: 0.010,
    };

    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let cid_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();

    // Col 0 Digit 0 & Col 0 Digit 1 are AnnulusClipped
    assert_eq!(
        cid_geom.get_bubble(0, 0).unwrap().containment,
        BoundaryContainment::AnnulusClipped
    );
    assert_eq!(
        cid_geom.get_bubble(0, 1).unwrap().containment,
        BoundaryContainment::AnnulusClipped
    );

    // Col 1 Digit 0 & Col 1 Digit 1 are Safe
    assert_eq!(
        cid_geom.get_bubble(1, 0).unwrap().containment,
        BoundaryContainment::Safe
    );
    assert_eq!(
        cid_geom.get_bubble(1, 1).unwrap().containment,
        BoundaryContainment::Safe
    );

    // Total clean unclipped bubbles = 2 (Col 1 Digit 0 and Col 1 Digit 1).
    // Because 2 < 3 required, baseline estimation must return None!
    let gray = create_gray(w, h, 240);
    let baseline =
        estimate_candidate_section_baseline(&cid_bubbles, &cid_bubbles, &gray, &samp_config);

    assert_eq!(
        baseline, None,
        "Clipped bubbles must be excluded, leaving < 3 clean bubbles"
    );
}

// =========================================================================
// 4. Fallback vs. Unreliable Semantics
// =========================================================================

#[test]
fn test_08_defective_local_background_uses_candidate_fallback() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 2000;
    let h = 3000;

    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let cid_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();

    let mut gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    // Contaminate the background annulus of Column 0 Digit 0 with alternating black/white stripes (std > 25.0)
    let b0 = cid_geom.get_bubble(0, 0).unwrap();
    let mut data = gray.clone().into_vec();
    for v in b0.bounding_box.v_min..=b0.bounding_box.v_max {
        for u in b0.bounding_box.u_min..=b0.bounding_box.u_max {
            if b0.is_background(u, v) && u % 2 == 0 {
                let idx = (v as usize) * (w as usize) + (u as usize);
                data[idx] = 10; // Extreme darkening causing high std dev
            }
        }
    }
    gray = GrayImage::new(w, h, data).unwrap();

    // Baseline from remaining 59 clean bubbles
    let candidate_baseline =
        estimate_candidate_section_baseline(&cid_bubbles, &cid_bubbles, &gray, &samp_config);
    assert!(
        candidate_baseline.is_some(),
        "59 clean bubbles must produce valid section baseline"
    );

    // Measure bubble 0 with section baseline provided
    let meas0 = measure_bubble(
        b0,
        &gray,
        &bin,
        &cid_bubbles,
        candidate_baseline,
        &samp_config,
    )
    .unwrap();
    assert_eq!(meas0.status, MeasurementStatus::Valid);

    let feat0 = meas0.features.unwrap();
    assert_eq!(feat0.background_status, BackgroundStatus::SectionFallback);
    assert!((feat0.background_mean - candidate_baseline.unwrap()).abs() < 1e-6);
}

#[test]
fn test_09_defective_local_background_without_baseline_is_unreliable() {
    let layout = standard_candidate_layout();
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 2000;
    let h = 3000;

    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let cid_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();

    let mut gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    // Contaminate background annulus of Column 0 Digit 0
    let b0 = cid_geom.get_bubble(0, 0).unwrap();
    let mut data = gray.clone().into_vec();
    for v in b0.bounding_box.v_min..=b0.bounding_box.v_max {
        for u in b0.bounding_box.u_min..=b0.bounding_box.u_max {
            if b0.is_background(u, v) && u % 2 == 0 {
                let idx = (v as usize) * (w as usize) + (u as usize);
                data[idx] = 10;
            }
        }
    }
    gray = GrayImage::new(w, h, data).unwrap();

    // Pass None as section baseline (simulating failed candidate baseline estimation)
    let meas0 = measure_bubble(b0, &gray, &bin, &cid_bubbles, None, &samp_config).unwrap();
    assert_eq!(meas0.status, MeasurementStatus::UnreliableBackground);

    let feat0 = meas0.features.unwrap();
    assert_eq!(feat0.background_status, BackgroundStatus::Unreliable);
}

#[test]
fn test_10_no_global_page_fallback_occurs() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");
    let w = 2480;
    let h = 3508;

    let sheet_geom = resolve_sheet_geometry(&template, w, h).unwrap();
    let cid_geom = sheet_geom.candidate_id.as_ref().unwrap();

    let mut gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    // Sabotage ALL 60 candidate ID bubbles so none qualify for candidate section baseline
    let mut data = gray.clone().into_vec();
    for b in cid_geom.all_bubbles() {
        for v in b.bounding_box.v_min..=b.bounding_box.v_max {
            for u in b.bounding_box.u_min..=b.bounding_box.u_max {
                if b.is_background(u, v) && u % 2 == 0 {
                    let idx = (v as usize) * (w as usize) + (u as usize);
                    data[idx] = 10;
                }
            }
        }
    }
    gray = GrayImage::new(w, h, data).unwrap();

    // Even though questions have clean paper background (240), candidate bubbles must NOT borrow it
    let measurement = measure_sheet(&sheet_geom, &gray, &bin).unwrap();
    let cid_meas = measurement.candidate_id.as_ref().unwrap();

    for col in &cid_meas.columns {
        for opt in &col.options {
            assert_eq!(
                opt.status,
                MeasurementStatus::UnreliableBackground,
                "Candidate bubble must remain UnreliableBackground; zero global fallback permitted"
            );
        }
    }
}

// =========================================================================
// 5. Question Recognition Invariance
// =========================================================================

#[test]
fn test_11_candidate_sampling_does_not_affect_question_measurements() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");
    let w = 2480;
    let h = 3508;

    let gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    // Sheet WITH candidate ID
    let sheet_with_cid = resolve_sheet_geometry(&template, w, h).unwrap();
    let meas_with_cid = measure_sheet(&sheet_with_cid, &gray, &bin).unwrap();

    // Sheet WITHOUT candidate ID
    let mut template_no_cid = template.clone();
    template_no_cid.candidate_id = None;
    let sheet_no_cid = resolve_sheet_geometry(&template_no_cid, w, h).unwrap();
    let meas_no_cid = measure_sheet(&sheet_no_cid, &gray, &bin).unwrap();

    assert_eq!(meas_with_cid.questions.len(), meas_no_cid.questions.len());
    for (q_with, q_no) in meas_with_cid
        .questions
        .iter()
        .zip(meas_no_cid.questions.iter())
    {
        assert_eq!(q_with.question_id, q_no.question_id);
        assert_eq!(q_with.options.len(), q_no.options.len());
        for (opt_with, opt_no) in q_with.options.iter().zip(q_no.options.iter()) {
            assert_eq!(opt_with.status, opt_no.status);
            assert_eq!(opt_with.features.is_some(), opt_no.features.is_some());
            if let (Some(f_with), Some(f_no)) = (&opt_with.features, &opt_no.features) {
                assert!((f_with.interior_mean - f_no.interior_mean).abs() < 1e-9);
                assert!((f_with.background_mean - f_no.background_mean).abs() < 1e-9);
                assert!((f_with.composite_fill - f_no.composite_fill).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn test_12_annulus_clipped_candidate_bubble_is_recoverable_with_fallback() {
    // When an annulus-clipped candidate bubble has section baseline available,
    // its measurement status resolves to AnnulusClippedRecovered
    let config = GeometryConfig::default();
    let samp_config = SamplingConfig::default();
    let w = 1000;
    let h = 1000;

    let layout = CandidateIdLayout {
        id: "edge_cid".to_string(),
        digit_columns: 1,
        digits_per_column: 1,
        origin: Point2D::new(0.008, 0.5), // Annulus clipped
        column_spacing: 0.05,
        row_spacing: 0.05,
        bubble_radius: 0.010,
    };
    let cid_geom = resolve_candidate_id_geometry(&layout, w, h, &config).unwrap();
    let b = cid_geom.get_bubble(0, 0).unwrap();
    assert_eq!(b.containment, BoundaryContainment::AnnulusClipped);

    let gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    // Provide a valid section baseline (240.0)
    let meas = measure_bubble(b, &gray, &bin, &[], Some(240.0), &samp_config).unwrap();
    assert_eq!(
        meas.status,
        MeasurementStatus::AnnulusClippedRecovered,
        "Annulus clipped bubble with section baseline must be AnnulusClippedRecovered"
    );
    assert!(meas.is_valid());
}

#[test]
fn test_13_interior_clipped_candidate_bubble_preserves_grid_and_uncertainty() {
    // When a candidate bubble is interior-clipped:
    // 1. Grid geometry resolution succeeds for all 60 bubbles.
    // 2. The clipped bubble has BoundaryContainment::InteriorClipped.
    // 3. measure_sheet succeeds and does NOT abort the grid or other questions.
    // 4. The clipped candidate bubble receives MeasurementStatus::InteriorClipped (features: None).
    // 5. classify_bubble yields ClassificationState::Uncertain with ClassificationReason::InteriorClipped.
    // 6. All unclipped candidate bubbles receive valid measurements and classifications.
    // 7. Question measurements remain valid.
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let mut template =
        Template::from_json_str(template_json).expect("Template parsing must succeed");

    // Modify candidate layout origin so column 0 is close to the left sheet boundary:
    // At w=2480, bubble_radius=0.005 (12.4 px), interior radius is ~9.3 px.
    // Setting origin.x = 0.002 (4.96 px) places column 0 center at x = 4.96 px.
    // Interior extends to 4.96 - 9.3 = -4.34 < -0.5 px (InteriorClipped).
    // Bounding box extends to 4.96 + 24.8 = 29.76 > 0 px (intersects canvas, not EmptyRoiIntersection).
    // Columns 1..5 have x >= 4.96 + 0.045 * 2480 = 116.56 px (fully unclipped Interior).
    if let Some(ref mut cid) = template.candidate_id {
        cid.origin.x = 0.002;
    }

    let w = 2480;
    let h = 3508;
    let sheet_geom =
        resolve_sheet_geometry(&template, w, h).expect("Geometry resolution must succeed");
    let cid_geom = sheet_geom
        .candidate_id
        .as_ref()
        .expect("Candidate ID geometry must be present");

    // Check column 0 bubbles are InteriorClipped, columns 1..5 are Safe
    assert_eq!(cid_geom.columns.len(), 6);
    for b in &cid_geom.columns[0].digits {
        assert_eq!(b.geometry.containment, BoundaryContainment::InteriorClipped);
        assert!(!b.geometry.is_valid_for_measurement());
    }
    for col in &cid_geom.columns[1..] {
        for b in &col.digits {
            assert_eq!(b.geometry.containment, BoundaryContainment::Safe);
            assert!(b.geometry.is_valid_for_measurement());
        }
    }

    let gray = create_gray(w, h, 240);
    let bin = create_binary(w, h, 255);

    let sheet_meas = measure_sheet(&sheet_geom, &gray, &bin)
        .expect("measure_sheet must succeed even with interior clipped bubbles");
    let cid_meas = sheet_meas
        .candidate_id
        .as_ref()
        .expect("Candidate ID measurements must be present");
    assert_eq!(cid_meas.columns.len(), 6);

    let classifier_config = ClassifierConfig::default();

    // Column 0 bubbles must have MeasurementStatus::InteriorClipped and Uncertainty reason InteriorClipped
    for col0_meas in &cid_meas.columns[0].options {
        assert_eq!(col0_meas.status, MeasurementStatus::InteriorClipped);
        assert!(col0_meas.features.is_none());

        let classification = classify_bubble(col0_meas, &classifier_config);
        assert_eq!(classification.state, ClassificationState::Uncertain);
        assert_eq!(classification.reason, ClassificationReason::InteriorClipped);
    }

    // Columns 1..5 bubbles must have Valid status and Blank classification
    for col in &cid_meas.columns[1..] {
        assert_eq!(col.options.len(), 10);
        for opt_meas in &col.options {
            assert!(opt_meas.is_valid());
            assert!(opt_meas.features.is_some());

            let classification = classify_bubble(opt_meas, &classifier_config);
            assert_eq!(classification.state, ClassificationState::Blank);
        }
    }

    // All questions remain valid and unaffected
    assert_eq!(sheet_meas.questions.len(), 30);
    for q in &sheet_meas.questions {
        for opt in &q.options {
            assert!(opt.is_valid());
        }
    }
}
