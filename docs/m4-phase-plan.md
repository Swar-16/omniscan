# OMNISCAN M4 — Phase Plan
## Bubble Analysis & Question-Level Response Interpretation (Consolidated Specification & Design Freeze)

---

## 1. Executive Summary & Phase Roadmap

Milestone M4 delivers the core Optical Mark Recognition (OMR) interpretation capabilities of OMNISCAN. Building on top of Milestone M3's verified sheet alignment and perspective rectification pipeline, M4 transforms the canonical rectified sheet raster into structured, verified question responses.

The milestone is organized into five sequential, tightly-scoped implementation phases:
- **Phase 4A: Bubble Geometry, Normalization & ROI Mapping** — Resolving normalized template coordinates to canonical pixel space across all supported M1 shapes (`Circle`, `Oval`, `Rectangle`), bounding box calculation, subpixel centroid tracking, and spatial boundary containment classification (`InteriorClipped`, `AnnulusClipped`, `Safe`).
- **Phase 4B: Bubble Sampling, Feature Extraction & Boundary Immunity** — Implementing concentric sampling masks (interior erosion disk and local background paper annulus), defending against background contamination via geometric bubble masking and 75th-percentile trimmed estimation, computing relative optical contrast, binary foreground density, interior variance, and 4-quadrant topological symmetry.
- **Phase 4C: Bubble Classification & Thresholding Models** — Classifying individual bubbles into `Filled`, `Empty`, or `Uncertain` states using a dual-threshold hysteresis model with variance and quadrant-symmetry gating.
- **Phase 4D: Question-Level Response Aggregation & Marking Semantics** — Aggregating option-level measurements into question-level `ResponseState` (`Selected`, `Blank`, `Multiple`, `Ambiguous`) via an exhaustive truth table, enforcing `SingleChoice` vs `MultipleSelect` rules, propagating measurement invalidity, and setting auditable `review_required` flags.
- **Phase 4E: Diagnostics Telemetry, Visual Overlays & CLI Integration** — Serializing structured JSON diagnostics, generating annotated visual debug overlay images, instrumenting microsecond stage timings, and integrating the complete bubble analysis pipeline into the `omniscan process` CLI command.

---

## 2. Phase Dependency Graph (DAG) & Sequential Milestones

```
 +-----------------------------------------------------------------------------------+
 | Milestone M3 Baseline: Rectified Canonical Sheet (RectifiedImage / ImageBuffer)  |
 +-----------------------------------------------------------------------------------+
                                           |
                                           v
 +-----------------------------------------------------------------------------------+
 | Phase 4A: Bubble Geometry, Normalization & ROI Mapping                            |
 | - Unit tests: tests/bubble_geometry_tests.rs                                      |
 | - Deliverable: src/recognition/geometry.rs                                        |
 +-----------------------------------------------------------------------------------+
                                           |
                                           v
 +-----------------------------------------------------------------------------------+
 | Phase 4B: Bubble Sampling, Feature Extraction & Boundary Immunity                 |
 | - Unit & Synthetic tests: tests/bubble_sampling_tests.rs                          |
 | - Deliverable: src/recognition/sampling.rs                                        |
 +-----------------------------------------------------------------------------------+
                                           |
                                           v
 +-----------------------------------------------------------------------------------+
 | Phase 4C: Bubble Classification & Thresholding Models                             |
 | - Unit tests: tests/bubble_classification_tests.rs                                |
 | - Deliverable: src/recognition/classifier.rs                                      |
 +-----------------------------------------------------------------------------------+
                                           |
                                           v
 +-----------------------------------------------------------------------------------+
 | Phase 4D: Question-Level Response Aggregation & Marking Semantics                |
 | - Domain logic tests: tests/response_aggregation_tests.rs                         |
 | - Deliverable: src/recognition/aggregation.rs                                     |
 +-----------------------------------------------------------------------------------+
                                           |
                                           v
 +-----------------------------------------------------------------------------------+
 | Phase 4E: Diagnostics Telemetry, Visual Overlays & CLI Integration                |
 | - Integration & CLI tests: tests/cli_process_m4_tests.rs                          |
 | - Deliverables: src/recognition/mod.rs, diagnostics.rs, src/imaging/overlay.rs    |
 +-----------------------------------------------------------------------------------+
```

---

## 3. Phase 4A: Bubble Geometry, Normalization & ROI Mapping

### 3.1 Objective
Translate normalized template layout coordinates $[0.0, 1.0] \times [0.0, 1.0]$ into continuous subpixel coordinates and discrete integer pixel bounding boxes on the canonical rectified sheet image, establishing safe sampling regions for all questions and options across all supported M1 shapes (`Circle`, `Oval`, `Rectangle`).

### 3.2 Scope & Concrete Deliverables
- Mathematical mapping from template $(x_{\text{norm}}, y_{\text{norm}}, r_{\text{norm}})$ to canonical pixel space $(u_c, v_c, r_{px})$.
- Shape-specific geometry handling:
  - `OptionShape::Circle`: Isotropic radius scaling $r_{px} = r_n \cdot W$.
  - `OptionShape::Oval`: Axis-aligned elliptical semi-axes $(a, b) = (r_n \cdot W, r_n \cdot W \cdot \lambda_{\text{oval}})$.
  - `OptionShape::Rectangle`: Axis-aligned rectangular half-dimensions $(a_w, a_h) = (r_n \cdot W, r_n \cdot W \cdot \lambda_{\text{rect}})$.
  - Template validation rejection of rotated or non-axis-aligned shapes (`TemplateError::UnsupportedShapeGeometry`).
- Discrete bounding-box integer snapping $[u_{\min}, u_{\max}] \times [v_{\min}, v_{\max}]$ with raster boundary clamping.
- Explicit spatial containment classification: `Safe`, `AnnulusClipped`, `InteriorClipped`.
- Resolved geometry data structures: `PixelRect`, `ResolvedBubbleGeometry`, `ResolvedQuestionGeometry`, `ResolvedSheetGeometry`.

### 3.3 Dependencies & Prerequisites
- Validated `Template` domain structure from `src/layout/mod.rs`.
- Canonical image dimensions ($W_{\text{canonical}}, H_{\text{canonical}}$) from `src/imaging/rectification.rs`.

### 3.4 Files to Create / Modify
- **Create:** `src/recognition/geometry.rs`
- **Create:** `src/recognition/error.rs`
- **Modify:** `src/recognition/mod.rs` (re-export geometry types)
- **Modify:** `src/lib.rs` (expose `recognition` module)
- **Create:** `tests/bubble_geometry_tests.rs`

### 3.5 Domain Contracts & Proposed Type Signatures
```rust
use crate::layout::{OptionLayout, OptionShape, QuestionLayout, QuestionType, Template};
use serde::{Deserialize, Serialize};

/// Integer pixel rectangle on the canonical raster grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelRect {
    pub u_min: u32,
    pub v_min: u32,
    pub u_max: u32,
    pub v_max: u32,
}

impl PixelRect {
    pub const fn new(u_min: u32, v_min: u32, u_max: u32, v_max: u32) -> Self {
        Self { u_min, v_min, u_max, v_max }
    }

    pub const fn width(&self) -> u32 {
        self.u_max.saturating_sub(self.u_min) + 1
    }

    pub const fn height(&self) -> u32 {
        self.v_max.saturating_sub(self.v_min) + 1
    }

    pub const fn area(&self) -> u32 {
        self.width() * self.height()
    }
}

/// Boundary containment classification of a resolved bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoundaryContainment {
    /// Fully contained within sheet boundaries with clear margins.
    Safe,
    /// Interior disk is safe, but background annulus crosses page boundary.
    AnnulusClipped,
    /// Interior sampling disk extends outside physical image bounds (fatal).
    InteriorClipped,
}

/// Resolved pixel-space geometry for a single option bubble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedBubbleGeometry {
    pub label: String,
    pub shape: OptionShape,
    /// Continuous subpixel centroid (u_c, v_c).
    pub center: (f64, f64),
    /// Outer nominal radius (or horizontal semi-axis) in canonical pixels.
    pub radius_px: f64,
    /// Interior erosion sampling radius: alpha * radius_px.
    pub interior_radius_px: f64,
    /// Background reference annulus inner radius: beta_in * radius_px.
    pub bg_inner_radius_px: f64,
    /// Background reference annulus outer radius: beta_out * radius_px.
    pub bg_outer_radius_px: f64,
    /// Integer bounding box encompassing the entire sampling zone.
    pub bounding_box: PixelRect,
    /// Spatial boundary containment status.
    pub containment: BoundaryContainment,
}

/// Fully resolved pixel-space geometry for an assessment question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedQuestionGeometry {
    pub question_id: String,
    pub question_number: u32,
    pub question_type: QuestionType,
    pub options: Vec<ResolvedBubbleGeometry>,
}

/// Resolved sheet geometry collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSheetGeometry {
    pub template_id: String,
    pub canonical_dimensions: (u32, u32),
    pub questions: Vec<ResolvedQuestionGeometry>,
}
```

### 3.6 Detailed Algorithm Specification & Step-by-Step Logic
1. **Input Validation:** Ensure $W_{\text{canonical}} > 0$ and $H_{\text{canonical}} > 0$.
2. **Dimension Scaling:** For each question $q$ and option $o$ in `template.sections`:
   - $u_c = o.\text{center}.x \times W_{\text{canonical}}$
   - $v_c = o.\text{center}.y \times H_{\text{canonical}}$
   - $r_{px} = o.\text{radius} \times W_{\text{canonical}}$ (isotropic square-pixel scaling)
3. **Concentric Radii Derivation:**
   - $r_{\text{in}} = \alpha \times r_{px}$ (default $\alpha = 0.75$)
   - $r_{\text{bg\_in}} = \beta_{\text{in}} \times r_{px}$ (default $\beta_{\text{in}} = 1.25$)
   - $r_{\text{bg\_out}} = \beta_{\text{out}} \times r_{px}$ (default $\beta_{\text{out}} = 1.60$)
4. **Boundary Containment Classification:**
   - Check interior disk: $(u_c - r_{\text{in}} < 0) \lor (u_c + r_{\text{in}} \ge W) \lor (v_c - r_{\text{in}} < 0) \lor (v_c + r_{\text{in}} \ge H)$.
     If true $\implies$ `containment = BoundaryContainment::InteriorClipped`.
   - Check background annulus: $(u_c - r_{\text{bg\_out}} < 0) \lor (u_c + r_{\text{bg\_out}} \ge W) \lor (v_c - r_{\text{bg\_out}} < 0) \lor (v_c + r_{\text{bg\_out}} \ge H)$.
     If true and interior is safe $\implies$ `containment = BoundaryContainment::AnnulusClipped`.
   - Otherwise $\implies$ `containment = BoundaryContainment::Safe`.
5. **Bounding Box Snapping:**
   - $u_{\min} = \max(0, \lfloor u_c - r_{\text{bg\_out}} \rfloor \text{ as } i64) \text{ as } u32$
   - $u_{\max} = \min(W_{\text{canonical}} - 1, \lceil u_c + r_{\text{bg\_out}} \rceil \text{ as } i64) \text{ as } u32$
   - $v_{\min} = \max(0, \lfloor v_c - r_{\text{bg\_out}} \rfloor \text{ as } i64) \text{ as } u32$
   - $v_{\max} = \min(H_{\text{canonical}} - 1, \lceil v_c + r_{\text{bg\_out}} \rceil \text{ as } i64) \text{ as } u32$
6. **Sampling Resolution Check:** If $r_{\text{in}} < 3.0\text{ px}$, return `RecognitionError::InsufficientSamplingResolution`.

### 3.7 Edge Cases Handled & Guardrails
- **Floating-point precision drift:** Clamped with `saturating_sub` and bounds checks.
- **Edge-of-sheet bubbles:** Snapped and classified into `InteriorClipped` or `AnnulusClipped`.
- **Oval / Rectangle shapes:** Elliptical / rectangular metric calculations preserving aspect ratio.

### 3.8 Testing Requirements
- Unit tests validating continuous centroid and radius values for standard A4 300 DPI templates ($2480 \times 3508$).
- Bounding box containment tests for `Circle`, `Oval`, and `Rectangle`.
- Clipping tests: synthetic bubbles placed at $(0.001, 0.001)$ must flag `InteriorClipped`; bubbles placed at $(0.015, 0.015)$ must flag `AnnulusClipped`.

### 3.9 Acceptance Criteria
- `resolve_sheet_geometry` maps all 30 questions and 120 options of `synthetic-standard-30q-v1.json` deterministically.
- All resolved bounding boxes are strictly within canonical raster dimensions.
- 100% test pass rate with zero clippy warnings.

### 3.10 Non-Goals / Deferred Work
- No pixel sampling or image memory reading (deferred to Phase 4B).

---

## 4. Phase 4B: Bubble Sampling, Feature Extraction & Boundary Immunity

### 4.1 Objective
Extract optical density, foreground binary density, interior variance, and 4-quadrant topological symmetry from the canonical sheet image for each resolved bubble geometry, utilizing concentric sampling masks immune to printed borders and defended against background annulus contamination.

### 4.2 Scope & Concrete Deliverables
- Boundary-immune concentric sampling iterator operating on `GrayImage` and `BinaryImage`.
- Background contamination defense:
  - Geometric masking of all neighboring option bubble radii.
  - 75th-percentile upper-quartile trimmed mean estimator.
  - Background sample quality check ($N_{\text{bg},\text{valid}} \ge N_{\text{bg},\min}$, $\sigma_{\text{bg}} \le 25.0$).
  - Section-level baseline fallback; explicit `UnreliableBackground` uncertainty propagation.
- Multi-feature extraction: interior mean $\bar{I}_{\text{in}}$, background reflectance $\bar{I}_{\text{bg}}$, relative optical density $F_{\text{contrast}}$, binary fill $F_{\text{binary}}$, interior variance $\sigma^2_{\text{in}}$, 4-quadrant topological symmetry $S_{\text{quad}}$, and centroid shift $\Delta c$.
- Zero-allocation inner sampling loops.

### 4.3 Dependencies & Prerequisites
- Phase 4A `ResolvedBubbleGeometry`.
- Project-owned `GrayImage` and `BinaryImage` buffers from `src/imaging/buffer.rs`.

### 4.4 Files to Create / Modify
- **Create:** `src/recognition/sampling.rs`
- **Modify:** `src/recognition/mod.rs`
- **Create:** `tests/bubble_sampling_tests.rs`

### 4.5 Domain Contracts & Proposed Type Signatures
```rust
use crate::imaging::buffer::{BinaryImage, GrayImage};
use crate::recognition::geometry::ResolvedBubbleGeometry;
use serde::{Deserialize, Serialize};

/// Reliability status of local background measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundStatus {
    /// Local annulus passed quality checks and was trimmed successfully.
    LocalClean,
    /// Local annulus contaminated/clipped; fell back to section baseline.
    SectionFallback,
    /// Background could not be determined reliably (forces uncertainty).
    Unreliable,
}

/// Extracted raw optical and topological features for a single bubble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BubbleFeatures {
    pub label: String,
    /// Mean 8-bit luminance inside eroded interior disk [0.0, 255.0].
    pub interior_mean: f64,
    /// Mean 8-bit luminance in local background paper annulus [0.0, 255.0].
    pub background_mean: f64,
    /// Status of background measurement.
    pub background_status: BackgroundStatus,
    /// Relative optical contrast fill ratio [0.0, 1.0]: 1.0 - (interior / background).
    pub contrast_fill_ratio: f64,
    /// Binarized dark pixel fill ratio [0.0, 1.0] (fraction of pixels == 0).
    pub binary_fill_ratio: f64,
    /// Spatial variance of interior luminance.
    pub interior_variance: f64,
    /// 4-quadrant topological symmetry: min(F_Qk) / max(F_Qk).
    pub quadrant_symmetry: f64,
    /// Optical centroid offset from geometric center in pixels.
    pub centroid_shift_px: f64,
    /// Composite fill metric combining continuous contrast and binary ratio.
    pub composite_fill: f64,
    /// Number of pixels sampled inside interior disk.
    pub interior_sample_count: usize,
    /// Number of valid clean pixels sampled in background annulus.
    pub background_sample_count: usize,
}

/// Configuration parameters for concentric sampling and background defense.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SamplingConfig {
    pub contrast_weight: f64,
    pub binary_weight: f64,
    pub min_background_samples: usize,
    pub max_background_std_dev: f64,
    pub background_trim_percentile: f64,
}

impl Default for SamplingConfig {
    fn default() -> Self {
        Self {
            contrast_weight: 0.60,
            binary_weight: 0.40,
            min_background_samples: 20,
            max_background_std_dev: 25.0,
            background_trim_percentile: 0.30,
        }
    }
}
```

### 4.6 Detailed Algorithm Specification & Step-by-Step Logic
1. **Geometric Bubble Masking:** For each candidate pixel $(u, v)$ in bounding box:
   - Check if $(u, v)$ falls within outer radius $r_{\text{outer}}$ of any neighboring bubble in the template. If so, flag pixel as `neighbor_bubble_masked`.
2. **Concentric Sampling:**
   - **Zone 1: Interior Disk ($d^2 \le r_{\text{in}}^2$):**
     Accumulate interior grayscale sum $S_{\text{in}}$, squared sum $SS_{\text{in}}$, binary dark count $C_{\text{dark}}$, quadrant counts $C_{Q1..Q4}$, and pixel moments $(u \cdot I, v \cdot I)$.
   - **Zone 2: Deadband ($r_{\text{in}}^2 < d^2 < r_{\text{bg\_in}}^2$):** Skip.
   - **Zone 3: Background Annulus ($r_{\text{bg\_in}}^2 \le d^2 \le r_{\text{bg\_out}}^2$):**
     If not `neighbor_bubble_masked`, record intensity into background buffer.
3. **Background Reflectance Estimation:**
   - Sort clean background pixel intensities.
   - Discard lower $30\%$ of pixels.
   - Compute mean $\bar{I}_{\text{bg}}$ and standard deviation $\sigma_{\text{bg}}$ of surviving upper $70\%$ pixels.
   - If valid pixels $\ge N_{\text{bg},\min}$ and $\sigma_{\text{bg}} \le 25.0 \implies \text{BackgroundStatus::LocalClean}$.
   - Else if section baseline available $\implies \text{BackgroundStatus::SectionFallback}$, $\bar{I}_{\text{bg}} = \bar{I}_{\text{section}}$.
   - Else $\implies \text{BackgroundStatus::Unreliable}$.
4. **Feature Vector Derivation:**
   - Compute $\bar{I}_{\text{in}}$, $F_{\text{contrast}}$, $F_{\text{binary}}$, $\sigma^2_{\text{in}}$.
   - Compute $S_{\text{quad}} = \min(F_{Qk}) / \max(1e-4, \max(F_{Qk}))$.
   - Compute optical centroid shift $\Delta c$.
   - $F_{\text{combined}} = w_c \cdot F_{\text{contrast}} + w_b \cdot F_{\text{binary}}$.

### 4.7 Edge Cases Handled & Guardrails
- **Boundary ink completely excluded:** Sampling disk safely inside printed stroke.
- **Adjacent bubble contamination:** Excluded via geometric masking.
- **Printed label touching annulus:** Filtered out by 75th-percentile trimmed mean.
- **Unreliable background:** Propagated to `Uncertain` state; never silently guessed.

### 4.8 Testing Requirements
- Unit tests on synthetic blank bubbles with dark borders: assert $F_{\text{contrast}} < 0.05$.
- Unit tests with a dark adjacent bubble overlapping the background annulus: assert geometric mask successfully filters adjacent ink and background reflectance remains $> 230$.
- Unit tests on cross-out marks: assert $S_{\text{quad}} < 0.30$.

### 4.9 Acceptance Criteria
- Verified boundary immunity: blank bubbles with thick borders ($2.0\text{ px}$) produce fill $< 0.08$.
- Adjacent bubble ink rejected from background annulus.
- Zero heap allocations in inner sampling loop.

### 4.10 Non-Goals / Deferred Work
- Discrete classification and question aggregation (deferred to Phases 4C and 4D).

---

## 5. Phase 4C: Bubble Classification & Thresholding Models

### 5.1 Objective
Classify each individual bubble into `Filled`, `Empty`, or `Uncertain` states using a dual-threshold hysteresis model with variance and quadrant-symmetry gating, and compute a calibrated confidence score.

### 5.2 Scope & Concrete Deliverables
- `BubbleState` enum (`Filled`, `Empty`, `Uncertain`).
- Dual-threshold decision model with lower threshold $T_{\text{blank}}$ and upper threshold $T_{\text{fill}}$.
- Variance thresholding $\sigma^2_{\max}$ to detect incomplete erasures or smudges.
- Quadrant symmetry thresholding $S_{\min}$ to detect cross-outs, ticks, or crescent fills.
- Confidence scoring $C_b \in [0.0, 1.0]$.

### 5.3 Dependencies & Prerequisites
- Phase 4B `BubbleFeatures`.

### 5.4 Files to Create / Modify
- **Create:** `src/recognition/classifier.rs`
- **Modify:** `src/recognition/mod.rs`
- **Create:** `tests/bubble_classification_tests.rs`

### 5.5 Domain Contracts & Proposed Type Signatures
```rust
use crate::recognition::sampling::{BackgroundStatus, BubbleFeatures};
use serde::{Deserialize, Serialize};

/// Discrete state of an individual bubble mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BubbleState {
    /// Mark clearly exceeds fill criteria and satisfies topological uniformity.
    Filled,
    /// Bubble is clean and unmarked.
    Empty,
    /// Mark falls in uncertain gray zone or exhibits high spatial variance/asymmetry.
    Uncertain,
}

/// Fully classified bubble mark with confidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassifiedBubble {
    pub label: String,
    pub state: BubbleState,
    pub confidence: f64,
    pub features: BubbleFeatures,
}

/// Configuration parameters for bubble classification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassifierConfig {
    pub blank_threshold: f64,
    pub fill_threshold: f64,
    pub max_interior_variance: f64,
    pub min_quadrant_symmetry: f64,
}

impl Default for ClassifierConfig {
    fn default() -> Self {
        Self {
            blank_threshold: 0.15,
            fill_threshold: 0.35,
            max_interior_variance: 650.0,
            min_quadrant_symmetry: 0.50,
        }
    }
}
```

### 5.6 Detailed Algorithm Specification & Step-by-Step Logic
1. **Background Reliability Check:**
   If `features.background_status == BackgroundStatus::Unreliable`:
   Assign `BubbleState::Uncertain`, $C_b = 0.0$.
2. **Hysteresis Evaluation:**
   - If $F_{\text{combined}} < T_{\text{blank}}$:
     - Assign `BubbleState::Empty`.
     - Confidence: $C_b = \text{clamp}(1.0 - (F_{\text{combined}} / T_{\text{blank}}), 0.0, 1.0)$.
   - Else if $F_{\text{combined}} \ge T_{\text{fill}}$:
     - Check variance: if $\sigma^2_{\text{in}} \ge \sigma^2_{\max} \implies \text{Uncertain}, C_b = 0.0$.
     - Check symmetry: if $S_{\text{quad}} < S_{\min} \implies \text{Uncertain}, C_b = 0.0$.
     - Otherwise $\implies \text{Filled}$.
     - Confidence: $C_b = \text{clamp}\left(\frac{F_{\text{combined}} - T_{\text{fill}}}{1.0 - T_{\text{fill}}} \cdot S_{\text{quad}}, 0.0, 1.0\right)$.
   - Else ($T_{\text{blank}} \le F_{\text{combined}} < T_{\text{fill}}$):
     - Assign `BubbleState::Uncertain`, $C_b = 0.0$.

### 5.7 Edge Cases Handled & Guardrails
- **Cross-out ($X$) or tick mark:** High fill in 1-2 quadrants triggers symmetry gate ($S_{\text{quad}} < 0.50$) $\implies$ `Uncertain`.
- **Incomplete erasure with smudging:** High interior variance triggers variance gate ($\sigma^2_{\text{in}} \ge 650$) $\implies$ `Uncertain`.
- **Unreliable background:** Automatically assigned `Uncertain`.

### 5.8 Testing Requirements
- Unit tests validating state transitions across synthetic fill values.
- Quadrant symmetry gating tests: $F = 0.60$ with $S_{\text{quad}} = 0.20$ must yield `Uncertain`.
- Confidence bounds: all confidence values must lie strictly in $[0.0, 1.0]$.

### 5.9 Acceptance Criteria
- Deterministic 3-state output for any input feature vector.
- 100% test pass rate with zero clippy warnings.

### 5.10 Non-Goals / Deferred Work
- Question-level decision making (deferred to Phase 4D).

---

## 6. Phase 4D: Question-Level Response Aggregation & Marking Semantics

### 6.1 Objective
Aggregate classified option bubbles into domain-compliant `QuestionResponse` records (`Selected`, `Blank`, `Multiple`, `Ambiguous`), enforcing `SingleChoice` vs `MultipleSelect` rules, verifying winning margins, propagating measurement invalidity, and setting auditable `review_required` flags.

### 6.2 Scope & Concrete Deliverables
- Domain contracts implementation aligned with `docs/03-domain-contracts.md`: `ResponseState`, `AmbiguityReason`, `OptionMeasurement`, `QuestionResponse`.
- Full Decision Truth Table covering all permutations of option states and measurement validity.
- Single-choice winning margin verification ($\Delta = F_{(1)} - F_{(2)} \ge \Delta_{\text{margin}}$).
- Invariant enforcement: invalid measurements (clipped geometry, corrupted background) can never silently become empty or blank responses.
- Audit trail telemetry and human review flagging.

### 6.3 Dependencies & Prerequisites
- Phase 4C `ClassifiedBubble`.
- Question metadata (`question_id`, `question_type`) from `src/layout/mod.rs`.

### 6.4 Files to Create / Modify
- **Create:** `src/recognition/aggregation.rs`
- **Modify:** `src/recognition/mod.rs`
- **Create:** `tests/response_aggregation_tests.rs`

### 6.5 Domain Contracts & Proposed Type Signatures
```rust
use crate::layout::QuestionType;
use crate::recognition::classifier::ClassifiedBubble;
use serde::{Deserialize, Serialize};

/// High-level response state matching docs/03-domain-contracts.md.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum ResponseState {
    /// Exactly one recognized option exceeding fill criteria with sufficient margin.
    Selected(String),
    /// No option mark exceeded blank threshold.
    Blank,
    /// Multiple options marked.
    Multiple(Vec<String>),
    /// Ambiguous evidence requiring manual proctor review.
    Ambiguous(AmbiguityReason),
}

/// Explicit taxonomy of ambiguity causes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbiguityReason {
    /// Winning option does not achieve required margin over second candidate.
    InsufficientMargin,
    /// Mark falls in uncertain gray zone [T_blank, T_fill].
    MarginalFill,
    /// Conflicting filled marks detected on a single-choice question.
    ConflictingMarksSingleChoice,
    /// High interior variance indicates suspected erasure.
    SuspectedErasure,
    /// Mark failed topological uniformity (cross-out, tick, crescent fill).
    NonUniformMarkTopology,
    /// Local background paper baseline could not be reliably determined.
    UnreliableBackground,
    /// Bubble geometry lies partially outside physical raster bounds.
    BoundaryClipped,
}

/// Per-option fill measurement record for auditability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionMeasurement {
    pub label: String,
    pub fill_ratio: f64,
    pub state: String,
    pub confidence: f64,
    pub background_status: String,
    pub quadrant_symmetry: f64,
    pub interior_variance: f64,
}

/// Aggregated assessment question response record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionResponse {
    pub question_id: String,
    pub question_number: u32,
    pub question_type: QuestionType,
    pub state: ResponseState,
    pub option_measurements: Vec<OptionMeasurement>,
    pub confidence: f64,
    pub review_required: bool,
    pub review_reason: Option<String>,
}

/// Configuration parameters for response aggregation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AggregationConfig {
    pub min_margin: f64,
}

impl Default for AggregationConfig {
    fn default() -> Self {
        Self { min_margin: 0.15 }
    }
}
```

### 6.6 Detailed Algorithm Specification & Truth Table Logic
Let options be sorted in descending order of composite fill: $F_{(1)} \ge F_{(2)} \ge \dots \ge F_{(k)}$.

1. **Pre-Check Invalid Measurement Invariants:**
   - If any option has `containment == BoundaryContainment::InteriorClipped`:
     $\implies \text{Ambiguous(BoundaryClipped)}$, `review_required = true`.
   - If any option has `background_status == BackgroundStatus::Unreliable`:
     $\implies \text{Ambiguous(UnreliableBackground)}$, `review_required = true`.
2. **Handle SingleChoice Questions:**
   - If all options are `Empty` ($F_{(1)} < T_{\text{blank}}$) $\implies \text{Blank}$, `review_required = false`.
   - Else if option $(1)$ is `Filled` and option $(2)$ is `Filled`:
     Collect all options with $F_i \ge T_{\text{fill}}$ into `labels`:
     $\implies \text{Multiple}(labels)$, `review_required = true`, reason: `"Conflicting marks on single-choice"`.
   - Else if option $(1)$ is `Filled` and option $(2)$ is `Empty`:
     - Check margin: $\Delta = F_{(1)} - F_{(2)}$.
     - If $\Delta \ge \Delta_{\text{margin}} \implies \text{Selected}(o_{(1)}.\text{label})$, `review_required = false`.
     - Else $\implies \text{Ambiguous(InsufficientMargin)}$, `review_required = true`.
   - Else if option $(1)$ is `Filled` and any other option is `Uncertain`:
     - Check cause on uncertain option: if $\sigma^2_{\text{in}} \ge \sigma^2_{\max} \implies \text{Ambiguous(SuspectedErasure)}$.
     - If $S_{\text{quad}} < S_{\min} \implies \text{Ambiguous(NonUniformMarkTopology)}$.
     - Otherwise $\implies \text{Ambiguous(MarginalFill)}$.
     - `review_required = true`.
   - Else (0 `Filled`, $\ge 1$ `Uncertain`):
     $\implies \text{Ambiguous(MarginalFill)}$, `review_required = true`.
3. **Handle MultipleSelect Questions:**
   - If any option is `Uncertain` $\implies \text{Ambiguous}$, `review_required = true`.
   - Else collect all options with state `Filled` into `selected_labels`.
   - If `selected_labels.is_empty()` $\implies \text{Blank}$, `review_required = false`.
   - Else if `selected_labels.len() == 1` $\implies \text{Selected}(selected_labels[0])$, `review_required = false`.
   - Else $\implies \text{Multiple}(selected_labels)$, `review_required = false`.

### 6.7 Edge Cases Handled & Guardrails
- **Multiple marks on single choice:** Converted to `Multiple` with `review_required = true`.
- **Filled + Uncertain on single choice:** Converted to `Ambiguous` with `review_required = true` (erasure ambiguity).
- **Tight margin:** Flags `InsufficientMargin`.

### 6.8 Testing Requirements
- Unit tests covering all 11 truth table scenarios.
- Invariant tests: clipped bubbles must never produce `Blank` or `Selected`.
- Margin threshold edge case tests ($\Delta = 0.149$ vs $0.151$).

### 6.9 Acceptance Criteria
- All 4 response states represented exactly as required by `docs/03-domain-contracts.md`.
- `review_required` is `true` for all ambiguous or conflicting single-choice responses.
- 100% test pass rate with zero clippy warnings.

### 6.10 Non-Goals / Deferred Work
- Score evaluation against answer key (deferred to M6).

---

## 7. Phase 4E: Diagnostics Telemetry, Visual Overlays & CLI Integration

### 7.1 Objective
Connect the complete bubble analysis subsystem to the CLI and M3 alignment pipeline, emit comprehensive JSON diagnostics, generate color-coded visual debug overlay images, and report clean terminal summaries.

### 7.2 Scope & Concrete Deliverables
- Orchestration entry point: `analyze_sheet_responses` in `src/recognition/mod.rs`.
- Telemetry serialization: `SheetResponseReport` JSON schema with auditability flags.
- Visual debug overlay renderer: `render_debug_overlay` in `src/imaging/overlay.rs`.
- CLI integration in `src/cli.rs` and `src/main.rs` for `omniscan process`.
- Microsecond stage latency instrumentation.

### 7.3 Dependencies & Prerequisites
- Phases 4A–4D completed and verified.
- Existing `execute_process_command` from M3.

### 7.4 Files to Create / Modify
- **Create:** `src/recognition/diagnostics.rs`
- **Create:** `src/imaging/overlay.rs`
- **Modify:** `src/recognition/mod.rs`
- **Modify:** `src/imaging/mod.rs`
- **Modify:** `src/cli.rs` (add `--responses-output` and `--overlay-output`)
- **Modify:** `src/main.rs` (invoke recognition and overlay generation)
- **Create:** `tests/cli_process_m4_tests.rs`

### 7.5 Domain Contracts & Proposed Type Signatures
```rust
use crate::layout::Template;
use crate::imaging::buffer::GrayImage;
use crate::recognition::aggregation::QuestionResponse;
use serde::{Deserialize, Serialize};

/// High-level summary of recognized sheet responses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecognitionSummary {
    pub total_questions: usize,
    pub selected_count: usize,
    pub blank_count: usize,
    pub multiple_count: usize,
    pub ambiguous_count: usize,
    pub review_required_count: usize,
    pub mean_confidence: f64,
}

/// Detailed stage timings in microseconds for Milestone M4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecognitionStageTimings {
    pub geometry_resolution_us: u64,
    pub sampling_and_features_us: u64,
    pub classification_us: u64,
    pub aggregation_us: u64,
    pub overlay_rendering_us: u64,
    pub total_recognition_us: u64,
}

/// Complete persisted response report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetResponseReport {
    pub schema_version: u32,
    pub template_id: String,
    pub source_image: String,
    pub summary: RecognitionSummary,
    pub stage_timings: RecognitionStageTimings,
    pub questions: Vec<QuestionResponse>,
}
```

### 7.6 Detailed Algorithm Specification & Step-by-Step Logic
1. **Pipeline Execution:** In `omniscan process`:
   - Run M3 `align_and_rectify` $\implies$ obtain canonical rectified image and transform.
   - Run `resolve_sheet_geometry` $\implies$ obtain pixel coordinates and containment.
   - Run `sample_sheet_bubbles` $\implies$ obtain feature vectors and background reliability.
   - Run `classify_bubbles` $\implies$ obtain bubble states.
   - Run `aggregate_responses` $\implies$ obtain `Vec<QuestionResponse>`.
2. **Telemetry Aggregation:** Calculate summary counts, average confidence, and microsecond latencies.
3. **Artifact Persistence:**
   - If `--responses-output <path>` is specified, write formatted JSON.
   - If `--overlay-output <path>` is specified, render color-coded overlay image and save via `save_image`.
4. **Terminal Reporting:** Print human-readable summary table detailing processed questions, response counts, review warnings, and total execution latency.

### 7.7 Edge Cases Handled & Guardrails
- **File overwrite protection:** Respect `--overwrite` flag.
- **Corrupt / unaligned sheet:** If M3 alignment failed, M4 is never executed; alignment errors bubble up gracefully.

### 7.8 Testing Requirements
- End-to-end integration test running `omniscan process` on synthetic 30-question sheet.
- Validating that `responses.json` matches expected ground truth.
- Validating that `annotated_sheet.png` is generated with correct dimensions and valid header.

### 7.9 Acceptance Criteria
- `omniscan process` runs end-to-end from raw scan to rectified image, diagnostics JSON, and response JSON.
- Terminal output includes complete recognition summary.
- Full test suite passes under `--release`.

### 7.10 Non-Goals / Deferred Work
- Evaluation against answer key (M6) and candidate ID roll decoding (M5).

---

## 8. Cross-Cutting Engineering Standards & Quality Gates

Every phase must pass all five mandatory quality gates before acceptance:

1. **Formatting Gate:** `cargo fmt --check` passes with zero formatting diffs.
2. **Clippy Quality Gate:** `cargo clippy --all-targets -- -D warnings` compiles cleanly with zero warnings.
3. **Debug Test Suite Gate:** `cargo test` passes 100% of unit, integration, and doc tests.
4. **Release Test Suite Gate:** `cargo test --release` passes cleanly without timing truncation or optimization artifacts.
5. **No Regressions Gate:** All pre-existing **243 tests** from Milestones M1, M2, and M3 continue to pass without modification.

---

## 9. Milestone M4 Definition of Done (DoD)

Milestone M4 is complete and ready for production merging only when:
- [ ] All 5 phases (4A through 4E) are fully implemented and documented.
- [ ] Complete boundary immunity is verified on pre-printed bubble borders ($F_{\text{blank}} < 0.08$).
- [ ] Background contamination defense is verified against adjacent bubbles and printed text.
- [ ] All four domain response states (`Selected`, `Blank`, `Multiple`, `Ambiguous`) are correctly produced and serialized.
- [ ] SingleChoice conflicting marks, marginal differences, and measurement uncertainties reliably trigger `review_required = true`.
- [ ] The `omniscan process` CLI command exports valid `responses.json` and annotated debug overlays.
- [ ] Test coverage exceeds 85% across all new recognition modules.
- [ ] Total recognition latency for a 30-question sheet is $< 35\text{ ms}$ in release mode.
- [ ] All 243+ tests pass on Windows and Linux GitHub Actions CI runners.

---

## 10. Design Review, Freeze & Limitations

### 10.1 Decisions Now Frozen
1. **Architecture & Phase Boundaries:** The 5-phase sequential architecture (4A $\to$ 4B $\to$ 4C $\to$ 4D $\to$ 4E) is formally frozen.
2. **Subsystem Isolation:** `src/recognition/` is pure Rust, zero OpenCV; OpenCV is confined to `src/imaging/overlay.rs`.
3. **Domain Contracts:** Response states strictly adhere to `docs/03-domain-contracts.md` (`Selected`, `Blank`, `Multiple`, `Ambiguous`).
4. **Boundary Immunity Model:** Concentric interior erosion disk ($\alpha_{\text{in}} = 0.75$) with deadband is the mandatory mark sampling mechanism.
5. **Background Defense:** Geometric bubble exclusion masking and 75th-percentile trimmed estimation are mandatory for background sampling. Silent global page substitution is strictly prohibited.
6. **Error Invariant:** Clipped geometry and unreliable background measurements can never silently become blank responses.

### 10.2 Provisional Parameters Requiring Calibration
The following parameters are frozen as provisional engineering defaults for initial implementation and will undergo formal calibration on held-out datasets:
- Interior erosion factor: $\alpha_{\text{in}} = 0.75$
- Background annulus radii: $\beta_{\text{in}} = 1.25, \beta_{\text{out}} = 1.60$
- Blank threshold: $T_{\text{blank}} = 0.15$
- Fill threshold: $T_{\text{fill}} = 0.35$
- Interior variance threshold: $\sigma^2_{\max} = 650.0$
- Quadrant symmetry threshold: $S_{\min} = 0.50$
- Single-choice winning margin: $\Delta_{\text{margin}} = 0.15$
- Feature combination weights: $w_c = 0.60, w_b = 0.40$

### 10.3 Known Algorithmic Limitations
1. **Severe Creases & Tears:** A physical tear running directly through a bubble interior will alter luminance and be flagged as `Ambiguous(NonUniformMarkTopology)` or `Ambiguous(MarginalFill)`. It cannot be automatically reconstructed.
2. **Extremely Low Resolution Scans ($< 150\text{ DPI}$):** At low DPI, bubble interior disks contain $< 28\text{ px}$, causing variance and quadrant symmetry metrics to degrade. The system safely rejects such scans.
3. **Heavy Smudging Across Bubble Pairs:** If an erasure smudges heavy graphite across an entire option row, both options may be flagged as `Uncertain`, resulting in an ambiguous question response requiring human review.

### 10.4 Remaining Unresolved Questions
1. *Optimal Multi-Select Confidence Aggregation:* Should multi-select confidence be the arithmetic mean or minimum confidence of all individual selected bubbles? (Provisional default: minimum confidence of selected bubbles).
2. *Section Baseline Dispersion Sensitivity:* What is the maximum acceptable standard deviation across section background baselines on heavily tinted or aged paper? (To be evaluated during Phase 4B testing).

---

## 11. Downstream Handover & Transition to M5 / M6

1. **Milestone M5 (Candidate ID Extraction):**
   - The bubble grid layout in `template.candidate_id` (6 columns $\times$ 10 rows) will directly reuse `src/recognition/geometry.rs` and `src/recognition/sampling.rs`.
   - Digit columns will be evaluated as 10-option single-choice questions with digit labels `0` through `9`.
2. **Milestone M6 (Response Evaluation & Answer Key Scoring):**
   - M6 will consume `SheetResponseReport` produced by Phase 4E.
   - An answer key evaluator in `src/evaluation/` will match `QuestionResponse.state` against `AnswerKey` rules to calculate raw scores, penalties, and percentages.
