//! Comprehensive integration test suite for Milestone M4 Phase 4E:
//! End-to-End Bubble Analysis, Visual Overlays, Diagnostics Telemetry & CLI Integration.
//!
//! Verifies the complete `omniscan process` pipeline from raw scan to rectified image,
//! alignment diagnostics, recognition results JSON, and annotated visual debug overlays.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use omniscan::imaging::buffer::{ImageBuffer, PixelFormat};
use omniscan::imaging::{decode_image, save_image};
use omniscan::recognition::aggregation::ResponseStatus;
use omniscan::recognition::diagnostics::{
    RecognitionOutcome, SheetRecognitionReport, RECOGNITION_REPORT_SCHEMA_VERSION,
};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempWorkspace {
    dir: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let count = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "omniscan_m4_cli_{}_{}_{}",
            name,
            std::process::id(),
            count
        ));
        let _ = fs::create_dir_all(&dir);
        Self { dir }
    }

    fn file_path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Draws a solid dark square onto a grayscale canvas (0 = dark ink, 255 = paper background).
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

/// Draws a circular bubble border (thin dark ring) onto canvas.
fn draw_bubble_border(canvas: &mut [u8], width: u32, height: u32, cx: f64, cy: f64, radius: f64) {
    let r_inner = radius - 1.5;
    let r_outer = radius + 1.5;
    let min_x = (cx - r_outer).floor().max(0.0) as u32;
    let max_x = (cx + r_outer).ceil().min((width - 1) as f64) as u32;
    let min_y = (cy - r_outer).floor().max(0.0) as u32;
    let max_y = (cy + r_outer).ceil().min((height - 1) as f64) as u32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f64) - cx;
            let dy = (y as f64) - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d >= r_inner && d <= r_outer {
                canvas[(y * width + x) as usize] = 30; // dark ink
            }
        }
    }
}

/// Fills a bubble interior with a solid or shaded disk.
fn fill_bubble_disk(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    cx: f64,
    cy: f64,
    fill_radius: f64,
    ink_intensity: u8,
) {
    let min_x = (cx - fill_radius).floor().max(0.0) as u32;
    let max_x = (cx + fill_radius).ceil().min((width - 1) as f64) as u32;
    let min_y = (cy - fill_radius).floor().max(0.0) as u32;
    let max_y = (cy + fill_radius).ceil().min((height - 1) as f64) as u32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = (x as f64) - cx;
            let dy = (y as f64) - cy;
            if dx * dx + dy * dy <= fill_radius * fill_radius {
                canvas[(y * width + x) as usize] = ink_intensity;
            }
        }
    }
}

/// Creates a synthetic template with 3 SingleChoice questions.
fn create_test_template_3q(path: &Path, ref_w: u32, ref_h: u32) -> PathBuf {
    let aspect_ratio = ref_w as f64 / ref_h as f64;
    let json = format!(
        r#"{{
        "schema_version": 1,
        "template_id": "synthetic_3q_template",
        "name": "Synthetic 3-Question Template",
        "description": "Integration test template for Milestone M4 Phase 4E",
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
                "section_id": "sec_main",
                "name": "Main Section",
                "columns": 1,
                "questions": [
                    {{
                        "question_id": "Q1",
                        "question_number": 1,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.20, "y": 0.30 }}, "radius": 0.015, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.35, "y": 0.30 }}, "radius": 0.015, "shape": "circle" }},
                            {{ "label": "C", "center": {{ "x": 0.50, "y": 0.30 }}, "radius": 0.015, "shape": "circle" }}
                        ]
                    }},
                    {{
                        "question_id": "Q2",
                        "question_number": 2,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.20, "y": 0.45 }}, "radius": 0.015, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.35, "y": 0.45 }}, "radius": 0.015, "shape": "circle" }},
                            {{ "label": "C", "center": {{ "x": 0.50, "y": 0.45 }}, "radius": 0.015, "shape": "circle" }}
                        ]
                    }},
                    {{
                        "question_id": "Q3",
                        "question_number": 3,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.20, "y": 0.60 }}, "radius": 0.015, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.35, "y": 0.60 }}, "radius": 0.015, "shape": "circle" }},
                            {{ "label": "C", "center": {{ "x": 0.50, "y": 0.60 }}, "radius": 0.015, "shape": "circle" }}
                        ]
                    }}
                ]
            }}
        ]
    }}"#
    );

    fs::write(path, json).expect("failed to write test template");
    path.to_path_buf()
}

/// Helper to render a full synthetic scan image with 4 fiducials and pre-printed bubble borders.
fn render_base_scan(width: u32, height: u32) -> Vec<u8> {
    let mut canvas = vec![255u8; (width * height) as usize];

    // Draw 4 fiducials
    let fiducials = [
        (0.05 * width as f64, 0.05 * height as f64),
        (0.95 * width as f64, 0.05 * height as f64),
        (0.95 * width as f64, 0.95 * height as f64),
        (0.05 * width as f64, 0.95 * height as f64),
    ];
    for &(cx, cy) in &fiducials {
        draw_square(&mut canvas, width, height, cx, cy, 20.0);
    }

    // Draw bubble borders for Q1, Q2, Q3
    let radius_px = 0.015 * (width as f64);
    let q_centers = [
        // Q1: y = 0.30
        (0.20 * width as f64, 0.30 * height as f64),
        (0.35 * width as f64, 0.30 * height as f64),
        (0.50 * width as f64, 0.30 * height as f64),
        // Q2: y = 0.45
        (0.20 * width as f64, 0.45 * height as f64),
        (0.35 * width as f64, 0.45 * height as f64),
        (0.50 * width as f64, 0.45 * height as f64),
        // Q3: y = 0.60
        (0.20 * width as f64, 0.60 * height as f64),
        (0.35 * width as f64, 0.60 * height as f64),
        (0.50 * width as f64, 0.60 * height as f64),
    ];

    for &(cx, cy) in &q_centers {
        draw_bubble_border(&mut canvas, width, height, cx, cy, radius_px);
    }

    canvas
}

/// Saves a buffer as PNG.
fn save_scan(path: &Path, width: u32, height: u32, canvas: Vec<u8>) -> PathBuf {
    let buf = ImageBuffer::new(width, height, PixelFormat::Gray8, canvas).expect("valid buffer");
    save_image(path, &buf).expect("failed to save scan image");
    path.to_path_buf()
}

// =========================================================================
// Integration Test Cases
// =========================================================================

/// Test 1: Verify `process --help` displays all M4 output options.
#[test]
fn test_01_process_help_displays_m4_flags() {
    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args(["process", "--help"])
        .output()
        .expect("Failed to execute process --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("--results-output"));
    assert!(stdout.contains("responses-output"));
    assert!(stdout.contains("--overlay-output"));
}

/// Test 2: Standard end-to-end execution with `-o <DIR>` generating all 4 output artifacts:
/// `rectified.png`, `diagnostics.json`, `results.json`, and `overlay.png`.
#[test]
fn test_02_e2e_process_generates_all_artifacts_with_output_dir() {
    let ws = TempWorkspace::new("e2e_all_artifacts");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan(width, height);
    let radius_px = 0.015 * (width as f64);
    let fill_r = radius_px;

    // Q1: Mark Option A (x=0.20, y=0.30) -> Selected("A")
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
        0.30 * height as f64,
        fill_r,
        10,
    );
    // Q2: Left completely blank -> Blank
    // Q3: Mark Option B (x=0.35, y=0.60) -> Selected("B")
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.35 * width as f64,
        0.60 * height as f64,
        fill_r,
        10,
    );

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Execution failed: stderr = {stderr}"
    );

    // Verify stdout contains alignment and recognition sections
    assert!(stdout.contains("Sheet alignment completed successfully:"));
    assert!(stdout.contains("Sheet recognition completed:"));
    assert!(stdout.contains("Outcome:            SUCCESS"));
    assert!(stdout.contains("Questions:          3"));
    assert!(stdout.contains("Selected: 2"));
    assert!(stdout.contains("Blank: 1"));
    assert!(stdout.contains("Multiple: 0"));
    assert!(stdout.contains("Ambiguous: 0"));
    assert!(stdout.contains("Review Required:    0 question(s)"));

    // Verify all 4 artifacts exist on disk
    let rect_file = out_dir.join("rectified.png");
    let diag_file = out_dir.join("diagnostics.json");
    let results_file = out_dir.join("results.json");
    let overlay_file = out_dir.join("overlay.png");

    assert!(rect_file.exists(), "rectified.png was not generated");
    assert!(diag_file.exists(), "diagnostics.json was not generated");
    assert!(results_file.exists(), "results.json was not generated");
    assert!(overlay_file.exists(), "overlay.png was not generated");

    // Verify results.json content and schema
    let json_str = fs::read_to_string(&results_file).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.schema_version, RECOGNITION_REPORT_SCHEMA_VERSION);
    assert_eq!(report.outcome, RecognitionOutcome::Success);
    assert_eq!(report.summary.total_questions, 3);
    assert_eq!(report.summary.selected_count, 2);
    assert_eq!(report.summary.blank_count, 1);
    assert_eq!(report.summary.review_required_count, 0);

    // Verify Q1 response
    assert_eq!(report.responses[0].question_id, "Q1");
    assert_eq!(report.responses[0].status, ResponseStatus::Selected);
    assert_eq!(report.responses[0].selected_options, vec!["A".to_string()]);
    assert!(!report.responses[0].review_required);

    // Verify Q2 response (Blank)
    assert_eq!(report.responses[1].question_id, "Q2");
    assert_eq!(report.responses[1].status, ResponseStatus::Blank);
    assert!(!report.responses[1].review_required);

    // Verify Q3 response
    assert_eq!(report.responses[2].question_id, "Q3");
    assert_eq!(report.responses[2].status, ResponseStatus::Selected);
    assert_eq!(report.responses[2].selected_options, vec!["B".to_string()]);

    // Verify overlay image properties
    let overlay_img = decode_image(&overlay_file).expect("decode overlay image");
    assert_eq!(overlay_img.width(), width);
    assert_eq!(overlay_img.height(), height);
    assert_eq!(overlay_img.channels(), 3);
}

/// Test 3: Explicit `--results-output` and `--overlay-output` flags without `-o`.
#[test]
fn test_03_explicit_output_flags_results_and_overlay() {
    let ws = TempWorkspace::new("explicit_flags");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan(width, height);
    let radius_px = 0.015 * (width as f64);
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.50 * width as f64,
        0.30 * height as f64,
        radius_px,
        10,
    ); // Q1 Option C

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);
    let custom_results = ws.file_path("custom_responses.json");
    let custom_overlay = ws.file_path("custom_annotated.png");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--responses-output", // Testing alias
            custom_results.to_str().unwrap(),
            "--overlay-output",
            custom_overlay.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "Execution failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(stdout.contains("Results JSON:"));
    assert!(stdout.contains("Overlay Image:"));
    assert!(custom_results.exists());
    assert!(custom_overlay.exists());

    let json_str = fs::read_to_string(&custom_results).expect("read custom_responses.json");
    let report = SheetRecognitionReport::from_json(&json_str).expect("valid JSON");
    assert_eq!(report.responses[0].selected_options, vec!["C".to_string()]);
}

/// Test 4: Conflicting marks on SingleChoice question correctly trigger `Multiple` status,
/// `review_required = true`, and `Outcome = ReviewRequired` while exiting with code 0.
#[test]
fn test_04_review_required_on_conflicting_marks_single_choice() {
    let ws = TempWorkspace::new("conflicting_marks");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan(width, height);
    let radius_px = 0.015 * (width as f64);
    let fill_r = radius_px;

    // Q1: Fill BOTH Option A (dark ink) and Option B (medium-dark ink)
    // Both exceed filled_threshold (0.35), and their margin >= 0.15 so both classify as Filled.
    // On SingleChoice, having 2 Filled options triggers ResponseStatus::Multiple!
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
        0.30 * height as f64,
        fill_r,
        10,
    );
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.35 * width as f64,
        0.30 * height as f64,
        fill_r,
        90,
    );

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Recognition ambiguity/conflict must NOT crash or return non-zero exit code!
    assert!(
        output.status.success(),
        "Process command should succeed even when review required"
    );

    assert!(stdout.contains("Outcome:            REVIEW_REQUIRED"));
    assert!(stdout.contains("Multiple: 1"));
    assert!(stdout.contains("Review Required:    1 question(s)"));

    let results_file = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_file).expect("read results.json");
    let report = SheetRecognitionReport::from_json(&json_str).expect("parse report");

    assert_eq!(report.outcome, RecognitionOutcome::ReviewRequired);
    assert_eq!(report.summary.multiple_count, 1);
    assert_eq!(report.summary.review_required_count, 1);

    let q1 = &report.responses[0];
    assert_eq!(q1.status, ResponseStatus::Multiple);
    assert!(q1.review_required);
    assert!(q1.review_reason.is_some());
}

/// Test 5: Faint/marginal mark triggering `Ambiguous` status and `review_required = true`.
#[test]
fn test_05_review_required_on_marginal_fill() {
    let ws = TempWorkspace::new("marginal_fill");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan(width, height);
    let radius_px = 0.015 * (width as f64);

    // Q1 Option A: Uniform moderate gray fill (pixel intensity 160 out of 255 paper)
    // Contrast: (255 - 160)/255 = 0.37. Composite fill: 0.6 * 0.37 = 0.22 (in [0.15, 0.35] deadband)
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
        0.30 * height as f64,
        radius_px,
        160,
    );

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Outcome:            REVIEW_REQUIRED"));

    let results_file = out_dir.join("results.json");
    let report =
        SheetRecognitionReport::from_json(&fs::read_to_string(results_file).unwrap()).unwrap();
    assert_eq!(report.outcome, RecognitionOutcome::ReviewRequired);
    assert!(report.summary.review_required_count >= 1);
}

/// Test 6: Overwrite protection prevents clobbering existing `results.json` or `overlay.png`
/// unless `--overwrite` is specified.
#[test]
fn test_06_overwrite_protection_on_m4_artifacts() {
    let ws = TempWorkspace::new("overwrite_guard");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let canvas = render_base_scan(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let custom_results = ws.file_path("existing_results.json");
    fs::write(&custom_results, b"existing json content").unwrap();

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // 1. Without --overwrite: should fail
    let output_fail = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--results-output",
            custom_results.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output_fail.status.success());
    let stderr = String::from_utf8_lossy(&output_fail.stderr);
    assert!(stderr.contains("already exists"));

    // 2. With --overwrite: should succeed and overwrite
    let output_ok = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--results-output",
            custom_results.to_str().unwrap(),
            "--overwrite",
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output_ok.status.success());
    let new_content = fs::read_to_string(&custom_results).unwrap();
    assert!(new_content.contains(RECOGNITION_REPORT_SCHEMA_VERSION));
}

/// Test 7: Refusal to overwrite input image scan with recognition results or overlay.
#[test]
fn test_07_refuse_to_overwrite_input_scan() {
    let ws = TempWorkspace::new("collision_guard");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let canvas = render_base_scan(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Attempt to point --overlay-output directly to the input scan
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--overlay-output",
            img_path.to_str().unwrap(),
            "--overwrite",
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Refusing to overwrite input image"));
}

/// Test 8: Visual debug overlay pixel validation — verifies annotations are colored and distinct.
#[test]
fn test_08_overlay_image_visual_validation() {
    let ws = TempWorkspace::new("overlay_visual");
    let width = 1000;
    let height = 1400;
    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan(width, height);
    let radius_px = 0.015 * (width as f64);
    let fill_r = radius_px * 0.75;
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
        0.30 * height as f64,
        fill_r,
        10,
    );

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);
    let overlay_path = ws.file_path("overlay.png");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--overlay-output",
            overlay_path.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output.status.success());
    assert!(overlay_path.exists());

    let img = decode_image(&overlay_path).expect("failed to decode generated overlay");
    assert_eq!(img.width(), width);
    assert_eq!(img.height(), height);

    // Verify presence of non-grayscale (colored) pixels in the overlay
    // (In pure grayscale, R == G == B. In BGR overlay, annotations like Green [0, 200, 0] differ)
    let slice = img.as_slice();
    let has_colored_pixels = slice
        .as_chunks::<3>()
        .0
        .iter()
        .any(|rgb| rgb[0] != rgb[1] || rgb[1] != rgb[2]);

    assert!(
        has_colored_pixels,
        "Overlay image should contain colored annotations!"
    );
}
