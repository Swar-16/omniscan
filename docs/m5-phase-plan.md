# OMNISCAN M5 — Phase Implementation Plan & Execution Roadmap
## Candidate Identification & Mapping

---

## 1. Overview & Execution Strategy

Milestone M5 integrates **Candidate Identification & Mapping** into OMNISCAN. Building on the perspective-rectified rasters from M3 and the boundary-immune sampling, feature extraction, and classification primitives from M4, M5 executes in four tightly-coupled, sequential implementation phases:

```mermaid
flowchart LR
    P5A["Phase 5A:<br>Geometry & Sampling Integration"] --> P5B["Phase 5B:<br>Digit Column Classification & Decoding"]
    P5B --> P5C["Phase 5C:<br>Mapping Domain, Parser & Resolver"]
    P5C --> P5D["Phase 5D:<br>CLI Orchestration, Diagnostics & Overlay"]
```

### 1.1 Phase Dependency Graph

| Phase | Title | Primary Responsibility | Upstream Dependencies | Downstream Dependents |
| :---: | :--- | :--- | :--- | :--- |
| **5A** | **Geometry & Sampling Integration** | Generic geometry resolution; shared sampling orchestration with neighbor masking ($\mu \le 1.60$) and baseline eligibility. | M4A (`geometry.rs`), M4B (`sampling.rs`) | Phase 5B, Phase 5D |
| **5B** | **Digit Column Classification & Decoding** | Column decision algorithm on `ClassificationState`; multiple-mark precedence; 6-position string assembly preserving leading zeros. | Phase 5A, M4C (`classification.rs`) | Phase 5C, Phase 5D |
| **5C** | **Candidate Mapping Domain, Parser & Resolver** | RFC 4180 CSV parsing (`csv` crate); edge-case validation; duplicate detection with dual line numbers; in-memory lookup table. | Phase 5B | Phase 5D |
| **5D** | **CLI Orchestration, Diagnostics & Overlay** | Extend `SheetRecognitionReport` (v2 schema, optional ID fields), preserve 6-field stage timings, render_debug_overlay, and `omniscan process` with `--candidate-mapping`. | Phase 5A, Phase 5B, Phase 5C, M4E | Milestone M5 Completion |

---

## 2. Phase 5A: Candidate ID Geometry & Sampling Integration

### 2.1 Objectives
1. Extract a generic `resolve_bubble_geometry_core` function in `src/recognition/geometry.rs` to eliminate fake `OptionLayout` workarounds.
2. Resolve `CandidateIdLayout` into 60 `ResolvedBubbleGeometry` items matching the normalized lattice:
   $$x_c = (\text{origin.x} + c \cdot \text{column\_spacing}) \cdot W_{\text{canonical}}$$
   $$y_r = (\text{origin.y} + r \cdot \text{row\_spacing}) \cdot H_{\text{canonical}}$$
   $$\text{radius\_px} = \text{bubble\_radius} \cdot W_{\text{canonical}}$$
3. Inherit M4's verified `GeometryConfig` and `SamplingConfig` parameters unchanged (`interior_erosion_factor = 0.75`, `bg_annulus_inner_factor = 1.25`, `bg_annulus_outer_factor = 1.60`, `neighbor_exclusion_factor = 1.60`).
4. Integrate candidate ID bubbles into `measure_sheet_with_config` in `src/recognition/sampling.rs` using a shared pipeline on the canonical raster with two distinct pixel sampling passes:
   - **Pass 1 (Baseline Estimation Pass):** Evaluates surviving background pixels of eligible reference bubbles with active neighbor masking ($\mu \le 1.60$), trims lower 30%, and computes candidate section median baseline.
   - **Pass 2 (Per-Bubble Feature Sampling Pass):** Measures interior eroded disks and local background annuli across all 180 bubbles, applying section fallback only when local background is defective.
5. Implement the explicit candidate baseline eligibility algorithm:
   - Exclude clipped bubbles (`InteriorClipped` and `AnnulusClipped`).
   - Require surviving unmasked background samples $\ge \max(20, \lfloor 0.25 \times A_{\text{expected}}\rfloor)$.
   - Require lower-tail trimmed standard deviation $\le 25.0$.
   - Require $\ge 3$ eligible clean bubbles across candidate grid to compute median baseline; otherwise emit `None` (forces `UnreliableBackground`).
6. Reconcile geometry clipping and measurement status with actual M4 types:
   - Annulus clipping (`BoundaryContainment::AnnulusClipped`) is recoverable if local unmasked background samples or candidate section median fallback succeed, yielding `MeasurementStatus::Valid` or `MeasurementStatus::AnnulusClippedRecovered`.
   - Interior clipping (`BoundaryContainment::InteriorClipped`) yields `MeasurementStatus::InteriorClipped`, which `classify_bubble` maps to `ClassificationState::Uncertain(ClassificationReason::InteriorClipped)`.
   - Resolution defect yields `MeasurementStatus::InsufficientResolution`, mapped to `ClassificationState::Uncertain(ClassificationReason::InsufficientResolution)`.
   - Out-of-raster ROI triggers `RecognitionError::EmptyRoiIntersection` before sampling, mapping at the candidate ID boundary to `CandidateIdentityResult::Unresolved { reason: UnresolvedIdentityReason::BoundaryClipped, .. }`.

### 2.2 Work Breakdown
- **Files Modified:**
  - `src/recognition/geometry.rs`
  - `src/recognition/sampling.rs`
  - `src/recognition/mod.rs`
- **New Types / Functions:**
  - `resolve_bubble_geometry_core(...) -> Result<ResolvedBubbleGeometry>`
  - `resolve_candidate_id_geometry(layout: &CandidateIdLayout, w: u32, h: u32, config: &GeometryConfig) -> Result<ResolvedCandidateIdGeometry>`
  - `estimate_candidate_section_baseline(candidate_bubbles: &[&ResolvedBubbleGeometry], all_bubbles: &[&ResolvedBubbleGeometry], gray_image: &GrayImage, config: &SamplingConfig) -> Option<f64>`
  - `ResolvedCandidateIdGeometry`, `ResolvedDigitColumnGeometry`, `ResolvedDigitBubbleGeometry`
  - `CandidateIdMeasurement`, `DigitColumnMeasurement`
- **New Unit / Integration Tests:**
  - `tests/candidate_geometry_tests.rs`:
    - Test 6-column, 10-row coordinate grid alignment.
    - Test boundary clipping: annulus clipping is recoverable, interior clipping is marked `InteriorClipped`.
    - Test templates lacking candidate ID grid (`None`).
    - Test non-finite geometry rejection.
  - `tests/candidate_sampling_tests.rs`:
    - Test concentric sampling of all 60 bubbles.
    - Test neighbor exclusion across adjacent candidate bubbles ($\mu \le 1.60$).
    - Test baseline eligibility: clean grid yields valid median baseline.
    - Test baseline eligibility failure: smudged/clipped grid yields `None` (unreliable background, zero global fallback).

### 2.3 Phase 5A Acceptance Criteria
- [x] 60 candidate ID bubbles resolve to continuous subpixel centers and discrete `PixelRect` bounding boxes matching template coordinates.
- [x] No synthetic or fake `OptionLayout` instances are constructed.
- [x] Inner sampling loops execute with zero per-bubble heap allocations.
- [x] Neighbor masking excludes adjacent candidate bubble boundaries using established factor `1.60`.
- [x] Candidate baseline eligibility requires $\ge 3$ clean, unclipped bubbles. Zero unsafe global fallback.
- [x] Annulus clipped bubbles are confirmed recoverable when fallback or local samples succeed.
- [x] All existing M4 geometry and sampling tests pass without regression.

---

## 3. Phase 5B: Digit Column Classification & Identifier Decoding

### 3.1 Objectives
1. Classify the 10 digit options in each column using M4's `classify_bubble` and `ClassifierConfig` (`blank_threshold = 0.15`, `filled_threshold = 0.35`, `min_winning_margin = 0.15`).
2. Implement the deterministic column decision algorithm (`InterpretDigitColumn`) operating strictly on initial `ClassificationState` with precedence:
   - **Precedence 1 (Multiple Marks):** If two or more bubbles are classified as `ClassificationState::Filled`, emit `DigitColumnOutcome::Multiple`. Winning-margin demotion is prohibited from erasing confirmed multiple-mark evidence, and multiple marks must never be determined from raw fill thresholds alone.
   - **Precedence 2 (Filled + Uncertain):** If exactly 1 bubble is `Filled` and $\ge 1$ bubble is `Uncertain`, emit `DigitColumnOutcome::Uncertain`. Never decode a digit when another bubble in the column is uncertain.
   - **Precedence 3 (Zero Filled + Uncertain):** If 0 bubbles are `Filled` and $\ge 1$ bubble is `Uncertain`, emit `DigitColumnOutcome::Uncertain`.
   - **Precedence 4 (Single Clean Fill):** If exactly 1 bubble is `Filled` and remaining 9 are `Blank`, verify margin over runner-up $\Delta \ge 0.15$. If satisfied, emit `DigitColumnOutcome::Decoded`. If margin $< 0.15$, emit `DigitColumnOutcome::Uncertain(InsufficientMargin)`.
   - **Precedence 5 (All Blank):** If all 10 bubbles are `Blank`, emit `DigitColumnOutcome::Blank`.
   - **Defective / Clipped Measurement:** Bubbles with measurement defects (`InteriorClipped`, `InsufficientResolution`, `UnreliableBackground`) yield `ClassificationState::Uncertain`, producing `DigitColumnOutcome::Uncertain` under Precedence 2 or 3. Zero speculative `Invalid` outcome variants.
3. Assemble the 6 column outcomes into `DecodedCandidateId`:
   - `Complete { candidate_id, confidence, digits }`
   - `Partial { display_code, columns }` (e.g. `"00?271"`)
   - `Blank { display_code: "______" }`
4. Guarantee that candidate IDs are strictly strings with leading zeros preserved (never integers).

### 3.2 Work Breakdown
- **Files Created:**
  - `src/candidate/mod.rs`
  - `src/candidate/decoding.rs`
- **Files Modified:**
  - `src/lib.rs` (register `pub mod candidate;`)
  - `src/recognition/mod.rs`
- **New Types / Functions:**
  - `DigitColumnOutcome` (`Decoded`, `Blank`, `Multiple`, `Uncertain`)
  - `DecodedCandidateId` (`Complete`, `Partial`, `Blank`)
  - `decode_candidate_id(measurement: &CandidateIdMeasurement, config: &ClassifierConfig) -> DecodedCandidateId`
- **New Unit / Integration Tests:**
  - `tests/candidate_decoding_tests.rs`:
    - Clean 6-digit candidate IDs (`"004271"`, `"000000"`, `"999999"`).
    - Preserving leading zeros (`"000001"`).
    - Single blank column producing `Partial` (`"00?271"`).
    - Completely blank ID producing `Blank` (`"______"`).
    - Two filled marks producing `Multiple` (precedence test over margin demotion).
    - One filled + one uncertain (smudge/erasure) producing `Uncertain`.
    - Winning margin failure on single filled mark producing `Uncertain(InsufficientMargin)`.

### 3.3 Phase 5B Acceptance Criteria
- [x] Identifiers with leading zeros (e.g. `"004271"`) assemble with exact string length 6 and zero numeric truncation.
- [x] Conflicting multiple marks take precedence over margin demotions and are preserved as `Multiple`.
- [x] One filled plus one uncertain bubble strictly produces `Uncertain`.
- [x] Incomplete or defective grids emit `Partial` with explicit per-column diagnostic records.
- [x] All digit decoding logic is strictly deterministic and free of OpenCV dependencies.

---

## 4. Phase 5C: Candidate Mapping Domain, Parser & Resolver

### 4.1 Objectives
1. Add `csv = "1.3"` to `Cargo.toml`.
2. Implement RFC 4180-compliant candidate mapping CSV parser:
   - **Required Headers:** `candidate_id`, `roll_number`. Optional: `name`. Extra unknown headers safely ignored.
   - **Header Case-Sensitivity:** Case-insensitive duplicate headers (e.g. `candidate_id` and `Candidate_ID`) rejected.
   - **Missing Required Headers:** Rejected with `MappingError::MissingRequiredHeader`.
   - **Field Validation:** `candidate_id` validated against `^[0-9]{6}$`. `roll_number` validated non-empty, max 64 bytes. Empty name becomes `None`. Duplicate names permitted.
   - **Row & Syntax Edge Cases:** Empty trailing rows and whitespace-only rows safely ignored. Missing fields in a row trigger `MappingError::InvalidRecordLength`. Empty or header-only files trigger `MappingError::NoRecordsFound`.
   - **Duplicate Detection:** Duplicate `candidate_id` or `roll_number` rejected with fatal error identifying both line numbers (current line + original line).
3. Build in-memory lookup table `CandidateMapping` supporting $O(1)$ query by candidate ID.
4. Implement `resolve_candidate_identity`:
   - `Resolved`: ID found in mapping roster (`review_required: false`).
   - `DecodedOnly`: Clean ID decoded, but mapping omitted (`review_required: false`).
   - `UnknownCode`: Clean ID decoded, but absent from roster (`review_required: true`).
   - `Ambiguous` / `Unresolved`: Sheet decoding defective (`review_required: true`).

### 4.2 Work Breakdown
- **Files Created:**
  - `src/candidate/mapping.rs`
  - `src/candidate/error.rs`
- **Files Modified:**
  - `src/candidate/mod.rs`
  - `Cargo.toml` (add `csv = "1.3"`)
- **New Types / Functions:**
  - `CandidateRecord { candidate_id: String, roll_number: String, name: Option<String> }`
  - `CandidateMapping` (`from_file`, `from_reader`, `lookup`, `len`)
  - `CandidateIdentityResult` (`Resolved`, `DecodedOnly`, `UnknownCode`, `Ambiguous`, `Unresolved`)
  - `resolve_candidate_identity(decoded: &DecodedCandidateId, mapping: Option<&CandidateMapping>) -> CandidateIdentityResult`
- **New Unit / Integration Tests:**
  - `tests/candidate_mapping_tests.rs`:
    - Valid standard CSV parsing.
    - Quoted names with commas (`"Smith, Jr., Alice"`).
    - Windows CRLF and Excel UTF-8 BOM headers.
    - Rejection of duplicate `candidate_id` reporting both line numbers.
    - Rejection of duplicate `roll_number` reporting both line numbers.
    - Permitting duplicate student names with distinct IDs.
    - Rejection of non-numeric or non-6-digit IDs.
    - Rejection of missing required headers and case-insensitive duplicate headers.
    - Candidate lookup resolution (`Resolved`, `UnknownCode`, `DecodedOnly`, `Ambiguous`).

### 4.3 Phase 5C Acceptance Criteria
- [x] CSV parser handles standard RFC 4180 rosters with quotes, escapes, and CRLF endings via `csv` crate.
- [x] Duplicate IDs or roll numbers trigger actionable fatal errors identifying both line numbers before scan processing.
- [x] Clean decoded IDs match correctly against the mapping table.
- [x] Unmapped IDs produce `UnknownCode` and flag `review_required: true` without aborting.

---

## 5. Phase 5D: CLI Orchestration, Diagnostics, Overlay & E2E Verification

### 5.1 Objectives
1. Extend `omniscan process` CLI command with `--candidate-mapping <PATH>`.
2. Validate mapping file early in `pipeline.rs`, before image decoding.
3. Update `SheetRecognitionReport` to v2 schema (`"omniscan-recognition-report-v2"`):
   - Add `candidate_id_decoding: Option<DecodedCandidateId>` (optical result).
   - Add `candidate_identity: Option<CandidateIdentityResult>` (resolution result).
   - Maintain backward compatibility: existing v1 reports deserialize cleanly via Serde defaults (`#[serde(default, skip_serializing_if = "Option::is_none")]`).
   - Preserve existing 6-field `RecognitionStageTimings` telemetry without schema expansion (`geometry_resolution_us`, `sampling_and_features_us`, `classification_us`, `aggregation_us`, `overlay_rendering_us`, `total_recognition_us`). Granular candidate measurements (`candidate_baseline_estimation_us`, `candidate_decoding_us`, `mapping_ingestion_us`) are isolated strictly to dedicated benchmark targets (`benches/recognition_benchmark.rs`).
4. Extend `render_debug_overlay` (`overlay.png`) to render color-coded circles and digit labels for all 60 candidate ID bubbles.
5. Author comprehensive integration test suite `tests/cli_process_m5_tests.rs`.
6. Run benchmark tests against coherent median targets ($\le 35\text{ ms}$ core, $\le 20\text{ ms}$ overlay, $\le 55\text{ ms}$ total).
7. Verify all repository quality gates pass cleanly.

### 5.2 Work Breakdown
- **Files Modified:**
  - `src/cli.rs`
  - `src/main.rs`
  - `src/recognition/diagnostics.rs`
  - `src/imaging/overlay.rs`
  - `src/imaging/alignment/pipeline.rs`
- **New Integration Test Suite:**
  - `tests/cli_process_m5_tests.rs`:
    - `test_01_process_help_displays_candidate_mapping_flag`
    - `test_02_e2e_decode_and_resolve_with_mapping`
    - `test_03_e2e_decode_only_without_mapping`
    - `test_04_unknown_candidate_code_flags_review_required`
    - `test_05_ambiguous_candidate_marks_flag_review_required`
    - `test_06_unresolved_blank_id_flags_review_required`
    - `test_07_fatal_error_on_missing_mapping_file`
    - `test_08_fatal_error_on_duplicate_mapping_file`
    - `test_09_fatal_error_when_mapping_supplied_to_template_without_id`
    - `test_10_overlay_visual_validation_contains_candidate_annotations`
    - `test_11_backward_compatibility_v1_report_fixture_deserialization`
    - `test_12_m4_question_recognition_preserves_accuracy`

### 5.3 Phase 5D Acceptance Criteria
- [x] All 12 end-to-end integration tests in `tests/cli_process_m5_tests.rs` pass cleanly.
- [x] Early validation catches mapping errors before scan decoding.
- [x] `results.json` includes both `candidate_id_decoding` and `candidate_identity`.
- [x] Existing 6-field `RecognitionStageTimings` public telemetry preserved unchanged; candidate sub-stage measurements isolated to benchmarks.
- [x] Existing v1 JSON report fixture deserializes cleanly into updated Rust structs.
- [x] `overlay.png` contains green, grey, orange, and red annotations on candidate ID bubbles.
- [x] Non-fatal recognition conditions exit with code `0`.
- [x] Fatal configuration errors exit with non-zero code.
- [x] All existing M1, M2, M3, and M4 test suites (250+ tests) pass without regression.
- [x] All quality gates pass (`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --release`, `git diff --check`).

---

## 6. Testing Gates & Milestone Completion Checklist

### 6.1 Non-Negotiable Quality Gates
Every phase must pass the five repository quality gates before being declared complete:
1. `cargo fmt --manifest-path omniscan/Cargo.toml --all -- --check`
2. `cargo clippy --manifest-path omniscan/Cargo.toml --all-targets --all-features -- -D warnings`
3. `cargo test --manifest-path omniscan/Cargo.toml --all-targets`
4. `cargo test --manifest-path omniscan/Cargo.toml --release`
5. `git -C omniscan diff --check`

### 6.2 Milestone M5 Completion Checklist
- [x] **Phase 5A Done:** Candidate ID geometry resolved and measured with neighbor masking and baseline eligibility.
- [x] **Phase 5B Done:** Column-level classification with multiple-mark precedence and length-6 string assembly.
- [x] **Phase 5C Done:** RFC 4180 CSV parser, uniqueness validator, and candidate resolver.
- [x] **Phase 5D Done:** CLI `--candidate-mapping` flag, v2 schema report telemetry (candidate decoding and identity fields), and `overlay.png` visualization.
- [x] **No Guessing Invariant:** Unresolved, ambiguous, or blank candidate marks are never defaulted to zero.
- [x] **Leading Zero Invariant:** `"004271"` is preserved as a string across all data structures.
- [x] **Precedence Invariant:** Multiple confident marks are never demoted into a single uncertain mark.
- [x] **Regression Invariant:** All 250+ existing tests across M1-M4 pass without regression.
- [x] **Documentation Invariant:** No false claims of real-world dataset validation; limitations explicitly stated.
