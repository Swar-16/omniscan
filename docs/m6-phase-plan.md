# OMNISCAN M6 — Phase Implementation Plan
## Answer-Key Management and Evaluation (Refined & Frozen Execution Plan)

---

## 1. Executive Roadmap & Phasing Strategy

Milestone M6 introduces the assessment evaluation layer to OMNISCAN, transforming raw optical response classifications (M4) and candidate identification records (M5) into graded, auditable examination results.

To maintain architectural rigor, minimize regressions, and enable granular review, M6 is decomposed into **four independently implementable, fully testable phases**:

```mermaid
flowchart LR
    Phase6A["Phase 6A<br><b>Domain Model &<br>Template Validation</b>"] --> Phase6B["Phase 6B<br><b>JSON & CSV<br>Ingestion Engine</b>"]
    Phase6B --> Phase6C["Phase 6C<br><b>Evaluation Engine &<br>Scoring Rules</b>"]
    Phase6C --> Phase6D["Phase 6D<br><b>CLI Orchestration &<br>E2E Verification</b>"]
```

- **Phase 6A: Answer-Key Domain Model & Template Validation**
  Establishes the core data structures (`AnswerKey`, `AnswerKeyQuestion`, `MarkingRule`, `Score`), programmatic builder API, pure-integer decimal parser, and semantic validation against canonical sheet templates (`Template`).
- **Phase 6B: JSON & CSV Ingestion Engine**
  Implements multi-format parsers for versioned JSON and RFC 4180 CSV answer keys with line-number-aware duplicate detection and delimited option parsing (semicolon and quoted comma).
- **Phase 6C: Assessment Evaluation Engine & Scoring Rules**
  Implements the deterministic evaluation state machine, all four multi-select partial credit algorithms, fixed-point score aggregation, and ambiguity-preserving transitions.
- **Phase 6D: CLI Orchestration, Diagnostics, Offline Evaluation & E2E Verification**
  Integrates `--answer-key` into `omniscan process`, implements standalone `omniscan evaluate`, generates v1 evaluation reports, and enforces quality gates across the entire system.

---

## 2. Phase 6A: Answer-Key Domain Model & Template Validation

### 2.1 Objectives
1. Define the internal, format-independent answer-key representation in a new pure Rust module: `crate::evaluation`.
2. Implement fixed-point arithmetic `Score` (scaled by 1,000 millimarks) with pure-integer ASCII decimal parsing, bypassing floating-point conversions and enforcing strict 3-decimal precision limits.
3. Establish the `MarkingRule` domain model supporting standard positive, negative, blank, multiple, and multi-select partial credit configurations.
4. Implement semantic cross-validation of an `AnswerKey` against a validated `Template`, verifying question ID existence, option label validity, non-empty option sets, choice-count bounds, and single-choice uniqueness.
5. Provide a programmatic builder `AnswerKeyBuilder` for in-memory synthesis and unit testing without disk I/O.

### 2.2 Work Breakdown
- **Files Created:**
  - `src/evaluation/mod.rs`
  - `src/evaluation/answer_key.rs`
  - `src/evaluation/validation.rs`
  - `src/evaluation/error.rs`
- **Files Modified:**
  - `src/lib.rs` (register `pub mod evaluation;`)
  - `src/error.rs` (implement `From<EvaluationError> for OmniscanError`)
- **New Types & Public APIs:**
  - `Score` (private `i64` millimarks, checked constructor `try_from_millimarks`, pure integer `parse_ascii_decimal`, safe `to_decimal_string`, arithmetic operators, `checked_add`, `checked_sub`)
  - `ScoreError` (`OutOfRange`)
  - `ScoreParseError` (`Empty`, `InvalidDigit`, `ExcessPrecision`, `Overflow`)
  - `PartialCreditPolicy` (`AllOrNothing`, `ProportionalStrict`, `ProportionalWithPenalty`, `DiscretePerOption`)
  - `MarkingRule` (`correct`, `incorrect`, `unattempted`, `ambiguous`, `multiple`, `partial_credit_policy`)
  - `AnswerKeyQuestion` (`question_id`, `correct_options`, `marking_rule`, `explanation`)
  - `AnswerKey` (`schema_version`, `key_id`, `template_id`, `name`, `description`, `default_marking`, `questions`)
  - `AnswerKeyBuilder` (fluent builder for programmatic construction)
  - `ValidationOptions` (`require_all_questions: bool`, `strict_template_id: bool`, `allow_alternative_keys: bool`)
  - `validate_answer_key_against_template(key: &AnswerKey, template: &Template, options: &ValidationOptions) -> Result<(), EvaluationError>`
  - `EvaluationError` (strongly typed error enum)
- **New Unit & Integration Tests:**
  - `tests/answer_key_domain_tests.rs`:
    - Pure integer decimal parsing: `"4"`, `"4.0"`, `"-1.25"`, `"0.333"`.
    - Precision rejection rule: `Score::parse_ascii_decimal("4.1255")` triggers `ExcessPrecision`.
    - Checked construction & range bounds: `Score::try_from_millimarks` strictly enforces $[-10^{11}, +10^{11}]$ millimarks.
    - Overflow protection: `checked_add` and `checked_sub` guard against overflow outside $[-10^{11}, +10^{11}]$ millimarks.
    - Safe negative formatting: `to_decimal_string` formats negative numbers without signs in fractional components.
    - `MarkingRule` construction and default presets (standard +1/0, negative +4/-1, JEE step).
    - `AnswerKeyBuilder` programmatic assembly.
  - `tests/answer_key_validation_tests.rs`:
    - Valid key matching template passes validation.
    - Rejection of unknown `question_id` not present in template.
    - Rejection of unknown option label on valid question (e.g. option 'E' on A-D question).
    - Rejection of empty correct options array.
    - Rejection of duplicate correct options in question key (e.g. `["A", "A"]`).
    - Rejection of multiple correct options on `QuestionType::SingleChoice` under strict validation.
    - Rejection of template ID mismatch between answer key and template.
    - Rejection of incomplete answer key under strict mode vs acceptance under partial mode.

### 2.3 Phase 6A Acceptance Criteria
- [ ] `Score` provides exact millimark precision with zero IEEE 754 floating-point drift across $1,000+$ summations.
- [ ] Decimal parsing in `Score` operates purely on integer arithmetic, rejecting $>3$ decimal digits without silent rounding.
- [ ] Answer-key domain model is completely independent of JSON or CSV serialization crates.
- [ ] Semantic validation detects and rejects template mismatches, missing questions, and invalid option labels with actionable error messages.
- [ ] All code is 100% safe Rust with zero OpenCV dependencies.
- [ ] All existing M1–M5 tests pass without regression.

### 2.4 Explicit Non-Goals
- No file parsing (JSON/CSV) in Phase 6A (deferred to Phase 6B).
- No evaluation against recognized responses (deferred to Phase 6C).
- No CLI changes (deferred to Phase 6D).

---

## 3. Phase 6B: JSON & CSV Ingestion Engine

### 3.1 Objectives
1. Implement canonical decimal-string `Serialize` and `Deserialize` for `Score` (e.g. `"4.000"`, `"-1.000"`), strictly utilizing `Score::parse_ascii_decimal` on deserialization and rejecting raw numeric JSON floats.
2. Implement RFC 4180-compliant CSV ingestion for answer keys using the existing `csv` crate.
3. Implement schema-versioned JSON ingestion for answer keys using `serde` and `serde_json`.
4. Support flexible option delimiters in CSV: semicolon (`A;C`) and quoted comma (`"A,C"`).
5. Enforce strict line-number-aware duplicate detection on `question_id` in CSV, reporting both current and original line numbers.
6. Provide automatic whitespace trimming, empty token rejection (`A;;C`), and duplicate option rejection (`"A,B,A"`).
7. Guarantee atomic parsing: on syntax or schema errors, no partial answer key is constructed.

### 3.2 Work Breakdown
- **Files Created:**
  - `src/evaluation/ingestion.rs`
- **Files Modified:**
  - `src/evaluation/mod.rs` (re-export ingestion functions)
  - `src/evaluation/answer_key.rs` (add `Score` Serde `Serialize`/`Deserialize` implementations, add `from_json_str`, `from_json_file`, `from_csv_str`, `from_csv_file`)
- **New Types & Public APIs:**
  - `Score: Serialize, Deserialize` (canonical decimal strings: `"4.000"`, `"-1.000"`, `"0.250"`)
  - `AnswerKey::from_json_str(json: &str) -> Result<AnswerKey, EvaluationError>`
  - `AnswerKey::from_json_file<P: AsRef<Path>>(path: P) -> Result<AnswerKey, EvaluationError>`
  - `AnswerKey::from_csv_reader<R: Read>(reader: R) -> Result<AnswerKey, EvaluationError>`
  - `AnswerKey::from_csv_file<P: AsRef<Path>>(path: P) -> Result<AnswerKey, EvaluationError>`
  - `AnswerKeyFormat` (`Json`, `Csv`)
  - `AnswerKey::from_file_auto<P: AsRef<Path>>(path: P) -> Result<AnswerKey, EvaluationError>` (auto-detects extension)
- **New Unit & Integration Tests:**
  - `tests/answer_key_ingestion_tests.rs`:
    - `Score` JSON decimal-string serialization (`"4.000"`, `"-1.000"`).
    - `Score` JSON deserialization via pure-integer ASCII parser.
    - `Score` JSON rejection of raw float numbers (e.g. `4.0`) and non-string or excess-precision inputs.
    - Valid standard JSON ingestion roundtrip.
    - JSON rejection of unsupported schema version.
    - JSON rejection of missing required fields (`key_id`, `template_id`, `questions`).
    - Valid standard CSV ingestion with single-choice questions.
    - CSV multi-select parsing with semicolon delimiter (`"A;C"`).
    - CSV multi-select parsing with quoted comma delimiter (`"A,C"`).
    - CSV rejection of empty option tokens (e.g. `A;;C`).
    - CSV rejection of duplicate option tokens within question (e.g. `"A,B,A"`).
    - CSV rejection of duplicate `question_id` reporting both line numbers.
    - CSV rejection of missing required headers (`question_id`, `correct_options`).
    - CSV tolerance for Windows CRLF line endings and Excel UTF-8 BOM headers.
    - CSV handling of optional per-question marks columns.
    - Auto-detection of file format based on extension (`.json` vs `.csv`).

### 3.3 Phase 6B Acceptance Criteria
- [ ] JSON parser enforces `schema_version = 1` and produces validated `AnswerKey`.
- [ ] CSV parser handles standard RFC 4180 rosters with quotes, escapes, and CRLF endings.
- [ ] Duplicate question IDs in CSV trigger fatal errors identifying both line numbers before execution.
- [ ] Whitespace around question IDs and option labels is cleanly trimmed.
- [ ] Ingestion logic contains zero OpenCV dependencies.

### 3.4 Explicit Non-Goals
- No grading against student responses (deferred to Phase 6C).
- No CLI argument wiring (deferred to Phase 6D).

---

## 4. Phase 6C: Assessment Evaluation Engine & Scoring Rules

### 4.1 Objectives
1. Implement the deterministic evaluation core mapping `SheetResponse` + `AnswerKey` $\to$ `AssessmentEvaluation`.
2. Implement per-question status transitions distinguishing `Correct`, `PartiallyCorrect`, `Incorrect`, `Unattempted`, `MultipleMarks`, `Ambiguous`, `MissingResponse`, and `Unkeyed`.
3. Enforce the strict uncertainty invariant: ambiguous recognition responses must never be silently guessed, coerced to blank, or penalized as incorrect without flagging `review_required = true` and preserving the original M4 `AmbiguityReason`.
4. Implement all four multi-select partial credit policies (`AllOrNothing`, `ProportionalStrict`, `ProportionalWithPenalty`, `DiscretePerOption`) with deterministic integer arithmetic and nearest-millimark rounding (ties away from zero: `(A + B / 2) / B` for $A \ge 0$, `(A - B / 2) / B` for $A < 0$).
5. Explicitly guard `ProportionalWithPenalty` against division by zero when $N_{\text{total\_incorrect}} = 0$ ($P_{\text{penalty}} = 0$).
6. Calculate aggregate assessment statistics (total questions, counts by category, total awarded marks, maximum possible marks, percentage, and `AssessmentOutcome` representing evaluation completion/review status).
7. Support binding optional candidate identity data (`CandidateIdentityResult`) into the evaluation report without making it an evaluation prerequisite.

### 4.2 Work Breakdown
- **Files Created:**
  - `src/evaluation/engine.rs`
  - `src/evaluation/results.rs`
- **Files Modified:**
  - `src/evaluation/mod.rs` (re-export evaluation engine and result types)
- **New Types & Public APIs:**
  - `EvaluationStatus` (`Correct`, `PartiallyCorrect`, `Incorrect`, `Unattempted`, `MultipleMarks`, `Ambiguous`, `MissingResponse`, `Unkeyed`)
  - `AssessmentOutcome` (`Completed`, `ReviewRequired`)
  - `QuestionEvaluation` (per-question evaluated record)
  - `AssessmentEvaluation` (aggregate summary and collection of question evaluations)
  - `evaluate_sheet_responses(responses: &SheetResponse, key: &AnswerKey, candidate: Option<&CandidateIdentityResult>) -> Result<AssessmentEvaluation, EvaluationError>`
  - `evaluate_single_response(response: &QuestionResponse, key: Option<&AnswerKeyQuestion>, default_rule: &MarkingRule) -> QuestionEvaluation`
- **New Unit & Integration Tests:**
  - `tests/evaluation_engine_tests.rs`:
    - SingleChoice: correct response awards $M_{\text{correct}}$, incorrect awards $M_{\text{incorrect}}$.
    - SingleChoice: unattempted (`Blank`) awards $M_{\text{unattempted}}$ and review is false.
    - SingleChoice: multiple marks (`Multiple`) awards $M_{\text{multiple}}$ and review is false (definitive grading outcome).
    - SingleChoice: ambiguous mark (`Ambiguous`) awards $M_{\text{ambiguous}}$, flags `review_required = true`, and preserves M4 `AmbiguityReason`.
    - Question missing from recognition triggers `MissingResponse`, awards 0, and flags review.
    - Question missing from key in partial mode triggers `Unkeyed`, awards 0, and flags review.
    - MultipleSelect AllOrNothing: exact match awards full marks; partial match awards incorrect mark.
    - MultipleSelect ProportionalStrict: clean subset awards proportional credit; wrong option triggers full penalty.
    - MultipleSelect ProportionalWithPenalty: false positive deductions calculated accurately according to formula.
    - MultipleSelect DiscretePerOption: JEE integer step calculation (+1 per correct, penalty on wrong).
    - Partial credit rounding contract tests:
      - Exact integer division ($3000 \times 2 / 3 = 2000$).
      - Non-integral integer division ($4000 \times 1 / 3 = 1333$).
      - Half-millimark ties rounding away from zero ($+0.5 \to +1$, $-0.5 \to -1$).
      - Zero incorrect options division guard ($N_{\text{total\_incorrect}} = 0 \implies P_{\text{penalty}} = 0$, no division by zero).
      - Score bounds clamping to $[M_{\text{incorrect}}, M_{\text{correct}}]$.
    - Aggregate calculations: verify sum of question marks matches `total_awarded_marks`, and percentage is exact.
    - Completion semantics: verify `AssessmentOutcome::Completed` when no review is required and `AssessmentOutcome::ReviewRequired` when ambiguities or missing responses exist.
    - Integration with candidate identity: `Resolved`, `DecodedOnly`, `UnknownCode`, `Ambiguous`, `Unresolved`, and `None` candidate results bind correctly.

### 4.3 Phase 6C Acceptance Criteria
- [ ] Ambiguous responses strictly preserve `EvaluationStatus::Ambiguous` with `review_required = true`, preserving the original M4 optical ambiguity reason.
- [ ] Missing recognition responses strictly map to `MissingResponse` and flag `review_required = true`.
- [ ] Multiple marks on single-choice questions are definitively graded with penalty without triggering review.
- [ ] Multi-select partial credit calculates deterministically according to the configured policy with ties rounded away from zero.
- [ ] Division-by-zero is strictly prevented when all options on a multi-select question are correct ($N_{\text{total\_incorrect}} = 0$).
- [ ] Aggregate score exactly equals the sum of per-question awarded marks with zero fixed-point drift.
- [ ] Maximum score denominator reflects the sum of $M_{\text{correct}}$ for all keyed questions.
- [ ] Evaluation executes independently of candidate identity availability.
- [ ] Evaluation engine executes in $\le 50\ \mu\text{s}$ for a 100-question sheet.

### 4.4 Explicit Non-Goals
- No CLI parsing or file output writing (deferred to Phase 6D).

---

## 5. Phase 6D: CLI Orchestration, Diagnostics, Offline Evaluation & E2E Verification

### 5.1 Objectives
1. Extend `omniscan process` with optional `--answer-key <PATH>` (`-a`) flag.
2. Implement early answer-key validation in `pipeline.rs`: parse key and validate against template before image decoding.
3. Add answer key file to `paths_conflict` collision protection to prevent accidental overwrite.
4. Implement standalone `omniscan evaluate` command:
   $$\text{omniscan evaluate } <\text{RESULTS\_JSON}> \text{ -a } <\text{KEY\_PATH}> \text{ [-t } <\text{TEMPLATE}>] \text{ [-o } <\text{OUT\_JSON}>]$$
5. Emit standardized evaluation report schema (`omniscan-evaluation-report-v1`) as standalone `evaluation.json` and optionally embedded in `results.json`.
6. Display formatted evaluation score and category counts in the CLI console terminal summary.
7. Author comprehensive end-to-end integration test suite `tests/cli_evaluation_m6_tests.rs`.
8. Verify all 5 repository quality gates pass cleanly across debug and release profiles.

### 5.2 Work Breakdown
- **Files Modified:**
  - `src/cli.rs` (ensure `-a, --answer-key` on `Process`, update `Evaluate` command args)
  - `src/main.rs` (wire evaluation into `process_command`, implement `evaluate_command`, print terminal summary)
  - `src/imaging/alignment/pipeline.rs` (early answer-key validation in Step 2c, collision protection, execute evaluation, write `evaluation.json`)
  - `src/recognition/diagnostics.rs` (embed optional `evaluation: Option<AssessmentEvaluation>` in `SheetRecognitionReport`)
- **New Integration Test Suite:**
  - `tests/cli_evaluation_m6_tests.rs`:
    - `test_01_process_help_displays_answer_key_flag`
    - `test_02_e2e_process_with_json_answer_key_evaluates_correctly`
    - `test_03_e2e_process_with_csv_answer_key_evaluates_correctly`
    - `test_04_e2e_process_without_answer_key_preserves_pure_recognition`
    - `test_05_fatal_error_on_missing_answer_key_file`
    - `test_06_fatal_error_on_corrupted_or_duplicate_answer_key_csv`
    - `test_07_fatal_error_on_answer_key_template_mismatch`
    - `test_08_early_validation_reports_answer_key_error_before_image_decode`
    - `test_09_answer_key_file_is_protected_against_overwrite`
    - `test_10_standalone_evaluate_command_evaluates_results_json_offline`
    - `test_11_standalone_evaluate_command_with_candidate_identity`
    - `test_12_regression_m4_m5_telemetry_and_overlays_remain_intact`

### 5.3 Phase 6D Acceptance Criteria
- [ ] All 12 end-to-end integration tests in `tests/cli_evaluation_m6_tests.rs` pass cleanly.
- [ ] Early answer-key validation catches key errors prior to scan image decoding.
- [ ] Answer-key files are strictly protected against output overwrite collision.
- [ ] Standalone `omniscan evaluate` evaluates a pre-existing `results.json` in $< 1\text{ ms}$ without OpenCV.
- [ ] Existing M4 question recognition and M5 candidate identification behavior and tests remain 100% backward compatible with zero regressions.
- [ ] All 5 repository quality gates pass cleanly.

---

## 6. Testing Gates & Milestone Completion Checklist

### 6.1 Non-Negotiable Quality Gates
Every phase must pass the five repository quality gates before being declared complete:
1. `cargo fmt --manifest-path omniscan/Cargo.toml --all -- --check`
2. `cargo clippy --manifest-path omniscan/Cargo.toml --all-targets --all-features -- -D warnings`
3. `cargo test --manifest-path omniscan/Cargo.toml --all-targets`
4. `cargo test --manifest-path omniscan/Cargo.toml --release`
5. `git -C omniscan diff --check`

### 6.2 Milestone M6 Completion Checklist
- [ ] **Phase 6A Done:** AnswerKey domain types, pure-integer decimal parser, fixed-point Score arithmetic, and template cross-validation.
- [ ] **Phase 6B Done:** Versioned JSON and RFC 4180 CSV answer-key ingestion with line-aware duplicate detection and delimiter support.
- [ ] **Phase 6C Done:** Evaluation state machine, all 4 multi-select partial credit policies, ambiguity preservation, and aggregate metrics.
- [ ] **Phase 6D Done:** CLI `--answer-key` flag, offline `omniscan evaluate` command, and E2E verification.
- [ ] **Float Precision Invariant:** All score calculations and string parsing utilize fixed-point `Score` without floating-point conversion.
- [ ] **Uncertainty Invariant:** Ambiguous responses are never coerced to blank or incorrect without flagging `review_required = true` and preserving the original M4 reason.
- [ ] **Decoupling Invariant:** Candidate identity is never a hard prerequisite for assessment grading.
- [ ] **Pre-Decode Invariant:** Answer-key validation errors are reported before image decoding begins.
- [ ] **Regression Invariant:** All existing M1–M5 tests (460+ tests) pass without regression.
- [ ] **Pure Rust Invariant:** Evaluation domain and scoring contain zero OpenCV dependencies.
