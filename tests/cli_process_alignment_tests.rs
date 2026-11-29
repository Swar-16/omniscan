//! Comprehensive integration test suite for Milestone M3 Phase 3E:
//! CLI Integration, Alignment Processing & Diagnostic Artifacts.
//!
//! Verifies the end-to-end `process` CLI subcommand, file safety boundaries,
//! diagnostics JSON telemetry schema validation, and actionable error reporting.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use omniscan::imaging::alignment::ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION;
use omniscan::imaging::buffer::{ImageBuffer, PixelFormat};
use omniscan::imaging::{decode_image, save_image};
use serde_json::Value;

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempWorkspace {
    dir: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let count = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "omniscan_cli_proc_{}_{}_{}",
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

/// Helper to render a solid dark square (0 = ink) onto a byte canvas (255 = paper background).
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

/// Creates and saves a synthetic grayscale PNG with fiducials.
fn create_synthetic_scan(
    path: &Path,
    width: u32,
    height: u32,
    fiducials: &[(f64, f64)],
    square_size: f64,
) -> PathBuf {
    let mut canvas = vec![255u8; (width * height) as usize];
    for &(cx, cy) in fiducials {
        draw_square(&mut canvas, width, height, cx, cy, square_size);
    }
    let buf = ImageBuffer::new(width, height, PixelFormat::Gray8, canvas).expect("valid buffer");
    save_image(path, &buf).expect("failed to save synthetic test image");
    path.to_path_buf()
}

/// Creates a valid synthetic template JSON file.
fn create_test_template(path: &Path, ref_w: u32, ref_h: u32) -> PathBuf {
    let aspect_ratio = ref_w as f64 / ref_h as f64;
    let json = format!(
        r#"{{
        "schema_version": 1,
        "template_id": "test_template_m3e",
        "name": "Test Template M3E",
        "description": "Integration test template for Phase 3E",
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
    fs::write(path, json).expect("failed to write test template JSON");
    path.to_path_buf()
}

// ============================================================================
// 15 Comprehensive CLI Process Integration Tests
// ============================================================================

/// Test 1: Verify `process --help` displays command usage and all documented options.
#[test]
fn test_01_process_help() {
    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args(["process", "--help"])
        .output()
        .expect("Failed to execute process --help");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("process") || stdout.contains("Process"));
    assert!(stdout.contains("--template") || stdout.contains("-t"));
    assert!(stdout.contains("--output") || stdout.contains("-o"));
    assert!(stdout.contains("--rectified-output"));
    assert!(stdout.contains("--diagnostics-output"));
    assert!(stdout.contains("--binarization"));
    assert!(stdout.contains("--interpolation"));
    assert!(stdout.contains("--border-mode"));
    assert!(stdout.contains("--overwrite"));
    assert!(stdout.contains("--answer-key"));
}

/// Test 2: Standard execution with valid template and synthetic sheet.
#[test]
fn test_02_process_valid_template_and_synthetic_sheet() {
    let ws = TempWorkspace::new("valid_proc");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);

    // 4 standard corner fiducials on a 1000x1400 sheet
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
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

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "Command failed: stderr = {stderr}");

    assert!(stdout.contains("Sheet alignment completed successfully"));
    assert!(stdout.contains("Input Scan:"));
    assert!(stdout.contains("1000x1400"));
    assert!(stdout.contains("Template:"));
    assert!(stdout.contains("test_template_m3e"));
    assert!(stdout.contains("Fiducials Detected:"));
    assert!(stdout.contains("Orientation:"));
    assert!(stdout.contains("DLT Conditioning:"));
    assert!(stdout.contains("Rectified Image:"));
    assert!(stdout.contains("Total Latency:"));
}

/// Test 3: Verifies rectified canonical image generation and dimensions.
#[test]
fn test_03_rectified_image_generation() {
    let ws = TempWorkspace::new("rect_gen");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 800, 1200);

    let fiducials = [(40.0, 60.0), (760.0, 60.0), (760.0, 1140.0), (40.0, 1140.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 800, 1200, &fiducials, 18.0);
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

    let rect_path = out_dir.join("rectified.png");
    assert!(rect_path.exists(), "rectified.png was not created");

    let decoded = decode_image(&rect_path).expect("failed to decode rectified image");
    assert_eq!(decoded.width(), 800);
    assert_eq!(decoded.height(), 1200);
}

/// Test 4: Verifies diagnostics JSON generation and basic schema conformity.
#[test]
fn test_04_diagnostics_json_generation() {
    let ws = TempWorkspace::new("diag_gen");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);

    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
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

    let diag_path = out_dir.join("diagnostics.json");
    assert!(diag_path.exists(), "diagnostics.json was not created");

    let content = fs::read_to_string(&diag_path).expect("failed to read diagnostics.json");
    let v: Value = serde_json::from_str(&content).expect("invalid json");

    assert_eq!(v["schema_version"], ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION);
    assert_eq!(v["outcome"], "success");
    assert_eq!(v["candidate_count"], 4);
    assert_eq!(v["source_dimensions"], serde_json::json!([1000, 1400]));
    assert_eq!(v["destination_dimensions"], serde_json::json!([1000, 1400]));
}

/// Test 5: Rejection of missing input image.
#[test]
fn test_05_missing_input_image() {
    let ws = TempWorkspace::new("missing_img");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let missing_img = ws.file_path("non_existent_sheet.png");
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            missing_img.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Error:"));
    assert!(stderr.contains("non_existent_sheet.png") || stderr.contains("not found"));
}

/// Test 6: Rejection of missing or malformed template JSON.
#[test]
fn test_06_missing_or_malformed_template() {
    let ws = TempWorkspace::new("bad_tpl");
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Case A: Missing template file
    let missing_tpl = ws.file_path("non_existent_template.json");
    let output_a = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            missing_tpl.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output_a.status.success());
    let stderr_a = String::from_utf8_lossy(&output_a.stderr);
    assert!(stderr_a.contains("Error:"));
    assert!(stderr_a.contains("Template file not found"));

    // Case B: Malformed template JSON
    let malformed_tpl = ws.file_path("broken_template.json");
    fs::write(&malformed_tpl, "{ \"broken\": true }").unwrap();

    let output_b = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            malformed_tpl.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output_b.status.success());
    let stderr_b = String::from_utf8_lossy(&output_b.stderr);
    assert!(stderr_b.contains("Error:"));
}

/// Test 7: Rejection of invalid output destinations.
#[test]
fn test_07_invalid_output_destination() {
    let ws = TempWorkspace::new("invalid_out");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Case A: --output points to an existing regular file
    let file_as_dir = ws.file_path("already_a_file.txt");
    fs::write(&file_as_dir, "content").unwrap();

    let output_a = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            file_as_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output_a.status.success());
    let stderr_a = String::from_utf8_lossy(&output_a.stderr);
    assert!(stderr_a.contains("is not a directory"));

    // Case B: --diagnostics-output without .json extension
    let bad_diag = ws.file_path("diag.txt");
    let output_b = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--diagnostics-output",
            bad_diag.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output_b.status.success());
    let stderr_b = String::from_utf8_lossy(&output_b.stderr);
    assert!(stderr_b.contains(".json extension"));
}

/// Test 8: Rejection of unsupported image format.
#[test]
fn test_08_unsupported_image_extension() {
    let ws = TempWorkspace::new("unsupp_ext");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let unsupported_file = ws.file_path("sheet.bmp");
    fs::write(&unsupported_file, b"BM dummy bmp content").unwrap();
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            unsupported_file.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unsupported image format") || stderr.contains("bmp"));
}

/// Test 9: Rejection when insufficient fiducial candidates are present.
#[test]
fn test_09_insufficient_fiducials() {
    let ws = TempWorkspace::new("insuff_fid");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);

    // Only 2 fiducials provided (minimum 4 required for quadrilateral)
    let fiducials = [(50.0, 70.0), (950.0, 70.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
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

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Insufficient candidates") || stderr.contains("candidates"));
}

/// Test 10: Rejection when fiducial candidates produce ambiguous groups.
#[test]
fn test_10_ambiguous_fiducial_grouping() {
    let ws = TempWorkspace::new("ambig_grp");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);

    // 5 fiducials forming two near-identical quadrilaterals with score difference < 0.05
    let fiducials = [
        (70.0, 90.0),
        (970.0, 90.0),
        (970.0, 1350.0),
        (70.0, 1350.0),
        (970.0, 1315.0),
    ];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1100, 1500, &fiducials, 24.0);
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

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Multiple plausible")
            || stderr.contains("ambiguous")
            || stderr.contains("ambiguity"),
        "Expected ambiguity error, got: {stderr}"
    );
}

/// Test 11: Rejection of invalid rectification configuration flags.
#[test]
fn test_11_invalid_rectification_configuration() {
    let ws = TempWorkspace::new("invalid_cfg");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Invalid binarization mode
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
            "--binarization",
            "nonexistent_mode",
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid value 'nonexistent_mode'") || stderr.contains("error:"));
}

/// Test 12: Overwrite flag behavior on existing output files.
#[test]
fn test_12_existing_output_file_behavior() {
    let ws = TempWorkspace::new("overwrite_behavior");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
    let out_dir = ws.file_path("output");
    let _ = fs::create_dir_all(&out_dir);

    let rect_path = out_dir.join("rectified.png");
    fs::write(&rect_path, b"preexisting content").unwrap();

    let binary = env!("CARGO_BIN_EXE_omniscan");

    // Attempt without --overwrite: should fail
    let output_fail = Command::new(binary)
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

    assert!(!output_fail.status.success());
    let stderr = String::from_utf8_lossy(&output_fail.stderr);
    assert!(stderr.contains("already exists"));

    // Attempt with --overwrite: should succeed and overwrite preexisting file
    let output_success = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
            "--overwrite",
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output_success.status.success());
    let content = fs::read(&rect_path).unwrap();
    assert_ne!(content, b"preexisting content");
}

/// Test 13: Protection of source image — must remain unmodified even with --overwrite.
#[test]
fn test_13_source_image_remains_unchanged() {
    let ws = TempWorkspace::new("source_protect");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);
    let out_dir = ws.file_path("output");

    let initial_bytes = fs::read(&img_path).expect("read source image bytes");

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

    let final_bytes = fs::read(&img_path).expect("read source image bytes");
    assert_eq!(initial_bytes, final_bytes, "Source image was modified!");

    // Also verify: attempting to target source image directly as rectified output is rejected
    let output_target_source = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--rectified-output",
            img_path.to_str().unwrap(),
            "--overwrite",
        ])
        .output()
        .expect("Failed to execute process");

    assert!(!output_target_source.status.success());
    let stderr = String::from_utf8_lossy(&output_target_source.stderr);
    assert!(stderr.contains("Refusing to overwrite input image"));
}

/// Test 14: Comprehensive verification of diagnostics JSON schema and fields.
#[test]
fn test_14_diagnostics_json_schema_and_fields() {
    let ws = TempWorkspace::new("diag_schema");
    let tpl_path = create_test_template(&ws.file_path("template.json"), 1000, 1400);
    let fiducials = [(50.0, 70.0), (950.0, 70.0), (950.0, 1330.0), (50.0, 1330.0)];
    let img_path = create_synthetic_scan(&ws.file_path("sheet.png"), 1000, 1400, &fiducials, 20.0);

    let explicit_rect = ws.file_path("custom_rectified.png");
    let explicit_diag = ws.file_path("custom_diagnostics.json");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            img_path.to_str().unwrap(),
            "-t",
            tpl_path.to_str().unwrap(),
            "--rectified-output",
            explicit_rect.to_str().unwrap(),
            "--diagnostics-output",
            explicit_diag.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    assert!(output.status.success());

    let content = fs::read_to_string(&explicit_diag).expect("read diagnostics JSON");
    let v: Value = serde_json::from_str(&content).expect("parse json");

    // Verify all mandatory schema fields
    assert_eq!(v["schema_version"], ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION);
    assert!(v["input_image_path"].is_string());
    assert_eq!(v["template_id"], "test_template_m3e");
    assert!(v["template_path"].is_string());
    assert_eq!(
        v["rectified_image_path"].as_str().unwrap(),
        explicit_rect.to_str().unwrap()
    );
    assert_eq!(v["outcome"], "success");
    assert_eq!(v["source_dimensions"], serde_json::json!([1000, 1400]));
    assert_eq!(v["destination_dimensions"], serde_json::json!([1000, 1400]));

    assert_eq!(v["candidate_count"].as_u64().unwrap(), 4);
    assert_eq!(v["evaluated_group_count"].as_u64().unwrap(), 1);
    assert!(v["selected_group_score"].as_f64().unwrap() >= 0.35);

    assert_eq!(v["orientation_resolution"], "UprightPresumed");
    assert!(v["condition_number"].as_f64().unwrap() > 0.0);
    assert!(v["fiducial_residual_rmse"].as_f64().unwrap() >= 0.0);

    assert!(v["min_sheet_vanishing_distance_px"].as_f64().is_some());
    assert!(v["min_scan_corner_vanishing_distance_px"]
        .as_f64()
        .is_some());
    assert!(v["horizon_crosses_scan_margin"].is_boolean());
    assert!(v["page_corners_outside_scan"].is_boolean());
    assert!(v["out_of_bounds_corners"].is_number());
    assert!(v["sheet_extends_outside_source"].is_boolean());

    assert_eq!(v["interpolation_mode"], "Bilinear");
    assert_eq!(v["border_mode"], "Constant(255)");

    // Stage timings breakdown
    let timings = &v["stage_timings"];
    assert!(timings["validation_us"].is_number());
    assert!(timings["binarization_us"].is_number());
    assert!(timings["detection_us"].is_number());
    assert!(timings["grouping_us"].is_number());
    assert!(timings["correspondence_us"].is_number());
    assert!(timings["homography_us"].is_number());
    assert!(timings["verification_us"].is_number());
    assert!(timings["rectification_us"].is_number());
    assert!(timings["total_us"].is_number());

    assert!(v["total_latency_us"].as_u64().unwrap() > 0);
    assert!(v["total_latency_ms"].as_f64().unwrap() > 0.0);
}

/// Test 15: Verifies exit status and absence of panics across failures.
#[test]
fn test_15_exit_status_and_error_messages() {
    let ws = TempWorkspace::new("exit_status");
    let missing_img = ws.file_path("ghost.png");
    let missing_tpl = ws.file_path("ghost.json");
    let out_dir = ws.file_path("output");

    let binary = env!("CARGO_BIN_EXE_omniscan");
    let output = Command::new(binary)
        .args([
            "process",
            missing_img.to_str().unwrap(),
            "-t",
            missing_tpl.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .expect("Failed to execute process");

    // Exit status must be FAILURE (non-zero)
    assert_eq!(output.status.code(), Some(1));

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);

    // Stderr must begin with Error: and present an actionable message
    assert!(stderr.starts_with("Error:"));

    // Neither stdout nor stderr should contain thread panics
    assert!(!stdout.contains("panicked at"));
    assert!(!stderr.contains("panicked at"));
    assert!(!stderr.contains("stack backtrace"));
}
