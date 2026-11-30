# OMNISCAN M6 — Architecture and Algorithm Design
## Answer-Key Management and Evaluation (Refined Technical Specification & Contract Freeze)

---

## 1. Executive Summary

Milestone M6 introduces the **Assessment Evaluation Layer** to OMNISCAN. Building upon perspective rectification (M3), boundary-immune optical mark measurement and classification (M4), and candidate identification and roster reconciliation (M5), M6 provides the authoritative capability to:

1. Ingest, parse, and validate assessment answer keys from both **JSON** and **RFC 4180 CSV** formats.
2. Provide a strongly-typed, format-independent in-memory answer-key representation (`AnswerKey`, `AnswerKeyQuestion`, `MarkingRule`) capable of programmatic, manual, or file-based instantiation.
3. Enforce exact fixed-point decimal arithmetic (`Score`) using signed 64-bit millimarks ($10^{-3}$ resolution), bypassing floating-point conversions during configuration parsing, marking calculation, and summation.
4. Validate answer keys strictly against canonical sheet templates (`Template`), detecting unknown questions, invalid options, choice-count discrepancies, duplicate keys, and question-type incompatibilities prior to execution.
5. Execute configurable, mathematically deterministic marking policies, including correct awards, negative marking penalties, unattempted handling, and multi-select partial credit.
6. Consume existing M4 recognition responses (`QuestionResponse`, `ResponseStatus`, `ResponseState`) without modifying bubble classification or coupling the evaluation engine to image processing or OpenCV.
7. Evaluate optical responses against expected answers under strict uncertainty-preserving semantics: ambiguous marks and multiple conflicting marks on single-choice questions are never guessed or coerced to blank.
8. Compute per-question evaluation breakdowns and comprehensive aggregate assessment metrics (total score, percentages, accuracy counts, review flags) while strictly preserving original M4 optical ambiguity causes.
9. Decouple candidate administrative identity from evaluation: sheets with unresolved, ambiguous, or absent candidate identifiers remain fully evaluable, while resolved identities bind cleanly into unified assessment reports.
10. Deliver seamless dual-mode CLI integration:
    - **Embedded Mode:** `omniscan process <IMAGE> -t <TEMPLATE> [-m <ROSTER>] -a <KEY>` grades scans directly during sheet processing.
    - **Standalone / Offline Mode:** `omniscan evaluate <RESULTS_JSON> -a <KEY> [-t <TEMPLATE>]` evaluates or regrades pre-recognized response sets without requiring the original scan raster or invoking OpenCV.

### 1.1 The Mathematical Evaluation Model
The core evaluation operation is a pure, deterministic mapping:

$$\mathcal{E}: \mathcal{R}_{\text{sheet}} \times \mathcal{K}_{\text{answer\_key}} \times \mathcal{M}_{\text{rules}} \longrightarrow \mathcal{S}_{\text{evaluation}}$$

Where:
- $\mathcal{R}_{\text{sheet}}$ is the optical recognition response set from M4, containing ordered $\langle q_i, \text{status}_i, \text{options}_i, \text{confidence}_i \rangle$.
- $\mathcal{K}_{\text{answer\_key}}$ is the validated answer key containing $\langle q_i, \text{correct\_options}_i \rangle$.
- $\mathcal{M}_{\text{rules}}$ is the hierarchical marking rule policy containing base awards, penalties, and partial credit formulas.
- $\mathcal{S}_{\text{evaluation}}$ is the structured assessment evaluation containing per-question marks, status transitions, review flags, and aggregate metrics.

---

## 2. Existing Architecture Assessment & Baseline

### 2.1 Codebase Inspection & Verification
Inspection of the existing OMNISCAN implementation confirms the following contracts:

| Module / Area | File Location | Existing Capability | M6 Role & Interaction |
| :--- | :--- | :--- | :--- |
| **Template Domain** | [`src/layout/mod.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/layout/mod.rs) | Normalized `Template`, `QuestionLayout`, `OptionLayout`, `QuestionType` (SingleChoice, MultipleSelect). | Target for semantic validation. Answer keys must match question IDs, option labels, and question types. |
| **Response Aggregation** | [`src/recognition/aggregation.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/aggregation.rs) | `SheetResponse`, `QuestionResponse`, `ResponseStatus` (Selected, Blank, Multiple, Ambiguous), `ResponseState`. | Primary input payload to the evaluation engine. Evaluator reads recognized choices directly. |
| **Candidate Identity** | [`src/candidate/mapping.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/candidate/mapping.rs) | `CandidateIdentityResult` (Resolved, DecodedOnly, UnknownCode, Ambiguous, Unresolved). | Attached to the final evaluation report. Evaluation logic remains independent of candidate lookup. |
| **Pipeline Orchestration** | [`src/imaging/alignment/pipeline.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/imaging/alignment/pipeline.rs) | `execute_process_command`, early validation, artifact writing. | Extended to parse and validate answer key early, run evaluation after M4/M5, and emit results. |
| **Diagnostics & Telemetry** | [`src/recognition/diagnostics.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/diagnostics.rs) | `SheetRecognitionReport` (v2 schema), `RecognitionStageTimings`. | Maintained for pure recognition; evaluation produces a dedicated `AssessmentEvaluation` record. |
| **CLI Dispatcher** | [`src/cli.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/cli.rs), [`src/main.rs`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/main.rs) | `Commands::Process` (has `-a, --answer-key`), `Commands::Evaluate` (stubbed). | Wire CLI arguments to pipeline and implement offline `Commands::Evaluate`. |

### 2.2 Preserved Architectural Principles
1. **Zero OpenCV in Evaluation Domain:** The evaluation engine must be implemented in 100% pure, safe Rust. No OpenCV types, image buffers, or native bindings may leak into answer-key parsing, validation, or grading logic.
2. **Deterministic & Explainable Evaluation:** Given identical sheet responses and answer key, scoring output must be bit-for-bit reproducible across all platforms.
3. **Never Guess or Coerce:** Ambiguous or multiple-marked responses must never be silently converted into blank or wrong without explicit status tracking and review flags.
4. **Local-First & File-Based:** The evaluation engine operates strictly on local JSON and CSV files. No network calls, cloud endpoints, or external databases are introduced.

---

## 3. M6 Scope and Non-Goals

### 3.1 In-Scope Deliverables
1. **Answer-Key Domain Types:** Strongly-typed representation supporting metadata, question bindings, correct options, and per-question marking overrides.
2. **Fixed-Point Score Engine:** Pure integer decimal parser and exact millimark arithmetic (`Score`) eliminating IEEE 754 float drift.
3. **Multi-Format Ingestion:**
   - RFC 4180 CSV parser with line-number-aware duplicate detection, whitespace trimming, and multi-option delimiters (semicolon and comma).
   - Versioned JSON parser (`schema_version = 1`) validating required fields, option arrays, and marking configuration.
   - Programmatic / manual builder API (`AnswerKeyBuilder`) for in-memory synthesis.
4. **Template Validation Engine:** Fail-fast cross-validation against `Template` checking question ID existence, option label validity, option counts, and single-choice vs. multiple-select consistency.
5. **Configurable Marking System:** Standard baseline correct/incorrect/blank marks and four multi-select partial credit policies.
6. **Evaluation Core:** Deterministic state machine comparing `QuestionResponse` with `AnswerKeyQuestion`, computing per-question and aggregate outcomes.
7. **Candidate Identity Binding:** Optional association of student demographic data (`CandidateIdentityResult`) with the evaluation summary without creating a hard dependency.
8. **CLI Integration:**
   - Active integration in `omniscan process` via `--answer-key` (`-a`).
   - Implementation of standalone `omniscan evaluate` for offline JSON evaluation.
9. **Structured Reporting:** Standardized JSON serialization for evaluation results (`omniscan-evaluation-report-v1`) and optional embedding in processing output.

### 3.2 Explicit Non-Goals (Scope Boundaries)
- **NO PDF Report Generation:** PDF export and printable scorecards belong to M7/M8.
- **NO PostgreSQL / Database Integration:** The academic CLI remains file-based. Database persistence is deferred to the future multi-user platform.
- **NO Machine Learning / AI Grading:** Evaluation is strictly deterministic and rules-based.
- **NO Graphical User Interface (GUI):** All operations are controlled via CLI and machine-readable JSON/CSV.
- **NO Cloud or Network Telemetry:** Operates air-gapped on the local workstation.
- **NO Modification to M4 Bubble Classification:** Evaluator consumes M4 output as an immutable upstream contract.

---

## 4. Domain Model Design

The evaluation domain is housed in a dedicated module `crate::evaluation`, completely separated from image recognition.

```mermaid
classDiagram
    class AnswerKey {
        +u32 schema_version
        +String key_id
        +String template_id
        +Option~String~ name
        +Option~String~ description
        +MarkingRule default_marking
        +Vec~AnswerKeyQuestion~ questions
        +get_question(id) Option~AnswerKeyQuestion~
        +validate_against_template(template, options) Result
    }

    class AnswerKeyQuestion {
        +String question_id
        +Vec~String~ correct_options
        +Option~MarkingRule~ marking_rule
        +Option~String~ explanation
    }

    class MarkingRule {
        +Score correct
        +Score incorrect
        +Score unattempted
        +Score ambiguous
        +Score multiple
        +PartialCreditPolicy partial_credit_policy
    }

    class Score {
        -i64 millimarks
        +try_from_millimarks(m) Result~Score, ScoreError~
        +millimarks() i64
        +parse_ascii_decimal(s) Result~Score, ScoreParseError~
        +to_decimal_string() String
        +checked_add(rhs) Option~Score~
        +checked_sub(rhs) Option~Score~
    }

    class PartialCreditPolicy {
        <<enumeration>>
        AllOrNothing
        ProportionalStrict
        ProportionalWithPenalty
        DiscretePerOption
    }

    AnswerKey "1" *-- "many" AnswerKeyQuestion
    AnswerKey "1" *-- "1" MarkingRule
    AnswerKeyQuestion "1" *-- "0..1" MarkingRule
    MarkingRule "1" *-- "1" PartialCreditPolicy
    MarkingRule "1" *-- "many" Score
```

### 4.1 Fixed-Point Representation (`Score`)
To eliminate IEEE 754 floating-point inaccuracies ($0.1 + 0.2 \neq 0.3$), scores are stored internally as signed 64-bit integers scaled by $1000$ (millimarks).

$$\text{Score} = \text{millimarks} \quad \text{where } 1.000\text{ point} = 1000\text{ millimarks}$$

#### Invariants & Construction Rules
1. **Private Representation:** The inner `i64` field is strictly private to prevent unvalidated construction or bypass of domain invariants.
2. **Supported Value Range:** Millimarks are strictly clamped and bounded within $[-100\_000\_000\_000, +100\_000\_000\_000]$ ($-100$ million to $+100$ million points).
3. **Checked Construction:** `Score::try_from_millimarks(i64) -> Result<Score, ScoreError>` validates the range invariant and rejects any value outside the supported bounds with `ScoreError::OutOfRange`. The only public non-checked constructor is `Score::ZERO` (or internal crate-scoped `Score::from_millimarks_unchecked`).
4. **Checked Arithmetic & Range Preservation:** Additions and subtractions enforce range preservation and checked arithmetic (`checked_add`, `checked_sub`). Arithmetic overflow or range violations return `None` (triggering `EvaluationError::ScoreOverflow`).
5. **Pure-Integer Ingestion:** Decimal strings (from CSV or JSON) are parsed into integer millimarks without calling `f64::from_str`.

#### Pure-Integer Decimal Parsing Algorithm
Decimal strings (from CSV or JSON) are parsed into integer millimarks without ever invoking floating-point conversions:
1. Parse optional sign (`+` or `-`).
2. Parse integer portion into integer accumulator $I$ with checked arithmetic.
3. If decimal point `.` is present, parse up to 3 fractional digits into fractional accumulator $F$:
   - 1 fractional digit: $F \times 100$
   - 2 fractional digits: $F \times 10$
   - 3 fractional digits: $F \times 1$
4. **Precision Rejection Rule:** If more than 3 fractional digits are provided in a configuration string (e.g. `"4.1255"`), parsing is strictly rejected with `ScoreParseError::ExcessPrecision { value, max_decimals: 3 }`. No silent rounding occurs during configuration ingestion.
5. Compute total millimarks: $\text{sign} \times (I \times 1000 + F)$.
6. Verify total millimarks are within $[-100\_000\_000\_000, +100\_000\_000\_000]$.

#### Canonical JSON Decimal-String Representation
- In JSON schemas (both answer keys and evaluation reports), `Score` values are canonically serialized and deserialized as exact decimal strings with three fractional digits (e.g. `"4.000"`, `"-1.000"`, `"0.250"`, `"1.333"`).
- Deserialization operates strictly through the pure-integer ASCII decimal parser `Score::parse_ascii_decimal`.
- Raw floating-point numbers in JSON are strictly prohibited.
- Formatting of negative values uses safe string assembly (`"{sign}{whole}.{frac:03}"` from absolute value) to prevent negative zeros (`"-0.000"`) or negative signs embedded inside fractional parts.

```rust
/// Exact fixed-point score representation (scaled by 1,000 millimarks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Score(i64);

impl Score {
    pub const ZERO: Score = Score(0);
    pub const SCALE: i64 = 1000;
    pub const MIN_MILLIMARKS: i64 = -100_000_000_000; // -100 million points
    pub const MAX_MILLIMARKS: i64 = 100_000_000_000;  // +100 million points

    /// Checked constructor verifying millimark range bounds.
    pub fn try_from_millimarks(millimarks: i64) -> Result<Self, ScoreError> {
        if millimarks < Self::MIN_MILLIMARKS || millimarks > Self::MAX_MILLIMARKS {
            return Err(ScoreError::OutOfRange {
                millimarks,
                min: Self::MIN_MILLIMARKS,
                max: Self::MAX_MILLIMARKS,
            });
        }
        Ok(Score(millimarks))
    }

    /// Internal/crate-only constructor for trusted constants and verified operations.
    pub(crate) const fn from_millimarks_unchecked(millimarks: i64) -> Self {
        Score(millimarks)
    }

    /// Returns the underlying raw millimarks.
    pub const fn millimarks(self) -> i64 {
        self.0
    }

    /// Pure integer decimal string parser bypassing f64.
    pub fn parse_ascii_decimal(s: &str) -> Result<Self, ScoreParseError> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err(ScoreParseError::Empty);
        }
        // Pure-integer parsing with sign, whole, and max 3-digit fractional parts...
        // Validates range and rejects >3 decimal places with ScoreParseError::ExcessPrecision.
    }

    /// Formats the score as a canonical 3-decimal string (e.g. "4.000", "-1.000", "0.250").
    pub fn to_decimal_string(self) -> String {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.abs();
        let whole = abs / Self::SCALE;
        let frac = abs % Self::SCALE;
        format!("{sign}{whole}.{frac:03}")
    }

    pub fn checked_add(self, rhs: Self) -> Option<Self> {
        let sum = self.0.checked_add(rhs.0)?;
        if sum < Self::MIN_MILLIMARKS || sum > Self::MAX_MILLIMARKS {
            None
        } else {
            Some(Score(sum))
        }
    }

    pub fn checked_sub(self, rhs: Self) -> Option<Self> {
        let diff = self.0.checked_sub(rhs.0)?;
        if diff < Self::MIN_MILLIMARKS || diff > Self::MAX_MILLIMARKS {
            None
        } else {
            Some(Score(diff))
        }
    }
}
```

---

## 5. Answer-Key Formats & Ingestion Specification

### 5.1 JSON Answer-Key Schema (`schema_version = 1`)
```json
{
  "schema_version": 1,
  "key_id": "math-final-2026",
  "template_id": "standard_exam_v1",
  "name": "Mathematics Final Examination 2026",
  "description": "Authoritative key for exam cohort A",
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
      "correct_options": ["B"],
      "explanation": "Calculus fundamental theorem"
    },
    {
      "question_id": "Q2",
      "correct_options": ["A", "C"],
      "marking_rule": {
        "correct": "5.000",
        "incorrect": "-2.000",
        "unattempted": "0.000",
        "ambiguous": "0.000",
        "multiple": "-2.000",
        "partial_credit_policy": "proportional_strict"
      }
    }
  ]
}
```

### 5.2 RFC 4180 CSV Grammar & Delimiter Contracts
CSV answer keys must strictly conform to RFC 4180.

#### Delimiters & Multi-Select Option Grammar
Within the `correct_options` column:
- **Primary Delimiter:** Semicolon `;` (e.g. `A;C` or `A;B;D`).
- **Quoted Comma Delimiter:** Comma `,` enclosed in standard RFC 4180 double quotes (e.g. `"A,C"` or `"A,B,D"`).
- **Whitespace Rules:** Whitespace surrounding option labels is trimmed (e.g. `" A , C "` parses to `["A", "C"]`).
- **Empty Option Tokens:** Empty tokens (e.g. `A;;C` or `"A,,C"`) are strictly invalid and trigger `CsvParseError`.
- **Duplicate Option Tokens:** Specifying duplicate options within the same question (e.g. `A;A` or `"A,B,A"`) is strictly invalid and triggers `CsvParseError`.

#### Column Headers
- **Required:** `question_id`, `correct_options` (case-insensitive; aliases `question`, `id`; `correct_option`, `answer`, `keys` accepted).
- **Optional:** `marks_correct`, `marks_incorrect`, `marks_unattempted`, `explanation`.

#### Valid CSV Example
```csv
question_id,correct_options,marks_correct,marks_incorrect,explanation
Q1,B,,,Single Choice Calculus
Q2,"A,C",5.000,-2.000,Multi-select quoted comma
Q3,A;C;D,4.000,-1.000,Multi-select semicolon
Q4,True,,,Boolean option
```

#### Invalid CSV Examples & Line-Aware Errors
1. **Duplicate `question_id`:**
   ```csv
   question_id,correct_options
   Q1,B
   Q2,C
   Q1,D
   ```
   $\implies$ Fatal error: `DuplicateQuestionId { question_id: "Q1", line: 4, original_line: 2 }`.
2. **Empty Option Token:**
   ```csv
   question_id,correct_options
   Q1,A;;C
   ```
   $\implies$ Fatal error: `CsvParseError { line: 2, message: "Empty option token in question 'Q1'" }`.
3. **Duplicate Option in Question Key:**
   ```csv
   question_id,correct_options
   Q1,"A,B,A"
   ```
   $\implies$ Fatal error: `CsvParseError { line: 2, message: "Duplicate option label 'A' in question 'Q1'" }`.
4. **Missing Required Header:**
   ```csv
   id,response
   Q1,A
   ```
   $\implies$ Fatal error: `MissingRequiredHeader { header: "correct_options", line: 1 }`.

---

## 6. Template Compatibility & Validation Rules

Before evaluation executes, the answer key is validated against the canonical `Template`:

```mermaid
flowchart TD
    Start["Validate Answer Key against Template"] --> V1{"Schema Version == 1?"}
    V1 -- No --> E1["Error: Unsupported Schema Version"]
    V1 -- Yes --> V2{"Template ID Match?"}
    V2 -- No --> E2["Error: Template Mismatch (Key vs Template)"]
    V2 -- Yes --> V3{"Duplicate Question IDs in Key?"}
    V3 -- Yes --> E3["Error: Duplicate Question ID with Line Numbers"]
    V3 -- No --> Loop["For Each Question in Answer Key"]
    
    Loop --> Q1{"Question ID Exists in Template?"}
    Q1 -- No --> EQ1["Error: Unknown Question ID"]
    Q1 -- Yes --> Q2{"Correct Options Non-Empty?"}
    Q2 -- No --> EQ2["Error: Empty Correct Options Set"]
    Q2 -- Yes --> Q3{"Options Exist in Question Layout?"}
    Q3 -- No --> EQ3["Error: Unknown Option Label"]
    Q3 -- Yes --> Q4{"SingleChoice with >1 Option?"}
    Q4 -- Yes & Strict --> EQ4["Error: Multiple Keys on SingleChoice Question"]
    Q4 -- No / MultipleSelect --> Comp{"All Template Questions Covered?"}
    
    Comp -- No & Strict --> EComp["Error: Incomplete Key (Missing Questions)"]
    Comp -- Yes --> Success["Validation Passed: Key Ready for Evaluation"]
```

### 6.1 Validation Invariants
1. **Template ID Binding:** `answer_key.template_id` must match `template.template_id`. If an answer key targets a different template, execution halts immediately with `EvaluationError::TemplateMismatch`.
2. **Question Existence:** Every `question_id` declared in the answer key must exist in one of the template's sections. Unknown IDs trigger `EvaluationError::UnknownQuestion`.
3. **Option Label Legitimacy:** Every string in `correct_options` must match an `OptionLayout::label` on that specific question. Specifying option `'E'` when the template defines only `'A'` through `'D'` triggers `EvaluationError::UnknownOption`.
4. **Non-Empty Correct Set:** Every keyed question must specify at least one valid correct option. Empty sets trigger `EvaluationError::EmptyCorrectOptions`.
5. **No Duplicate Correct Options:** Correct option lists must not contain duplicate entries (e.g. `["A", "A"]`).
6. **Single-Choice Compatibility:** If a question is defined as `QuestionType::SingleChoice` in the template, specifying multiple correct options (e.g. `["A", "B"]`) triggers `EvaluationError::InvalidSingleChoiceKeys` unless the validation option `allow_alternative_keys: true` is explicitly provided.
7. **Completeness Policy:**
   - **Strict Mode (Default):** All questions defined in the template must be present in the answer key. Omission of template questions triggers `EvaluationError::MissingQuestion`.
   - **Partial Key Mode (Opt-in via `--allow-partial-key`):** Permitted for modular or single-section grading. Unkeyed template questions transition to `EvaluationStatus::Unkeyed` with zero marks awarded.

---

## 7. Marking-Rule Model & Scoring Formulas

### 7.1 Notation & Definitions
- $C$: Non-empty set of correct options according to the answer key ($|C| \ge 1$).
- $S$: Set of options selected by the candidate on the sheet ($S \subseteq O$).
- $O$: Set of all options available for the question from the template ($|O| \ge 2$).
- $N_{\text{correct}} = |S \cap C|$: Number of correct options selected (true positives).
- $N_{\text{wrong}} = |S \setminus C|$: Number of incorrect options selected (false positives).
- $N_{\text{total\_correct}} = |C|$: Total number of correct options in the key.
- $N_{\text{total\_incorrect}} = |O \setminus C|$: Total number of incorrect options on the question.
- $M_{\text{correct}}$: Marks awarded for fully correct response ($M_{\text{correct}} > 0$).
- $M_{\text{incorrect}}$: Penalty mark configured for incorrect response ($M_{\text{incorrect}} \le 0$).
- $M_{\text{unattempted}}$: Marks awarded for unattempted response ($M_{\text{unattempted}} \le 0$, default $0$).
- $M_{\text{multiple}}$: Marks awarded for conflicting multiple marks on SingleChoice (default $M_{\text{incorrect}}$).
- $M_{\text{ambiguous}}$: Marks awarded for ambiguous responses (default $0.0$).

---

### 7.2 SingleChoice Scoring Formula
For single-choice questions:

$$\text{Marks}(S, C) = \begin{cases}
M_{\text{correct}}, & \text{if } S = C \\
M_{\text{incorrect}}, & \text{if } S \neq \emptyset \land S \neq C \land |S| = 1 \\
M_{\text{multiple}}, & \text{if } |S| > 1 \land \text{Status} = \text{Multiple} \\
M_{\text{unattempted}}, & \text{if } S = \emptyset \land \text{Status} = \text{Blank} \\
M_{\text{ambiguous}}, & \text{if Status} = \text{Ambiguous}
\end{cases}$$

---

### 7.3 Multi-Select Partial Credit Formulas

#### Deterministic Integer Division & Rounding Contract
To eliminate cross-platform floating-point discrepancies, all partial credit formulas are computed strictly via 64-bit integer arithmetic. When fractional millimarks arise from division, values are rounded to the nearest integer millimark with **half-way ties rounded away from zero**:

$$\text{div\_round\_ties\_away\_from\_zero}(A, B) = \begin{cases}
(A + \lfloor B / 2 \rfloor) / B, & \text{if } A \ge 0 \\
(A - \lfloor B / 2 \rfloor) / B, & \text{if } A < 0
\end{cases}$$

Where $B > 0$ is the positive integer denominator and all operations represent integer arithmetic.
- **Exact division:** $3000 \times 2 / 3 = 2000$ millimarks ($+2.000$).
- **Non-integral division:** $4000 \times 1 / 3 = (4000 + 1) / 3 = 1333$ millimarks ($+1.333$).
- **Half-millimark ties (rounding away from zero):**
  - $(1 + 1) / 2 = +1$ millimark ($+0.5 \to +1$).
  - $(-1 - 1) / 2 = -1$ millimark ($-0.5 \to -1$).

#### Policy 1: All-or-Nothing (`AllOrNothing` — Default)
- Formula:
  $$\text{Marks}(S, C) = \begin{cases}
  M_{\text{correct}}, & \text{if } S = C \\
  M_{\text{unattempted}}, & \text{if } S = \emptyset \\
  M_{\text{incorrect}}, & \text{otherwise}
  \end{cases}$$
- **Clamping:** Bounded strictly to $[M_{\text{incorrect}}, M_{\text{correct}}]$.
- **Worked Examples:** ($C = \{A, C\}, M_{\text{correct}} = +4.000, M_{\text{incorrect}} = -1.000$)
  - $S = \{A, C\} \implies +4.000$ (`Correct`)
  - $S = \{A\} \implies -1.000$ (`Incorrect`)
  - $S = \{A, B\} \implies -1.000$ (`Incorrect`)
  - $S = \emptyset \implies 0.000$ (`Unattempted`)

#### Policy 2: Strict Proportional (`ProportionalStrict`)
- Philosophy: Candidate receives proportional credit for finding correct options, provided **zero** incorrect options are marked. If any wrong option is marked, full negative penalty $M_{\text{incorrect}}$ is applied.
- Formula:
  $$\text{Marks}(S, C) = \begin{cases}
  M_{\text{correct}}, & \text{if } S = C \\
  \text{Score::try\_from\_millimarks}(\text{div\_round\_ties\_away\_from\_zero}(M_{\text{correct}}.\text{millimarks}() \times N_{\text{correct}}, N_{\text{total\_correct}})).\text{unwrap}(), & \text{if } N_{\text{correct}} > 0 \land N_{\text{wrong}} = 0 \\
  M_{\text{unattempted}}, & \text{if } S = \emptyset \\
  M_{\text{incorrect}}, & \text{if } N_{\text{wrong}} > 0
  \end{cases}$$
- **Clamping:** Clamped to $[M_{\text{incorrect}}, M_{\text{correct}}]$.
- **Worked Examples:** ($C = \{A, B, C\}, M_{\text{correct}} = +3.000, M_{\text{incorrect}} = -1.000$)
  - $S = \{A, B, C\} \implies +3.000$ (`Correct`)
  - $S = \{A, B\} \implies \text{div\_round}(3000 \times 2, 3) = +2.000$ (`PartiallyCorrect`)
  - $S = \{A\} \implies \text{div\_round}(3000 \times 1, 3) = +1.000$ (`PartiallyCorrect`)
  - $S = \{A, B, D\} \implies N_{\text{wrong}} = 1 > 0 \implies -1.000$ (`Incorrect`)

#### Policy 3: Proportional with Penalty (`ProportionalWithPenalty`)
- Philosophy: Awards proportional credit for true positives, but deducts proportional penalties for false positives.
- Proportional Credit:
  $$P_{\text{correct}} = \text{div\_round\_ties\_away\_from\_zero}(M_{\text{correct}}.\text{millimarks}() \times N_{\text{correct}}, N_{\text{total\_correct}})$$
- Proportional Penalty Deduction (with Zero-Incorrect Options Division Guard):
  $$P_{\text{penalty}} = \begin{cases}
  0, & \text{if } N_{\text{total\_incorrect}} = 0 \\
  \text{div\_round\_ties\_away\_from\_zero}(|M_{\text{incorrect}}.\text{millimarks}()| \times N_{\text{wrong}}, N_{\text{total\_incorrect}}), & \text{if } N_{\text{total\_incorrect}} > 0
  \end{cases}$$
  *Guard Explanation:* If all options on a question are correct ($|C| = |O|$), then $N_{\text{total\_incorrect}} = |O \setminus C| = 0$. In this case, no incorrect options exist on the question, so $N_{\text{wrong}} = |S \setminus C|$ is mathematically guaranteed to be $0$. The penalty deduction $P_{\text{penalty}}$ is explicitly set to $0$ millimarks, preventing division by zero.
- Raw Score:
  $$P_{\text{raw}} = P_{\text{correct}} - P_{\text{penalty}}$$
- Floor & Ceiling Clamping:
  $$\text{Marks}(S, C) = \begin{cases}
  M_{\text{correct}}, & \text{if } S = C \\
  M_{\text{unattempted}}, & \text{if } S = \emptyset \\
  \max\left( M_{\text{incorrect}}, \min\left( M_{\text{correct}}, \text{Score::try\_from\_millimarks}(P_{\text{raw}}).\text{unwrap}() \right) \right), & \text{otherwise}
  \end{cases}$$
- **Worked Examples:**
  - Case A ($O = \{A, B, C, D\}, C = \{A, C\}, N_{\text{total\_correct}} = 2, N_{\text{total\_incorrect}} = 2, M_{\text{correct}} = +4.000, M_{\text{incorrect}} = -2.000$):
    - $S = \{A, C\} \implies +4.000$ (`Correct`)
    - $S = \{A\} \implies \text{div\_round}(4000 \times 1, 2) - 0 = +2.000$ (`PartiallyCorrect`)
    - $S = \{A, B\} \implies \text{div\_round}(4000 \times 1, 2) - \text{div\_round}(2000 \times 1, 2) = 2000 - 1000 = +1.000$ (`PartiallyCorrect`)
    - $S = \{B, D\} \implies 0 - \text{div\_round}(2000 \times 2, 2) = -2.000$ (`Incorrect`)
    - $S = \{A, B, D\} \implies 2000 - 2000 = 0.000$ (`Incorrect`)
  - Case B ($O = \{A, B, C\}, C = \{A, B, C\}, N_{\text{total\_correct}} = 3, N_{\text{total\_incorrect}} = 0, M_{\text{correct}} = +3.000, M_{\text{incorrect}} = -1.000$):
    - $S = \{A, B\} \implies P_{\text{correct}} = \text{div\_round}(3000 \times 2, 3) = 2000$, $P_{\text{penalty}} = 0 \implies +2.000$ (`PartiallyCorrect`)
    - $S = \{A\} \implies P_{\text{correct}} = \text{div\_round}(3000 \times 1, 3) = 1000$, $P_{\text{penalty}} = 0 \implies +1.000$ (`PartiallyCorrect`)
    - $S = \{A, B, C\} \implies +3.000$ (`Correct`)

#### Policy 4: Discrete Per-Option Step (`DiscretePerOption` — JEE Advanced Style)
- Philosophy:
  - If all correct options selected: $+M_{\text{correct}}$.
  - If a clean subset of correct options is selected ($N_{\text{wrong}} = 0$): $+1.000$ point ($1000$ millimarks) for EACH correct option selected.
  - If ANY incorrect option is selected ($N_{\text{wrong}} > 0$): full negative penalty $M_{\text{incorrect}}$.
  - If unattempted ($S = \emptyset$): $M_{\text{unattempted}}$.
- Formula:
  $$\text{Marks}(S, C) = \begin{cases}
  M_{\text{correct}}, & \text{if } S = C \\
  \text{Score::try\_from\_millimarks}(N_{\text{correct}} \times 1000).\text{unwrap}(), & \text{if } S \subset C \land S \neq \emptyset \land N_{\text{wrong}} = 0 \\
  M_{\text{unattempted}}, & \text{if } S = \emptyset \\
  M_{\text{incorrect}}, & \text{if } N_{\text{wrong}} > 0
  \end{cases}$$
- **Clamping:** Lower bound $M_{\text{incorrect}}$, upper bound $M_{\text{correct}}$.
- **Worked Examples:** ($C = \{A, B, C, D\}, M_{\text{correct}} = +4.000, M_{\text{incorrect}} = -2.000$)
  - $S = \{A, B, C, D\} \implies +4.000$ (`Correct`)
  - $S = \{A, B, C\} \implies +3.000$ (`PartiallyCorrect`)
  - $S = \{A, B\} \implies +2.000$ (`PartiallyCorrect`)
  - $S = \{A\} \implies +1.000$ (`PartiallyCorrect`)
  - $S = \{A, B, E\} \implies -2.000$ (`Incorrect`)

---

## 8. Evaluation Algorithms & State Transitions

```mermaid
stateDiagram-v2
    [*] --> IngestResponse: Read QuestionResponse
    
    IngestResponse --> CheckKey: Match with AnswerKeyQuestion
    CheckKey --> Unkeyed: No Key Found (Partial Key Mode)
    
    CheckKey --> EvaluateStatus: Key Found
    
    state EvaluateStatus {
        [*] --> CheckRecognitionStatus
        
        CheckRecognitionStatus --> HandleBlank: ResponseStatus::Blank
        HandleBlank --> Unattempted: Award M_blank
        
        CheckRecognitionStatus --> HandleMultiple: ResponseStatus::Multiple
        HandleMultiple --> MultipleMarks: Award M_multiple
        
        CheckRecognitionStatus --> HandleAmbiguous: ResponseStatus::Ambiguous
        HandleAmbiguous --> Ambiguous: Award M_ambiguous (Review Required)
        
        CheckRecognitionStatus --> HandleSelected: ResponseStatus::Selected
        
        state HandleSelected {
            [*] --> CompareOptions
            CompareOptions --> ExactMatch: S == C
            ExactMatch --> Correct: Award M_correct
            
            CompareOptions --> MismatchSingle: S != C (SingleChoice)
            MismatchSingle --> Incorrect: Award M_incorrect
            
            CompareOptions --> CheckMultiSelect: S != C (MultipleSelect)
            CheckMultiSelect --> SubsetClean: S subset C and zero wrong
            SubsetClean --> PartiallyCorrect: Apply Partial Credit Policy
            
            CheckMultiSelect --> HasWrongOptions: (S - C) != empty
            HasWrongOptions --> IncorrectMulti: Award M_incorrect
        }
    }
```

### 8.1 State Transition Matrix

| M4 `ResponseStatus` | M4 `selected_options` ($S$) | Answer Key ($C$) | Question Type | Evaluated Status | Marks Awarded | Review Required | Preserved Reason |
| :--- | :--- | :--- | :--- | :--- | :---: | :---: | :--- |
| `Selected` | `["B"]` | `["B"]` | `SingleChoice` | `Correct` | $M_{\text{correct}}$ | `false` | `None` |
| `Selected` | `["A"]` | `["B"]` | `SingleChoice` | `Incorrect` | $M_{\text{incorrect}}$ | `false` | `None` |
| `Selected` | `["A", "C"]` | `["A", "C"]` | `MultipleSelect` | `Correct` | $M_{\text{correct}}$ | `false` | `None` |
| `Selected` | `["A"]` | `["A", "C"]` | `MultipleSelect` | `PartiallyCorrect` | $M_{\text{partial}}$ | `false` | `None` |
| `Selected` | `["A", "B"]` | `["A", "C"]` | `MultipleSelect` | `Incorrect` | $M_{\text{incorrect}}$ | `false` | `None` |
| `Blank` | `[]` | `["B"]` | Any | `Unattempted` | $M_{\text{unattempted}}$ | `false` | `None` |
| `Multiple` | `["A", "B"]` | `["B"]` | `SingleChoice` | `MultipleMarks` | $M_{\text{multiple}}$ | `false` | `None` |
| `Ambiguous` | `[]` | `["B"]` | Any | `Ambiguous` | $M_{\text{ambiguous}}$ | **`true`** | **M4 `AmbiguityReason`** |
| *(Omitted in Recognition)*| None | `["B"]` | Any | `MissingResponse` | $0.000$ | **`true`** | `"Question omitted in recognition"` |
| *(Omitted in Key)* | `["B"]` | None | Any | `Unkeyed` | $0.000$ | **`true`** | `"Question omitted from partial key"` |

---

## 9. Ambiguous, Unattempted & Missing Response Semantics

OMNISCAN maintains a strict divide across non-selected response categories:

1. **Unattempted (`Blank` $\to$ `EvaluationStatus::Unattempted`):**
   - Candidate intentionally did not mark any option ($F < 0.15$ on all options).
   - Awards $M_{\text{unattempted}}$ (default $0.000$).
   - `review_required = false`.
2. **Ambiguous (`Ambiguous` $\to$ `EvaluationStatus::Ambiguous`):**
   - Optical evidence is uncertain (hysteresis deadband, suspected erasure, boundary clipping).
   - Candidate intent cannot be certified mathematically.
   - Must NEVER be silently treated as blank or wrong.
   - Awards $M_{\text{ambiguous}}$ (default $0.000$).
   - **`review_required = true`**.
   - **Preserves verbatim M4 `AmbiguityReason`** (`MarginalFill`, `SuspectedErasure`, `BoundaryClipped`, etc.).
3. **Multiple Marks (`Multiple` $\to$ `EvaluationStatus::MultipleMarks`):**
   - Candidate marked $\ge 2$ positive bubbles on `SingleChoice`.
   - Clear grading violation.
   - Awards $M_{\text{multiple}}$ (default $M_{\text{incorrect}}$).
   - `review_required = false`.
4. **Missing Recognition (`MissingResponse`):**
   - The question was defined in `Template`, but was absent from `SheetResponse.responses`.
   - Awards $0.000$.
   - **`review_required = true`**.
5. **Unkeyed Question (`Unkeyed`):**
   - Question recognized, but omitted from partial answer key.
   - Awards $0.000$.
   - **`review_required = true`**.

---

## 10. Candidate Identity Integration

Candidate identification (M5) and assessment grading (M6) are decoupled:

$$\text{AssessmentEvaluation} \longleftrightarrow \text{Option}\langle\text{CandidateIdentityResult}\rangle$$

1. **Independence Invariant:** Evaluation operates purely on question responses. A sheet whose candidate ID grid is completely blank, smudged, or unmapped is still fully evaluable.
2. **No Blocker for Missing Mapping:** Omission of `--candidate-mapping` does not block evaluation with `--answer-key`.
3. **Unified Reporting:** When candidate identity is resolved (e.g. `CandidateIdentityResult::Resolved`), student demographic information (`candidate_id`, `roll_number`, `name`) is embedded in the evaluation summary.
4. **Audit Trail Preservation:** If candidate identification was flagged as `UnknownCode`, `Ambiguous`, or `Unresolved`, that flag is preserved alongside the grading results, ensuring proctors can review both identity defects and response ambiguities.

---

## 11. Evaluation Result & Aggregate Models

### 11.1 Per-Question Evaluation Record (`QuestionEvaluation`)
```rust
/// Comprehensive evaluation record for an individual question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionEvaluation {
    pub question_id: String,
    pub question_number: u32,
    pub question_type: QuestionType,
    pub recognition_status: ResponseStatus,
    pub selected_options: Vec<String>,
    pub expected_options: Vec<String>,
    pub evaluation_status: EvaluationStatus,
    pub awarded_marks: Score,
    pub max_marks: Score,
    pub review_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_reason: Option<String>,
}
```

### 11.2 Sheet Aggregate Summary (`AssessmentEvaluation`)
```rust
/// Complete assessment evaluation report for an answer sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssessmentEvaluation {
    pub schema_version: String,
    pub key_id: String,
    pub template_id: String,
    pub outcome: AssessmentOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<CandidateIdentityResult>,
    pub total_questions: usize,
    pub evaluated_questions: usize,
    pub correct_count: usize,
    pub partially_correct_count: usize,
    pub incorrect_count: usize,
    pub unattempted_count: usize,
    pub multiple_marks_count: usize,
    pub ambiguous_count: usize,
    pub missing_response_count: usize,
    pub unkeyed_count: usize,
    pub review_required_count: usize,
    pub total_awarded_marks: Score,
    pub total_max_marks: Score,
    pub percentage: f64,
    pub questions: Vec<QuestionEvaluation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentOutcome {
    Completed,
    ReviewRequired,
}
```

#### Denominator & Percentage Contract
- **Denominator ($\text{total\_max\_marks}$):** The sum of $M_{\text{correct}}$ for all **keyed** questions on the sheet. Unkeyed questions in partial mode do not inflate the denominator.
- **Percentage:**
  $$\text{percentage} = \begin{cases}
  0.0, & \text{if } \text{total\_max\_marks} \le 0 \\
  \frac{\text{total\_awarded\_marks.millimarks}() \text{ as } f64}{\text{total\_max\_marks.millimarks}() \text{ as } f64} \times 100.0, & \text{otherwise}
  \end{cases}$$
  `percentage` is an auxiliary display float, while `total_awarded_marks` and `total_max_marks` remain exact `Score` values.
- **Assessment Completion Rule & Semantics:**
  - `AssessmentOutcome` represents the operational evaluation completion and proctoring review status of the examination paper, **not** an academic passing/failing grade of the candidate.
  - `AssessmentOutcome::Completed`: The paper was fully and definitively evaluated by the automated engine without requiring human intervention (`review_required_count == 0` AND candidate identity, if present, does not require review).
  - `AssessmentOutcome::ReviewRequired`: One or more items require proctor inspection (`review_required_count > 0` OR candidate identity requires review) due to optical ambiguities (`Ambiguous`), missing recognition responses (`MissingResponse`), or unkeyed questions in partial mode (`Unkeyed`).
  - **Definitive Handling of Multiple Marks:** Selecting multiple marks on a single-choice question is a definitive grading outcome (evaluated as an invalid attempt with penalty $M_{\text{multiple}}$), **not** an optical ambiguity, and does **not** trigger `ReviewRequired`.

---

## 12. CLI & Pipeline Integration

### 12.1 Execution Modes

#### Mode 1: Embedded Processing (`omniscan process`)
```bash
omniscan process scan.png \
  --template template.json \
  --answer-key answer_key.json \
  --candidate-mapping roster.csv \
  --output ./output
```
- **Lifecycle & Execution Order:**
  1. Parse CLI arguments.
  2. Load and validate template.
  3. Load and validate candidate mapping (if provided).
  4. **Load and validate answer key against template (early fail-fast before image decode!).**
  5. Validate input image & decode raster.
  6. Perform M3 alignment & rectification.
  7. Perform M4 response analysis & M5 candidate ID extraction.
  8. Execute M6 evaluation: compare responses against answer key.
  9. Write output artifacts: `rectified.png`, `diagnostics.json`, `results.json`, `overlay.png`, and `evaluation.json`.

#### Mode 2: Standalone Offline Evaluation (`omniscan evaluate`)
```bash
omniscan evaluate ./output/results.json \
  --answer-key answer_key.json \
  [--template template.json] \
  [--output ./output/evaluation.json]
```
- Bypasses OpenCV, image decoding, and warping entirely.
- Executes offline grading in $< 1\text{ ms}$ ($> 10,000\text{ sheets/sec/core}$).

### 12.2 Overwrite & Collision Protection
- Input answer-key files are added to `paths_conflict` collision detection.
- OMNISCAN will refuse execution if any output path (`evaluation.json`, `results.json`, etc.) coincides with the input answer-key file, even if `--overwrite` is specified.

---

## 13. Serialization & Schema Compatibility Strategy

### 13.1 Schema Independence
1. `SheetRecognitionReport` (v2) continues to record purely optical outcomes. An optional `evaluation: Option<AssessmentEvaluation>` field is added with `#[serde(default, skip_serializing_if = "Option::is_none")]`.
2. When `--answer-key` is supplied, `results.json` includes the embedded `evaluation` payload.
3. Simultaneously, a dedicated standalone `evaluation.json` artifact using schema `"omniscan-evaluation-report-v1"` is emitted into the output directory.

### 13.2 Evaluation Report JSON Schema (`omniscan-evaluation-report-v1`)
All `Score` fields are canonically serialized as exact 3-decimal strings to guarantee bit-for-bit fidelity across consumers:

```json
{
  "schema_version": "omniscan-evaluation-report-v1",
  "key_id": "math-final-2026",
  "template_id": "standard_exam_v1",
  "outcome": "completed",
  "candidate": {
    "status": "resolved",
    "candidate_id": "123456",
    "roll_number": "CS-2026-042",
    "name": "Jane Doe",
    "raw_digits": "123456"
  },
  "total_questions": 2,
  "evaluated_questions": 2,
  "correct_count": 1,
  "partially_correct_count": 1,
  "incorrect_count": 0,
  "unattempted_count": 0,
  "multiple_marks_count": 0,
  "ambiguous_count": 0,
  "missing_response_count": 0,
  "unkeyed_count": 0,
  "review_required_count": 0,
  "total_awarded_marks": "6.500",
  "total_max_marks": "9.000",
  "percentage": 72.22,
  "questions": [
    {
      "question_id": "Q1",
      "question_number": 1,
      "question_type": "single_choice",
      "recognition_status": "selected",
      "selected_options": ["B"],
      "expected_options": ["B"],
      "evaluation_status": "correct",
      "awarded_marks": "4.000",
      "max_marks": "4.000",
      "review_required": false
    },
    {
      "question_id": "Q2",
      "question_number": 2,
      "question_type": "multiple_select",
      "recognition_status": "selected",
      "selected_options": ["A"],
      "expected_options": ["A", "C"],
      "evaluation_status": "partially_correct",
      "awarded_marks": "2.500",
      "max_marks": "5.000",
      "review_required": false
    }
  ]
}
```

---

## 14. Error Handling & Diagnostics

M6 introduces a dedicated, typed error domain in `src/evaluation/error.rs`:

```rust
#[derive(Debug, thiserror::Error)]
pub enum EvaluationError {
    #[error("I/O error reading answer key at '{path}': {message}")]
    IoError { path: String, message: String },

    #[error("JSON answer-key parsing error at '{path}': {message}")]
    JsonParseError { path: String, message: String },

    #[error("CSV answer-key parsing error at line {line}: {message}")]
    CsvParseError { line: usize, message: String },

    #[error("Score parsing error for value '{value}': {message}")]
    ScoreParseError { value: String, message: String },

    #[error("Arithmetic score overflow encountered during evaluation")]
    ScoreOverflow,

    #[error("Duplicate question_id '{question_id}' at line {line} (originally defined at line {original_line})")]
    DuplicateQuestionId { question_id: String, line: usize, original_line: usize },

    #[error("Answer key template_id '{key_template_id}' does not match template '{template_id}'")]
    TemplateMismatch { key_template_id: String, template_id: String },

    #[error("Answer key references unknown question '{question_id}' not present in template")]
    UnknownQuestion { question_id: String },

    #[error("Answer key for question '{question_id}' references unknown option '{option}'")]
    UnknownOption { question_id: String, option: String },

    #[error("Answer key for question '{question_id}' specifies empty correct options")]
    EmptyCorrectOptions { question_id: String },

    #[error("Template question '{question_id}' is missing from answer key (strict completeness mode)")]
    MissingQuestion { question_id: String },

    #[error("Question '{question_id}' is SingleChoice but answer key specifies multiple options: {options:?}")]
    InvalidSingleChoiceKeys { question_id: String, options: Vec<String> },

    #[error("Evaluation configuration error: {0}")]
    Config(String),
}
```

---

## 15. Testing & Verification Strategy

The testing strategy covers the full contract matrix:

### 15.1 Domain Unit Tests (`src/evaluation/`)
- `test_score_fixed_point_precision_and_arithmetic` (no float drift across $10,000$ operations).
- `test_score_integer_decimal_parsing_and_excess_precision_rejection`.
- `test_score_overflow_guards`.
- `test_evaluator_single_choice_permutations` (correct, incorrect, blank, multiple, ambiguous).
- `test_evaluator_multi_select_partial_credit_all_four_policies`.

### 15.2 Ingestion & CSV Grammar Tests (`tests/answer_key_ingestion_tests.rs`)
- Semicolon-delimited options (`A;C;D`).
- Quoted comma-delimited options (`"A,C,D"`).
- Whitespace trimming on options and question IDs.
- Rejection of empty option tokens (`A;;C`).
- Rejection of duplicate options in key (`"A,B,A"`).
- Rejection of duplicate `question_id` reporting current and original line numbers.
- CRLF and UTF-8 BOM tolerance.

### 15.3 Template Validation Tests (`tests/answer_key_validation_tests.rs`)
- Strict template ID matching vs mismatch rejection.
- Unknown question ID rejection.
- Unknown option label rejection.
- Empty correct-options array rejection.
- SingleChoice multi-option rejection.
- Incomplete answer key rejection in strict mode vs acceptance in partial mode.

### 15.4 Pipeline & CLI E2E Tests (`tests/cli_evaluation_m6_tests.rs`)
- `process` command with JSON answer key.
- `process` command with CSV answer key.
- `process` command without answer key (preserves pure M4/M5 output).
- `evaluate` command offline grading of `results.json`.
- Fail-fast validation error before image decode on corrupted key.
- Answer-key overwrite protection test.
- Regression check verifying M4 recognition scores remain identical.

---

## 16. Performance Considerations & Complexity Analysis

- **Memory Allocation:** Answer key lookup uses $O(1)$ `HashMap<String, usize>` index mapping to flat `Vec<AnswerKeyQuestion>`. Zero heap allocation occurs during per-question grading loops.
- **Evaluation Latency:** The evaluation pass operates purely in memory on domain structs. For a 100-question sheet, total evaluation latency is $\le 20\ \mu\text{s}$, well within the overall system budget ($\le 35\text{ ms}$).
- **Offline Evaluation Scalability:** `omniscan evaluate` executes at $> 10,000\text{ sheets/second}$ per CPU core because image decoding, warping, and sampling are entirely bypassed.

---

## 17. Architectural Decisions and Trade-offs

| Decision | Alternatives Considered | Chosen Rationale & Trade-off |
| :--- | :--- | :--- |
| **Fixed-Point Decimal (`Score`)** | `f64` floats; `num-rational` crate. | `Score` wrapping integer millimarks avoids IEEE 754 drift without requiring heavy external rational math crates. |
| **Pure Integer Decimal Parsing** | `f64::from_str` scaled by 1000. | Completely prevents float representation drift during ingestion. Rejects excess precision $>3$ decimals. |
| **Dual-Mode CLI (`process` + `evaluate`)** | Only embedded in `process`; only separate `evaluate` command. | Embedded mode provides single-command convenience for scanning workflows; standalone `evaluate` enables instant offline regrading of existing batches. |
| **Strict Template Completeness by Default** | Allow arbitrary partial keys by default. | Prevents silent zeroing of omitted questions in official exams. Partial grading is allowed only via explicit opt-in flag `--allow-partial-key`. |
| **Pure Safe Rust Domain Module** | Integrating evaluation into imaging or OpenCV pipeline. | Strictly isolates grading from computer vision, enabling headless, fast server/CLI execution and zero C++ ABI risks. |

---

## 18. Risks and Mitigations

| Risk | Impact | Mitigation Strategy |
| :--- | :--- | :--- |
| **Ambiguous Marks Inadvertently Penalized** | Candidate unfairly marked wrong due to smudged erasure. | Status transitions preserve `Ambiguous` status and trigger `review_required = true`; awarded score defaults to $0.000$ and original M4 reason is preserved. |
| **Floating-Point Score Discrepancies** | Rank calculation drift in competitive exams. | All arithmetic and string parsing utilizes fixed-point integer millimarks (`Score`). |
| **Accidental Overwrite of Answer Key File** | Loss of master scoring key if `--output` collides. | `paths_conflict` collision detection aborts execution before writing if an output destination targets the answer key path. |
| **Template and Answer Key Desynchronization** | Misaligned question IDs lead to invalid scores. | Strict pre-decode validation verifies question IDs, option labels, and template IDs. |

---

## 19. Future Extension Points

- **M7 Batch Pipeline:** Feeding directory-wide evaluation results into unified tabular CSV score rosters.
- **M8 Benchmark & Item Analysis:** Computing classical test theory metrics (question difficulty index $p$, discrimination index $D$, point-biserial correlation) from aggregate `QuestionEvaluation` data.
- **Section-Level Cutoffs:** Configurable section passing criteria (e.g. Physics $\ge 40\%$, Chemistry $\ge 40\%$).
- **PDF Scorecards:** Generating candidate-facing score reports with bubble overlays and itemized feedback.
