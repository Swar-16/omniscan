# OMNISCAN M4 — Architecture and Algorithm Design
## Bubble Analysis & Question-Level Response Interpretation (Consolidated Specification & Design Freeze)

---

## 1. Executive Summary

Milestone M4 establishes the optical mark recognition (OMR) interpretation engine for OMNISCAN. Following the successful geometric registration and perspective rectification of physical answer sheets in Milestone M3, M4 is responsible for reading the canonical rectified sheet raster, extracting bubble regions of interest (ROIs), measuring mark optical density with boundary immunity, classifying individual mark states, and aggregating option-level evidence into deterministic question responses.

### 1.1 The Core Mission of Milestone M4
OMNISCAN's foundational philosophy is **deterministic, explainable, local-first assessment processing without black-box machine learning or silent heuristics**. Milestone M4 converts the continuous 2D luminance field of a rectified assessment sheet into discrete, structured, and auditable question responses:
$$\mathcal{I}_{\text{canonical}} \times \mathcal{T}_{\text{template}} \longrightarrow \mathcal{R}_{\text{responses}} \times \mathcal{D}_{\text{diagnostics}}$$

### 1.2 Key Engineering Challenges Solved in M4
1. **Printed Boundary Contamination:** Pre-printed circular, oval, or rectangular bubble borders (typically $1\text{--}2\text{ px}$ thick dark strokes) introduce significant dark pixel density ($\approx 15\text{--}30\%$ of total disk area). Naive bounding-box or full-disk integration falsely registers blank bubbles as partially filled. M4 designs concentric interior erosion sampling and annular reference masks to achieve complete boundary immunity.
2. **Background Annulus Contamination & Exposure Drift:** Adjacent option bubbles, question numbers, printed column dividers, handwritten marginal notes, and paper boundaries can contaminate local background reference rings. M4 introduces geometric bubble exclusion masking paired with a 75th-percentile trimmed estimator and section-level fallback hierarchy, ensuring local paper baseline reflectance is measured reliably without silent global substitution.
3. **Imperfect Human Marking Behaviors & Mark Topology:** Real-world test-takers produce diverse mark topologies: solid pencil/pen fills, partial crescent fills, faint strokes ($2\text{H}$ pencil), incomplete pencil erasures with smudged graphite, cross-outs ($X$ or tick marks), and marks straying outside the bubble perimeter. M4 formulates an explainable multi-feature decision space (relative optical contrast, binary foreground density, interior variance, and 4-quadrant topological symmetry) paired with margin-gated classification and explicit ambiguity tracking.
4. **Question-Level Marking Semantics & Invariant Guarantees:** Bubble fill metrics map into well-defined assessment states according to question type (`SingleChoice` vs `MultipleSelect`). In single-choice questions, conflicting marks, marginal distinctions, or presence of uncertain bubbles yield `Multiple` or `Ambiguous` states with explicit reasons. Invalid measurements (clipped geometry, contaminated background) are never permitted to silently become blank or empty responses.
5. **Zero-Allocation High-Throughput Performance:** With up to hundreds of bubbles per sheet, sampling and feature calculation operate with minimal latency ($< 35\text{ ms}$ for 120 bubbles in release mode) and zero per-bubble heap allocations, utilizing contiguous buffer slicing and precomputed scanline tables.

---

## 2. Existing Architecture & Contract Analysis

### 2.1 Verified Repository Baseline
Inspection of the repository on branch `feat/m4-bubble-analysis-pipeline` establishes the following verified baseline:
- **Active Branch:** `feat/m4-bubble-analysis-pipeline`
- **HEAD Commit:** `b930686 Merge pull request #5 from Swar-16/feat/m3-sheet-alignment`
- **Verified Test Suite Status:** **243 passed; 0 failed; 0 ignored** across 15 test targets:
  - `src/lib.rs` (unit tests): 67 passed
  - `tests/alignment_grouping_tests.rs`: 24 passed
  - `tests/alignment_homography_tests.rs`: 23 passed
  - `tests/alignment_pipeline_tests.rs`: 15 passed
  - `tests/alignment_validation_tests.rs`: 15 passed
  - `tests/cli_preprocessing_tests.rs`: 12 passed
  - `tests/cli_process_alignment_tests.rs`: 15 passed
  - `tests/cli_smoke_tests.rs`: 8 passed
  - `tests/fiducial_detection_tests.rs`: 15 passed
  - `tests/image_decoding_tests.rs`: 10 passed
  - `tests/manifest_and_labels_tests.rs`: 8 passed
  - `tests/perspective_rectification_tests.rs`: 15 passed
  - `tests/preprocessing_tests.rs`: 7 passed
  - `tests/template_validation_tests.rs`: 9 passed
  - `omniscan` bin tests: 0 tests
  - Doc-tests: 0 tests

### 2.2 Canonical Coordinate System Guarantees (M3 Contract)
The input to M4 is the canonical rectified raster produced by M3's perspective rectification engine:
1. **Discrete Lattice & Dimensions:** The canonical image dimensions strictly match the template reference dimensions: $W_{\text{canonical}} = \text{page.reference\_width}$, $H_{\text{canonical}} = \text{page.reference\_height}$.
2. **Pixel-Center Convention:** Integer coordinate $(u, v)$ denotes the exact physical center of pixel $(u, v)$. Continuous coordinate bounds span $[-0.5, W_{\text{canonical}} - 0.5] \times [-0.5, H_{\text{canonical}} - 0.5]$.
3. **Zero Translation Offset:** Canonical coordinates align directly with template normalized coordinates without half-pixel offsets or unmodeled affine drift.
4. **Upright Orientation:** The rectified image is oriented upright (`OrientationResolution::UprightPresumed` or `OrientationResolution::Resolved`), with top-left fiducial at template top-left, guaranteeing that spatial layout matches the template specification.

### 2.3 Template Coordinate System & Normalized Space
In `src/layout/mod.rs`, all geometric locations are defined in normalized coordinates $[0.0, 1.0] \times [0.0, 1.0]$ relative to the reference page dimensions:
- `OptionLayout.center`: `Point2D { x, y }` where $x, y \in [0.0, 1.0]$.
- `OptionLayout.radius`: $f64$ normalized radius where $r \in (0.0, 0.5)$.
- `OptionLayout.shape`: `OptionShape` (`Circle`, `Oval`, `Rectangle`).
- `QuestionLayout.question_type`: `QuestionType` (`SingleChoice`, `MultipleSelect`).

### 2.4 Domain Contracts (`docs/03-domain-contracts.md`)
The domain contract establishes four mutually exclusive question response states:
1. `Selected(String)`: Exactly one recognized option exceeding the fill criterion with sufficient confidence and margin.
2. `Blank`: No option mark exceeds the minimum fill threshold.
3. `Multiple(Vec<String>)`: More than one option exceeds the mark criterion on a question where multiple marks represent either a valid multi-select response or an invalid conflicting single-choice mark.
4. `Ambiguous(AmbiguityReason)`: Evidence is conflicting, marginal, or corrupted, requiring explicit human intervention.

The contract explicitly forbids encoding these states as magic numbers or silent defaults.

---

## 3. Milestone M4 Objectives & Non-Goals

### 3.1 In-Scope Objectives
- **Phase 4A (Bubble Geometry & ROI Mapping):** Deterministic projection of normalized template option locations into canonical pixel coordinates, integer bounding box calculation, subpixel centroid tracking, shape-specific geometry handling (`Circle`, `Oval`, `Rectangle`), and safety boundary clamping.
- **Phase 4B (Bubble Sampling & Feature Extraction):** Boundary-immune concentric mask generation, contamination-defended local paper baseline reflectance measurement, optical density and binary fill calculation, interior variance and 4-quadrant topological symmetry estimation, and zero-allocation iterator design.
- **Phase 4C (Bubble Classification & Thresholding):** Three-state classification per bubble (`Filled`, `Empty`, `Uncertain`), dual-criterion decision boundaries (optical density vs binary fill), variance/symmetry gating, and calibrated confidence scoring.
- **Phase 4D (Question-Level Response Aggregation):** Mapping option-level states into `ResponseState`, enforcing `SingleChoice` vs `MultipleSelect` rules, computing winning margins $\Delta = F_{(1)} - F_{(2)}$, evaluating comprehensive truth-table decision logic, classifying ambiguity reasons, and setting `review_required` flags.
- **Phase 4E (Diagnostics Telemetry & CLI Integration):** Rich JSON telemetry serialization (`responses.json`), visual debug overlay rendering (annotated rectified sheet with color-coded bubble circles), microsecond latency instrumentation, and CLI integration into `omniscan process`.

### 3.2 Explicit Non-Goals (Scope Exclusions)
- **No Answer Key Scoring:** Answer evaluation, correct/incorrect matching, and point calculation are strictly deferred to Milestone M6.
- **No Candidate ID Decoding:** Candidate roll-number grid extraction and barcode decoding are deferred to Milestone M5. (M4 bubble geometry primitives will be designed for clean reuse by M5).
- **No Machine Learning or Neural Models:** All classification is deterministic, classical computer vision based on measurable optical and geometric properties.
- **No Database Persistence or Web UI:** OMNISCAN remains a local-first CLI tool emitting structured JSON/CSV files and raster images.
- **No Batch Orchestration Expansion:** Batch directory traversal remains deferred to Milestone M7.

---

## 4. End-to-End Bubble Analysis Pipeline

```
 +-------------------------------------------------------------------------------+
 |                        M3 Rectified Canonical Image                           |
 |         (ImageBuffer / GrayImage / BinaryImage: W_canonical x H_canonical)   |
 +-------------------------------------------------------------------------------+
                                         |
                                         v
 +-------------------------------------------------------------------------------+
 | Stage 1: Geometry Resolution & ROI Mapping (Phase 4A)                         |
 | - Map normalized (x_norm, y_norm, r_norm) -> canonical pixels (u_c, v_c, r_px)|
 | - Resolve shape: Circle | Oval | Rectangle                                    |
 | - Compute integer bounding boxes [u_min, u_max] x [v_min, v_max]              |
 | - Classify boundary containment: InteriorClipped | AnnulusClipped | Safe      |
 +-------------------------------------------------------------------------------+
                                         |
                                         v
 +-------------------------------------------------------------------------------+
 | Stage 2: Sampling & Multi-Feature Extraction (Phase 4B)                       |
 | - Geometric mask: exclude adjacent bubble radii from background annulus       |
 | - Estimate clean paper baseline I_bg via 75th-percentile trimmed mean         |
 | - Sample interior eroded mask -> compute I_interior, Var_in, Quadrants Q1..Q4 |
 | - Calculate Relative Optical Density: F_contrast = 1.0 - (I_in / I_bg)        |
 | - Calculate Binary Foreground Fill Ratio: F_binary = count(pixel == 0) / N_in |
 | - Evaluate Quadrant Symmetry: S_quad = min(F_Qk) / max(F_Qk)                  |
 +-------------------------------------------------------------------------------+
                                         |
                                         v
 +-------------------------------------------------------------------------------+
 | Stage 3: Bubble Classification & Thresholding (Phase 4C)                      |
 | - Evaluate hysteresis thresholds: T_blank, T_fill                             |
 | - Apply variance gating (Var_in < Var_max) and symmetry gating (S_quad)       |
 | - Assign BubbleState: Filled | Empty | Uncertain                              |
 | - Compute bubble-level confidence score C_bubble in [0.0, 1.0]                |
 +-------------------------------------------------------------------------------+
                                         |
                                         v
 +-------------------------------------------------------------------------------+
 | Stage 4: Question Response Aggregation (Phase 4D)                             |
 | - Rank options by fill metric: F_(1) >= F_(2) >= ... >= F_(k)                 |
 | - Evaluate Full Decision Truth Table (SingleChoice vs MultipleSelect)         |
 | - Verify winning margin: Delta = F_(1) - F_(2) >= Delta_margin                 |
 | - Propagate measurement uncertainty (UnreliableBackground, InteriorClipped)   |
 | - Assign ResponseState: Selected | Blank | Multiple | Ambiguous               |
 | - Flag review_required if Ambiguous or SingleChoice Multiple                  |
 +-------------------------------------------------------------------------------+
                                         |
                                         v
 +-------------------------------------------------------------------------------+
 | Stage 5: Diagnostics, Overlays & CLI Integration (Phase 4E)                   |
 | - Construct SheetResponseReport JSON with full stage timings                  |
 | - Render color-coded visual debug overlay on canonical sheet                  |
 | - Export artifacts and output formatted summary to terminal                   |
 +-------------------------------------------------------------------------------+
```

---

## 5. Phase 4A: Bubble Geometry, Normalization & ROI Mapping

### 5.1 Coordinate Transformation Mathematics
Let the canonical rectified image have dimensions $W = \text{page.reference\_width}$ and $H = \text{page.reference\_height}$.
For any option bubble $o$ defined in normalized coordinates:
$$\text{center}_{\text{norm}} = (x_n, y_n) \in [0.0, 1.0]^2, \quad r_n \in (0.0, 0.5)$$

#### Continuous Canonical Centroid:
$$u_c = x_n \cdot W, \quad v_c = y_n \cdot H$$

#### Radius Scaling & Isotropic Square-Pixel Pitch:
In standard document printing (e.g. A4 at 300 DPI), physical pixels have a 1:1 aspect ratio ($DPI_x = DPI_y$). A physical circular bubble has equal radius in millimeters horizontally and vertically.
Because $W$ and $H$ differ ($2480 \times 3508$), scaling $r_n$ by $W$ horizontally and $H$ vertically would transform a physical circle into an ellipse with vertical axis $1.414 \times$ horizontal axis.
To preserve physical circularity on isotropic rasters:
$$r_{px} = r_n \cdot W \quad \text{`[Proposed Engineering Decision]`}$$

### 5.2 Geometry Handling for All Supported M1 Shapes
The M1 layout contract (`src/layout/mod.rs`) defines `OptionShape`:
```rust
pub enum OptionShape {
    Circle,
    Oval,
    Rectangle,
}
```

M4 provides explicit mathematical sampling models for all three shapes:

#### 1. Circular Bubbles (`OptionShape::Circle`):
- Nominal radius: $r = r_n \cdot W$.
- Interior eroded disk: $r_{\text{in}} = \alpha_{\text{in}} \cdot r$.
- Background annulus: $r_{\text{bg\_in}} = \beta_{\text{in}} \cdot r$, $r_{\text{bg\_out}} = \beta_{\text{out}} \cdot r$.
- Radial distance metric: $d^2 = (u - u_c)^2 + (v - v_c)^2$.

#### 2. Oval Bubbles (`OptionShape::Oval`):
- Horizontal semi-axis: $a = r_n \cdot W$.
- Vertical semi-axis: $b = r_n \cdot W \cdot \lambda_{\text{oval}}$, where $\lambda_{\text{oval}}$ is the vertical elongation factor (default $1.35$).
- Interior eroded ellipse: semi-axes $(\alpha_{\text{in}} a, \alpha_{\text{in}} b)$.
- Background elliptical shell: inner semi-axes $(\beta_{\text{in}} a, \beta_{\text{in}} b)$, outer semi-axes $(\beta_{\text{out}} a, \beta_{\text{out}} b)$.
- Elliptical metric: $\rho^2 = \left(\frac{u - u_c}{a}\right)^2 + \left(\frac{v - v_c}{b}\right)^2$.

#### 3. Rectangular Bubbles (`OptionShape::Rectangle`):
- Half-width: $a_w = r_n \cdot W$.
- Half-height: $a_h = r_n \cdot W \cdot \lambda_{\text{rect}}$ (default $\lambda_{\text{rect}} = 0.75$).
- Interior eroded box: $|u - u_c| \le \alpha_{\text{in}} a_w$ and $|v - v_c| \le \alpha_{\text{in}} a_h$.
- Background rectangular shell: zone between inner box $(\beta_{\text{in}} a_w, \beta_{\text{in}} a_h)$ and outer box $(\beta_{\text{out}} a_w, \beta_{\text{out}} a_h)$.

#### Template Validation Rejection for Unsupported Geometries:
If a template specifies rotated shapes, arbitrary polygons, or non-axis-aligned bounds, M4 template validation will explicitly reject the template with `TemplateError::UnsupportedShapeGeometry`, preventing silent circular approximations.

### 5.3 Bounding Box Snapping & Clipping Taxonomy
Integer bounding boxes are computed via floor and ceiling:
$$u_{\min} = \lfloor u_c - r_{\text{bg\_out}} \rfloor, \quad u_{\max} = \lceil u_c + r_{\text{bg\_out}} \rceil$$
$$v_{\min} = \lfloor v_c - r_{\text{bg\_out}} \rfloor, \quad v_{\max} = \lceil v_c + r_{\text{bg\_out}} \rceil$$

#### Precise Distinction Between Clipping Modes:
M4 strictly distinguishes between three spatial boundary conditions:
1. **`InteriorClipped` (Fatal Geometry Condition):**
   The interior mark sampling zone $\mathcal{M}_{\text{in}}$ extends beyond the physical raster bounds $[0, W-1] \times [0, H-1]$.
   *Consequence:* The bubble cannot be measured reliably. It is assigned `BubbleMeasurementStatus::InteriorClipped`, which forces question aggregation into `ResponseState::Ambiguous(AmbiguityReason::BoundaryClipped)` with `review_required = true`. It can **never** silently become empty.
2. **`AnnulusClipped` (Recoverable Background Condition):**
   The interior sampling zone $\mathcal{M}_{\text{in}}$ is completely inside the image, but the outer background annulus $\mathcal{M}_{\text{bg}}$ is partially truncated by a page boundary.
   *Consequence:* If the remaining valid background pixels satisfy $N_{\text{bg},\text{valid}} \ge N_{\text{bg},\min}$, local background reflectance is computed normally from the surviving pixels. If $< N_{\text{bg},\min}$, the system falls back to the section-level paper baseline with an explicit telemetry flag.
3. **`InsufficientSamplingResolution` (Raster Resolution Condition):**
   The physical scan resolution or template radius results in an interior sampling zone with radius $r_{\text{in}} < 3.0\text{ px}$ (yielding fewer than $28\text{ px}$ inside the bubble).
   *Consequence:* Rejection during geometry resolution with `RecognitionError::InsufficientSamplingResolution`.

---

## 6. Phase 4B: Sampling Strategy, Feature Extraction & Boundary Immunity

### 6.1 The Printed Boundary Problem
OMR sheets are printed with solid ink borders delineating response bubbles. Under a 300 DPI scan of a bubble with radius $r = 20\text{ px}$ and border thickness $t = 1.5\text{ px}$:
- Total disk area: $A_{\text{total}} = \pi \cdot 20^2 \approx 1256\text{ px}^2$.
- Border area: $A_{\text{border}} = \pi \cdot (20^2 - 18.5^2) \approx 181\text{ px}^2$.
- **Border fraction:** $\frac{A_{\text{border}}}{A_{\text{total}}} \approx 14.4\%$.

On a blank bubble, this dark border produces an unweighted optical density of $\approx 0.15\text{--}0.20$. Faint pencil fills or smudges often exhibit optical densities of $0.20\text{--}0.30$.
**A naive whole-bubble integration algorithm cannot reliably separate empty bubbles from faint marks.**

```
       Naive Sampling (Flawed)                  OMNISCAN Concentric Sampling (Immune)
     +--------------------------+             +--------------------------------------+
     |  . . . . . . . . . . .   |             |        Local Paper Background        |
     | .      BORDER INK     .  |             |      (r_bg_in <= r <= r_bg_out)      |
     | .   ################  .  |             |             . . . . . .              |
     | .  #                # .  |             |          .               .           |
     | .  #   Blank Paper  # .  |   ======>   |        .   BORDER (VOID)   .         |
     | .  #                # .  |             |        .   #############   .         |
     | .   ################  .  |             |        .  #  Interior   #  .         |
     | .                     .  |             |        .  # (r <= alpha)#  .         |
     |  . . . . . . . . . . .   |             |        .   #############   .         |
     +--------------------------+             +--------------------------------------+
     Contaminated by dark border               Border completely excluded from sample!
```

### 6.2 Background Annulus Contamination Defense
Local background paper reflectance $\bar{I}_{\text{bg}}$ establishes the denominator for relative optical contrast. However, an unconstrained background annulus frequently intersects:
- Adjacent option bubbles (e.g. bubble 'B' overlapping the annulus of bubble 'A').
- Printed text labels (letters "A", "B", question numbering "12.").
- Column separator rules or grid borders.
- Handwritten stray marks or erasure graphite smudges.

#### Defense Mechanism 1: Geometric Bubble Masking
During sampling of $\mathcal{M}_{\text{bg}}$, any candidate pixel $(u, v)$ that lies within the outer boundary radius $r_{\text{outer}}$ of **any other bubble in the template** is strictly excluded from the background set:
$$\mathcal{M}_{\text{bg},\text{clean}} = \mathcal{M}_{\text{bg}} \setminus \bigcup_{k \neq i} \mathcal{B}_k(r_{\text{outer}})$$

#### Defense Mechanism 2: 75th-Percentile Trimmed Mean Estimator
Clean paper is the brightest reflective element in the neighborhood (typical luminance $230\text{--}255$). Text strokes, separator lines, and stray marks are dark outliers (luminance $0\text{--}160$).
Instead of a vulnerable arithmetic mean, $\bar{I}_{\text{bg}}$ is estimated using an upper-quartile trimmed mean:
1. Collect all pixel intensities in $\mathcal{M}_{\text{bg},\text{clean}}$.
2. Sort intensities in ascending order.
3. Discard the lowest $30\%$ of pixels (eliminating any undetected ink lines or dark strokes).
4. Compute the mean of the upper $70\%$ surviving pixels.

#### Minimum Valid Background Sample Count:
$$N_{\text{bg},\min} = \max\left(20, \lfloor 0.25 \cdot |\mathcal{M}_{\text{bg}}| \rfloor\right)$$

#### Background Quality & Dispersion Gate:
Compute the standard deviation $\sigma_{\text{bg}}$ of the trimmed background sample. If $\sigma_{\text{bg}} > 25.0$, the background substrate is severely corrupted.

#### Safe Fallback Hierarchy & Uncertainty Propagation:
1. **Normal Local:** $N_{\text{bg},\text{valid}} \ge N_{\text{bg},\min}$ and $\sigma_{\text{bg}} \le 25.0 \implies$ use local $\bar{I}_{\text{bg}}$.
2. **Section Baseline Fallback:** If local background is contaminated or clipped ($N_{\text{bg},\text{valid}} < N_{\text{bg},\min}$), fallback to the median background luminance of all valid bubbles in the same section ($\bar{I}_{\text{section}}$). Record `background_status = "section_fallback"`.
3. **Uncertainty Gate (No Silent Global Guessing):** If the section baseline is also corrupted or unavailable, **do not substitute a hardcoded global constant**. Assign `BubbleMeasurementStatus::UnreliableBackground`, which forces the bubble classification to `Uncertain` and question response to `Ambiguous(AmbiguityReason::UnreliableBackground)`.

### 6.3 Multi-Feature Extraction Vector
For each bubble, OMNISCAN extracts a 7-dimensional feature vector:
$$\vec{\phi} = (\bar{I}_{\text{in}}, \bar{I}_{\text{bg}}, F_{\text{contrast}}, F_{\text{binary}}, \sigma^2_{\text{in}}, S_{\text{quad}}, \Delta c)$$

#### 1. Mean Interior Luminance:
$$\bar{I}_{\text{in}} = \frac{1}{|\mathcal{M}_{\text{in}}|} \sum_{(u,v) \in \mathcal{M}_{\text{in}}} I_{\text{gray}}(u, v)$$

#### 2. Local Background Luminance:
$$\bar{I}_{\text{bg}} = \text{TrimmedMean}_{70\%}(\mathcal{M}_{\text{bg},\text{clean}})$$

#### 3. Relative Optical Contrast ($F_{\text{contrast}}$):
$$F_{\text{contrast}} = \text{clamp}\left(1.0 - \frac{\bar{I}_{\text{in}}}{\max(1.0, \bar{I}_{\text{bg}})}, 0.0, 1.0\right)$$

#### 4. Binary Foreground Fill Ratio ($F_{\text{binary}}$):
Under the OMNISCAN canonical binarization contract ($0 = \text{ink}$, $255 = \text{paper}$):
$$F_{\text{binary}} = \frac{1}{|\mathcal{M}_{\text{in}}|} \sum_{(u,v) \in \mathcal{M}_{\text{in}}} \mathbb{I}[I_{\text{binary}}(u, v) == 0]$$

#### 5. Interior Luminance Variance ($\sigma^2_{\text{in}}$):
$$\sigma^2_{\text{in}} = \frac{1}{|\mathcal{M}_{\text{in}}|} \sum_{(u,v) \in \mathcal{M}_{\text{in}}} \left( I_{\text{gray}}(u, v) - \bar{I}_{\text{in}} \right)^2$$

#### 6. 4-Quadrant Topological Symmetry ($S_{\text{quad}}$):
Divide the interior disk into 4 Cartesian quadrants ($Q_1, Q_2, Q_3, Q_4$) relative to continuous center $(u_c, v_c)$. Compute binary fill $F_{Q1}, F_{Q2}, F_{Q3}, F_{Q4}$ in each quadrant:
$$S_{\text{quad}} = \frac{\min_{k=1..4} F_{Qk}}{\max(1e-4, \max_{k=1..4} F_{Qk})}$$
- **Solid uniform fill:** All quadrants evenly shaded $\implies S_{\text{quad}} \ge 0.65$.
- **Cross-out ($X$), tick mark ($\checkmark$), or crescent fill:** One or two quadrants heavily filled while opposing quadrants remain empty $\implies S_{\text{quad}} < 0.30$.

#### 7. Interior Centroid Shift ($\Delta c$):
The offset between geometric bubble center $(u_c, v_c)$ and the optical center of mass of dark pixels:
$$\Delta c = \sqrt{(c_u - u_c)^2 + (c_v - v_c)^2}$$
- Centered fill: $\Delta c \le 0.25 \cdot r_{\text{in}}$.
- Off-center stray mark or edge tick: $\Delta c > 0.40 \cdot r_{\text{in}}$.

#### 8. Composite Fill Metric ($F_{\text{combined}}$):
$$F_{\text{combined}} = w_c \cdot F_{\text{contrast}} + w_b \cdot F_{\text{binary}}$$

---

## 7. Phase 4C: Bubble Classification & Thresholding Models

### 7.1 Individual Bubble State Taxonomy
Every individual bubble is classified into one of three discrete states:
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BubbleState {
    /// Mark clearly exceeds fill criteria and satisfies topological uniformity.
    Filled,
    /// Bubble is clean and unmarked.
    Empty,
    /// Mark is ambiguous (faint, smudged, partially erased, or topologically uneven).
    Uncertain,
}
```

### 7.2 Classification Limitations & Mark Topology
Using interior variance $\sigma^2_{\text{in}}$ alone as an erasure detector has known failure modes:
1. A uniform faint pencil stroke ($2\text{H}$) has low variance, identical to a blank bubble or solid fill.
2. An incomplete erasure with thorough graphite smearing has low variance but intermediate density.
3. A cross-out mark ($X$) has high variance, but so does an off-center pencil stroke or crescent fill.

To address these limitations deterministically without machine learning, M4 pairs variance gating with **quadrant symmetry gating**:

```
    0.0                    T_blank (0.15)         T_fill (0.35)                     1.0
     |------------------------|-----------------------|------------------------------|
            EMPTY (Clean)             UNCERTAIN                    FILLED
                               (Marginal / Erased /     (Uniform, S_quad >= 0.50,
                                Non-Uniform Stroke)       Var_in < Var_max)
```

$$\text{State}(b) = \begin{cases} 
\text{Empty}, & F_{\text{combined}} < T_{\text{blank}} \\
\text{Filled}, & F_{\text{combined}} \ge T_{\text{fill}} \;\land\; \sigma^2_{\text{in}} < \sigma^2_{\max} \;\land\; S_{\text{quad}} \ge S_{\min} \\
\text{Uncertain}, & \text{otherwise}
\end{cases}$$

### 7.3 Bubble Confidence Score
Each bubble receives a normalized confidence score $C_b \in [0.0, 1.0]$:
$$C_b = \begin{cases}
\text{clamp}\left(1.0 - \frac{F_{\text{combined}}}{T_{\text{blank}}}, 0.0, 1.0\right), & \text{if Empty} \\
\text{clamp}\left(\frac{F_{\text{combined}} - T_{\text{fill}}}{1.0 - T_{\text{fill}}} \cdot S_{\text{quad}}, 0.0, 1.0\right), & \text{if Filled} \\
0.0, & \text{if Uncertain}
\end{cases}$$

---

## 8. Phase 4D: Question-Level Response Aggregation & Marking Semantics

### 8.1 Domain Representation (`docs/03-domain-contracts.md`)
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum ResponseState {
    /// Exactly one unambiguous mark selected.
    Selected(String),
    /// No bubble exceeded blank threshold.
    Blank,
    /// Multiple marks detected.
    Multiple(Vec<String>),
    /// Ambiguous response requiring manual human review.
    Ambiguous(AmbiguityReason),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbiguityReason {
    /// Winning candidate does not achieve required margin over second candidate.
    InsufficientMargin,
    /// Fill level falls in the uncertain gray zone [T_blank, T_fill].
    MarginalFill,
    /// Conflicting filled marks detected on a single-choice question.
    ConflictingMarksSingleChoice,
    /// High interior variance or faint uneven pattern indicates suspected erasure.
    SuspectedErasure,
    /// Mark failed topological uniformity (cross-out, tick, crescent fill).
    NonUniformMarkTopology,
    /// Local background paper baseline could not be reliably determined.
    UnreliableBackground,
    /// Bubble geometry lies partially outside physical raster bounds.
    BoundaryClipped,
}
```

### 8.2 Comprehensive Aggregation Decision Truth Table
Let options be sorted by composite fill: $F_{(1)} \ge F_{(2)} \ge \dots \ge F_{(k)}$.

| Scenario | Classified Options State | Geometry / Measurement Status | Question Type | Resulting `ResponseState` | `review_required` | Justification & Contract Safety |
|---|---|---|---|---|---|---|
| **D1** | All `Empty` ($F_{(1)} < T_{\text{blank}}$) | All Valid | Any | `Blank` | `false` | Clean unanswered question. |
| **D2** | Exactly 1 `Filled`, all others `Empty` | All Valid, Margin $\Delta \ge \Delta_{\text{margin}}$ | `SingleChoice` | `Selected(o_{(1)}.\text{label})` | `false` | Unequivocal single mark with verified margin. |
| **D3** | Exactly 1 `Filled`, all others `Empty` | All Valid, Margin $\Delta < \Delta_{\text{margin}}$ | `SingleChoice` | `Ambiguous(InsufficientMargin)` | `true` | Margin between top two choices too narrow to be safe. |
| **D4** | $\ge 2$ `Filled` | All Valid | `SingleChoice` | `Multiple(vec![...])` | `true` | Conflicting double mark on single choice. |
| **D5** | $\ge 1$ `Filled`, zero `Uncertain` | All Valid | `MultipleSelect` | `Selected(label)` if 1, else `Multiple(vec![...])` | `false` | Legitimate multi-select mark. |
| **D6** | 1 `Filled` + 1 `Uncertain` | All Valid, $\sigma^2_{\text{in}} \ge \sigma^2_{\max}$ on uncertain | `SingleChoice` | `Ambiguous(SuspectedErasure)` | `true` | Candidate may have erased option 2 to choose option 1. |
| **D7** | 1 `Filled` + 1 `Uncertain` | All Valid, $S_{\text{quad}} < S_{\min}$ on uncertain | `SingleChoice` | `Ambiguous(NonUniformMarkTopology)` | `true` | Possible cross-out or marginal intent. |
| **D8** | 0 `Filled` + $\ge 1$ `Uncertain` | All Valid | Any | `Ambiguous(MarginalFill)` | `true` | Faint or partial stroke without clear selection. |
| **D9** | All `Uncertain` | All Valid | Any | `Ambiguous(MarginalFill)` | `true` | Corrupted or greyed out question block. |
| **D10**| Any Option | `InteriorClipped` | Any | `Ambiguous(BoundaryClipped)` | `true` | **Invariant:** Clipped bubble can NEVER silently become empty. |
| **D11**| Any Option | `UnreliableBackground` | Any | `Ambiguous(UnreliableBackground)` | `true` | **Invariant:** Unreliable background forces audit review. |

---

## 9. Phase 4E: Diagnostics Telemetry, Visual Overlays & CLI Integration

### 9.1 Diagnostics JSON Telemetry Schema
```json
{
  "schema_version": 1,
  "template_id": "synthetic-standard-30q-v1",
  "source_image": "tests/fixtures/scans/sample_01.png",
  "recognition_summary": {
    "total_questions": 30,
    "selected_count": 28,
    "blank_count": 1,
    "multiple_count": 0,
    "ambiguous_count": 1,
    "review_required_count": 1,
    "mean_confidence": 0.942
  },
  "stage_timings_us": {
    "geometry_resolution_us": 120,
    "sampling_and_features_us": 8450,
    "classification_us": 310,
    "aggregation_us": 180,
    "overlay_rendering_us": 12500,
    "total_recognition_us": 21560
  },
  "questions": [
    {
      "question_id": "Q01",
      "question_number": 1,
      "question_type": "single_choice",
      "state": { "state": "selected", "value": "B" },
      "confidence": 0.95,
      "review_required": false,
      "review_reason": null,
      "options": [
        {
          "label": "A",
          "fill_ratio": 0.02,
          "state": "empty",
          "confidence": 0.98,
          "background_status": "valid",
          "quadrant_symmetry": 0.92,
          "interior_variance": 18.4
        },
        {
          "label": "B",
          "fill_ratio": 0.88,
          "state": "filled",
          "confidence": 0.95,
          "background_status": "valid",
          "quadrant_symmetry": 0.84,
          "interior_variance": 42.1
        }
      ]
    }
  ]
}
```

### 9.2 Visual Debug Overlay Renderer
Visual diagnostics allow human proctors to immediately verify OMR accuracy:
- Base image: 24-bit RGB/BGR copy of the rectified canonical sheet.
- **Bubble Perimeter Circles:**
  - `Selected / Filled`: **Solid Green** circle ($R = r_{px}$, thickness $2\text{ px}$).
  - `Empty`: **Faint Gray** circle ($R = r_{px}$, thickness $1\text{ px}$).
  - `Multiple (Conflicting)`: **Solid Orange** circle ($R = r_{px}$, thickness $2\text{ px}$).
  - `Ambiguous / Uncertain`: **Solid Red** circle ($R = r_{px}$, thickness $2\text{ px}$).
- **Sampling Guides (Diagnostic Mode):**
  - Inner sampling radius $\alpha \cdot r_{px}$: dashed cyan circle.
  - Background outer annulus: dashed magenta circle.

---

## 10. Comprehensive Edge-Case Matrix

| # | Edge Case Scenario | Detection Mechanism | System Behavior & Pipeline Action | Final Outcome State | Telemetry / Diagnostics | Verification Test |
|---|--------------------|---------------------|-----------------------------------|---------------------|-------------------------|-------------------|
| **E1** | **Completely Blank Question** | All option fills $F_i < T_{\text{blank}}$ | Valid unattempted question | `ResponseState::Blank` | `review_required = false`, confidence $> 0.95$ | `test_blank_question` |
| **E2** | **Solid Pencil/Pen Mark** | Winning option $F_{(1)} > 0.70$, $F_{(2)} < 0.05$, $\Delta > 0.60$ | Unequivocal single mark | `ResponseState::Selected("B")` | `review_required = false`, confidence $> 0.95$ | `test_solid_fill` |
| **E3** | **Faint Mark ($2\text{H}$ Pencil)** | $T_{\text{blank}} \le F_{(1)} < T_{\text{fill}}$ | Fall in uncertain gray zone | `ResponseState::Ambiguous(MarginalFill)` | `review_required = true`, reason: `"Marginal fill"` | `test_faint_mark` |
| **E4** | **Incomplete Erasure (Smudge)** | $F = 0.22$, $\sigma^2_{\text{in}} > 650$ | High interior variance indicates smudge | `ResponseState::Ambiguous(SuspectedErasure)` | `review_required = true`, reason: `"Suspected erasure"` | `test_incomplete_erasure` |
| **E5** | **Double Mark on Single-Choice** | Two options exceed $T_{\text{fill}}$ | Conflict detected in single-choice mode | `ResponseState::Multiple(["A", "B"])` | `review_required = true`, reason: `"Conflicting marks"` | `test_single_choice_multiple` |
| **E6** | **Valid Multiple-Select Mark** | Two options exceed $T_{\text{fill}}$ on `MultipleSelect` | Valid multi-choice response | `ResponseState::Multiple(["A", "C"])` | `review_required = false`, confidence high | `test_multiple_select_valid` |
| **E7** | **Off-Center / Spilled Mark** | Ink extends into border deadband; interior has $F = 0.45$ | Interior sampling captures central ink | `ResponseState::Selected(label)` | Lower confidence ($0.65\text{--}0.75$) | `test_off_center_fill` |
| **E8** | **Cross-Out Mark ($X$ or Tick)** | Thin pen stroke through bubble: $S_{\text{quad}} < 0.30$ | Non-uniform topological symmetry | `ResponseState::Ambiguous(NonUniformMarkTopology)` | `review_required = true`, flags non-uniform mark | `test_cross_out_mark` |
| **E9** | **Marginal Winner ($\Delta < \Delta_{\text{margin}}$)** | $F_A = 0.42, F_B = 0.36$ ($\Delta = 0.06 < 0.15$) | Gap too small to decide candidate intent | `ResponseState::Ambiguous(InsufficientMargin)` | `review_required = true`, flags marginal difference | `test_insufficient_margin` |
| **E10**| **Bubble Clipped at Sheet Boundary** | Interior mask extends beyond raster bounds | Mask truncated; flagged as `InteriorClipped` | `ResponseState::Ambiguous(BoundaryClipped)` | `review_required = true`, logged error | `test_clipped_bubble_geometry` |
| **E11**| **Local Shadow / Illumination Falloff**| Background luminance drops $240 \to 160$ | Trimmed annulus tracks local paper falloff | Correct classification unaffected | Telemetry records lower $\bar{I}_{\text{bg}}$ | `test_non_uniform_lighting` |
| **E12**| **Adjacent Bubble Contamination** | Neighboring filled bubble intersects annulus | Geometric bubble mask excludes adjacent bubble | Correct background paper baseline preserved | Telemetry logs masked pixel count | `test_adjacent_bubble_isolation` |
| **E13**| **Text Label Intersects Annulus** | Option label 'A' touches outer ring | 75th-percentile trimmed mean discards dark text | Correct paper baseline preserved | Trimmed variance remains low | `test_label_intersection_defense` |
| **E14**| **Dust Pinhole / Paper Texture Speckle**| Isolated dark speck: $F_{\text{binary}} = 0.03 < T_{\text{blank}}$ | Below noise floor $T_{\text{blank}}$ | `ResponseState::Empty` | Ignores sub-threshold noise | `test_paper_speckle_noise` |
| **E15**| **Severely Corrupted Background** | $\sigma_{\text{bg}} > 25.0$ and section baseline invalid | Fails background quality check | `ResponseState::Ambiguous(UnreliableBackground)` | `review_required = true`, reason: `"Unreliable background"`| `test_corrupted_background` |

---

## 11. Testing & Verification Strategy

### 11.1 Test Pyramid for Milestone M4
1. **Unit Tests (`src/recognition/`):**
   - Geometry mapping tests for `Circle`, `Oval`, `Rectangle`.
   - Concentric mask generation tests: verifying exact pixel count in interior disk and background annulus.
   - Background contamination tests: geometric masking and trimmed mean estimator.
   - Classification logic tests: mock feature vectors tested against hysteresis gates.
   - Aggregation logic tests: complete truth table coverage across all 11 scenarios.
2. **Synthetic Image Generator Tests (`tests/synthetic_bubble_tests.rs`):**
   - Programmatic generation of canonical test sheets with known ground truth.
   - Synthetic marks: clean fills, faint fills, partial erasures with Gaussian noise, cross-outs, double marks.
   - Verifying exact 100% agreement with synthetic ground truth.
3. **Integration Pipeline Tests (`tests/bubble_analysis_tests.rs`):**
   - Ingesting M3 rectified canonical images from `tests/fixtures/`.
   - Executing the complete M4 pipeline: `analyze_sheet_responses`.
   - Verifying JSON diagnostics schema serialization and deserialization roundtrip.
4. **End-to-End CLI Tests (`tests/cli_process_m4_tests.rs`):**
   - Running `omniscan process` with `--responses-output` and `--overlay-output`.
   - Checking output file creation, exit codes, and terminal output formatting.

### 11.2 Reproducible Parameter Calibration Strategy
OMNISCAN avoids arbitrary or uncalibrated magic numbers by establishing an explicit classification and empirical calibration protocol:

#### Parameter Classification Taxonomy:
1. **`[Mathematical Invariant]`:** Immutable geometric relationships (e.g. Euclidean distance $d \le r_{\text{in}}$, discrete lattice containment, boundary clamping limits).
2. **`[Provisional Engineering Default]`:** Initial heuristic values established for baseline implementation:
   - Interior erosion factor: $\alpha_{\text{in}} = 0.75$
   - Background annulus radii: $\beta_{\text{in}} = 1.25, \beta_{\text{out}} = 1.60$
   - Blank threshold: $T_{\text{blank}} = 0.15$
   - Fill threshold: $T_{\text{fill}} = 0.35$
   - Variance threshold: $\sigma^2_{\max} = 650.0$
   - Symmetry threshold: $S_{\min} = 0.50$
   - Feature weights: $w_c = 0.60, w_b = 0.40$
   - Single-choice margin: $\Delta_{\text{margin}} = 0.15$
3. **`[Empirically Calibrated Parameter]`:** Final tuned parameter values resulting from systematic grid search across training datasets.

#### Calibration Protocol & Dataset Separation:
- **Tuning Set ($60\%$):** Synthetic sheets with parameterized noise (blur, exposure drift, pencil grades $2\text{H}, \text{HB}, 2\text{B}$, varied erasure levels) and public OMR training scans.
- **Held-Out Validation Set ($40\%$):** Independent real scans and held-out synthetic test forms never seen during grid search.
- **Optimization Metric:** Macro F1-score for individual bubble states (`Filled` vs `Empty`) combined with Sheet Exact Accuracy ($100\%$ match of all question responses against human ground truth).
- **Domain Independence Disclaimer:** Calibration must be performed per sheet template and scanner profile. Thresholds are not claimed to be universally optimal for arbitrary uncalibrated camera photos.

---

## 12. Performance, Computational Complexity & Memory Constraints

### 12.1 Performance Targets & Measurement Methodology
- **Test Image Specifications:** $2480 \times 3508\text{ px}$ (A4 @ 300 DPI, single-channel 8-bit grayscale).
- **Workload Sizes:**
  - Standard workload: 30 questions $\times$ 4 options = 120 bubbles.
  - Stress workload: 100 questions $\times$ 4 options = 400 bubbles.
- **Benchmark Hardware Baseline:** Modern x86-64 CPU ($\ge 4$ physical cores, $\ge 2.5\text{ GHz}$, AVX2 enabled), 16 GiB RAM.
- **Build Profile:** `cargo test --release` / `cargo bench`.
- **Measurement Methodology:** 3 warm-up iterations followed by $N = 10$ timed iterations using `std::time::Instant`. Latency reported as median and p95 in microseconds.
- **Realistic Measurable Targets:**
  - 120 bubbles: sampling & classification $< 20\text{ ms}$, overlay rendering $< 15\text{ ms}$, **Total $< 35\text{ ms}$**.
  - 400 bubbles: sampling & classification $< 55\text{ ms}$, overlay rendering $< 35\text{ ms}$, **Total $< 90\text{ ms}$**.

### 12.2 Complexity & Allocation Constraints
- Algorithmic Complexity: $\mathcal{O}(N_{\text{bubbles}} \cdot r_{px}^2)$ — strictly linear in bubble count and independent of total page area.
- Memory: Zero heap allocations in inner sampling loops; precomputed scanline offset arrays; read-only row-major slice indexing into `GrayImage`.

---

## 13. Domain & Module Architecture

### 13.1 Proposed Module Tree
```
src/
├── recognition/                   # Pure Rust OMR Recognition Subsystem
│   ├── mod.rs                     # High-level entry point: analyze_sheet_responses
│   ├── geometry.rs                # Pixel space geometry resolution & bounding boxes
│   ├── sampling.rs                # Concentric sampling, feature extraction, boundary immunity
│   ├── classifier.rs              # BubbleState evaluation, hysteresis thresholding
│   ├── aggregation.rs             # QuestionResponse aggregation, marking semantics
│   ├── diagnostics.rs             # RecognitionDiagnostics, telemetry, JSON serialization
│   └── error.rs                   # RecognitionError, BubbleGeometryError
├── imaging/
│   ├── overlay.rs                 # Visual debug overlay rendering (OpenCV-backed)
│   └── ...
```

### 13.2 Error Taxonomy
```rust
#[derive(Debug, Error, PartialEq)]
pub enum RecognitionError {
    #[error("Geometry error: {0}")]
    Geometry(String),

    #[error("Sampling error on bubble '{bubble}' of question '{question}': {message}")]
    SamplingFailed {
        question: String,
        bubble: String,
        message: String,
    },

    #[error("Template inconsistency: {0}")]
    TemplateMismatch(String),

    #[error("Invalid image buffer: {0}")]
    InvalidBuffer(String),
}
```

---

## 14. Architecture Decision Record (ADR) Recommendations

- **ADR-011: Concentric Annular Sampling for Printed Boundary Immunity**
  - *Context:* Pre-printed bubble borders corrupt unweighted optical density integration.
  - *Decision:* Mandate an interior erosion sampling disk ($\alpha = 0.75$) and outer background annulus ($\beta = 1.25\text{--}1.60$), leaving a protective deadband around the printed boundary.
- **ADR-012: Local Background Baseline Reflectance Normalization & Annulus Defense**
  - *Context:* Scanner exposure drift, paper yellowing, and adjacent bubble ink contaminate reference paper measurements.
  - *Decision:* Compute relative optical density $F_{\text{contrast}} = 1.0 - (\bar{I}_{\text{in}} / \bar{I}_{\text{bg}})$ using geometric bubble masking, 75th-percentile trimmed mean estimation, and section fallback.
- **ADR-013: Dual-Criterion Hysteresis Classification with Variance & Symmetry Gating**
  - *Context:* Faint fills, partial erasures, and cross-outs create intermediate gray values.
  - *Decision:* Combine continuous optical contrast with binarized foreground density, enforce dual thresholds $[T_{\text{blank}}, T_{\text{fill}}]$, and use interior variance and 4-quadrant symmetry to detect uneven marks.
- **ADR-014: Question-Level Response Aggregation & Explicit Ambiguity Taxonomy**
  - *Context:* Single-choice questions with multiple marks or marginal differences must not be resolved with silent guesses.
  - *Decision:* Explicitly represent `Selected`, `Blank`, `Multiple`, and `Ambiguous` states with typed `AmbiguityReason` enums and an auditable `review_required` flag.
- **ADR-015: Recognition Subsystem Isolation & OpenCV Encapsulation**
  - *Context:* Computer vision algorithms should remain testable without OpenCV runtime dependencies where possible.
  - *Decision:* Keep `src/recognition/` pure Rust operating on `GrayImage` and `BinaryImage` slices. Restrict OpenCV usage to the diagnostic overlay generator in `src/imaging/overlay.rs`.

---

## 15. Design Review, Freeze & Limitations

### 15.1 Decisions Now Frozen
1. **Architecture & Phase Boundaries:** The 5-phase sequential architecture (4A $\to$ 4B $\to$ 4C $\to$ 4D $\to$ 4E) is formally frozen.
2. **Subsystem Isolation:** `src/recognition/` is pure Rust, zero OpenCV; OpenCV is confined to `src/imaging/overlay.rs`.
3. **Domain Contracts:** Response states strictly adhere to `docs/03-domain-contracts.md` (`Selected`, `Blank`, `Multiple`, `Ambiguous`).
4. **Boundary Immunity Model:** Concentric interior erosion disk ($\alpha_{\text{in}} = 0.75$) with deadband is the mandatory mark sampling mechanism.
5. **Background Defense:** Geometric bubble exclusion masking and 75th-percentile trimmed estimation are mandatory for background sampling. Silent global page substitution is strictly prohibited.
6. **Error Invariant:** Clipped geometry and unreliable background measurements can never silently become blank responses.

### 15.2 Provisional Parameters Requiring Calibration
The following parameters are frozen as provisional engineering defaults for initial implementation and will undergo formal calibration on held-out datasets:
- Interior erosion factor: $\alpha_{\text{in}} = 0.75$
- Background annulus radii: $\beta_{\text{in}} = 1.25, \beta_{\text{out}} = 1.60$
- Blank threshold: $T_{\text{blank}} = 0.15$
- Fill threshold: $T_{\text{fill}} = 0.35$
- Interior variance threshold: $\sigma^2_{\max} = 650.0$
- Quadrant symmetry threshold: $S_{\min} = 0.50$
- Single-choice winning margin: $\Delta_{\text{margin}} = 0.15$
- Feature combination weights: $w_c = 0.60, w_b = 0.40$

### 15.3 Known Algorithmic Limitations
1. **Severe Creases & Tears:** A physical tear running directly through a bubble interior will alter luminance and be flagged as `Ambiguous(NonUniformMarkTopology)` or `Ambiguous(MarginalFill)`. It cannot be automatically reconstructed.
2. **Extremely Low Resolution Scans ($< 150\text{ DPI}$):** At low DPI, bubble interior disks contain $< 28\text{ px}$, causing variance and quadrant symmetry metrics to degrade. The system safely rejects such scans.
3. **Heavy Smudging Across Bubble Pairs:** If an erasure smudges heavy graphite across an entire option row, both options may be flagged as `Uncertain`, resulting in an ambiguous question response requiring human review.

### 15.4 Remaining Unresolved Questions
1. *Optimal Multi-Select Confidence Aggregation:* Should multi-select confidence be the arithmetic mean or minimum confidence of all individual selected bubbles? (Provisional default: minimum confidence of selected bubbles).
2. *Section Baseline Dispersion Sensitivity:* What is the maximum acceptable standard deviation across section background baselines on heavily tinted or aged paper? (To be evaluated during Phase 4B testing).

---

## 16. Implementation Quality & Review Checklist

- [ ] **Strict Compiler Quality Gates:** All code must compile under `cargo clippy --all-targets -- -D warnings` with zero warnings.
- [ ] **Formatting:** All files formatted with `cargo fmt --check`.
- [ ] **Zero Unsafe Code:** No `unsafe` blocks in `src/recognition/`.
- [ ] **Zero Unchecked Unwraps:** No `.unwrap()` or `.expect()` in production library paths; all errors must return typed `Result<T, RecognitionError>`.
- [ ] **Floating-Point Robustness:** Explicit guards against `NaN`, `f64::INFINITY`, and division by zero ($\max(1.0, \bar{I}_{\text{bg}})$).
- [ ] **Test Coverage:** Minimum 85% code coverage across unit, synthetic, and integration suites.
- [ ] **Zero Regressions:** All existing 243 tests from M1–M3 must pass without modification.

---

## 17. Scope Exclusions & Downstream Milestone Handover

### 17.1 Handover to Milestone M5 (Candidate Identifier Extraction)
- M5 requires reading a 6-column $\times$ 10-row bubble grid (`CandidateIdLayout`) representing student roll numbers.
- Phase 4A geometry mapping and Phase 4B feature extraction are designed to be directly callable by M5's candidate ID decoder, avoiding duplicate CV logic.

### 17.2 Handover to Milestone M6 (Evaluation & Answer Key Scoring)
- M6 consumes `QuestionResponse` records produced by Phase 4D.
- M6 matches `QuestionResponse.state` against the answer key (`correct_options`, positive/negative marking rules).
- Clear separation: M4 produces what the candidate marked; M6 decides how many points it earns.
