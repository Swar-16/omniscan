# ADR-012: Decoupled Dual-Mode Evaluation Architecture

- **Status:** Accepted

## Context
Assessment grading may take place either concurrently with image scanning or asynchronously after physical sheets have already been digitized and recognized. Furthermore, post-exam reviews often necessitate regrading entire batches of sheets when an answer key is amended, challenged, or corrected.

Requiring the original scan image and rerunning OpenCV registration, homography estimation, perspective warping, and bubble sampling simply to recompute question marks is computationally expensive ($> 30\text{ ms}$ per sheet vs $< 20\ \mu\text{s}$ for domain evaluation).

## Decision
Strictly decouple the evaluation engine from computer vision and provide two distinct CLI execution pathways sharing the same evaluation core:
1. **Embedded Evaluation (`omniscan process`):** When `--answer-key` (`-a`) is supplied, evaluates recognized responses during sheet processing and emits both recognition and evaluation artifacts.
2. **Standalone Offline Evaluation (`omniscan evaluate`):** Ingests previously generated `results.json` (`SheetRecognitionReport`) and an answer key, producing an updated `evaluation.json` without requiring the source scan raster or invoking OpenCV.

## Consequences
- Evaluation domain logic remains 100% pure, safe Rust with zero OpenCV dependencies.
- Standalone regrading executes at $> 10,000$ sheets/second per CPU core.
- The pipeline architecture cleanly separates optical recognition (M4), candidate identification (M5), and assessment grading (M6).
