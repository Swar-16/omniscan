//! OMNISCAN CLI entry point.

use clap::Parser;
use omniscan::candidate::CandidateIdentityResult;
use omniscan::cli::{Cli, Commands};
use omniscan::error::{ImageError, OmniscanError, Result};
use omniscan::imaging::{
    decode_image, execute_preprocess, execute_process_command, is_supported_format,
    PreprocessConfig, ProcessCommandConfig, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXEL_BYTES,
};
use omniscan::layout::Template;
use omniscan::recognition::SheetRecognitionReport;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::ValidateImage { image } => {
            validate_image_command(&image)?;
            Ok(())
        }
        Commands::Preprocess {
            image,
            output,
            method,
            block_size,
            c,
            benchmark,
            benchmark_iterations,
        } => {
            let config = PreprocessConfig {
                input_path: image,
                output_dir: output,
                method,
                block_size,
                c,
                benchmark,
                benchmark_iterations,
            };
            preprocess_command(&config)?;
            Ok(())
        }
        Commands::InspectTemplate { template } => {
            let t = Template::from_file(&template)?;
            let summary = t.summary();
            println!("{summary}");
            Ok(())
        }
        Commands::Process {
            image,
            template,
            output,
            rectified_output,
            diagnostics_output,
            results_output,
            overlay_output,
            binarization,
            interpolation,
            border_mode,
            answer_key,
            allow_partial_key,
            evaluation_output,
            overwrite,
            candidate_mapping,
        } => {
            let config = ProcessCommandConfig {
                image_path: image,
                template_path: template,
                output_dir: output,
                rectified_output,
                diagnostics_output,
                results_output,
                overlay_output,
                binarization,
                interpolation,
                border_mode,
                answer_key,
                allow_partial_key,
                evaluation_output,
                overwrite,
                candidate_mapping,
            };
            process_command(&config)?;
            Ok(())
        }
        Commands::Batch {
            input_dir,
            template,
            answer_key,
            output_dir,
        } => {
            eprintln!(
                "[omniscan] Batch processing directory '{}' with template '{}'",
                input_dir.display(),
                template.display()
            );
            if let Some(key) = answer_key {
                eprintln!("[omniscan] Answer key: '{}'", key.display());
            }
            eprintln!(
                "[omniscan] Batch output destination: '{}'",
                output_dir.display()
            );
            println!("Batch stub: Batch processing scheduled for M7");
            Ok(())
        }
        Commands::Evaluate {
            results,
            answer_key,
            template,
            output,
            allow_partial_key,
            overwrite,
        } => {
            evaluate_command(
                &results,
                &answer_key,
                template.as_deref(),
                output.as_deref(),
                allow_partial_key,
                overwrite,
            )?;
            Ok(())
        }
        Commands::Benchmark { manifest, template } => {
            eprintln!(
                "[omniscan] Benchmarking manifest '{}' with template '{}'",
                manifest.display(),
                template.display()
            );
            println!("Benchmark stub: Dataset benchmarking scheduled for M8");
            Ok(())
        }
    }
}

fn validate_image_command(image: &Path) -> Result<()> {
    if !is_supported_format(image) {
        let ext = image.extension().and_then(|s| s.to_str()).unwrap_or("none");
        return Err(OmniscanError::from(ImageError::UnsupportedFormat {
            path: image.display().to_string(),
            format: ext.to_string(),
        }));
    }

    if !image.exists() {
        return Err(OmniscanError::from(ImageError::FileNotFound {
            path: image.display().to_string(),
        }));
    }

    let file_size_bytes =
        fs::metadata(image)
            .map(|m| m.len())
            .map_err(|e| ImageError::IoError {
                path: image.display().to_string(),
                message: e.to_string(),
            })?;

    let decoded = decode_image(image)?;

    println!("Image Validation: PASSED");
    println!("  Path:               {}", image.display());
    println!(
        "  Dimensions:         {} x {} px",
        decoded.width(),
        decoded.height()
    );
    println!("  Pixel Format:       {:?}", decoded.format());
    println!("  Channels:           {}", decoded.channels());
    println!("  Row Stride:         {} bytes", decoded.stride());
    println!(
        "  Container Size:     {:.2} KB ({} bytes compressed)",
        file_size_bytes as f64 / 1024.0,
        file_size_bytes
    );
    println!(
        "  Decoded Memory:     {:.2} KB ({} bytes uncompressed)",
        decoded.as_slice().len() as f64 / 1024.0,
        decoded.as_slice().len()
    );
    println!(
        "  Dimension Limits:   Satisfied (max {} px)",
        MAX_IMAGE_DIMENSION
    );
    println!(
        "  Allocation Limit:   Satisfied (max {:.2} MB)",
        MAX_IMAGE_PIXEL_BYTES as f64 / (1024.0 * 1024.0)
    );
    Ok(())
}

fn preprocess_command(config: &PreprocessConfig) -> Result<()> {
    let result = execute_preprocess(config)?;

    println!("[omniscan] Preprocessing completed successfully.");
    println!("  Input:        {}", config.input_path.display());
    println!("  Method:       {:?}", config.method);
    println!(
        "  Dimensions:   {} x {} px",
        result.grayscale.width(),
        result.grayscale.height()
    );
    println!("  Output Dir:   {}", config.output_dir.display());
    println!("  Artifacts:");
    for (name, path) in &result.diagnostics.output_artifacts {
        println!("    - {}: {}", name, path);
    }

    if let Some(ref bench) = result.diagnostics.benchmark {
        println!();
        println!(
            "Benchmark Results ({} measured iterations, {} warm-up):",
            bench.measured_iterations, bench.warmup_iterations
        );
        println!(
            "  Throughput: {:.2} images/sec",
            bench.throughput_images_per_sec
        );
        println!(
            "  Total Latency:    min: {:.2} us | median: {:.2} us | mean: {:.2} us | max: {:.2} us",
            bench.latency_micros.min_micros,
            bench.latency_micros.median_micros,
            bench.latency_micros.mean_micros,
            bench.latency_micros.max_micros
        );
        if let Some(ref g) = bench.grayscale_latency_micros {
            println!(
                "  Grayscale:        min: {:.2} us | median: {:.2} us | mean: {:.2} us | max: {:.2} us",
                g.min_micros, g.median_micros, g.mean_micros, g.max_micros
            );
        }
        if let Some(ref o) = bench.otsu_latency_micros {
            println!(
                "  Otsu:             min: {:.2} us | median: {:.2} us | mean: {:.2} us | max: {:.2} us",
                o.min_micros, o.median_micros, o.mean_micros, o.max_micros
            );
        }
        if let Some(ref a) = bench.adaptive_latency_micros {
            println!(
                "  Adaptive:         min: {:.2} us | median: {:.2} us | mean: {:.2} us | max: {:.2} us",
                a.min_micros, a.median_micros, a.mean_micros, a.max_micros
            );
        }
    }

    Ok(())
}

fn process_command(config: &ProcessCommandConfig) -> Result<()> {
    let result = execute_process_command(config)?;
    let diag = &result.alignment;

    println!("[omniscan] Sheet alignment completed successfully:");
    println!(
        "  Input Scan:         {} ({}x{})",
        config.image_path.display(),
        diag.source_dimensions.0,
        diag.source_dimensions.1
    );
    println!(
        "  Template:           {} ({}x{})",
        diag.template_id, diag.destination_dimensions.0, diag.destination_dimensions.1
    );
    println!(
        "  Fiducials Detected: {} candidates, {} groups evaluated (score: {:.3})",
        diag.candidate_count, diag.evaluated_group_count, diag.selected_group_score
    );
    println!("  Orientation:        {}", diag.orientation_resolution);
    println!(
        "  DLT Conditioning:   kappa(A) = {:.2e}, RMSE = {:.2} px",
        diag.condition_number, diag.fiducial_residual_rmse
    );
    if let Some(ref rect_path) = diag.rectified_image_path {
        println!(
            "  Rectified Image:    {} ({}x{})",
            rect_path, diag.destination_dimensions.0, diag.destination_dimensions.1
        );
    }
    println!("  Total Latency:      {:.2} ms", diag.total_latency_ms);

    if let Some(ref report) = result.recognition {
        println!();
        println!("[omniscan] Sheet recognition completed:");
        println!("  Outcome:            {}", report.outcome.as_str());
        println!(
            "  Questions:          {} (Selected: {}, Blank: {}, Multiple: {}, Ambiguous: {})",
            report.summary.total_questions,
            report.summary.selected_count,
            report.summary.blank_count,
            report.summary.multiple_count,
            report.summary.ambiguous_count
        );
        println!(
            "  Review Required:    {} question(s)",
            report.summary.review_required_count
        );
        if let Some(ref identity) = report.candidate_identity {
            match identity {
                CandidateIdentityResult::Resolved {
                    candidate_id,
                    roll_number,
                    name,
                    confidence,
                } => {
                    let name_str = name.as_deref().unwrap_or("N/A");
                    println!(
                        "  Candidate ID:       {} (Roll: {}, Name: {}, Conf: {:.1}%)",
                        candidate_id,
                        roll_number,
                        name_str,
                        confidence * 100.0
                    );
                }
                CandidateIdentityResult::DecodedOnly {
                    candidate_id,
                    confidence,
                } => {
                    println!(
                        "  Candidate ID:       {} (Decoded only, Conf: {:.1}%)",
                        candidate_id,
                        confidence * 100.0
                    );
                }
                CandidateIdentityResult::UnknownCode {
                    candidate_id,
                    confidence,
                } => {
                    println!(
                        "  Candidate ID:       {} (Unknown code, Conf: {:.1}%) [REVIEW REQUIRED]",
                        candidate_id,
                        confidence * 100.0
                    );
                }
                CandidateIdentityResult::Ambiguous {
                    display_code,
                    reason,
                    ..
                } => {
                    println!(
                        "  Candidate ID:       {} (Ambiguous: {:?}) [REVIEW REQUIRED]",
                        display_code, reason
                    );
                }
                CandidateIdentityResult::Unresolved {
                    display_code,
                    reason,
                    ..
                } => {
                    println!(
                        "  Candidate ID:       {} (Unresolved: {:?}) [REVIEW REQUIRED]",
                        display_code, reason
                    );
                }
            }
        }
        println!(
            "  Mean Confidence:    {:.1}%",
            report.summary.mean_confidence * 100.0
        );
        println!(
            "  Recognition Time:   {:.2} ms",
            report.stage_timings.total_ms()
        );
        if let Some(ref res_path) = result.results_path {
            println!("  Results JSON:       {}", res_path);
        }
        if let Some(ref ov_path) = result.overlay_path {
            println!("  Overlay Image:      {}", ov_path);
        }
    }

    if let Some(ref eval) = result.evaluation {
        println!();
        println!("[omniscan] Assessment evaluation completed:");
        println!("  Outcome:            {:?}", eval.outcome);
        println!(
            "  Awarded Marks:      {} / {} ({:.2}%)",
            eval.total_awarded_marks, eval.total_max_marks, eval.percentage
        );
        println!(
            "  Questions:          {} (Correct: {}, Partial: {}, Incorrect: {}, Unattempted: {})",
            eval.total_questions,
            eval.correct_count,
            eval.partially_correct_count,
            eval.incorrect_count,
            eval.unattempted_count
        );
        if eval.multiple_marks_count > 0
            || eval.ambiguous_count > 0
            || eval.missing_response_count > 0
            || eval.unkeyed_count > 0
        {
            println!(
                "  Special Categories: Multiple: {}, Ambiguous: {}, Missing: {}, Unkeyed: {}",
                eval.multiple_marks_count,
                eval.ambiguous_count,
                eval.missing_response_count,
                eval.unkeyed_count
            );
        }
        if eval.review_required_count > 0 {
            println!(
                "  Review Required:    {} question(s)",
                eval.review_required_count
            );
        }
        if let Some(ref eval_path) = result.evaluation_path {
            println!("  Evaluation JSON:    {}", eval_path);
        }
    }

    Ok(())
}

fn evaluate_command(
    results_path: &Path,
    answer_key_path: &Path,
    template_path: Option<&Path>,
    output_path: Option<&Path>,
    allow_partial_key: bool,
    overwrite: bool,
) -> Result<()> {
    if !results_path.exists() {
        return Err(OmniscanError::Config(format!(
            "Recognition results file not found: '{}'",
            results_path.display()
        )));
    }
    if !results_path.is_file() {
        return Err(OmniscanError::Config(format!(
            "Recognition results path is not a regular file: '{}'",
            results_path.display()
        )));
    }

    let report_content = fs::read_to_string(results_path).map_err(|e| {
        OmniscanError::Config(format!(
            "Failed to read recognition results file '{}': {e}",
            results_path.display()
        ))
    })?;

    let report = SheetRecognitionReport::from_json(&report_content).map_err(|e| {
        OmniscanError::Config(format!(
            "Failed to parse recognition report JSON '{}': {e}",
            results_path.display()
        ))
    })?;

    if report.schema_version != "omniscan-recognition-report-v1"
        && report.schema_version != "omniscan-recognition-report-v2"
    {
        return Err(OmniscanError::Config(format!(
            "Unsupported recognition report schema version: '{}'. Expected 'omniscan-recognition-report-v1' or 'omniscan-recognition-report-v2'",
            report.schema_version
        )));
    }

    let answer_key = omniscan::cli::load_answer_key(answer_key_path, Some(&report.template_id))?;

    let validation_opts = omniscan::evaluation::ValidationOptions {
        require_all_questions: !allow_partial_key,
        strict_template_id: true,
        allow_alternative_keys: false,
    };

    if let Some(t_path) = template_path {
        if !t_path.exists() {
            return Err(OmniscanError::Template(format!(
                "Template file not found: '{}'",
                t_path.display()
            )));
        }
        let template = Template::from_file(t_path)?;
        if template.template_id != report.template_id {
            return Err(OmniscanError::Config(format!(
                "Template mismatch: recognition report specifies '{}', but template file defines '{}'",
                report.template_id, template.template_id
            )));
        }
        answer_key.validate_against_template(&template, &validation_opts)?;
    } else {
        if answer_key.template_id != report.template_id {
            return Err(OmniscanError::Config(format!(
                "Answer key template mismatch: answer key specifies '{}', but recognition report defines '{}'",
                answer_key.template_id, report.template_id
            )));
        }
        if !allow_partial_key {
            for resp in &report.responses {
                if answer_key.get_question(&resp.question_id).is_none() {
                    return Err(OmniscanError::Config(format!(
                        "Answer key is incomplete: question '{}' from recognition report is missing from answer key (use --allow-partial-key to permit partial keys)",
                        resp.question_id
                    )));
                }
            }
        }
    }

    let dest_path = match output_path {
        Some(p) => p.to_path_buf(),
        None => results_path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join("evaluation.json"),
    };

    let paths_conflict = |p1: &Path, p2: &Path| -> bool {
        if p1 == p2 {
            return true;
        }
        if let (Ok(c1), Ok(c2)) = (p1.canonicalize(), p2.canonicalize()) {
            return c1 == c2;
        }
        if let (Ok(c1), Some(p2_parent)) = (p1.canonicalize(), p2.parent()) {
            if let Ok(c2_parent) = p2_parent.canonicalize() {
                if let (Some(f1), Some(f2)) = (p1.file_name(), p2.file_name()) {
                    if c1.parent() == Some(&c2_parent)
                        && f1
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&f2.to_string_lossy())
                    {
                        return true;
                    }
                }
            }
        }
        false
    };

    if paths_conflict(results_path, &dest_path) {
        return Err(OmniscanError::Config(format!(
            "Refusing to overwrite input recognition results file '{}' with evaluation output",
            results_path.display()
        )));
    }
    if paths_conflict(answer_key_path, &dest_path) {
        return Err(OmniscanError::Config(format!(
            "Refusing to overwrite answer key file '{}' with evaluation output",
            answer_key_path.display()
        )));
    }
    if let Some(t_path) = template_path {
        if paths_conflict(t_path, &dest_path) {
            return Err(OmniscanError::Config(format!(
                "Refusing to overwrite template file '{}' with evaluation output",
                t_path.display()
            )));
        }
    }

    if !overwrite && dest_path.exists() {
        return Err(OmniscanError::Config(format!(
            "Evaluation output file '{}' already exists (use --overwrite to replace)",
            dest_path.display()
        )));
    }

    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent).map_err(|e| {
                OmniscanError::Config(format!(
                    "Failed to create directory for evaluation output '{}': {e}",
                    dest_path.display()
                ))
            })?;
        }
    }

    let assessment_eval = omniscan::evaluation::evaluate_recognition_report(&report, &answer_key)?;

    let eval_json = serde_json::to_string_pretty(&assessment_eval).map_err(|e| {
        OmniscanError::Config(format!("Failed to serialize evaluation report JSON: {e}"))
    })?;

    fs::write(&dest_path, eval_json).map_err(|e| {
        OmniscanError::Config(format!(
            "Failed to write evaluation report JSON to '{}': {e}",
            dest_path.display()
        ))
    })?;

    println!("[omniscan] Offline evaluation completed successfully:");
    println!("  Results Input:      {}", results_path.display());
    println!("  Answer Key:         {}", answer_key_path.display());
    println!("  Template ID:        {}", report.template_id);
    println!("  Key ID:             {}", answer_key.key_id);
    println!("  Outcome:            {:?}", assessment_eval.outcome);
    println!(
        "  Awarded Marks:      {} / {} ({:.2}%)",
        assessment_eval.total_awarded_marks,
        assessment_eval.total_max_marks,
        assessment_eval.percentage
    );
    println!(
        "  Questions:          {} (Correct: {}, Partial: {}, Incorrect: {}, Unattempted: {})",
        assessment_eval.total_questions,
        assessment_eval.correct_count,
        assessment_eval.partially_correct_count,
        assessment_eval.incorrect_count,
        assessment_eval.unattempted_count
    );
    if assessment_eval.multiple_marks_count > 0
        || assessment_eval.ambiguous_count > 0
        || assessment_eval.missing_response_count > 0
        || assessment_eval.unkeyed_count > 0
    {
        println!(
            "  Special:            Multiple: {}, Ambiguous: {}, Missing: {}, Unkeyed: {}",
            assessment_eval.multiple_marks_count,
            assessment_eval.ambiguous_count,
            assessment_eval.missing_response_count,
            assessment_eval.unkeyed_count
        );
    }
    if assessment_eval.review_required_count > 0 {
        println!(
            "  Review Required:    {} question(s)",
            assessment_eval.review_required_count
        );
    }
    println!("  Evaluation Output:  {}", dest_path.display());

    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}
