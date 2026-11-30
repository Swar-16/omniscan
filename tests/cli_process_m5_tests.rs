//! Comprehensive integration test suite for Milestone M5 Phase 5D:
//! End-to-End Candidate ID Extraction, Roster Resolution, Diagnostics, Visual Overlays & CLI Orchestration.
//!
//! Verifies:
//! 1. CLI support for `--candidate-mapping <CSV_PATH>` and `-m` flag.
//! 2. Early validation of candidate mapping before image decoding.
//! 3. Clean end-to-end optical decoding and roster resolution.
//! 4. Decoded-only status when mapping is omitted.
//! 5. Unknown candidate code handling (`UnknownCode`, `review_required: true`).
//! 6. Ambiguous and multiple marks handling (`Ambiguous`, `review_required: true`).
//! 7. Unresolved blank identifier handling (`Unresolved`, `AllBlank`, `review_required: true`).
//! 8. Fatal error handling on missing mapping file (non-zero exit code).
//! 9. Fatal error handling on duplicate mapping CSV entries with line numbers (non-zero exit code).
//! 10. Fatal error when mapping is supplied to template without candidate layout.
//! 11. Visual debug overlay annotations across candidate ID grid.
//! 12. Backward deserialization compatibility of v1 JSON reports.
//! 13. M4 question recognition accuracy preserved alongside candidate ID.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use omniscan::candidate::{
    AmbiguousIdentityReason, CandidateIdentityResult, DecodedCandidateId, UnresolvedIdentityReason,
};
use omniscan::imaging::decode_image;
use omniscan::recognition::aggregation::ResponseStatus;
use omniscan::recognition::diagnostics::{
    RecognitionOutcome, SheetRecognitionReport, RECOGNITION_REPORT_SCHEMA_VERSION,
};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(1);

struct TempWorkspace {
    dir: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let count = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "omniscan_m5_cli_{}_{}_{}",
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

/// Fills a bubble interior with a solid disk.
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

/// Creates a synthetic template with candidate ID grid and questions.
fn create_test_template_with_candidate_id(path: &Path, ref_w: u32, ref_h: u32) -> PathBuf {
    let aspect_ratio = ref_w as f64 / ref_h as f64;
    let json = format!(
        r#"{{
        "schema_version": 1,
        "template_id": "synthetic_m5_template",
        "name": "Synthetic M5 Candidate Template",
        "description": "Integration test template for Milestone M5 Phase 5D",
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
        "candidate_id": {{
            "id": "candidate_id",
            "digit_columns": 6,
            "digits_per_column": 10,
            "origin": {{ "x": 0.50, "y": 0.15 }},
            "column_spacing": 0.05,
            "row_spacing": 0.025,
            "bubble_radius": 0.008
        }},
        "sections": [
            {{
                "section_id": "sec_1",
                "name": "Assessment Section",
                "columns": 1,
                "questions": [
                    {{
                        "question_id": "Q1",
                        "question_number": 1,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.10, "y": 0.60 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.15, "y": 0.60 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "C", "center": {{ "x": 0.20, "y": 0.60 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "D", "center": {{ "x": 0.25, "y": 0.60 }}, "radius": 0.008, "shape": "circle" }}
                        ]
                    }},
                    {{
                        "question_id": "Q2",
                        "question_number": 2,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.10, "y": 0.65 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.15, "y": 0.65 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "C", "center": {{ "x": 0.20, "y": 0.65 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "D", "center": {{ "x": 0.25, "y": 0.65 }}, "radius": 0.008, "shape": "circle" }}
                        ]
                    }}
                ]
            }}
        ]
    }}"#
    );

    fs::write(path, json).expect("Failed to write test template");
    path.to_path_buf()
}

/// Creates a template WITHOUT candidate_id layout.
fn create_test_template_without_candidate_id(path: &Path, ref_w: u32, ref_h: u32) -> PathBuf {
    let aspect_ratio = ref_w as f64 / ref_h as f64;
    let json = format!(
        r#"{{
        "schema_version": 1,
        "template_id": "template_no_candidate_id",
        "name": "Template Without Candidate ID",
        "description": "Integration test template without candidate ID",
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
                "name": "Assessment Section",
                "columns": 1,
                "questions": [
                    {{
                        "question_id": "Q1",
                        "question_number": 1,
                        "question_type": "single_choice",
                        "options": [
                            {{ "label": "A", "center": {{ "x": 0.10, "y": 0.60 }}, "radius": 0.008, "shape": "circle" }},
                            {{ "label": "B", "center": {{ "x": 0.15, "y": 0.60 }}, "radius": 0.008, "shape": "circle" }}
                        ]
                    }}
                ]
            }}
        ]
    }}"#
    );

    fs::write(path, json).expect("Failed to write template without candidate ID");
    path.to_path_buf()
}

/// Renders a synthetic upright scan with fiducials, candidate ID grid borders, and question options.
fn render_base_scan_with_candidate_grid(width: u32, height: u32) -> Vec<u8> {
    let mut canvas = vec![255u8; (width * height) as usize];

    // Draw fiducials
    let marker_sz = 0.02 * (width as f64);
    draw_square(
        &mut canvas,
        width,
        height,
        0.05 * width as f64,
        0.05 * height as f64,
        marker_sz,
    );
    draw_square(
        &mut canvas,
        width,
        height,
        0.95 * width as f64,
        0.05 * height as f64,
        marker_sz,
    );
    draw_square(
        &mut canvas,
        width,
        height,
        0.95 * width as f64,
        0.95 * height as f64,
        marker_sz,
    );
    draw_square(
        &mut canvas,
        width,
        height,
        0.05 * width as f64,
        0.95 * height as f64,
        marker_sz,
    );

    // Draw all 60 candidate ID bubble borders
    let bubble_r = 0.008 * (width as f64);
    for col in 0..6 {
        for row in 0..10 {
            let cx = width as f64 * (0.50 + col as f64 * 0.05);
            let cy = height as f64 * (0.15 + row as f64 * 0.025);
            draw_bubble_border(&mut canvas, width, height, cx, cy, bubble_r);
        }
    }

    // Q1 options
    for opt in 0..4 {
        let cx = width as f64 * (0.10 + opt as f64 * 0.05);
        let cy = height as f64 * 0.60;
        draw_bubble_border(&mut canvas, width, height, cx, cy, bubble_r);
    }
    // Q2 options
    for opt in 0..4 {
        let cx = width as f64 * (0.10 + opt as f64 * 0.05);
        let cy = height as f64 * 0.65;
        draw_bubble_border(&mut canvas, width, height, cx, cy, bubble_r);
    }

    canvas
}

/// Helper to fill a specific candidate ID digit bubble (col: 0..5, digit: 0..9).
fn fill_candidate_bubble(canvas: &mut [u8], width: u32, height: u32, col: usize, digit: usize) {
    let cx = width as f64 * (0.50 + col as f64 * 0.05);
    let cy = height as f64 * (0.15 + digit as f64 * 0.025);
    let fill_r = 0.0065 * (width as f64);
    fill_bubble_disk(canvas, width, height, cx, cy, fill_r, 10);
}

/// Helper to fill a 6-digit candidate ID string (e.g. "004271").
fn fill_candidate_id_string(canvas: &mut [u8], width: u32, height: u32, id_str: &str) {
    assert_eq!(id_str.len(), 6);
    for (col, ch) in id_str.chars().enumerate() {
        let digit = (ch as u8 - b'0') as usize;
        fill_candidate_bubble(canvas, width, height, col, digit);
    }
}

/// Saves grayscale canvas to PNG file.
fn save_scan(path: &Path, width: u32, height: u32, data: Vec<u8>) -> PathBuf {
    let gray = omniscan::imaging::GrayImage::new(width, height, data).expect("valid GrayImage");
    omniscan::imaging::save_gray_image(path, &gray).expect("save scan PNG");
    path.to_path_buf()
}

// =========================================================================
// Tests
// =========================================================================

/// Test 1: Verify `omniscan process --help` displays `--candidate-mapping` and `-m`.
#[test]
fn test_01_process_help_displays_candidate_mapping_flag() {
    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args(["process", "--help"])
        .output()
        .expect("Failed to execute process --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("--candidate-mapping"));
    assert!(stdout.contains("-m"));
    assert!(stdout.contains("candidate roster mapping CSV"));
}

/// Test 2: Standard end-to-end decode and resolve with `--candidate-mapping`.
#[test]
fn test_02_e2e_decode_and_resolve_with_mapping() {
    let ws = TempWorkspace::new("e2e_resolve_mapping");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan_with_candidate_grid(width, height);
    fill_candidate_id_string(&mut canvas, width, height, "004271");
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let mapping_csv = "candidate_id,roll_number,name\n004271,ROLL-004271,Alice Smith\n004272,ROLL-004272,Bob Jones\n";
    let map_path = ws.file_path("roster.csv");
    fs::write(&map_path, mapping_csv).expect("write roster.csv");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Process failed: {stdout}\n{stderr}"
    );

    let results_path = out_dir.join("results.json");
    assert!(results_path.exists(), "results.json must exist");

    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.schema_version, RECOGNITION_REPORT_SCHEMA_VERSION);
    assert_eq!(report.outcome, RecognitionOutcome::Success);

    // Verify candidate ID decoding
    let decoding = report
        .candidate_id_decoding
        .expect("decoding must be present");
    assert_eq!(decoding.candidate_id(), Some("004271"));
    assert_eq!(decoding.display_code(), "004271");

    // Verify candidate identity resolution
    let identity = report.candidate_identity.expect("identity must be present");
    assert_eq!(identity.candidate_id(), Some("004271"));
    assert_eq!(identity.roll_number(), Some("ROLL-004271"));
    assert_eq!(identity.name(), Some("Alice Smith"));
    assert!(!identity.review_required());

    // Verify console output
    assert!(stdout.contains("004271"));
    assert!(stdout.contains("ROLL-004271"));
    assert!(stdout.contains("Alice Smith"));
}

/// Test 3: Optical decode only when `--candidate-mapping` is omitted (`DecodedOnly`).
#[test]
fn test_03_e2e_decode_only_without_mapping() {
    let ws = TempWorkspace::new("e2e_decode_only");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan_with_candidate_grid(width, height);
    fill_candidate_id_string(&mut canvas, width, height, "004271");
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
    assert!(output.status.success(), "Process failed: {stdout}");

    let results_path = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.outcome, RecognitionOutcome::Success);

    let decoding = report.candidate_id_decoding.expect("decoding present");
    assert_eq!(decoding.candidate_id(), Some("004271"));

    let identity = report.candidate_identity.expect("identity present");
    assert_eq!(identity.candidate_id(), Some("004271"));
    assert_eq!(identity.roll_number(), None);
    assert!(!identity.review_required());
    assert!(matches!(
        identity,
        CandidateIdentityResult::DecodedOnly { .. }
    ));

    assert!(stdout.contains("Decoded only"));
}

/// Test 4: Unknown candidate code flags `review_required: true` and `UnknownCode`.
#[test]
fn test_04_unknown_candidate_code_flags_review_required() {
    let ws = TempWorkspace::new("unknown_code");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    // Fill candidate ID 999888
    let mut canvas = render_base_scan_with_candidate_grid(width, height);
    fill_candidate_id_string(&mut canvas, width, height, "999888");
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    // Mapping does NOT contain 999888
    let mapping_csv = "candidate_id,roll_number,name\n004271,ROLL-004271,Alice Smith\n";
    let map_path = ws.file_path("roster.csv");
    fs::write(&map_path, mapping_csv).expect("write roster.csv");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    // Non-fatal recognition condition exits with 0
    assert!(output.status.success());

    let results_path = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.outcome, RecognitionOutcome::ReviewRequired);

    let identity = report.candidate_identity.expect("identity present");
    assert!(identity.review_required());
    assert_eq!(identity.candidate_id(), Some("999888"));
    assert!(matches!(
        identity,
        CandidateIdentityResult::UnknownCode { .. }
    ));
}

/// Test 5: Ambiguous multiple marks in a column flag `review_required: true` and `Ambiguous`.
#[test]
fn test_05_ambiguous_candidate_marks_flag_review_required() {
    let ws = TempWorkspace::new("ambiguous_marks");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan_with_candidate_grid(width, height);
    // Fill '0' and '1' in column 0 (Multiple mark conflict)
    fill_candidate_bubble(&mut canvas, width, height, 0, 0);
    fill_candidate_bubble(&mut canvas, width, height, 0, 1);
    // Fill remaining columns normally: 0, 4, 2, 7, 1
    fill_candidate_bubble(&mut canvas, width, height, 1, 0);
    fill_candidate_bubble(&mut canvas, width, height, 2, 4);
    fill_candidate_bubble(&mut canvas, width, height, 3, 2);
    fill_candidate_bubble(&mut canvas, width, height, 4, 7);
    fill_candidate_bubble(&mut canvas, width, height, 5, 1);

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let mapping_csv = "candidate_id,roll_number\n004271,ROLL-004271\n";
    let map_path = ws.file_path("roster.csv");
    fs::write(&map_path, mapping_csv).expect("write roster.csv");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output.status.success());

    let results_path = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.outcome, RecognitionOutcome::ReviewRequired);

    let identity = report.candidate_identity.expect("identity present");
    assert!(identity.review_required());
    assert!(matches!(
        identity,
        CandidateIdentityResult::Ambiguous {
            reason: AmbiguousIdentityReason::ConflictingMarks,
            ..
        }
    ));
}

/// Test 6: Entirely blank candidate ID flags `review_required: true` and `Unresolved(AllBlank)`.
#[test]
fn test_06_unresolved_blank_id_flags_review_required() {
    let ws = TempWorkspace::new("unresolved_blank");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    // All 60 bubbles left blank
    let canvas = render_base_scan_with_candidate_grid(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let mapping_csv = "candidate_id,roll_number\n004271,ROLL-004271\n";
    let map_path = ws.file_path("roster.csv");
    fs::write(&map_path, mapping_csv).expect("write roster.csv");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output.status.success());

    let results_path = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.outcome, RecognitionOutcome::ReviewRequired);

    let decoding = report.candidate_id_decoding.expect("decoding present");
    assert_eq!(decoding.display_code(), "______");
    assert!(matches!(decoding, DecodedCandidateId::Blank { .. }));

    let identity = report.candidate_identity.expect("identity present");
    assert!(identity.review_required());
    assert!(matches!(
        identity,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::AllBlank,
            ..
        }
    ));
}

/// Test 7: Missing candidate mapping file triggers fatal non-zero exit code.
#[test]
fn test_07_fatal_error_on_missing_mapping_file() {
    let ws = TempWorkspace::new("missing_map");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let canvas = render_base_scan_with_candidate_grid(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let non_existent_map = ws.file_path("does_not_exist.csv");
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            non_existent_map.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(
        !output.status.success(),
        "Must fail with non-zero exit code"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Failed to load candidate mapping"));
    assert!(!out_dir.join("results.json").exists());
}

/// Test 8: Duplicate entry in candidate mapping triggers fatal non-zero exit code.
#[test]
fn test_08_fatal_error_on_duplicate_mapping_file() {
    let ws = TempWorkspace::new("duplicate_map");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let canvas = render_base_scan_with_candidate_grid(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    // Duplicate candidate_id at lines 2 and 4
    let dup_csv = "candidate_id,roll_number\n004271,ROLL-01\n004272,ROLL-02\n004271,ROLL-03\n";
    let map_path = ws.file_path("duplicate.csv");
    fs::write(&map_path, dup_csv).expect("write duplicate.csv");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(
        !output.status.success(),
        "Must fail with non-zero exit code"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("line 4"));
    assert!(stderr.contains("line 2"));
    assert!(!out_dir.join("results.json").exists());
}

/// Test 9: Fatal error when candidate mapping is supplied to template without candidate layout.
#[test]
fn test_09_fatal_error_when_mapping_supplied_to_template_without_id() {
    let ws = TempWorkspace::new("template_without_id");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_without_candidate_id(
        &ws.file_path("template_no_id.json"),
        width,
        height,
    );

    let canvas = vec![255u8; (width * height) as usize];
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let map_path = ws.file_path("roster.csv");
    fs::write(&map_path, "candidate_id,roll_number\n004271,ROLL-01\n").expect("write roster");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(
        !output.status.success(),
        "Must fail with non-zero exit code"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("does not define a candidate ID layout"));
    assert!(!out_dir.join("results.json").exists());
}

/// Test 10: Visual overlay visual validation contains candidate grid annotations.
#[test]
fn test_10_overlay_visual_validation_contains_candidate_annotations() {
    let ws = TempWorkspace::new("overlay_visual_candidate");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan_with_candidate_grid(width, height);
    fill_candidate_id_string(&mut canvas, width, height, "004271");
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

    let overlay_path = out_dir.join("overlay.png");
    assert!(overlay_path.exists(), "overlay.png must exist");

    let overlay_img = decode_image(&overlay_path).expect("decode overlay image");
    assert_eq!(overlay_img.width(), width);
    assert_eq!(overlay_img.height(), height);
    assert_eq!(overlay_img.channels(), 3);

    // Verify colored pixels exist in the candidate ID region (y in [140..560], x in [480..800])
    let slice = overlay_img.as_slice();
    let mut has_colored_pixel_in_candidate_region = false;

    for y in 180..540 {
        for x in 490..780 {
            let offset = ((y * width + x) * 3) as usize;
            let b = slice[offset];
            let g = slice[offset + 1];
            let r = slice[offset + 2];
            // Non-grayscale pixel: B != G or G != R
            if b != g || g != r {
                has_colored_pixel_in_candidate_region = true;
                break;
            }
        }
        if has_colored_pixel_in_candidate_region {
            break;
        }
    }

    assert!(
        has_colored_pixel_in_candidate_region,
        "Candidate ID region must contain color-coded overlay annotations"
    );
}

/// Test 11: Backward deserialization compatibility of v1 JSON report fixture.
#[test]
fn test_11_backward_compatibility_v1_report_fixture_deserialization() {
    let v1_report_json = r#"{
  "schema_version": "omniscan-recognition-report-v1",
  "template_id": "standard_exam_v1",
  "source_image": "/data/scans/sheet_001.png",
  "outcome": "success",
  "summary": {
    "total_questions": 1,
    "selected_count": 1,
    "blank_count": 0,
    "multiple_count": 0,
    "ambiguous_count": 0,
    "review_required_count": 0,
    "mean_confidence": 0.98,
    "bubble_counts": {
      "total_bubbles": 4,
      "filled_count": 1,
      "blank_count": 3,
      "uncertain_count": 0
    }
  },
  "stage_timings": {
    "geometry_resolution_us": 120,
    "sampling_and_features_us": 4500,
    "classification_us": 180,
    "aggregation_us": 140,
    "overlay_rendering_us": 0,
    "total_recognition_us": 4940
  },
  "responses": [
    {
      "question_id": "Q01",
      "question_number": 1,
      "question_type": "single_choice",
      "status": "selected",
      "state": {
        "status": "selected",
        "value": ["A"]
      },
      "selected_options": ["A"],
      "confidence": 0.98,
      "review_required": false,
      "review_reason": null,
      "option_classifications": [
        {
          "label": "A",
          "state": "filled",
          "reason": "clear_filled",
          "confidence": 0.98,
          "review_recommended": false
        }
      ]
    }
  ]
}"#;

    let report = SheetRecognitionReport::from_json(v1_report_json)
        .expect("v1 report must deserialize cleanly under v2 structs");

    assert_eq!(report.schema_version, "omniscan-recognition-report-v1");
    assert_eq!(report.outcome, RecognitionOutcome::Success);
    assert!(report.candidate_id_decoding.is_none());
    assert!(report.candidate_identity.is_none());
    assert_eq!(report.responses.len(), 1);
    assert_eq!(report.responses[0].selected_options, vec!["A"]);
}

/// Test 12: M4 question recognition preserves accuracy alongside candidate ID extraction.
#[test]
fn test_12_m4_question_recognition_preserves_accuracy() {
    let ws = TempWorkspace::new("question_and_candidate");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let mut canvas = render_base_scan_with_candidate_grid(width, height);

    // Fill candidate ID 004271
    fill_candidate_id_string(&mut canvas, width, height, "004271");

    // Fill Q1 option B (index 1) and Q2 option C (index 2)
    let fill_r = 0.0065 * (width as f64);
    // Q1 B: x = 0.15, y = 0.60
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.15 * width as f64,
        0.60 * height as f64,
        fill_r,
        10,
    );
    // Q2 C: x = 0.20, y = 0.65
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
        0.65 * height as f64,
        fill_r,
        10,
    );

    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let mapping_csv = "candidate_id,roll_number,name\n004271,ROLL-004271,Alice Smith\n";
    let map_path = ws.file_path("roster.csv");
    fs::write(&map_path, mapping_csv).expect("write roster.csv");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output.status.success());

    let results_path = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&json_str).expect("valid SheetRecognitionReport JSON");

    assert_eq!(report.outcome, RecognitionOutcome::Success);
    assert_eq!(report.summary.total_questions, 2);
    assert_eq!(report.summary.selected_count, 2);

    // Verify Q1
    assert_eq!(report.responses[0].question_id, "Q1");
    assert_eq!(report.responses[0].status, ResponseStatus::Selected);
    assert_eq!(report.responses[0].selected_options, vec!["B".to_string()]);

    // Verify Q2
    assert_eq!(report.responses[1].question_id, "Q2");
    assert_eq!(report.responses[1].status, ResponseStatus::Selected);
    assert_eq!(report.responses[1].selected_options, vec!["C".to_string()]);

    // Verify Candidate ID
    let identity = report.candidate_identity.expect("identity present");
    assert_eq!(identity.candidate_id(), Some("004271"));
    assert_eq!(identity.roll_number(), Some("ROLL-004271"));
}

/// Test 13: Regression test verifying candidate mapping error takes precedence over an invalid image.
#[test]
fn test_13_mapping_error_takes_precedence_over_invalid_image() {
    let ws = TempWorkspace::new("mapping_precedence");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    // Provide an invalid image (corrupt/non-image content or non-existent file)
    let invalid_img_path = ws.file_path("invalid_scan.png");
    fs::write(&invalid_img_path, b"THIS IS NOT A VALID PNG IMAGE HEADER")
        .expect("write invalid scan");

    // Provide an invalid candidate mapping (duplicate roll numbers in CSV)
    let invalid_map_path = ws.file_path("invalid_roster.csv");
    let duplicate_csv = "candidate_id,roll_number\n000001,ROLL-DUP\n000002,ROLL-DUP\n";
    fs::write(&invalid_map_path, duplicate_csv).expect("write invalid roster");

    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            invalid_img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            invalid_map_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(
        !output.status.success(),
        "Must fail due to candidate mapping error"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Verify mapping error was reported and took precedence
    assert!(
        stderr.contains("Failed to load candidate mapping")
            || stderr.contains("Duplicate roll_number"),
        "stderr must report mapping failure before image decoding. Actual stderr: {stderr}"
    );

    // Verify image decoding was never reached / image error was not the reported failure
    assert!(
        !stderr.contains("Failed to decode image") && !stderr.contains("decode"),
        "Image decoding must not be attempted when mapping is invalid"
    );

    // Also verify when mapping file does not exist and image does not exist
    let non_existent_img = ws.file_path("non_existent_scan.png");
    let non_existent_map = ws.file_path("non_existent_roster.csv");

    let output2 = Command::new(binary)
        .args([
            "process",
            non_existent_img.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            non_existent_map.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output2.status.success());
    let stderr2 = String::from_utf8_lossy(&output2.stderr);
    assert!(
        stderr2.contains("Failed to load candidate mapping") || stderr2.contains("non_existent_roster"),
        "stderr must report missing mapping file rather than missing image. Actual stderr: {stderr2}"
    );
    assert!(
        !stderr2.contains("non_existent_scan.png"),
        "Image existence must not be reported when mapping is missing"
    );
}

/// Test 14: Verifies candidate mapping file is protected against overwrite even with --overwrite.
#[test]
fn test_14_candidate_mapping_protected_against_overwrite() {
    let ws = TempWorkspace::new("map_overwrite_protect");
    let width = 1000;
    let height = 1400;

    let tpl_path =
        create_test_template_with_candidate_id(&ws.file_path("template.json"), width, height);

    let canvas = vec![255u8; (width * height) as usize];
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let map_path = ws.file_path("roster.json");
    let csv_content = "candidate_id,roll_number\n004271,ROLL-01\n";
    fs::write(&map_path, csv_content).expect("write roster");

    // Attempt to target the roster CSV as results output with --overwrite
    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-m",
            map_path.to_str().unwrap(),
            "--results-output",
            map_path.to_str().unwrap(),
            "--overwrite",
        ])
        .output()
        .expect("Failed to execute process");

    assert!(
        !output.status.success(),
        "Must refuse to overwrite candidate mapping file"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Refusing to overwrite candidate mapping file"),
        "stderr must report refusal to overwrite candidate mapping. Actual: {stderr}"
    );

    // Verify file content was preserved
    let current_content = fs::read_to_string(&map_path).expect("read roster");
    assert_eq!(current_content, csv_content);
}
