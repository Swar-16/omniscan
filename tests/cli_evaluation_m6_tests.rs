//! Comprehensive integration test suite for Milestone M6 Phase 6D:
//! CLI Orchestration, Offline Evaluation & End-to-End Verification.
//!
//! Verifies:
//! 1. Embedded evaluation workflow via `omniscan process` with `--answer-key` and `--allow-partial-key`.
//! 2. Standalone offline evaluation workflow via `omniscan evaluate`.
//! 3. Pure offline architectural isolation (no OpenCV, raster buffers, or image decoding).
//! 4. Fail-fast answer-key validation before image decoding.
//! 5. Collision and overwrite protection for critical input files.
//! 6. Standardized evaluation report schema (`omniscan-evaluation-report-v1`) with canonical decimal string scores.
//! 7. Backward compatibility for legacy v1 and v2 recognition reports without evaluation.
//! 8. Incomplete answer-key enforcement and `--allow-partial-key` opt-in.
//! 9. Candidate identity preservation from recognition through evaluation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use omniscan::evaluation::results::AssessmentEvaluation;
use omniscan::imaging::buffer::{ImageBuffer, PixelFormat};
use omniscan::imaging::save_image;
use omniscan::recognition::diagnostics::{RecognitionOutcome, SheetRecognitionReport};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(1);

struct TempWorkspace {
    dir: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let count = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "omniscan_m6_cli_{}_{}_{}",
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
                canvas[(y * width + x) as usize] = 30;
            }
        }
    }
}

/// Fills a bubble interior with dark ink.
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

/// Creates a test template with 3 questions:
/// Q1: SingleChoice (A, B, C; y = 0.30)
/// Q2: SingleChoice (A, B, C; y = 0.45)
/// Q3: MultipleSelect (A, B, C; y = 0.60)
fn create_test_template_3q(path: &Path, ref_w: u32, ref_h: u32) -> PathBuf {
    let aspect_ratio = ref_w as f64 / ref_h as f64;
    let json = format!(
        r#"{{
        "schema_version": 1,
        "template_id": "test_m6_eval_template",
        "name": "M6 Evaluation Test Template",
        "description": "Integration test template for Milestone M6 Phase 6D",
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
                        "question_type": "multiple_select",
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

    let fiducials = [
        (0.05 * width as f64, 0.05 * height as f64),
        (0.95 * width as f64, 0.05 * height as f64),
        (0.95 * width as f64, 0.95 * height as f64),
        (0.05 * width as f64, 0.95 * height as f64),
    ];
    for &(cx, cy) in &fiducials {
        draw_square(&mut canvas, width, height, cx, cy, 20.0);
    }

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

/// Creates a standard 3-question JSON answer key matching `test_m6_eval_template`.
fn create_json_answer_key(path: &Path) -> PathBuf {
    let json = r#"{
        "schema_version": 1,
        "key_id": "key_eval_3q_v1",
        "template_id": "test_m6_eval_template",
        "default_marking": {
            "correct": "4.000",
            "incorrect": "-1.000",
            "unattempted": "0.000",
            "ambiguous": "0.000",
            "multiple": "-1.000",
            "partial_credit_policy": "all_or_nothing"
        },
        "questions": [
            {
                "question_id": "Q1",
                "correct_options": ["B"]
            },
            {
                "question_id": "Q2",
                "correct_options": ["C"],
                "marking_rule": {
                    "correct": "3.000",
                    "incorrect": "-1.000",
                    "unattempted": "0.000",
                    "ambiguous": "0.000",
                    "multiple": "-1.000",
                    "partial_credit_policy": "all_or_nothing"
                }
            },
            {
                "question_id": "Q3",
                "correct_options": ["A", "C"],
                "marking_rule": {
                    "correct": "4.000",
                    "incorrect": "-1.000",
                    "unattempted": "0.000",
                    "ambiguous": "0.000",
                    "multiple": "-1.000",
                    "partial_credit_policy": "proportional_strict"
                }
            }
        ]
    }"#;
    fs::write(path, json).expect("failed to write json answer key");
    path.to_path_buf()
}

/// Creates a standard 3-question CSV answer key matching `test_m6_eval_template`.
fn create_csv_answer_key(path: &Path) -> PathBuf {
    let csv = "question_id,correct_options,marks_correct,marks_incorrect\n\
               Q1,B,4.000,-1.000\n\
               Q2,C,3.000,-1.000\n\
               Q3,A;C,4.000,-1.000\n";
    fs::write(path, csv).expect("failed to write csv answer key");
    path.to_path_buf()
}

/// Helper to generate a fully compliant SheetRecognitionReport JSON string for tests.
fn create_valid_recognition_report_json(
    template_id: &str,
    responses_json: &str,
    candidate_json: Option<&str>,
) -> String {
    let candidate_field = match candidate_json {
        Some(c) => format!(",\n  \"candidate_identity\": {}", c),
        None => String::new(),
    };
    format!(
        r#"{{
  "schema_version": "omniscan-recognition-report-v1",
  "template_id": "{template_id}",
  "source_image": "scan.png",
  "outcome": "success",
  "summary": {{
    "total_questions": 3,
    "selected_count": 3,
    "blank_count": 0,
    "multiple_count": 0,
    "ambiguous_count": 0,
    "review_required_count": 0,
    "mean_confidence": 0.98,
    "bubble_counts": {{
      "total_bubbles": 9,
      "filled_count": 3,
      "blank_count": 6,
      "uncertain_count": 0
    }}
  }},
  "stage_timings": {{
    "geometry_resolution_us": 120,
    "sampling_and_features_us": 4500,
    "classification_us": 180,
    "aggregation_us": 140,
    "overlay_rendering_us": 0,
    "total_recognition_us": 4940
  }},
  "responses": {responses_json}{candidate_field}
}}"#
    )
}

// =========================================================================
// Integration Test Cases
// =========================================================================

/// Test 1: Verify `process --help` and `evaluate --help` display all M6 evaluation flags.
#[test]
fn test_01_cli_help_displays_evaluation_flags() {
    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Process command help
    let output = Command::new(binary)
        .args(["process", "--help"])
        .output()
        .expect("Failed to execute process --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("--answer-key"),
        "process --help must mention --answer-key"
    );
    assert!(
        stdout.contains("-k"),
        "process --help must mention -k short flag"
    );
    assert!(
        stdout.contains("--allow-partial-key"),
        "process --help must mention --allow-partial-key"
    );
    assert!(
        stdout.contains("--evaluation-output"),
        "process --help must mention --evaluation-output"
    );

    // Evaluate command help
    let output_eval = Command::new(binary)
        .args(["evaluate", "--help"])
        .output()
        .expect("Failed to execute evaluate --help");

    assert!(output_eval.status.success());
    let stdout_eval = String::from_utf8_lossy(&output_eval.stdout);
    assert!(
        stdout_eval.contains("evaluate"),
        "evaluate --help header check"
    );
    assert!(
        stdout_eval.contains("--answer-key"),
        "evaluate --help must mention --answer-key"
    );
    assert!(
        stdout_eval.contains("-k"),
        "evaluate --help must mention -k short flag"
    );
    assert!(
        stdout_eval.contains("--template"),
        "evaluate --help must mention --template"
    );
    assert!(
        stdout_eval.contains("--output"),
        "evaluate --help must mention --output"
    );
    assert!(
        stdout_eval.contains("--allow-partial-key"),
        "evaluate --help must mention --allow-partial-key"
    );
    assert!(
        stdout_eval.contains("--overwrite"),
        "evaluate --help must mention --overwrite"
    );
}

/// Test 2: Full end-to-end `omniscan process` with JSON answer key generating:
/// `rectified.png`, `diagnostics.json`, `results.json` (with embedded `evaluation`),
/// and standalone `evaluation.json`.
#[test]
fn test_02_e2e_process_with_json_answer_key() {
    let ws = TempWorkspace::new("e2e_process_json_key");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let key_path = create_json_answer_key(&ws.file_path("key.json"));

    // Render scan:
    // Q1: B filled (correct -> +4.000)
    // Q2: A filled (incorrect -> -1.000, since correct is C)
    // Q3: A filled (partial credit proportional_strict: 1 correct of 2 -> +2.000)
    let mut canvas = render_base_scan(width, height);
    let fill_r = 0.015 * (width as f64);
    // Q1 B: x = 0.35, y = 0.30
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.35 * width as f64,
        0.30 * height as f64,
        fill_r,
        10,
    );
    // Q2 A: x = 0.20, y = 0.45
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
        0.45 * height as f64,
        fill_r,
        10,
    );
    // Q3 A: x = 0.20, y = 0.60
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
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
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Process command failed: {stdout}\n{stderr}"
    );

    // Verify terminal output contains evaluation summary
    assert!(
        stdout.contains("Awarded Marks:"),
        "stdout must contain evaluation summary awarded marks"
    );
    assert!(
        stdout.contains("Assessment evaluation completed:"),
        "stdout must contain evaluation summary header"
    );

    // Verify all 4 artifacts exist in output directory
    let rectified_path = out_dir.join("rectified.png");
    let diagnostics_path = out_dir.join("diagnostics.json");
    let results_path = out_dir.join("results.json");
    let eval_path = out_dir.join("evaluation.json");

    assert!(rectified_path.exists(), "rectified.png must exist");
    assert!(diagnostics_path.exists(), "diagnostics.json must exist");
    assert!(results_path.exists(), "results.json must exist");
    assert!(eval_path.exists(), "evaluation.json must exist");

    // Verify embedded evaluation in results.json
    let results_str = fs::read_to_string(&results_path).expect("read results.json");
    let report =
        SheetRecognitionReport::from_json(&results_str).expect("parse SheetRecognitionReport");
    assert_eq!(report.outcome, RecognitionOutcome::Success);
    let embedded_eval = report
        .evaluation
        .expect("report must contain embedded evaluation");

    assert_eq!(
        embedded_eval.schema_version,
        "omniscan-evaluation-report-v1"
    );
    assert_eq!(embedded_eval.total_awarded_marks.to_string(), "5.000");
    assert_eq!(embedded_eval.total_max_marks.to_string(), "11.000");
    assert_eq!(embedded_eval.questions.len(), 3);

    // Verify standalone evaluation.json
    let eval_str = fs::read_to_string(&eval_path).expect("read evaluation.json");
    let standalone_eval =
        AssessmentEvaluation::from_json(&eval_str).expect("parse standalone AssessmentEvaluation");
    assert_eq!(
        standalone_eval.schema_version,
        "omniscan-evaluation-report-v1"
    );
    assert_eq!(standalone_eval.total_awarded_marks.to_string(), "5.000");
    assert_eq!(standalone_eval.total_max_marks.to_string(), "11.000");
    assert_eq!(standalone_eval.questions.len(), 3);
}

/// Test 3: Full end-to-end `omniscan process` with CSV answer key.
#[test]
fn test_03_e2e_process_with_csv_answer_key() {
    let ws = TempWorkspace::new("e2e_process_csv_key");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let key_path = create_csv_answer_key(&ws.file_path("key.csv"));

    // Render scan:
    // Q1: B filled (correct -> +4.000)
    // Q2: C filled (correct -> +3.000)
    // Q3: A filled only (incorrect for all_or_nothing -> -1.000)
    let mut canvas = render_base_scan(width, height);
    let fill_r = 0.015 * (width as f64);
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.35 * width as f64,
        0.30 * height as f64,
        fill_r,
        10,
    );
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.50 * width as f64,
        0.45 * height as f64,
        fill_r,
        10,
    );
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.20 * width as f64,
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
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Process command failed: {stdout}\n{stderr}"
    );

    let eval_path = out_dir.join("evaluation.json");
    assert!(eval_path.exists(), "evaluation.json must exist");

    let eval_str = fs::read_to_string(&eval_path).expect("read evaluation.json");
    let eval = AssessmentEvaluation::from_json(&eval_str).expect("valid evaluation report");

    // 4.000 + 3.000 - 1.000 = 6.000
    assert_eq!(eval.total_awarded_marks.to_string(), "6.000");
    assert_eq!(eval.total_max_marks.to_string(), "11.000");
    assert_eq!(eval.questions.len(), 3);
}

/// Test 4: When `--answer-key` is omitted, `results.json` preserves pure recognition
/// and strictly omits the `"evaluation"` field (backward compatibility).
#[test]
fn test_04_e2e_process_without_answer_key_preserves_pure_recognition() {
    let ws = TempWorkspace::new("e2e_no_answer_key");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let mut canvas = render_base_scan(width, height);
    let fill_r = 0.015 * (width as f64);
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.35 * width as f64,
        0.30 * height as f64,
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
        .expect("Failed to execute process command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Process command failed: {stdout}\n{stderr}"
    );

    // evaluation.json must NOT exist
    let eval_path = out_dir.join("evaluation.json");
    assert!(
        !eval_path.exists(),
        "evaluation.json must NOT be generated when --answer-key is omitted"
    );

    // results.json must exist and NOT have "evaluation" key in its raw JSON
    let results_path = out_dir.join("results.json");
    let json_str = fs::read_to_string(&results_path).expect("read results.json");
    assert!(
        !json_str.contains("\"evaluation\""),
        "results.json must NOT contain the evaluation field when --answer-key is omitted"
    );

    let report = SheetRecognitionReport::from_json(&json_str).expect("valid report");
    assert!(
        report.evaluation.is_none(),
        "report.evaluation must be None"
    );
}

/// Test 5: Fatal error when `--answer-key` points to a non-existent file.
#[test]
fn test_05_fatal_error_on_missing_answer_key_file() {
    let ws = TempWorkspace::new("missing_answer_key");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let canvas = render_base_scan(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);
    let non_existent_key = ws.file_path("non_existent_key.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            non_existent_key.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    assert!(
        !output.status.success(),
        "Must fail when answer key is missing"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Failed to read answer key")
            || stderr.contains("Failed to load answer key")
            || stderr.contains("not found")
            || stderr.contains("cannot find"),
        "stderr should mention failure to load answer key. Got: {stderr}"
    );
}

/// Test 6: Fatal error when answer key is syntactically malformed.
#[test]
fn test_06_fatal_error_on_malformed_answer_key_csv_or_json() {
    let ws = TempWorkspace::new("malformed_answer_key");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let canvas = render_base_scan(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let corrupt_json_key = ws.file_path("corrupt.json");
    fs::write(&corrupt_json_key, "{ \"schema_version\": 1, corrupt").unwrap();

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            corrupt_json_key.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    assert!(
        !output.status.success(),
        "Must fail when answer key is malformed"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Failed to parse")
            || stderr.contains("Answer key")
            || stderr.contains("JSON"),
        "stderr must report parse error. Got: {stderr}"
    );
}

/// Test 7: Fatal error when answer key template ID does not match template template ID.
#[test]
fn test_07_fatal_error_on_answer_key_template_mismatch() {
    let ws = TempWorkspace::new("template_mismatch");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let canvas = render_base_scan(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let mismatch_key = ws.file_path("mismatch_key.json");
    let json = r#"{
        "schema_version": 1,
        "key_id": "key_mismatch",
        "template_id": "completely_different_template_id",
        "default_marking": {
            "correct": "4.000",
            "incorrect": "-1.000"
        },
        "questions": [
            {
                "question_id": "Q1",
                "correct_options": ["B"]
            }
        ]
    }"#;
    fs::write(&mismatch_key, json).unwrap();

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            mismatch_key.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    assert!(
        !output.status.success(),
        "Must fail when template IDs do not match"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("does not match template")
            || stderr.contains("TemplateMismatch")
            || stderr.contains("template mismatch")
            || stderr.contains("Template ID mismatch"),
        "stderr must report template mismatch. Got: {stderr}"
    );
}

/// Test 8: Fail-fast answer-key validation happens before image decoding.
#[test]
fn test_08_early_validation_fails_before_image_decoding() {
    let ws = TempWorkspace::new("fail_fast_validation");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    // Provide a non-existent or corrupted image
    let non_existent_img = ws.file_path("does_not_exist.png");

    // Provide an invalid answer key (template ID mismatch)
    let mismatch_key = ws.file_path("mismatch_key.json");
    let json = r#"{
        "schema_version": 1,
        "key_id": "key_mismatch",
        "template_id": "different_template",
        "default_marking": {
            "correct": "4.000",
            "incorrect": "-1.000"
        },
        "questions": [
            {
                "question_id": "Q1",
                "correct_options": ["B"]
            }
        ]
    }"#;
    fs::write(&mismatch_key, json).unwrap();

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            non_existent_img.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            mismatch_key.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Must report answer key validation failure, NOT missing image or decode error!
    assert!(
        stderr.contains("does not match template")
            || stderr.contains("TemplateMismatch")
            || stderr.contains("template mismatch")
            || stderr.contains("Template ID mismatch")
            || stderr.contains("Failed to validate answer key"),
        "Must report answer key validation failure. Got: {stderr}"
    );
    assert!(
        !stderr.contains("Failed to decode image") && !stderr.contains("Image file not found"),
        "Image operations must not be reached when answer key is invalid. Got: {stderr}"
    );
}

/// Test 9: Collision protection refuses to overwrite answer key, template, or input image.
#[test]
fn test_09_collision_protection_refuses_to_overwrite_critical_files() {
    let ws = TempWorkspace::new("collision_protection");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);
    let key_path = create_json_answer_key(&ws.file_path("key.json"));
    let canvas = render_base_scan(width, height);
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let key_original_content = fs::read_to_string(&key_path).unwrap();

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Attempt to point --evaluation-output directly to the answer key file with --overwrite
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "--evaluation-output",
            key_path.to_str().unwrap(),
            "--overwrite",
        ])
        .output()
        .expect("Failed to execute process command");

    assert!(
        !output.status.success(),
        "Must refuse to overwrite answer key with evaluation output"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Collision")
            || stderr.contains("collision")
            || stderr.contains("refuses to overwrite")
            || stderr.contains("cannot overwrite"),
        "stderr must report collision protection. Got: {stderr}"
    );

    // Verify key was NOT corrupted or overwritten
    let key_after = fs::read_to_string(&key_path).unwrap();
    assert_eq!(
        key_original_content, key_after,
        "Answer key file must remain intact"
    );
}

/// Test 10: Standalone offline evaluation via `omniscan evaluate` with JSON answer key.
#[test]
fn test_10_standalone_evaluate_offline_with_json_key() {
    let ws = TempWorkspace::new("standalone_eval_json");
    let key_path = create_json_answer_key(&ws.file_path("key.json"));

    let responses_json = r#"[
        {
            "question_id": "Q1",
            "question_number": 1,
            "question_type": "single_choice",
            "status": "selected",
            "state": { "status": "selected", "value": ["B"] },
            "selected_options": ["B"],
            "confidence": 0.99,
            "review_required": false,
            "review_reason": null,
            "option_classifications": []
        },
        {
            "question_id": "Q2",
            "question_number": 2,
            "question_type": "single_choice",
            "status": "selected",
            "state": { "status": "selected", "value": ["A"] },
            "selected_options": ["A"],
            "confidence": 0.99,
            "review_required": false,
            "review_reason": null,
            "option_classifications": []
        },
        {
            "question_id": "Q3",
            "question_number": 3,
            "question_type": "multiple_select",
            "status": "selected",
            "state": { "status": "selected", "value": ["A"] },
            "selected_options": ["A"],
            "confidence": 0.99,
            "review_required": false,
            "review_reason": null,
            "option_classifications": []
        }
    ]"#;

    let results_json =
        create_valid_recognition_report_json("test_m6_eval_template", responses_json, None);
    let results_path = ws.file_path("results.json");
    fs::write(&results_path, results_json).unwrap();

    let eval_output = ws.file_path("eval_report.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute evaluate command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Evaluate failed: {stdout}\n{stderr}"
    );

    assert!(eval_output.exists(), "eval_report.json must be created");
    let eval_str = fs::read_to_string(&eval_output).unwrap();
    let eval = AssessmentEvaluation::from_json(&eval_str).unwrap();

    assert_eq!(eval.schema_version, "omniscan-evaluation-report-v1");
    // Q1: +4.000, Q2: -1.000, Q3: +2.000 -> 5.000
    assert_eq!(eval.total_awarded_marks.to_string(), "5.000");
    assert_eq!(eval.total_max_marks.to_string(), "11.000");
    assert_eq!(eval.questions.len(), 3);
}

/// Test 11: Standalone offline evaluation via `omniscan evaluate` with CSV answer key.
#[test]
fn test_11_standalone_evaluate_offline_with_csv_key() {
    let ws = TempWorkspace::new("standalone_eval_csv");
    let key_path = create_csv_answer_key(&ws.file_path("key.csv"));

    let responses_json = r#"[
        { "question_id": "Q1", "question_number": 1, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["B"] }, "selected_options": ["B"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] },
        { "question_id": "Q2", "question_number": 2, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["C"] }, "selected_options": ["C"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] },
        { "question_id": "Q3", "question_number": 3, "question_type": "multiple_select", "status": "selected", "state": { "status": "selected", "value": ["A", "C"] }, "selected_options": ["A", "C"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] }
    ]"#;

    let results_json =
        create_valid_recognition_report_json("test_m6_eval_template", responses_json, None);
    let results_path = ws.file_path("results.json");
    fs::write(&results_path, results_json).unwrap();

    let eval_output = ws.file_path("eval_report.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute evaluate command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Evaluate failed: {stdout}\n{stderr}"
    );

    let eval_str = fs::read_to_string(&eval_output).unwrap();
    let eval = AssessmentEvaluation::from_json(&eval_str).unwrap();

    // All correct: 4.000 + 3.000 + 4.000 = 11.000
    assert_eq!(eval.total_awarded_marks.to_string(), "11.000");
    assert_eq!(eval.total_max_marks.to_string(), "11.000");
    assert_eq!(eval.correct_count, 3);
}

/// Test 12: Standalone evaluate preserves candidate identity metadata from M5.
#[test]
fn test_12_standalone_evaluate_with_candidate_identity() {
    let ws = TempWorkspace::new("standalone_candidate_id");
    let key_path = create_json_answer_key(&ws.file_path("key.json"));

    let candidate_json = r#"{
        "status": "resolved",
        "candidate_id": "004271",
        "roll_number": "ROLL-004271",
        "name": "Alice Smith",
        "confidence": 0.99
    }"#;

    let responses_json = r#"[
        { "question_id": "Q1", "question_number": 1, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["B"] }, "selected_options": ["B"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] },
        { "question_id": "Q2", "question_number": 2, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["C"] }, "selected_options": ["C"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] },
        { "question_id": "Q3", "question_number": 3, "question_type": "multiple_select", "status": "selected", "state": { "status": "selected", "value": ["A"] }, "selected_options": ["A"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] }
    ]"#;

    let results_json = create_valid_recognition_report_json(
        "test_m6_eval_template",
        responses_json,
        Some(candidate_json),
    );
    let results_path = ws.file_path("results.json");
    fs::write(&results_path, results_json).unwrap();
    let eval_output = ws.file_path("eval.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute evaluate command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Evaluate failed: {stdout}\n{stderr}"
    );

    let eval_str = fs::read_to_string(&eval_output).unwrap();
    let eval = AssessmentEvaluation::from_json(&eval_str).unwrap();

    let candidate = eval
        .candidate
        .expect("candidate identity must be present in evaluation report");
    assert_eq!(candidate.candidate_id(), Some("004271"));
    assert_eq!(candidate.roll_number(), Some("ROLL-004271"));
    assert_eq!(candidate.name(), Some("Alice Smith"));
    assert!(!candidate.review_required());
}

/// Test 13: Incomplete answer key fails by default, but succeeds with `--allow-partial-key`.
#[test]
fn test_13_incomplete_key_fails_by_default_passes_with_allow_partial_key() {
    let ws = TempWorkspace::new("partial_key_opt_in");
    let width = 1000;
    let height = 1400;

    let tpl_path = create_test_template_3q(&ws.file_path("template.json"), width, height);

    // Answer key covering only Q1 (missing Q2 and Q3)
    let partial_key_json = r#"{
        "schema_version": 1,
        "key_id": "key_partial",
        "template_id": "test_m6_eval_template",
        "default_marking": {
            "correct": "4.000",
            "incorrect": "-1.000"
        },
        "questions": [
            {
                "question_id": "Q1",
                "correct_options": ["B"]
            }
        ]
    }"#;
    let partial_key_path = ws.file_path("partial_key.json");
    fs::write(&partial_key_path, partial_key_json).unwrap();

    let mut canvas = render_base_scan(width, height);
    let fill_r = 0.015 * (width as f64);
    fill_bubble_disk(
        &mut canvas,
        width,
        height,
        0.35 * width as f64,
        0.30 * height as f64,
        fill_r,
        10,
    );
    let img_path = save_scan(&ws.file_path("scan.png"), width, height, canvas);

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // 1. Process without --allow-partial-key -> must fail
    let out_fail = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            partial_key_path.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    assert!(
        !out_fail.status.success(),
        "Must fail when answer key is incomplete without opt-in flag"
    );
    let stderr = String::from_utf8_lossy(&out_fail.stderr);
    assert!(
        stderr.contains("missing from answer key")
            || stderr.contains("IncompleteAnswerKey")
            || stderr.contains("incomplete")
            || stderr.contains("not covered"),
        "stderr must mention incomplete answer key. Got: {stderr}"
    );

    // 2. Process with --allow-partial-key -> must succeed
    let out_dir = ws.file_path("partial_out");
    let out_succ = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-k",
            partial_key_path.to_str().unwrap(),
            "--allow-partial-key",
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process command");

    let stdout_succ = String::from_utf8_lossy(&out_succ.stdout);
    let stderr_succ = String::from_utf8_lossy(&out_succ.stderr);
    assert!(
        out_succ.status.success(),
        "Process must succeed with --allow-partial-key: {stdout_succ}\n{stderr_succ}"
    );

    let eval_file = out_dir.join("evaluation.json");
    let eval_str = fs::read_to_string(&eval_file).unwrap();
    let eval = AssessmentEvaluation::from_json(&eval_str).unwrap();
    assert_eq!(
        eval.evaluated_questions, 1,
        "Only covered question Q1 should be evaluated"
    );
    assert_eq!(eval.unkeyed_count, 2, "Q2 and Q3 should be unkeyed");
    assert_eq!(eval.total_questions, 3);
    assert_eq!(eval.questions[0].question_id, "Q1");
    assert!(eval.questions[0].is_correct());
    assert!(eval.questions[1].is_unkeyed());
    assert!(eval.questions[2].is_unkeyed());
}

/// Test 14: Canonical decimal string score serialization verification.
/// Every score in evaluation report JSON must serialize as canonical decimal strings (`"4.000"`).
#[test]
fn test_14_canonical_decimal_string_score_serialization() {
    let ws = TempWorkspace::new("score_string_serialization");
    let key_path = create_json_answer_key(&ws.file_path("key.json"));

    let responses_json = r#"[
        { "question_id": "Q1", "question_number": 1, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["B"] }, "selected_options": ["B"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] }
    ]"#;
    let results_json =
        create_valid_recognition_report_json("test_m6_eval_template", responses_json, None);
    let results_path = ws.file_path("results.json");
    fs::write(&results_path, results_json).unwrap();
    let eval_output = ws.file_path("eval.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
            "--allow-partial-key",
        ])
        .output()
        .expect("Failed to execute evaluate command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Evaluate failed: {stdout}\n{stderr}"
    );
    let raw_json = fs::read_to_string(&eval_output).unwrap();

    // Verify canonical decimal strings with quotes
    assert!(
        raw_json.contains("\"total_awarded_marks\": \"4.000\"")
            || raw_json.contains("\"total_awarded_marks\":\"4.000\""),
        "total_awarded_marks must be serialized as string '4.000'"
    );
    assert!(
        raw_json.contains("\"total_max_marks\": \"11.000\"")
            || raw_json.contains("\"total_max_marks\":\"11.000\""),
        "total_max_marks must be serialized as string '11.000'"
    );
    assert!(
        raw_json.contains("\"awarded_marks\": \"4.000\"")
            || raw_json.contains("\"awarded_marks\":\"4.000\""),
        "awarded_marks must be serialized as string '4.000'"
    );

    // Verify that NO score is serialized as a bare float or int like "total_awarded_marks": 4.0
    assert!(
        !raw_json.contains("\"total_awarded_marks\": 4"),
        "Score must not serialize as raw numeric 4"
    );
}

/// Test 15: Standalone `omniscan evaluate` architectural offline isolation.
/// Evaluates without touching any image files, OpenCV libraries, or raster buffers.
#[test]
fn test_15_standalone_evaluate_architectural_offline_isolation() {
    let ws = TempWorkspace::new("offline_isolation");
    let key_path = create_json_answer_key(&ws.file_path("key.json"));

    // Provide ONLY results.json and key.json. Absolutely no image files exist in workspace.
    let responses_json = r#"[
        { "question_id": "Q1", "question_number": 1, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["B"] }, "selected_options": ["B"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] },
        { "question_id": "Q2", "question_number": 2, "question_type": "single_choice", "status": "blank", "state": { "status": "blank", "value": null }, "selected_options": [], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] },
        { "question_id": "Q3", "question_number": 3, "question_type": "multiple_select", "status": "blank", "state": { "status": "blank", "value": null }, "selected_options": [], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] }
    ]"#;
    let results_json =
        create_valid_recognition_report_json("test_m6_eval_template", responses_json, None);
    let results_path = ws.file_path("results.json");
    fs::write(&results_path, results_json).unwrap();
    let eval_output = ws.file_path("eval.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute evaluate command");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "Evaluate failed: {stdout}\n{stderr}"
    );
    assert!(eval_output.exists());
    let eval_str = fs::read_to_string(&eval_output).unwrap();
    let eval = AssessmentEvaluation::from_json(&eval_str).unwrap();

    assert_eq!(eval.evaluated_questions, 3);
    assert_eq!(eval.correct_count, 1);
    assert_eq!(eval.unattempted_count, 2);
}

/// Test 16: Backward compatibility deserialization of legacy v1 and v2 recognition reports.
#[test]
fn test_16_backward_compatibility_v1_and_v2_fixtures() {
    let responses_json = r#"[
        { "question_id": "Q1", "question_number": 1, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["A"] }, "selected_options": ["A"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] }
    ]"#;

    // 1. Legacy v1 report (no candidate identity, no evaluation)
    let v1_json = create_valid_recognition_report_json("tpl_legacy_v1", responses_json, None);
    let report_v1 = SheetRecognitionReport::from_json(&v1_json).expect("v1 report parses");
    assert!(report_v1.candidate_identity.is_none());
    assert!(report_v1.evaluation.is_none());

    // 2. Legacy v2 report (with candidate identity, no evaluation)
    let candidate_json = r#"{
        "status": "resolved",
        "candidate_id": "004271",
        "roll_number": "ROLL-004271",
        "name": "Alice Smith",
        "confidence": 0.99
    }"#;
    let v2_json =
        create_valid_recognition_report_json("tpl_legacy_v2", responses_json, Some(candidate_json));
    let report_v2 = SheetRecognitionReport::from_json(&v2_json).expect("v2 report parses");
    assert!(report_v2.candidate_identity.is_some());
    assert!(report_v2.evaluation.is_none());
}

/// Test 17: Overwrite protection for standalone `omniscan evaluate`.
#[test]
fn test_17_evaluate_overwrite_protection() {
    let ws = TempWorkspace::new("evaluate_overwrite");
    let key_path = create_json_answer_key(&ws.file_path("key.json"));

    let responses_json = r#"[
        { "question_id": "Q1", "question_number": 1, "question_type": "single_choice", "status": "selected", "state": { "status": "selected", "value": ["B"] }, "selected_options": ["B"], "confidence": 0.99, "review_required": false, "review_reason": null, "option_classifications": [] }
    ]"#;
    let results_json =
        create_valid_recognition_report_json("test_m6_eval_template", responses_json, None);
    let results_path = ws.file_path("results.json");
    fs::write(&results_path, results_json).unwrap();
    let eval_output = ws.file_path("eval.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // First run creates eval.json
    let out1 = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
            "--allow-partial-key",
        ])
        .output()
        .expect("Failed first evaluate");
    let stdout1 = String::from_utf8_lossy(&out1.stdout);
    let stderr1 = String::from_utf8_lossy(&out1.stderr);
    assert!(
        out1.status.success(),
        "First evaluate failed: {stdout1}\n{stderr1}"
    );
    assert!(eval_output.exists());

    // Second run without --overwrite must fail
    let out2 = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
            "--allow-partial-key",
        ])
        .output()
        .expect("Failed second evaluate");
    assert!(
        !out2.status.success(),
        "Must fail when output file already exists and --overwrite is omitted"
    );
    let stderr = String::from_utf8_lossy(&out2.stderr);
    assert!(
        stderr.contains("already exists") || stderr.contains("overwrite"),
        "stderr must mention file already exists. Got: {stderr}"
    );

    // Third run with --overwrite must succeed
    let out3 = Command::new(binary)
        .args([
            "evaluate",
            results_path.to_str().unwrap(),
            "-k",
            key_path.to_str().unwrap(),
            "-o",
            eval_output.to_str().unwrap(),
            "--allow-partial-key",
            "--overwrite",
        ])
        .output()
        .expect("Failed third evaluate");
    let stdout3 = String::from_utf8_lossy(&out3.stdout);
    let stderr3 = String::from_utf8_lossy(&out3.stderr);
    assert!(
        out3.status.success(),
        "Must succeed with --overwrite: {stdout3}\n{stderr3}"
    );
}
