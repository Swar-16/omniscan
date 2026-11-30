# OMNISCAN M5 — Architecture and Algorithm Design
## Candidate Identification & Mapping (Consolidated Technical Specification & Blueprint)

---

## 1. Executive Summary

Milestone M5 introduces **Candidate Identification & Mapping** to OMNISCAN. Following the perspective rectification of physical answer sheets in Milestone M3 and the boundary-immune bubble measurement, feature extraction, and question-level response recognition established in Milestone M4, M5 provides the capability to:

1. Read the candidate identifier grid specification from a validated template.
2. Resolve candidate-ID bubble geometry in canonical image coordinates using M4's core coordinate mapping primitives without synthetic domain workarounds.
3. Measure candidate-ID bubbles using the existing M4 concentric sampling engine with active neighbor exclusion and an explicit candidate section baseline eligibility algorithm.
4. Classify the ten possible digit positions ($0\text{ through }9$) in each column under verified winning-margin constraints and strict multiple-mark precedence.
5. Decode the six-column grid into a candidate identifier string while strictly preserving leading zeros and identifying partial, blank, or ambiguous marks.
6. Ingest, validate, and query an external candidate mapping CSV file to resolve the decoded identifier to a verified student roll number and name.
7. Record comprehensive diagnostics, structured JSON telemetry (with backward-compatible v2 schema versioning), and visual debug overlays for candidate identification without disrupting M4 question recognition.
8. Integrate with the existing CLI command:
   $$\text{omniscan process } <\text{IMAGE}> \text{ --template } <\text{TEMPLATE}> \text{ [--candidate-mapping } <\text{MAPPING}>]$$

### 1.1 The Core Mission of Milestone M5
In academic and competitive examinations, test-taker identification is mission-critical. A defect or ambiguity in candidate identification must never result in an arbitrary guess or silent truncation of leading zeros. The mathematical mission of M5 is:

$$\mathcal{I}_{\text{canonical}} \times \mathcal{T}_{\text{template}} \times \mathcal{M}_{\text{mapping}} \longrightarrow \mathcal{R}_{\text{candidate\_decoding}} \times \mathcal{R}_{\text{candidate\_identity}} \times \mathcal{R}_{\text{responses}} \times \mathcal{D}_{\text{diagnostics}}$$

Where:
- $\mathcal{I}_{\text{canonical}}$ is the rectified canonical sheet raster produced by M3.
- $\mathcal{T}_{\text{template}}$ is the validated template containing question sections and `candidate_id` layout.
- $\mathcal{M}_{\text{mapping}}$ is the optional external candidate mapping roster.
- $\mathcal{R}_{\text{candidate\_decoding}}$ is the optical decoding result read from the bubbles (`Complete`, `Partial`, or `Blank`).
- $\mathcal{R}_{\text{candidate\_identity}}$ is the administrative resolution result (`Resolved`, `DecodedOnly`, `UnknownCode`, `Ambiguous`, or `Unresolved`).
- $\mathcal{R}_{\text{responses}}$ is the existing M4 question responses.
- $\mathcal{D}_{\text{diagnostics}}$ is the complete telemetry, microsecond timing, and visual overlay package.

---

## 2. Repository Audit & Verified Baseline

### 2.1 Verified Git Baseline
- **Active Branch:** `feat/m5-candidate-id-extraction`
- **Verified Test Suite Baseline:** **250+ passed; 0 failed; 0 ignored** across all debug and release profiles.
- **Quality Gates:** `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --all-targets`, and `git diff --check` all pass with code `0`.

### 2.2 Source Inspection of Established M4 Constants
Inspection of the actual Rust implementation in `src/recognition/` confirms the exact values established in M4:

| Parameter | Source Location | Exact Implementation Value | Semantics & Role in Sampling Pipeline |
| :--- | :--- | :---: | :--- |
| `interior_erosion_factor` | [`src/recognition/geometry.rs:606`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/geometry.rs#L606) | `0.75` | Radial erosion scaling to define inner sampling disk; completely excludes printed stroke borders. |
| `bg_annulus_inner_factor` | [`src/recognition/geometry.rs:607`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/geometry.rs#L607) | `1.25` | Inner radius of local background reference ring; excludes bubble outline deadband. |
| `bg_annulus_outer_factor` | [`src/recognition/geometry.rs:608`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/geometry.rs#L608) | `1.60` | Outer boundary of local background reference ring. |
| `neighbor_exclusion_factor` | [`src/recognition/sampling.rs:208`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/sampling.rs#L208) | `1.60` | Normalized distance $\mu$ below which candidate pixels are masked by neighbors (matches `bg_annulus_outer_factor`). |
| `min_background_samples` | [`src/recognition/sampling.rs:205`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/sampling.rs#L205) | `20` | Lower bound in $\max(20, \lfloor 0.25 \times \text{expected\_bg\_area}\rfloor)$. |
| `max_background_std_dev` | [`src/recognition/sampling.rs:206`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/sampling.rs#L206) | `25.0` | Maximum background standard deviation before flagging high variance / non-uniformity. |
| `background_trim_percentile` | [`src/recognition/sampling.rs:207`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/sampling.rs#L207) | `0.30` | Lower-tail trimming: discards lowest 30% of background samples to remove stroke intrusions. |
| `blank_threshold` | [`src/recognition/classification.rs:169`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/classification.rs#L169) | `0.15` | Composite fill threshold below which a bubble is classified as Blank. |
| `filled_threshold` | [`src/recognition/classification.rs:170`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/classification.rs#L170) | `0.35` | Composite fill threshold above which a bubble is classified as Filled. |
| `min_winning_margin` | [`src/recognition/classification.rs:174`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/classification.rs#L174) | `0.15` | Minimum margin $\Delta = F_{(1)} - F_{(2)}$ required between top candidate and runner-up. |
| `max_interior_variance` | [`src/recognition/classification.rs:171`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/classification.rs#L171) | `650.0` | Interior variance threshold flagging erasure smudges. |
| `min_quadrant_symmetry` | [`src/recognition/classification.rs:172`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/classification.rs#L172) | `0.50` | Minimum 4-quadrant topological fill symmetry for filled marks. |

> [!IMPORTANT]
> Milestone M5 **inherits the existing `GeometryConfig`, `SamplingConfig`, and `ClassifierConfig` completely unchanged**. There are no candidate-specific sampling overrides or divergent thresholds.

---

## 3. M5 Architectural Principles

The M5 design adheres to the following principles:

1. **Zero Duplicate Recognition Engines:**
   All candidate ID bubbles must be sampled via M4's `measure_bubble` and classified via M4's `classify_bubble` / `classify_options`.
2. **Decoupled Optical Decoding vs. Administrative Resolution:**
   Reading digits off a sheet (decoding) and looking up a student in a roster (resolution) are separate operations. Optical decoding results must be preserved even if no mapping file is provided.
3. **Leading-Zero Invariance:**
   Candidate identifiers are strictly strings of ASCII numeric characters (`^[0-9]{6}$` or `[char; 6]`), never integer primitives (`u32`, `u64`). Identifiers such as `"004271"` retain leading zeros across all domain models, parsers, and serializations.
4. **Never Silently Guess:**
   If a digit column is blank, smudged, doubly marked, or ambiguous, OMNISCAN must never guess a digit or default to `'0'`. Defective identifiers must remain explicitly unresolved or partial.
5. **Multiple-Mark Precedence:**
   If two or more bubbles in a column are confidently classified as `ClassificationState::Filled`, this must produce `DigitColumnOutcome::Multiple`. Winning-margin demotion is strictly prohibited from erasing confirmed multiple-mark evidence into a single uncertain or decoded winner, and multiple marks must never be evaluated using raw composite fill thresholds alone.
6. **No Unsafe Global Background Fallback:**
   If candidate-specific background estimation cannot produce a reliable baseline, background is flagged as `Unreliable` and uncertainty propagates explicitly.
7. **Fatal Configuration vs. Non-Fatal Review:**
   Malformed CSV rosters, duplicate candidate IDs, or duplicate roll numbers in a mapping file are fatal configuration errors that halt processing before scan decoding. In contrast, an unscanned bubble, an ambiguous mark, or an unknown student code on a scan is a non-fatal review condition (`review_required: true`, exit code 0).
8. **Private Computer Vision Types:**
   All candidate ID decoding, parsing, and mapping logic is implemented in safe, pure Rust. OpenCV types remain strictly confined behind the imaging abstraction layer.

---

## 4. System Context & Processing Pipeline

```mermaid
flowchart TD
    Scan["Ingested Scan Image"] --> M3["M3 Registration & Perspective Rectification"]
    M3 --> Rect["Canonical Rectified Raster (W x H)"]
    
    Template["Validated Template (.json)"] --> Geo["M5A Generic Geometry Resolver"]
    Geo --> SheetGeo["ResolvedSheetGeometry<br>(Questions + Candidate ID Grid)"]
    
    Rect --> BaseEst["M5A Candidate Baseline Estimator Pass"]
    SheetGeo --> BaseEst
    BaseEst --> BaseVal["Candidate Section Baseline (Option<f64>)"]
    
    Rect --> Sampler["M5A Per-Bubble Feature Sampling Pass"]
    SheetGeo --> Sampler
    BaseVal --> Sampler
    Sampler --> SheetMeas["SheetMeasurement<br>(Question Measurements + Candidate ID Measurements)"]
    
    SheetMeas --> M4C["M4C Bubble Classifier"]
    M4C --> Class["Bubble Classifications (60 Digits + N Questions)"]
    
    Class --> QAgg["M4D Question Aggregator"]
    QAgg --> QResp["Question Responses"]
    
    Class --> ColDec["M5B Column Decision Engine<br>(Precedence & Margin Verification)"]
    ColDec --> DecodedID["DecodedCandidateId<br>(Complete / Partial / Blank)"]
    
    MapFile["Candidate Mapping (.csv)"] --> MapParser["M5C Mapping Parser & Validator"]
    MapParser --> MapTable["CandidateMapping (In-Memory Table)"]
    
    DecodedID --> Resolver["M5C Candidate Resolver"]
    MapTable -.-> Resolver
    Resolver --> IdentityResult["CandidateIdentityResult<br>(Resolved / DecodedOnly / UnknownCode / Ambiguous / Unresolved)"]
    
    QResp --> RepGen["M5D Report Generator"]
    DecodedID --> RepGen
    IdentityResult --> RepGen
    RepGen --> ResJSON["results.json (v2 Schema)"]
    
    Rect --> Overlay["M5D Debug Overlay Renderer"]
    SheetGeo --> Overlay
    Class --> Overlay
    IdentityResult --> Overlay
    Overlay --> OverPNG["overlay.png"]
```

---

## 5. Geometry Architecture

### 5.1 Coordinate Mapping Specification
The template definition for candidate ID is defined in `CandidateIdLayout` (`src/layout/mod.rs`):
- `origin: Point2D` (normalized $[0.0, 1.0]$ page coordinates)
- `digit_columns: usize` (fixed to 6)
- `digits_per_column: usize` (fixed to 10)
- `column_spacing: f64` (normalized horizontal distance between adjacent column centers)
- `row_spacing: f64` (normalized vertical distance between adjacent row centers)
- `bubble_radius: f64` (normalized bubble radius)

For column index $c \in [0, 5]$ (left-to-right) and digit row index $r \in [0, 9]$ (top-to-bottom):
- **Normalized Coordinates:**
  $$u_{c} = \text{origin.x} + c \cdot \text{column\_spacing}$$
  $$v_{r} = \text{origin.y} + r \cdot \text{row\_spacing}$$

- **Canonical Pixel Coordinates (Zero-Offset Lattice Convention):**
  $$x_c = u_{c} \cdot W_{\text{canonical}} = (\text{origin.x} + c \cdot \text{column\_spacing}) \cdot W_{\text{canonical}}$$
  $$y_r = v_{r} \cdot H_{\text{canonical}} = (\text{origin.y} + r \cdot \text{row\_spacing}) \cdot H_{\text{canonical}}$$

- **Isotropic Radius Scaling:**
  $$\text{radius\_px} = \text{bubble\_radius} \cdot W_{\text{canonical}}$$

### 5.2 Elimination of Fake `OptionLayout` Workarounds
In M4A, `resolve_bubble_geometry` takes `&OptionLayout`, which belongs specifically to assessment questions. Constructing 60 dummy `OptionLayout` structs to resolve candidate ID bubbles introduces coupling and semantic confusion.

**Architectural Solution:** Extract a lower-level generic resolution primitive in `src/recognition/geometry.rs`:
```rust
pub fn resolve_bubble_geometry_core(
    context_id: &str,
    label: &str,
    center: Point2D,
    radius: f64,
    shape: OptionShape,
    canonical_width: u32,
    canonical_height: u32,
    config: &GeometryConfig,
) -> Result<ResolvedBubbleGeometry>
```
1. `resolve_bubble_geometry` (for questions) forwards directly:
   ```rust
   resolve_bubble_geometry_core(
       question_id,
       &option.label,
       option.center,
       option.radius,
       option.shape,
       canonical_width,
       canonical_height,
       config,
   )
   ```
2. `resolve_candidate_id_geometry` invokes `resolve_bubble_geometry_core` for each $(c, r)$ pair with:
   - `context_id = format!("candidate_col_{c}")`
   - `label = r.to_string()`
   - `center = Point2D::new(u_c, v_r)`
   - `radius = layout.bubble_radius`
   - `shape = OptionShape::Circle`

This achieves complete code reuse and identical numerical validation (bounds, resolution, clipping, and discrete raster intersection) without synthetic domain objects.

### 5.3 Candidate ID Geometry Data Model
```rust
/// Resolved geometry for a single digit bubble in the candidate ID matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedDigitBubbleGeometry {
    pub column_index: usize,
    pub digit_value: u8,
    pub geometry: ResolvedBubbleGeometry,
}

/// Resolved geometry for one vertical digit column (10 digits).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedDigitColumnGeometry {
    pub column_index: usize,
    pub digits: Vec<ResolvedDigitBubbleGeometry>,
}

/// Resolved geometry for the complete 6x10 candidate ID grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedCandidateIdGeometry {
    pub id: String,
    pub columns: Vec<ResolvedDigitColumnGeometry>,
    pub bounding_box: PixelRect,
}

impl ResolvedCandidateIdGeometry {
    /// Iterates over all 60 resolved bubble geometries.
    pub fn all_bubbles(&self) -> impl Iterator<Item = &ResolvedBubbleGeometry> {
        self.columns.iter().flat_map(|col| col.digits.iter().map(|d| &d.geometry))
    }
}
```

`ResolvedSheetGeometry` is extended cleanly:
```rust
pub struct ResolvedSheetGeometry {
    pub template_id: String,
    pub canonical_dimensions: (u32, u32),
    pub candidate_id: Option<ResolvedCandidateIdGeometry>,
    pub questions: Vec<ResolvedQuestionGeometry>,
}
```

---

## 6. Sampling Architecture & Raster Traversal Specification

### 6.1 Explicit Sampling Pass Disambiguation
OMNISCAN does **not** perform a single physical raster traversal. The workflow is a **shared orchestration pipeline** operating on the same in-memory canonical raster, explicitly distinguished into two sequential pixel sampling passes:

1. **Section Baseline Estimation Pass:**
   Iterates over candidate and question bubbles, evaluates surviving background pixels of eligible reference bubbles with active neighbor masking, lower-tail trims samples, and computes section median baselines (`estimate_section_background`).
2. **Per-Bubble Feature Sampling Pass:**
   Iterates over all 180 bubbles, evaluates interior eroded disks and local background annuli, applies active neighbor masking, applies section fallback if local background is defective, and calculates multi-feature metrics (`measure_bubble`).

### 6.2 Candidate Baseline Application Semantics
Candidate ID bubbles form their own logical section (`"__candidate_id__"`). When `estimate_candidate_section_baseline` successfully calculates a baseline $B_{\text{candidate}}$:
- **Application Condition:** $B_{\text{candidate}}$ is passed to `measure_bubble` as `section_baseline: Option<f64>`.
- **Selective Fallback:** It applies **only** to bubbles with defective local background (surviving background samples $< \max(20, \lfloor 0.25 \times A_{\text{expected}}\rfloor)$ or standard deviation $> 25.0$).
- **Clean Local Background Preserved:** Bubbles with clean local background retain their own local mean and are marked `BackgroundStatus::LocalClean`. The section baseline is not applied.
- **Representation:** Bubbles that utilize the baseline are marked `BackgroundStatus::SectionFallback`.
- **Unavailable Baseline:** If $B_{\text{candidate}}$ is `None`, defective bubbles receive `BackgroundStatus::Unreliable`. Under `classify_bubble`, this forces `ClassificationState::Uncertain(ClassificationReason::UnreliableBackground)`.
- **100% Reuse of M4 Semantics:** Reuses lines 469-487 of `src/recognition/sampling.rs` unchanged.

### 6.3 Candidate Baseline Eligibility Algorithm
The assumption that outer grid bubbles necessarily provide clean background samples is rejected. Candidate-ID annuli may be contaminated by adjacent candidate bubbles, neighboring marks, printed grid lines, template graphics, uneven illumination, or sheet-edge clipping.

```text
Algorithm: EstimateCandidateSectionBaseline(candidate_bubbles: &[&ResolvedBubbleGeometry], all_bubbles: &[&ResolvedBubbleGeometry], gray_image: &GrayImage, config: &SamplingConfig) -> Option<f64>

Input:
  candidate_bubbles: Slice of references to the 60 candidate ID bubbles
  all_bubbles: Slice of all bubbles on sheet (for active neighbor masking)
  gray_image: Canonical grayscale raster
  config: SamplingConfig (min_background_samples = 20, max_background_std_dev = 25.0, background_trim_percentile = 0.30, neighbor_exclusion_factor = 1.60)

1. Initialize clean_means = []

2. For each bubble b in candidate_bubbles:
   a. Containment Gate:
      If b.containment == BoundaryContainment::InteriorClipped or b.containment == BoundaryContainment::AnnulusClipped:
        Continue to next bubble (clipped annuli are completely ineligible as baseline references)

   b. Active Neighbor Filtering:
      Let active_neighbors = all_bubbles.filter(n != b and n.bounding_box overlaps b.bounding_box)

   c. Pixel Accumulation & Neighbor Masking:
      Let raw_bg_samples = []
      For each pixel (u, v) in b.bounding_box:
        If b.is_background(u, v):
          Let masked = false
          For each n in active_neighbors:
            If n.bounding_box.contains(u, v) and n.normalized_distance(u, v) <= config.neighbor_exclusion_factor (1.60):
              masked = true
              break
          If not masked:
            Append gray_image.get_pixel(u, v) to raw_bg_samples

   d. Sample Count Sufficiency Gate:
      Let A_expected = b.shape_geometry.background_area_px()
      Let min_required = max(config.min_background_samples (20), floor(0.25 * A_expected))
      If length(raw_bg_samples) < min_required:
        Continue to next bubble (insufficient surviving samples)

   e. Lower-Tail Trimming Gate:
      Sort raw_bg_samples ascending
      Let trim_count = round(length(raw_bg_samples) * config.background_trim_percentile (0.30))
      Let surviving = raw_bg_samples[trim_count..]
      If surviving is empty:
        Continue to next bubble

   f. Local Variance / Contamination Gate:
      Let mean_bg = Mean(surviving)
      Let std_bg = StandardDeviation(surviving, mean_bg)
      If std_bg <= config.max_background_std_dev (25.0):
        Append mean_bg to clean_means
      Else:
        // Contaminated by printed grid lines or smudges; ineligible for baseline
        Continue to next bubble

3. Section Baseline Aggregation:
   If length(clean_means) < 3:
     // Insufficient eligible clean bubbles across candidate grid
     Return None

   Sort clean_means ascending
   Let median_baseline = clean_means[length(clean_means) / 2]
   Return Some(median_baseline)
```

**Non-Negotiable Rule:**
If `EstimateCandidateSectionBaseline` returns `None`, candidate bubbles with defective local backgrounds receive `BackgroundStatus::Unreliable`. This forces `ClassificationState::Uncertain(ClassificationReason::UnreliableBackground)`. **There is zero unsafe global page fallback.**

---

## 7. Digit Classification & Decoding Architecture

### 7.1 Separation of Classification and Decision
Classification evaluates optical evidence per bubble. Column decision evaluates the 10 options collectively to determine the single-choice outcome for that digit position.

### 7.2 Geometry Failure Contract: Annulus vs. Interior Clipping vs. Resolution Errors
In accordance with established M4 contracts:

1. **Recoverable Annulus Clipping:**
   If a bubble has `BoundaryContainment::AnnulusClipped` ([`src/recognition/geometry.rs:174`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/geometry.rs#L174)), the mark interior is fully intact. If local background samples are sufficient or section fallback succeeds, the measurement succeeds with status `MeasurementStatus::Valid` or `MeasurementStatus::AnnulusClippedRecovered`. It proceeds to normal classification and is **not fatal** to the column.
2. **Measurement-Level Failures (`InteriorClipped` and `InsufficientResolution`):**
   If a bubble interior is clipped by the raster edge, `measure_bubble` sets `MeasurementStatus::InteriorClipped`. If pixel area/radius is too small, it sets `MeasurementStatus::InsufficientResolution`.
   When evaluated by `classify_bubble` ([`src/recognition/classification.rs:262-280`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/classification.rs#L262-L280)), these statuses are mapped deterministically into `ClassificationState::Uncertain`:
   - `MeasurementStatus::InteriorClipped` $\to$ `ClassificationReason::InteriorClipped`
   - `MeasurementStatus::InsufficientResolution` $\to$ `ClassificationReason::InsufficientResolution`
   - `MeasurementStatus::UnreliableBackground` $\to$ `ClassificationReason::UnreliableBackground`
3. **Geometry-Resolution Errors (`EmptyRoiIntersection`, etc.):**
   If an entire candidate bubble or grid lies completely outside the image raster, geometry resolution fails with `RecognitionError::EmptyRoiIntersection` ([`src/recognition/error.rs:68`](file:///c:/C/Sem-7/Digital_Image_Processing/omniscan/src/recognition/error.rs#L68)) before sampling begins. At the candidate ID boundary, unresolvable geometry produces `CandidateIdentityResult::Unresolved { reason: UnresolvedIdentityReason::BoundaryClipped, ... }`.

### 7.3 Decision Semantics & Multiple-Mark Precedence
The column decision algorithm operates strictly on the 10 initial M4 `ClassificationState` values, not raw fill thresholds.

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DigitColumnOutcome {
    /// Exactly one digit bubble is confidently filled, remaining 9 blank, margin satisfied.
    Decoded {
        digit: char,
        confidence: f64,
        fill_ratio: f64,
    },
    /// All ten digit bubbles in the column are confidently blank.
    Blank {
        mean_confidence: f64,
    },
    /// Two or more digit bubbles are confidently classified as `ClassificationState::Filled`.
    Multiple {
        digits: Vec<char>,
        confidences: Vec<f64>,
    },
    /// One or more bubbles are uncertain (marginal, erasure, smudge, margin defect, clipping).
    Uncertain {
        reason: ClassificationReason,
        contending_digits: Vec<char>,
    },
}
```

#### Final Column Decision Algorithm (Pseudocode)

```text
Algorithm: InterpretDigitColumn(options: &[BubbleMeasurement], config: &ClassifierConfig) -> DigitColumnOutcome

Input:
  options: 10 measurements for digits 0..9 in column c
  config: ClassifierConfig (filled_threshold = 0.35, blank_threshold = 0.15, min_winning_margin = 0.15)

1. Individual Bubble Classification:
   // Obtain original M4 classifications without margin mutation
   Let initial_classifications = options.map(opt => classify_bubble(opt, config))

2. Partition by ClassificationState:
   Let confidently_filled = []
   Let confidently_blank = []
   Let uncertain = []

   For i from 0 to 9:
     Match initial_classifications[i].state:
       Filled => Append (i as char, options[i].features.composite_fill, initial_classifications[i].confidence) to confidently_filled
       Blank => Append (i as char, initial_classifications[i].confidence) to confidently_blank
       Uncertain => Append (i as char, initial_classifications[i].reason) to uncertain

3. Evaluate Decision Precedence:

   Precedence 1: Two or More Confidently Filled
   If length(confidently_filled) >= 2:
     // Invariant: Multiple positive marks must be preserved as Multiple.
     // Winning-margin demotion is prohibited from erasing this evidence.
     Return DigitColumnOutcome::Multiple(confidently_filled.digits, confidently_filled.confidences)

   Precedence 2: Exactly One Confidently Filled AND At Least One Uncertain
   If length(confidently_filled) == 1 and length(uncertain) >= 1:
     // Invariant: Never decode a digit when another bubble remains Uncertain.
     Let primary_reason = uncertain[0].reason
     Return DigitColumnOutcome::Uncertain(primary_reason, [confidently_filled[0].digit, uncertain.digits])

   Precedence 3: Zero Confidently Filled AND At Least One Uncertain
   If length(confidently_filled) == 0 and length(uncertain) >= 1:
     Let primary_reason = uncertain[0].reason
     Return DigitColumnOutcome::Uncertain(primary_reason, uncertain.digits)

   Precedence 4: Exactly One Confidently Filled AND Nine Confidently Blank
   If length(confidently_filled) == 1 and length(confidently_blank) == 9:
     Let (winner_digit, winner_fill, winner_conf) = confidently_filled[0]

     // Margin Verification:
     Let runner_up_fill = Max(options[j].features.composite_fill for j != winner_digit)
     If (winner_fill - runner_up_fill) >= config.min_winning_margin (0.15):
       Return DigitColumnOutcome::Decoded(winner_digit, winner_conf, winner_fill)
     Else:
       Return DigitColumnOutcome::Uncertain(ClassificationReason::InsufficientMargin, [winner_digit])

   Precedence 5: All Ten Confidently Blank
   If length(confidently_blank) == 10:
     Let mean_conf = Mean(confidently_blank.confidences)
     Return DigitColumnOutcome::Blank(mean_conf)

   Fallback:
   Return DigitColumnOutcome::Uncertain(ClassificationReason::MarginalFill, [])
```

### 7.4 Final Column Decision Truth Table

| Confidently Filled (`ClassificationState::Filled`) | Confidently Blank (`ClassificationState::Blank`) | Uncertain (`ClassificationState::Uncertain`) | Runner-Up Margin $\Delta = F_{(1)} - F_{(2)}$ | Final Column Outcome | Invariant / Technical Rationale |
| :---: | :---: | :---: | :---: | :--- | :--- |
| **0** | **10** | **0** | N/A | `DigitColumnOutcome::Blank` | All 10 bubbles clean blank. No mark attempted. |
| **1** | **9** | **0** | $\Delta \ge 0.15$ | `DigitColumnOutcome::Decoded(d)` | Exactly 1 clean filled mark, margin satisfied. |
| **1** | **9** | **0** | $\Delta < 0.15$ | `DigitColumnOutcome::Uncertain(InsufficientMargin)` | Filled bubble fails required margin over runner-up. |
| **$\ge 2$** | Any | Any | Any | `DigitColumnOutcome::Multiple(digits)` | **Precedence 1:** Two or more bubbles classified as `Filled` produce `Multiple` regardless of runner-up margin or smudges. |
| **1** | $< 9$ | $\ge 1$ | Any | `DigitColumnOutcome::Uncertain(reason)` | **Precedence 2:** Never decode a digit when another bubble in column is uncertain. |
| **0** | $< 10$ | $\ge 1$ | Any | `DigitColumnOutcome::Uncertain(reason)` | **Precedence 3:** Faint mark, erasure, or smudge without confirmed winner. |
| Any | Any | Any | `MeasurementStatus::InteriorClipped` | `DigitColumnOutcome::Uncertain(InteriorClipped)` | Bubble interior clipped by raster edge (triggers Precedence 2/3). |
| Any | Any | Any | `MeasurementStatus::InsufficientResolution` | `DigitColumnOutcome::Uncertain(InsufficientResolution)` | Bubble sampling resolution too small (triggers Precedence 2/3). |

---

## 8. Candidate Identifier Assembly

### 8.1 Six-Position Assembly Representation
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecodedCandidateId {
    /// All 6 digit columns resolved cleanly to single numeric digits.
    Complete {
        candidate_id: String,
        confidence: f64,
        digits: [char; 6],
    },
    /// One or more digit columns could not be cleanly resolved.
    Partial {
        /// Display string with '?' for unresolved positions (e.g. "00?271").
        display_code: String,
        /// Explicit positional outcomes across all 6 columns.
        columns: Vec<DigitColumnOutcome>,
    },
    /// All 6 digit columns were completely blank.
    Blank {
        display_code: String, // Always "______"
    },
}
```

### 8.2 Assembly Invariants
1. **Length Invariant:** In `Complete`, `candidate_id.len() == 6`.
2. **Character Set Invariant:** Every character is an ASCII digit `'0'..='9'`.
3. **Leading-Zero Invariant:** Under no circumstances is `candidate_id` parsed as an integer. An identifier `"004271"` retains both leading zeros.
4. **Safety Invariant:** A `Partial` or `Blank` identifier is **never submitted to the candidate mapping resolver** as a valid search query.

---

## 9. Candidate Mapping Architecture & CSV Parser Specification

### 9.1 Mapping Format & Dependency Policy
OMNISCAN's candidate mapping file uses standard RFC 4180 comma-separated values (CSV).

```csv
candidate_id,roll_number,name
004271,ROLL-2026-042,Alice Smith
123456,ROLL-2026-101,Bob Johnson
908172,ROLL-2026-305,Charlie Brown
```

#### Dependency Decision
- **Crate:** In Phase 5C, `csv = "1.3"` will be added to `Cargo.toml`.
- **Justification:** Guarantees standard RFC 4180 compliance, native Serde mapping, robust quote escaping, and eliminates fragile hand-written delimiter splitting.

### 9.2 Parsing & Validation Contract (Edge Cases Fully Specified)

1. **Header Handling:**
   - **Required Headers:** `candidate_id` and `roll_number` (order-independent).
   - **Optional Header:** `name`.
   - **Case-Insensitive Duplicate Headers:** Header comparison is case-insensitive. Any duplicate header (e.g. `candidate_id` and `Candidate_ID`) triggers an immediate fatal error: `MappingError::DuplicateHeader { name, line: 1 }`.
   - **Extra Unknown Columns:** Columns beyond known headers (e.g. `email`, `section`) are **safely ignored**, allowing direct exports from student information systems.
   - **Missing Required Headers:** Triggers fatal error `MappingError::MissingRequiredHeader { missing_headers, line: 1 }`.
   - **BOM Handling:** UTF-8 BOM (`\u{FEFF}`) is stripped before header evaluation.
2. **Field Trimming & Formatting:**
   - `candidate_id`: Trimmed of leading/trailing ASCII whitespace. Must match `^[0-9]{6}$` exactly. Reject non-digits, negative signs, and lengths $\ne 6$. Never converted to numeric types.
   - `roll_number`: Trimmed of leading/trailing whitespace. Must be non-empty and at most 64 bytes.
   - `name`: Trimmed. If empty or whitespace-only, becomes `None`. Duplicate names across different students ARE permitted.
3. **Row & Syntax Edge Cases:**
   - **Missing Fields:** A record with fewer columns than defined headers triggers a fatal error: `MappingError::InvalidRecordLength { line, expected, actual }`.
   - **Empty Trailing Rows & Whitespace-Only Rows:** Safely ignored.
   - **Empty Files / Header-Only Files:** Trigger fatal error `MappingError::NoRecordsFound`.
   - **Invalid UTF-8:** Triggers fatal error `MappingError::Utf8Error { line, message }`.
   - **Quoting & Escapes:** RFC 4180 quoted fields containing commas (`"Smith, Jr., Alice"`) and escaped double quotes (`"Robert ""Bob"" Johnson"`) are supported natively by `csv`.
4. **Duplicate Detection:**
   - Every `candidate_id` must be unique. Duplicate IDs trigger a fatal configuration error identifying both line numbers:
     `Duplicate candidate_id '004271' at line 24 (previously defined at line 8)`
   - Every `roll_number` must be unique. Duplicate roll numbers trigger:
     `Duplicate roll_number 'ROLL-2026-042' at line 31 (previously defined at line 12)`

### 9.3 In-Memory Data Model
```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateRecord {
    pub candidate_id: String,
    pub roll_number: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CandidateMapping {
    by_candidate_id: HashMap<String, CandidateRecord>,
    by_roll_number: HashMap<String, (String, usize)>, // roll_number -> (candidate_id, line_number)
}

impl CandidateMapping {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self, OmniscanError>;
    pub fn lookup(&self, candidate_id: &str) -> Option<&CandidateRecord>;
    pub fn len(&self) -> usize;
}
```

---

## 10. Candidate Identity Domain Contracts

### 10.1 Separation of Optical Decoding and Identity Resolution
`SheetRecognitionReport` maintains two distinct fields:
1. `candidate_id_decoding: Option<DecodedCandidateId>` (what was optically read from the sheet)
2. `candidate_identity: Option<CandidateIdentityResult>` (the administrative resolution outcome)

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CandidateIdentityResult {
    /// Complete ID decoded and matched a unique record in mapping file.
    Resolved {
        candidate_id: String,
        roll_number: String,
        name: Option<String>,
        confidence: f64,
    },
    /// Complete ID decoded, but no mapping file was provided to CLI.
    DecodedOnly {
        candidate_id: String,
        confidence: f64,
    },
    /// Complete ID decoded, mapping file supplied, but ID absent from mapping.
    UnknownCode {
        candidate_id: String,
        confidence: f64,
    },
    /// Multiple marks, marginal fill, or erasures prevent unique identification.
    Ambiguous {
        display_code: String,
        reason: AmbiguousIdentityReason,
        columns: Vec<DigitColumnOutcome>,
    },
    /// The ID region is unreadable, completely blank, or clipped.
    Unresolved {
        display_code: String,
        reason: UnresolvedIdentityReason,
        columns: Vec<DigitColumnOutcome>,
    },
}
```

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbiguousIdentityReason {
    ConflictingMarks,
    MarginalFill,
    SuspectedErasure,
    InsufficientWinningMargin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedIdentityReason {
    AllBlank,
    IncompleteDigits,
    BoundaryClipped,
    InsufficientResolution,
}
```

### 10.2 Identity Resolution Decision Table

The relationship between optical mark decoding (`DecodedCandidateId`), mapping file availability, roster query result, and final identity resolution is defined explicitly below:

| Optical Decoding State (`candidate_id_decoding`) | Mapping File Supplied (`--candidate-mapping`) | Mapping Table Roster Match | Candidate Identity Result (`candidate_identity`) | Review Required? | Exit Code |
| :--- | :---: | :---: | :--- | :---: | :---: |
| **`Complete { candidate_id, .. }`** | **Yes** | **Match Found** | `Resolved { candidate_id, roll_number, name, confidence }` | **No** (if questions clean) | `0` |
| **`Complete { candidate_id, .. }`** | **No** | N/A | `DecodedOnly { candidate_id, confidence }` | **No** (if questions clean) | `0` |
| **`Complete { candidate_id, .. }`** | **Yes** | **No Match** | `UnknownCode { candidate_id, confidence }` | **Yes** | `0` |
| **`Partial { display_code, .. }`** | Irrelevant | Irrelevant | `Ambiguous { display_code, reason, columns }` | **Yes** | `0` |
| **`Blank { display_code }`** | Irrelevant | Irrelevant | `Unresolved { display_code, reason: AllBlank, columns }` | **Yes** | `0` |
| **None (Template lacks ID)** | **No** | N/A | `None` (omitted from report) | N/A | `0` |
| **None (Template lacks ID)** | **Yes** | N/A | **Fatal Configuration Error** (`OmniscanError::Config`) | N/A | `1` |

---

## 11. Error Taxonomy

OMNISCAN strictly separates fatal configuration errors from non-fatal review conditions:

```mermaid
flowchart TD
    Err["Condition Encountered"] --> Split{"Error Severity"}
    
    Split -->|Fatal Configuration| Fatal["Exit Non-Zero (code 1)<br>OmniscanError"]
    Split -->|Non-Fatal Recognition State| NonFatal["Exit Zero (code 0)<br>Recorded in results.json & overlay.png<br>review_required = true"]
    
    Fatal --> F1["Mapping File Not Found / Unreadable"]
    Fatal --> F2["CSV Syntax Malformed"]
    Fatal --> F3["Duplicate candidate_id in CSV"]
    Fatal --> F4["Duplicate roll_number in CSV"]
    Fatal --> F5["Mapping supplied for Template without ID"]
    
    NonFatal --> N1["UnknownCode (clean ID not in roster)"]
    NonFatal --> N2["Ambiguous (multiple marks, marginal fill)"]
    NonFatal --> N3["Unresolved (all blank, incomplete columns)"]
```

---

## 12. Diagnostics, Telemetry & Report Schema Compatibility

### 12.1 Schema Versioning & Report Definitions
- **Existing Schema Version:** `"omniscan-recognition-report-v1"`
- **Proposed M5 Schema Version:** `"omniscan-recognition-report-v2"`

#### Report Struct:
```rust
pub const RECOGNITION_REPORT_SCHEMA_VERSION: &str = "omniscan-recognition-report-v2";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetRecognitionReport {
    pub schema_version: String,
    pub template_id: String,
    pub source_image: String,
    pub outcome: RecognitionOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_id_decoding: Option<DecodedCandidateId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_identity: Option<CandidateIdentityResult>,
    pub summary: RecognitionSummary,
    pub stage_timings: RecognitionStageTimings,
    pub responses: Vec<QuestionResponse>,
}
```

#### Preserving Existing `RecognitionStageTimings` Telemetry:
In accordance with review directives, **`RecognitionStageTimings` is NOT expanded with new public telemetry fields**. All existing fields are preserved unchanged:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecognitionStageTimings {
    pub geometry_resolution_us: u64,
    pub sampling_and_features_us: u64,
    pub classification_us: u64,
    pub aggregation_us: u64,
    pub overlay_rendering_us: u64,
    pub total_recognition_us: u64,
}
```
In M5 execution:
- `geometry_resolution_us` records geometry resolution for questions and candidate ID grid.
- `sampling_and_features_us` records baseline estimation and per-bubble feature sampling for questions and candidate ID grid.
- `classification_us` records bubble classification for questions and candidate ID grid.
- `aggregation_us` records question response aggregation, candidate ID column interpretation, identifier string assembly, and candidate roster lookup.
- Sub-stage timings (e.g. `candidate_baseline_estimation_us`, `mapping_ingestion_us`) are **benchmark-only measurements** and are not serialized in public JSON reports.

### 12.2 Report Compatibility Guarantees
1. **Deserialization Compatibility:**
   Any existing v1 report JSON (which lacks `candidate_id_decoding` and `candidate_identity`) deserializes cleanly into `SheetRecognitionReport` via Serde defaults (`candidate_id_decoding = None`, `candidate_identity = None`).
2. **Explicit Non-Equivalence Notice:**
   *Deserialization compatibility does NOT imply v1 serialization compatibility.* M5 systems strictly serialize reports with `schema_version = "omniscan-recognition-report-v2"`. External consumers that enforce strict v1 schema validation or reject unknown fields must be updated to ingest v2 reports.
3. **Regression Test Requirement:**
   A dedicated unit test (`test_v1_report_fixture_deserialization`) will ingest an actual M4 v1 JSON report fixture from disk and verify clean deserialization without error.

---

## 13. Visual Overlay Architecture

`render_debug_overlay` (`src/imaging/overlay.rs`) is extended to draw annotations over the candidate ID grid on the canonical rectified sheet raster:

1. **Candidate Bubble Rendering:**
   - Every digit bubble is drawn using M4's color palette:
     - **Green (`#00C800`):** Classified as `Filled` (the marked digit).
     - **Grey (`#808080`):** Classified as `Blank`.
     - **Orange (`#FFA500`):** Classified as `Uncertain` (erasure, marginal fill, unresolvable defect).
     - **Red (`#FF2020`):** Part of a `Multiple` marks conflict.
2. **Digit Value Guides:**
   - The corresponding digit character (`0`..`9`) is drawn adjacent to or within the bubble in high-contrast text (`cv::FONT_HERSHEY_SIMPLEX`, scale $0.35$, thickness $1$).
3. **Column Box Bounding Outline:**
   - A bounding box is rendered around each of the 6 columns. If a column has an ambiguous or multiple mark, the column bounding box is outlined in Red or Orange to alert human proctors during visual review.

---

## 14. CLI Integration & Execution Matrix

### 14.1 CLI Command Signature
```text
omniscan process <IMAGE> --template <TEMPLATE> [OPTIONS]

OPTIONS:
  -t, --template <TEMPLATE>             Path to template JSON
  -m, --candidate-mapping <MAPPING>     Path to candidate mapping CSV (M5)
  -o, --output <DIR>                    Output directory for artifacts
      --results-output <FILE>           Output path for results JSON
      --overlay-output <FILE>           Output path for overlay PNG
      --overwrite                       Overwrite existing files
```

### 14.2 Execution Behavior Matrix

| Template Candidate ID | `--candidate-mapping` Flag | Execution Behavior | Output Report State |
| :---: | :---: | :--- | :--- |
| **Configured** | **Provided** | Validates CSV $\to$ Measures 60 bubbles $\to$ Decodes ID $\to$ Resolves against CSV. | `Resolved` (if found) or `UnknownCode` (if not found). |
| **Configured** | **Omitted** | Measures 60 bubbles $\to$ Decodes ID $\to$ No roster lookup. | `DecodedOnly { candidate_id, confidence }`. |
| **Not Configured** | **Omitted** | Candidate ID processing is completely bypassed. | `candidate_identity: None`. |
| **Not Configured** | **Provided** | **Fatal Error:** Template has no candidate ID region, but mapping was supplied. | Rejects with `OmniscanError::Config` (exit code 1). |

---

## 15. Testing & Synthetic Fixture Strategy

### 15.1 Real-World Dataset Limitation Statement
> [!IMPORTANT]
> The 5,721 sheets in the Tamaulipas MCQ Exam Image Dataset were fully anonymized prior to public publication. No candidate identity mappings or roll numbers exist in the public dataset. Consequently, M5 verification cannot rely on real-world candidate rosters and must be rigorously verified using calibrated synthetic test fixtures.

### 15.2 Synthetic Fixture Catalog

#### Mapping CSV Fixtures (`tests/fixtures/candidate_mapping/`)
1. `valid_standard_mapping.csv`: 10 students with valid 6-digit IDs and roll numbers.
2. `valid_leading_zeros.csv`: Contains `"000001"`, `"004271"`, `"099999"` to verify leading-zero preservation.
3. `valid_quoted_fields.csv`: Names containing commas (`"Smith, Jr., Alice"`).
4. `invalid_duplicate_id.csv`: Two students sharing ID `"004271"`. Must be rejected.
5. `invalid_duplicate_roll.csv`: Two students sharing roll number `"ROLL-01"`. Must be rejected.
6. `invalid_short_id.csv`: 5-digit ID `"12345"`. Must be rejected.
7. `invalid_non_numeric.csv`: Alphanumeric ID `"A04271"`. Must be rejected.
8. `invalid_missing_header.csv`: Lacks `candidate_id` or `roll_number`. Must be rejected.
9. `malformed_quotes.csv`: Unbalanced quotation marks. Must be rejected.

#### Synthetic Image Fixtures
Using the existing synthetic sheet generator at $2480 \times 3508$ canonical resolution:
1. `synthetic_clean_candidate_id.png`: ID `"004271"`, cleanly filled with graphite fill $0.85$.
2. `synthetic_all_zeros_id.png`: ID `"000000"`, verifying row 0 marks across all 6 columns.
3. `synthetic_blank_id.png`: All 60 bubbles clean white ($F < 0.05$).
4. `synthetic_double_mark_id.png`: Column 2 has digits 3 and 8 filled ($F = 0.90, 0.85$).
5. `synthetic_erasure_id.png`: Column 4 has digit 5 erased (graphite smudge, variance $> 650$).
6. `synthetic_marginal_id.png`: Column 1 marked faintly ($F = 0.22$, inside hysteresis deadband).
7. `synthetic_clipped_id.png`: Candidate ID grid positioned over sheet boundary.

---

## 16. Performance Benchmark Methodology

Unsupported hard latency guarantees are replaced with a reproducible benchmark methodology:

### 16.1 Benchmark Specification
- **Hardware Profile:** x86_64, 8 physical cores, 16 GB RAM (Windows 11 reference environment).
- **Compilation Mode:** `cargo bench` or `cargo test --release`.
- **Workload:** $2480 \times 3508$ canonical raster, 120 question bubbles + 60 candidate ID bubbles = 180 bubbles total.
- **Warmup & Measurement:** 5 warmup iterations followed by 30 measured runs.
- **Reported Statistics:** **Median** latency target, with 95th-percentile ($\text{P}_{95}$) reported for variance tracking.

### 16.2 Stage Breakdown & Coherent Benchmark Targets
All targets apply to median execution times and are explicitly unverified provisional targets until empirical benchmark testing:

1. **Geometry Resolution (`geometry_resolution_us`):** Target $\le 2.0\text{ ms}$.
2. **Unified Concentric Sampling (`sampling_and_features_us`):** Target $\le 30.0\text{ ms}$ (includes baseline estimation pass $\le 4.0\text{ ms}$ + per-bubble sampling pass $\le 25.0\text{ ms}$ for all 180 bubbles).
3. **Classification & Aggregation (`classification_us` + `aggregation_us`):** Target $\le 3.0\text{ ms}$ (includes candidate column interpretation $\le 0.5\text{ ms}$ + candidate roster lookup $\le 0.05\text{ ms}$).
   - **Core Recognition Subtotal (without overlay, without mapping ingestion):** Target $\le 35.0\text{ ms}$.
4. **Visual Debug Overlay Rendering (`overlay_rendering_us`):** Target $\le 20.0\text{ ms}$ (optional imaging pass).
   - **Total End-to-End Recognition (with overlay):** Target $\le 55.0\text{ ms}$.
5. **Benchmark-Only Sub-Stage Measurements (Not Public Telemetry):**
   - `candidate_baseline_estimation_us`: Target $\le 4.0\text{ ms}$ (sub-stage of sampling).
   - `mapping_ingestion_us`: Target $\le 5.0\text{ ms}$ for 1,000-record CSV (executed at CLI startup before image decoding).
6. **Excluded Stages:** Image decoding (M2) and perspective rectification (M3).

---

## 17. Phase Breakdown & Implementation Contracts

### Phase 5A: Candidate ID Geometry & Sampling Integration
- **Objective:** Extract `resolve_bubble_geometry_core`, resolve 60 candidate ID bubbles into canonical pixel space, and measure optical features with neighbor exclusion and baseline eligibility.
- **Files Modified:** `src/recognition/geometry.rs`, `src/recognition/sampling.rs`, `src/recognition/mod.rs`.
- **Public Types / APIs:**
  - `resolve_bubble_geometry_core(...) -> Result<ResolvedBubbleGeometry>`
  - `resolve_candidate_id_geometry(...) -> Result<ResolvedCandidateIdGeometry>`
  - `estimate_candidate_section_baseline(candidate_bubbles: &[&ResolvedBubbleGeometry], all_bubbles: &[&ResolvedBubbleGeometry], gray_image: &GrayImage, config: &SamplingConfig) -> Option<f64>`
  - `ResolvedCandidateIdGeometry`, `ResolvedDigitColumnGeometry`, `ResolvedDigitBubbleGeometry`
  - `CandidateIdMeasurement`, `DigitColumnMeasurement`
- **Acceptance Criteria:**
  - 60 bubbles mapped to pixel coordinates matching `origin + col * col_spacing, origin + row * row_spacing`.
  - Candidate ID bubbles excluded from each other's background annuli via `active_neighbors` ($\mu \le 1.60$).
  - Candidate baseline eligibility requires $\ge 3$ clean, unclipped bubbles. Emits `None` if $< 3$ bubbles qualify.
  - Annulus clipped bubbles are recoverable if background is clean or fallback succeeds; interior clipped bubbles produce `MeasurementStatus::InteriorClipped`.
  - Zero heap re-allocations inside inner sampling loops.
  - All existing M4 tests pass without regression.

### Phase 5B: Digit Column Classification & Identifier Decoding
- **Objective:** Interpret the 10 options of each column under strict multiple-mark precedence and assemble length-6 identifier strings.
- **Files Created:** `src/candidate/mod.rs`, `src/candidate/decoding.rs`.
- **Files Modified:** `src/lib.rs`, `src/recognition/mod.rs`.
- **Public Types / APIs:**
  - `DigitColumnOutcome` (`Decoded`, `Blank`, `Multiple`, `Uncertain`)
  - `DecodedCandidateId` (`Complete`, `Partial`, `Blank`)
  - `decode_candidate_id(measurement: &CandidateIdMeasurement, config: &ClassifierConfig) -> DecodedCandidateId`
- **Acceptance Criteria:**
  - Decodes `"004271"` and `"000000"` with leading zeros intact.
  - Precedence 1: Two or more bubbles classified as `ClassificationState::Filled` $\to$ `DigitColumnOutcome::Multiple(digits)`. Winning-margin demotion never erases confirmed multiple-mark evidence.
  - Precedence 2: 1 filled + $\ge 1$ uncertain $\to$ `Uncertain`.
  - Precedence 3: 0 filled + $\ge 1$ uncertain $\to$ `Uncertain`.
  - Precedence 4: 1 filled + 9 blank $\to$ verify margin $\Delta \ge 0.15$.
  - Precedence 5: 10 blank $\to$ `Blank`.
  - Partial patterns emit `"00?271"` with explicit column defect diagnostics.

### Phase 5C: Candidate Mapping Domain, Parser & Resolver
- **Objective:** Ingest and validate external candidate mapping CSV files using `csv = "1.3"`, index candidates in memory, and resolve decoded identifiers.
- **Files Created:** `src/candidate/mapping.rs`, `src/candidate/error.rs`.
- **Files Modified:** `src/candidate/mod.rs`, `Cargo.toml`.
- **Public Types / APIs:**
  - `CandidateRecord`, `CandidateMapping`
  - `CandidateIdentityResult` (`Resolved`, `DecodedOnly`, `UnknownCode`, `Ambiguous`, `Unresolved`)
  - `resolve_candidate_identity(decoded: &DecodedCandidateId, mapping: Option<&CandidateMapping>) -> CandidateIdentityResult`
- **Acceptance Criteria:**
  - Parses RFC 4180 CSV with quotes, CRLF, and BOM headers.
  - Case-insensitive duplicate headers trigger `MappingError::DuplicateHeader`. Extra unknown columns are ignored.
  - Rejects duplicate `candidate_id` or duplicate `roll_number` with line-numbered errors identifying both lines.
  - Clean decoded IDs match correctly against mapping table.
  - Clean but unmapped ID produces `UnknownCode`.

### Phase 5D: End-to-End Orchestration, Diagnostics, Overlay & CLI
- **Objective:** Integrate M5 into `omniscan process`, update `SheetRecognitionReport` to v2 schema, update `overlay.png`, and verify the entire pipeline.
- **Files Modified:** `src/cli.rs`, `src/main.rs`, `src/recognition/diagnostics.rs`, `src/imaging/overlay.rs`, `src/imaging/alignment/pipeline.rs`.
- **New Test Suite:** `tests/cli_process_m5_tests.rs`.
- **Acceptance Criteria:**
  - `omniscan process` supports `--candidate-mapping <CSV>`.
  - Early validation catches mapping errors before scan decoding.
  - `results.json` includes both `candidate_id_decoding` and `candidate_identity`.
  - `RecognitionStageTimings` fields preserved without unnecessary schema expansion.
  - Existing v1 JSON reports deserialize cleanly into updated Rust structs.
  - `overlay.png` renders color-coded digit annotations across the 60 candidate bubbles.
  - All quality gates pass (`cargo fmt`, `cargo clippy -D warnings`, `cargo test --release`, `git diff --check`).

---

## 18. Technical Risks & Mitigations

| Technical Risk | Probability | Severity | Mitigation Strategy |
| :--- | :---: | :---: | :--- |
| **Annulus Contamination in Dense Grid** | High | High | All 60 bubbles included in `neighbor_bubbles` with `neighbor_exclusion_factor = 1.60`. Explicit baseline eligibility algorithm requires $\ge 3$ clean, unclipped bubbles. |
| **Leading-Zero Loss** | Medium | Critical | Prohibit integer types for candidate IDs across all data structures, parsers, and serializations. Enforce `[char; 6]` / `String` regex validation `^[0-9]{6}$`. |
| **Multiple Mark Masked by Winning Margin** | Medium | High | Implement explicit precedence rule in `InterpretDigitColumn`: if two or more bubbles are classified as `ClassificationState::Filled`, emit `DigitColumnOutcome::Multiple` before applying winning-margin checks. Multiple marks must never be determined from raw fill thresholds alone. |
| **Malformed Non-Standard CSV Files** | High | Medium | Adopt battle-tested `csv` crate; validate headers; strip BOM; emit line-numbered actionable errors. |
| **Regression of M4 Question Recognition** | Low | Critical | Candidate ID logic is additive. Run all 250+ existing regression tests on every phase. |

---

## 19. Open Design Decisions

All architectural trade-offs have been evaluated and resolved as follows:

1. **Mapping File Format:** Resolved. Standard RFC 4180 CSV via `csv = "1.3"` crate is adopted.
2. **Missing Mapping Argument:** Resolved. When `--candidate-mapping` is omitted, the candidate ID is decoded from the sheet and emitted as `DecodedOnly { candidate_id, confidence }`.
3. **Invalid Mapping File:** Resolved. Fatal configuration error that halts execution before scan processing.
4. **Duplicate Mapping Records:** Resolved. Duplicate candidate IDs or roll numbers are fatal configuration errors identifying both line numbers.
5. **Report Field Separation:** Resolved. Two distinct fields (`candidate_id_decoding` and `candidate_identity`) are serialized in `results.json`.
6. **Telemetry Scope:** Resolved. `RecognitionStageTimings` retains existing 6 fields; sub-stage measurements are benchmark-only instrumentation.

---

## 20. Definition of Milestone M5 Completion

Milestone M5 is complete when:

1. `CandidateIdLayout` is projected into canonical pixel space without fake `OptionLayout` workarounds.
2. Candidate ID bubbles are sampled in two distinct sampling passes (baseline estimation and per-bubble feature measurement) with neighbor masking ($\mu \le 1.60$) and an explicit baseline eligibility algorithm.
3. Digit columns are classified with strict multiple-mark precedence and winning-margin logic operating on initial `ClassificationState`.
4. Identifiers are assembled with strict leading-zero preservation.
5. RFC 4180 CSV candidate mapping rosters are parsed, validated, and queried in memory.
6. `SheetRecognitionReport` (`results.json`) records `candidate_id_decoding` and `candidate_identity` under v2 schema with backward deserialization compatibility.
7. Visual debug overlays (`overlay.png`) annotate all 60 candidate ID bubbles.
8. CLI command `omniscan process` supports `--candidate-mapping` across all execution combinations.
9. Comprehensive integration test suite `tests/cli_process_m5_tests.rs` passes.
10. All quality gates pass cleanly (`cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --release`, `git diff --check`).
11. No source code or documentation claims unperformed real-world validation.
