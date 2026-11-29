# OMNISCAN M3 — Phase 3B Engineering Blueprint
## Fiducial Correspondence and Homography Estimation (Consolidated Specification)

---

## 1. Executive Summary

Milestone M3 establishes the geometric registration pipeline for OMNISCAN, transforming raw raster scans of assessment answer sheets into calibrated, canonical coordinates corresponding to versioned JSON templates.

Phase 3A (Fiducial Candidate Detection and Subpixel Localization) has been implemented and audited. It extracts up to 32 filtered candidate square shapes from a binary raster image and estimates their continuous subpixel centroids via spatial image moments.

**Phase 3B is responsible for the mathematical bridge between detected candidates and template geometry:**
1. **Candidate Group Selection:** Selecting the true 4-fiducial quadrilateral from $N \in [0, 32]$ candidates via exhaustive evaluation of all $\binom{N}{4} \le 35,960$ groups using a non-allocating streaming iterator, multi-stage geometric pruning, a bounded trapezoidal area prior, absolute normalized dot-product parallelism, clamped candidate shape metrics, and rigorous ambiguity tracking across shared candidates.
2. **Cyclic Ordering & Correspondence Hypotheses:** Ordering the 4 chosen points into a canonical cyclic sequence, formulating an upright correspondence hypothesis via directed edge-vector orientations, verifying opposite-edge and orthogonal-edge consistency under an explicit bounded perspective model, and mapping to template fiducial markers.
3. **Projective Homography Estimation:** Estimating the $3 \times 3$ projective transformation matrix $H$ mapping continuous scan pixel coordinates $(x, y)$ to canonical reference pixel coordinates $(u, v) \in [0, W_{ref}-1] \times [0, H_{ref}-1]$ using a scale-invariant Hartley-normalized Direct Linear Transformation (DLT) via Singular Value Decomposition (SVD) with full $9 \times 9$ $V^T$ nullspace extraction (`FULL_UV`), with full mathematical support for $h_{33} = 0$ or near-zero configurations.
4. **Independent Numerical & Geometric Validation:** Enforcing strict, scale-invariant mathematical invariant checks (finite coefficients, strict convexity, Hartley-normalized DLT system condition number $\kappa(A) = \sigma_1(A)/\sigma_8(A) \le 10^4$, exact convex-hull vanishing line intersection testing on the full physical sheet domain $\mathcal{Q}_{sheet}$, and numerical cycle consistency).
5. **Orientation Semantics & Contract Boundaries:** Explicitly separating geometrically established correspondence from orientation resolution, distinguishing presumed upright feed (`OrientationResolution::UprightPresumed`) from verified evidence (`OrientationResolution::Resolved`), and reporting $180^\circ$ ambiguity when templates feature visually symmetric fiducials.

---

## 2. Verified Repository Baseline

Inspection of the repository on branch `feat/m3-sheet-alignment` establishes the following baseline:

- **Active Branch:** `feat/m3-sheet-alignment`
- **HEAD Commit:** `d3f73e7 feat(imaging): implement fiducial candidate detection and subpixel localization (M3 Phase 3A)`
- **Working Tree State:** Clean; exactly one untracked documentation file (`docs/m3-phase-3b-blueprint.md`).
- **Baseline Test Suite Status:** **135 passed; 0 failed; 0 ignored** across all 8 test targets:
  - `src/lib.rs` (unit tests): 66 passed
  - `tests/cli_preprocessing_tests.rs`: 12 passed
  - `tests/cli_smoke_tests.rs`: 8 passed
  - `tests/fiducial_detection_tests.rs`: 15 passed
  - `tests/image_decoding_tests.rs`: 10 passed
  - `tests/manifest_and_labels_tests.rs`: 8 passed
  - `tests/preprocessing_tests.rs`: 7 passed
  - `tests/template_validation_tests.rs`: 9 passed
- **OpenCV Dependency Configuration:**
  `Cargo.toml` pins `opencv = { version = "0.102", default-features = false, features = ["imgcodecs", "imgproc"] }`.
  OpenCV `core` (including `Mat`, `Point`, `Scalar`, `Vector`, `SVD`, and `SVD_Flags`) is an implicit dependency of `imgproc` and `imgcodecs` and is available without additional feature flags.

> [!NOTE]
> **Phase 3A Follow-up Audit Item:** During the Phase 3A audit, `detect_fiducial_candidates_with_config` was noted to lack validation for malformed `DetectorConfig` inputs (e.g. negative or infinite area, inverted min/max, non-positive solidity). While existing tests pass, the error taxonomy defined herein specifies the required error variant `FiducialError::InvalidConfig(String)` for future remediation.

---

## 3. Architecture, Contracts, and Parameter Classification Scheme

### 3.1 Accepted Phase 3A Contracts
Phase 3A introduces the candidate extraction contract:
```rust
pub struct FiducialCandidate {
    pub center: (f64, f64),
    pub area: f64,
    pub aspect_ratio: f64,
    pub solidity: f64,
    pub vertices: [(f64, f64); 4],
}
```
- **Coordinate Convention:** Continuous floating-point image coordinates where integer $(x, y)$ denotes pixel centers. Origin `(0.0, 0.0)` is the center of the top-left pixel. The continuous domain spans $x \in [-0.5, W - 0.5]$ and $y \in [-0.5, H - 0.5]$.
- **Candidate Count Policy:** Returns all surviving candidates for $0 \le N \le 32$. If $N > 32$, returns `FiducialError::ExcessiveCandidates { found, max: 32 }`. Phase 3A does not enforce registration or 4-marker constraints.

### 3.2 M1 Template Geometry Contracts
Inspected in `src/layout/mod.rs` and `configs/templates/synthetic-standard-30q-v1.json`:
- **Page Layout:** `PageLayout { reference_width: 2480, reference_height: 3508, aspect_ratio: 0.7070, orientation: Orientation::Portrait }`.
- **Registration Markers:** Four fiducials defined in normalized coordinates $[0.0, 1.0] \times [0.0, 1.0]$:
  - `"top_left"`: center `(0.05, 0.05)`, size `(0.025, 0.025)`, shape `MarkerShape::Square`
  - `"top_right"`: center `(0.95, 0.05)`, size `(0.025, 0.025)`, shape `MarkerShape::Square`
  - `"bottom_left"`: center `(0.05, 0.95)`, size `(0.025, 0.025)`, shape `MarkerShape::Square`
  - `"bottom_right"`: center `(0.95, 0.95)`, size `(0.025, 0.025)`, shape `MarkerShape::Square`
- **Physical Extent vs Fiducial Center:** The physical page boundaries in normalized template space span $[0.0, 1.0] \times [0.0, 1.0]$. The fiducial centers occupy a strictly smaller interior region $[0.05, 0.95] \times [0.05, 0.95]$ spanning $90\%$ of page dimensions.

### 3.3 Rigorous Parameter Classification Scheme
To eliminate ambiguity, every architectural rule, mathematical constraint, and numerical parameter in this document is labeled with one of the following classifications:

1. `[Mathematical Invariant]`: An immutable mathematical necessity (e.g. non-singularity, strict polygon convexity, affine function extrema occurring strictly at convex vertices).
2. `[Inherited Contract]`: A frozen decision established by ADRs, M1, M2, or Phase 3A (e.g. candidate cap $N \le 32$, pixel-center coordinate definition).
3. `[Proposed Engineering Decision]`: A deliberate architectural choice introduced for Phase 3B (e.g. estimating $H$ in canonical pixel space rather than normalized space).
4. `[Provisional Engineering Choice]`: A design threshold selected for initial implementation that requires empirical verification.
5. `[Provisional Engineering Choice — Calibration Required Before Release]`: A parameter requiring empirical calibration against real-world test datasets before production release.
6. `[Benchmark Target - Unverified Hypothesis]`: An aspirational performance goal to be measured experimentally.
7. `[Resolved Decision]`: A design alternative that has been formally evaluated and resolved.

---

## 4. Problem Definition

Given:
1. A set of $N$ detected candidates $\{C_1, C_2, \dots, C_N\}$ from Phase 3A, where $0 \le N \le 32$.
2. A validated `Template` defining reference dimensions $(W_{ref}, H_{ref})$ and four expected fiducial markers $\{M_{TL}, M_{TR}, M_{BR}, M_{BL}\}$.

Phase 3B must:
1. Handle cases where $N < 4$ by returning an explicit `InsufficientCandidates` error `[Inherited Contract]`.
2. When $N \ge 4$, evaluate the 4-point subsets and select the unique subset $\{P_0, P_1, P_2, P_3\}$ that maximizes joint geometric consistency with the template layout.
3. Order the selected 4 points into a canonical cyclic sequence $[P_{TL}, P_{TR}, P_{BR}, P_{BL}]$ mapping 1-to-1 to template markers.
4. Estimate a projective homography matrix $H \in \mathbb{R}^{3 \times 3}$.
5. Validate $H$ against scale-invariant algebraic and geometric stability gates on the **full physical page domain**.
6. Provide structured transformation results with clear orientation semantics.

---

## 5. Candidate Grouping and Four-Marker Selection

### 5.1 Exhaustive Combinatorial Evaluation & Performance Hypotheses

Phase 3A caps surviving candidates at $N \le 32$ `[Inherited Contract]`. The maximum number of 4-candidate combinations is:
$$\binom{32}{4} = \frac{32 \times 31 \times 30 \times 29}{24} = 35,960 \quad \text{[Mathematical Invariant]}$$

#### Exhaustive Evaluation Policy `[Proposed Engineering Decision]`
The algorithm will perform an **exhaustive evaluation of all $\binom{N}{4}$ candidate groups** (where $N \le 32$, so $\le 35,960$ combinations). It does NOT employ greedy search, early-stopping heuristics, or approximate branch-and-bound pruning that could inadvertently skip the true global optimum.

- **Streaming Combination Generation:** `[Proposed Engineering Decision]`
  A streaming iterator `CombinationIterator` generates combinations sequentially in-place as `[usize; 4]` index tuples, avoiding heap allocation of a 35,960-element vector.
- **Latency Budget Hypothesis:** `[Benchmark Target - Unverified Hypothesis]`
  Exhaustive iteration over 35,960 combinations using lightweight vector math is targeted to execute in $< 10\text{ ms}$ single-threaded on a modern desktop CPU.

### 5.2 Multi-Stage Candidate Group Evaluation Pipeline

```text
All 35,960 Possible 4-Tuples (Exhaustive Stream)
       │
       ▼
[Gate 1: Spatial Spread & Minimum Span] ───► Heuristic Filter: Rejects tight clusters (< 20% of scan)
       │
       ▼
[Gate 2: Convexity & Non-Collinearity] ────► Math & Heuristic: Rejects concave, bowtie, or flat quads
       │
       ▼
[Gate 3: Feasible Aspect Ratio Bound] ─────► Heuristic Filter: Rejects quads incompatible with template AR
       │
       ▼
[Gate 4: Joint Geometric Scoring J(Q)] ───► Ranking Preference: Scores surviving candidate groups
       │
       ▼
Best Quad Q* and Competing Group Separation Check (across 0, 1, 2, and 3 shared points)
```

#### Gate 1: Spatial Spread & Bounding Span
The horizontal and vertical bounding box span of candidate centroids is:
$$\Delta X = \max_{i}(x_i) - \min_{i}(x_i), \quad \Delta Y = \max_{i}(y_i) - \min_{i}(y_i)$$

##### Derivation Under Explicit Operational Assumptions:
Let the scan image have dimensions $W_{scan} \times H_{scan}$ with aspect ratio $AR_{scan} = W_{scan}/H_{scan}$. Let the physical sheet have dimensions $W_{page} \times H_{page}$ with aspect ratio $AR_{page} = W_{page}/H_{page}$.

**Explicit Rectangular-Containment Assumptions:**
1. Upright rectangular page geometry ($AR_{page} \approx 0.707$).
2. Scan aspect ratio within supported envelope $AR_{scan} \in [0.50, 2.00]$ `[Proposed Engineering Decision]`.
3. Complete physical page containment within the scan frame ($W_{page} \le W_{scan}$ and $H_{page} \le H_{scan}$).
4. Minimum $25\%$ page area occupancy ($\rho = \frac{W_{page} H_{page}}{W_{scan} H_{scan}} \ge 0.25$).

Define the fractional width and height ratios of the page relative to the scan frame:
$$r_w = \frac{W_{page}}{W_{scan}}, \qquad r_h = \frac{H_{page}}{H_{scan}}$$

By definition of area occupancy $\rho$ and aspect ratios:
$$r_w r_h = \rho, \qquad \frac{r_w}{r_h} = \frac{AR_{page}}{AR_{scan}}$$

Solving this coupled system for $r_w$ and $r_h$:
$$r_w = \sqrt{\frac{\rho AR_{page}}{AR_{scan}}}, \qquad r_h = \sqrt{\frac{\rho AR_{scan}}{AR_{page}}}$$

Template fiducials span $90\%$ ($0.90$) of the physical page dimensions ($m = 0.05$ normalized margins on each side). The corresponding fractional fiducial bounding spans relative to the scan frame are:
$$\frac{\Delta X_{fid}}{W_{scan}} = 0.90 r_w = 0.90 \sqrt{\frac{\rho AR_{page}}{AR_{scan}}}$$
$$\frac{\Delta Y_{fid}}{H_{scan}} = 0.90 r_h = 0.90 \sqrt{\frac{\rho AR_{scan}}{AR_{page}}}$$

Evaluating the worst-case bounding spans over the supported operating envelope ($\rho \ge 0.25$, $AR_{page} \approx 0.7070$, and $AR_{scan} \in [0.50, 2.00]$):
- **Worst-case horizontal span** occurs at maximum wide-scan aspect ratio $AR_{scan} = 2.00$:
  $$\frac{\Delta X_{fid}}{W_{scan}} = 0.90 \sqrt{\frac{0.25 \times 0.7070}{2.00}} = 0.90 \sqrt{0.088375} \approx 0.2675 \quad (26.8\%)$$
- **Worst-case vertical span** occurs at minimum tall-scan aspect ratio $AR_{scan} = 0.50$:
  $$\frac{\Delta Y_{fid}}{H_{scan}} = 0.90 \sqrt{\frac{0.25 \times 0.50}{0.7070}} = 0.90 \sqrt{0.17680} \approx 0.3784 \quad (37.8\%)$$

Both worst-case theoretical spans strictly exceed $20\%$ ($0.20$).

**Critical Theoretical Boundary:**
This derivation applies **only under the stated rectangular containment assumptions** (ideal planar rectangular page axis-aligned within the scan frame). It **does not establish a universal mathematical guarantee under perspective projection**, where out-of-plane pitch/yaw, severe keystoning, camera tilt, or oblique rotations can alter apparent pixel bounding spans.

##### Gate 1 Rule:
$$\Delta X \ge S_{min} \cdot W_{scan}, \quad \Delta Y \ge S_{min} \cdot H_{scan}$$
- **Threshold:** $S_{min} = 0.20$ `[Provisional Engineering Choice]`.
- **Classification:** **Provisional Engineering Heuristic Filter** (NOT a universal mathematical guarantee).
- **Operational Boundaries:** Outside these explicit assumptions (e.g. extreme crops cutting into fiducials, document area occupancy $< 25\%$, non-standard scanner frame ratios outside $[0.50, 2.00]$, or severe out-of-plane perspective distortion), this filter could reject valid fiducial groups. Therefore, it is retained strictly as a provisional engineering heuristic requiring empirical calibration on physical datasets. The $20\%$ bounding span requirement ($S_{min} = 0.20$) is the sole spatial-spread threshold retained for Gate 1.

#### Gate 2: Quadrilateral Convexity and Non-Collinearity
Let the 4 points be ordered cyclically $[P_0, P_1, P_2, P_3]$ via polar angle around their centroid. Compute directed edge vectors and their 2D cross-products:
$$e_0 = P_1 - P_0, \quad e_1 = P_2 - P_1, \quad e_2 = P_3 - P_2, \quad e_3 = P_0 - P_3$$
$$z_i = e_{i, x} \cdot e_{(i+1)\%4, y} - e_{i, y} \cdot e_{(i+1)\%4, x}$$

- **Strict Convexity Invariant:** `[Mathematical Invariant]`
  **Mathematically Guaranteed Rejection:** All four cross-products must have the identical strict sign:
  $$(z_0 > 0 \land z_1 > 0 \land z_2 > 0 \land z_3 > 0) \quad \lor \quad (z_0 < 0 \land z_1 < 0 \land z_2 < 0 \land z_3 < 0)$$
  Any non-convex, re-entrant, or self-intersecting (bowtie) quadrilateral is physically impossible for a planar rectangular assessment sheet. This gate cannot eliminate the correct group.
- **Non-Collinearity Invariant:** `[Provisional Engineering Choice]`
  **Heuristic Rejection:** For every 3 consecutive points, require triangle area $A_{tri} = \frac{1}{2}|z_i| \ge A_{min} = 100.0\text{ px}^2$. Eliminates degenerate near-collinear triplets that would destabilize the Direct Linear Transformation (DLT) solver.

#### Gate 3: Feasible Aspect Ratio Bound Under Perspective
Compute mean top/bottom width and left/right height of the quadrilateral:
$$\bar{W}_{quad} = \frac{\|P_1 - P_0\|_2 + \|P_2 - P_3\|_2}{2}, \quad \bar{H}_{quad} = \frac{\|P_3 - P_0\|_2 + \|P_2 - P_1\|_2}{2}$$
$$AR_{quad} = \frac{\bar{W}_{quad}}{\bar{H}_{quad}}$$

The nominal template aspect ratio between fiducial centers is:
$$AR_{nom} = \frac{|M_{TR}.x - M_{TL}.x|}{|M_{BL}.y - M_{TL}.y|} \times \frac{W_{ref}}{H_{ref}} = \frac{0.90}{0.90} \times \frac{2480}{3508} \approx 0.7070 \quad \text{[Inherited Contract]}$$

- **Classification:** **Heuristic Rejection**.
- **Perspective Impact:** Out-of-plane pitch compresses vertical dimensions by $\approx \cos(\text{pitch})$, while keystone convergence causes unequal opposite edge lengths.
- **Feasible Acceptance Bound:**
  $$AR_{quad} \in [0.40, 1.40] \quad \text{[Provisional Engineering Choice]}$$
  Accommodates up to $30^\circ$ of perspective foreshortening while definitively rejecting landscape orientations ($AR > 1.40$) on portrait templates. Can eliminate the correct group only under extreme out-of-plane tilt ($> 45^\circ$).

#### Gate 4: Joint Geometric Scoring Function
Surviving candidate groups are ranked by a composite geometric consistency score:
$$J(Q) = S_{aspect} \times S_{parallel} \times S_{shape} \times S_{area\_prior} \quad \text{[Proposed Engineering Decision]}$$
- **Classification:** **Ranking Preference**.
- **Strict Bounded Range:** Every score component is strictly clamped to $[0.0, 1.0]$, ensuring $J(Q) \in [0.0, 1.0]$ for all inputs.

1. **Aspect Score ($S_{aspect} \in (0.0, 1.0]$):** `[Provisional Engineering Choice — Calibration Required Before Release]`
   $$S_{aspect} = \exp\left(-\frac{(AR_{quad} - AR_{nom})^2}{2 \sigma_{AR}^2}\right), \quad \sigma_{AR} = 0.15$$
2. **Parallelism Score via Vector Dot Products ($S_{parallel} \in [0.0, 1.0]$):**
   In a clockwise cyclic polygon $[P_0, P_1, P_2, P_3]$, opposite edge vectors point in opposite directions: $e_0 = P_1 - P_0$ (top, rightward) and $e_2 = P_3 - P_2$ (bottom, leftward).
   To measure undirected geometric parallelism, $S_{parallel}$ is computed using the **normalized absolute dot product**:
   $$S_{parallel} = \left(\frac{|e_0 \cdot e_2|}{\|e_0\|_2 \|e_2\|_2}\right) \times \left(\frac{|e_1 \cdot e_3|}{\|e_1\|_2 \|e_3\|_2}\right) \quad \text{[Mathematical Invariant for Parallelograms]}$$
   - **Ideal Rectangle Proof:** For any perfect rectangle (or parallelogram), $e_2 = -e_0$ and $e_3 = -e_1$.
     $$\frac{|e_0 \cdot (-e_0)|}{\|e_0\|_2^2} = 1.0, \quad \frac{|e_1 \cdot (-e_1)|}{\|e_1\|_2^2} = 1.0 \implies S_{parallel} = 1.000 \quad \text{identically}$$
   - This formulation requires zero trigonometric evaluations and strictly maps to $[0.0, 1.0]$.
3. **Clamped Candidate Shape Score ($S_{shape} \in [0.0, 1.0]$):**
   To prevent custom `DetectorConfig` values (e.g. `max_aspect_ratio = 2.5`) from producing negative scores, each candidate shape metric is explicitly clamped to $[0.0, 1.0]$:
   $$s_i = \operatorname{clamp}(\text{solidity}_i, 0.0, 1.0) \times \operatorname{clamp}(1.0 - |\text{aspect\_ratio}_i - 1.0|, 0.0, 1.0)$$
   $$S_{shape} = \frac{1}{4} \sum_{i=0}^3 s_i \in [0.0, 1.0] \quad \text{[Provisional Engineering Choice — Calibration Required Before Release]}$$
   - For a perfect square marker ($\text{solidity} = 1.0, \text{aspect\_ratio} = 1.0$), $s_i = 1.0$.
   - For any elongated distractor with $\text{aspect\_ratio} \ge 2.0$ or $\le 0.0$, $s_i = 0.0$.
4. **Trapezoidal Page Area Prior ($S_{area\_prior} \in [0.0, 1.0]$):**
   Let $f_{area} = \frac{\text{Area}(Q)}{W_{scan} \times H_{scan}}$ be the fraction of the scan frame occupied by the candidate quadrilateral.
   $$S_{area\_prior}(f_{area}) = \begin{cases} 0.0 & \text{if } f_{area} < 0.10 \\ \frac{f_{area} - 0.10}{0.10} & \text{if } 0.10 \le f_{area} < 0.20 \\ 1.0 & \text{if } 0.20 \le f_{area} \le 0.88 \\ 1.0 - \frac{f_{area} - 0.88}{0.08} & \text{if } 0.88 < f_{area} \le 0.96 \\ 0.0 & \text{if } f_{area} > 0.96 \end{cases}$$
   - **Reconciliation with $J_{min} = 0.35$:** For an ideal upright sheet with $f_{area} \in [0.20, 0.88]$ and $S_{shape} \approx 0.85$:
     $$J(Q) = 1.0 \times 1.0 \times 0.85 \times 1.0 = 0.85 \gg J_{min} = 0.35$$
   - **Border Frame Prevention:** Outer page border frames spanning the entire image frame ($f_{area} > 0.96$) receive $S_{area\_prior} = 0.0$, definitively preventing them from winning over genuine fiducial groups.

### 5.3 Ambiguity and Competing Group Separation Policy

Let candidate groups surviving Gates 1–3 be ranked by their composite geometric consistency score $J(Q)$.
Let $Q_1^*$ be the highest-scoring candidate group with score $J_1^*$. If at least one other group survives Gates 1–3, let $Q_2^*$ be the second-highest scoring group with score $J_2^*$.

To eliminate ambiguity and guarantee that low-quality spurious detections are never accepted, the selection procedure strictly executes the following **two-step decision order across all cases**:

#### Step 1: Universal Minimum Score Requirement on Winner ($J_1^* \ge J_{min}$)
The winning group $Q_1^*$ must satisfy $J_1^* \ge J_{min} = 0.35$ `[Provisional Engineering Choice — Calibration Required Before Release]` in **every case**, regardless of whether a second competing group exists:
- If $J_1^* < J_{min} = 0.35$, the registration is rejected immediately with:
  `AlignmentError::NoValidFiducialGroup { candidates_evaluated: N }`.
- Under this rule, a below-threshold winner is always rejected with `NoValidFiducialGroup`. No score-gap or ambiguity tests are evaluated when the top candidate group fails to meet the baseline geometric quality threshold.

#### Step 2: Score-Gap Ambiguity Test (Applied Only When $J_1^* \ge J_{min}$)
Only after $Q_1^*$ has successfully met the minimum score threshold ($J_1^* \ge J_{min}$) is the presence of competing groups evaluated:

- **Case 1: No Second Competing Group Exists ($M = 1$ surviving group):**
  $Q_1^*$ is uniquely accepted as the true fiducial quadrilateral.

- **Case 2: Second Competing Group Exists ($M \ge 2$ surviving groups, score $J_2^*$):**
  Let $k = |Q_1^* \cap Q_2^*| \in \{0, 1, 2, 3\}$ denote the number of shared candidate markers between the top two groups.
  Regardless of whether the competing groups are disjoint ($k = 0$), partially overlapping ($k \in \{1, 2\}$), or share three corners ($k = 3$, local corner ambiguity):
  - **Ambiguity Rejection:** If $(J_1^* - J_2^*) < \Delta J = 0.10$ `[Provisional Engineering Choice — Calibration Required Before Release]`, the top two hypotheses are insufficiently separated. Return:
    `AlignmentError::MultiplePlausibleGroups { score_primary: J_1^*, score_secondary: J_2^* }`.
  - **Unique Acceptance:** If $(J_1^* - J_2^*) \ge \Delta J = 0.10$, $Q_1^*$ is sufficiently separated from the nearest competitor and is uniquely accepted.

---

## 6. Correspondence and Orientation Design

### 6.1 Critical Analysis of Origin-Distance and Coordinate-Sum Heuristics

The naive heuristic `top-left = candidate nearest to image origin (0, 0)` fails under common imaging variations:
1. **Asymmetric Margins / Scanner Bed Placement:** If an A4 sheet is placed against the right ruler of an A3 scanner bed, the top-right corner of the sheet may be physically closer to coordinate $(0, 0)$ than the top-left corner.
2. **Asymmetric Cropping:** If an image is cropped closely along the top-right edge (margin 10 px) but loosely on the top-left (margin 300 px), the Euclidean distance to origin $\|P_{TR} - (0,0)\|_2$ will be significantly smaller than $\|P_{TL} - (0,0)\|_2$, erroneously identifying $TR$ as $TL$.
3. **Perspective Keystone Skew:** Out-of-plane pitch tilting the top edge toward the camera causes perspective distortion where Euclidean distances to sensor origin do not reflect page topology.
4. **Near-$45^\circ$ Coordinate Flips:** On rotated pages, $(x+y)$ or $\|P\|_2$ values of adjacent vertices cross over, causing abrupt corner swapping.

### 6.2 Semantic Corner Identification Under Bounded Perspective

```mermaid
flowchart TD
    A["Selected 4-Candidate Group"] --> B["Step 1: Cyclic Ordering (Polar Sort around Centroid)"]
    B --> C["Step 2: Directed Edge Extraction & Candidate Top-Edge Hypothesis"]
    C --> D["Step 3: Opposite-Edge & Cyclic Direction Consistency Verification"]
    D --> E["Step 4: Template Correspondence Assignment"]
```

#### Step 1: Cyclic Ordering (Pure Topology) `[Mathematical Invariant]`
1. Given 4 candidate centroids $\{P_0, P_1, P_2, P_3\}$, compute their arithmetic centroid:
   $$C = \frac{1}{4} \sum_{i=0}^3 P_i$$
2. Compute continuous polar angle of each vertex relative to $C$:
   $$\phi_i = \operatorname{atan2}(P_{i, y} - C_y, P_{i, x} - C_x) \in (-\pi, \pi]$$
3. Sort points in ascending order of $\phi_i$. In screen coordinates ($+Y$ pointing down), this produces a strictly ordered **clockwise polygon** $[V_0, V_1, V_2, V_3]$.
4. *Property:* Cyclic ordering is completely invariant to translation, scale, and global in-plane rotation.

#### Step 2: Edge Vector Selection & Directed Slopes
From the clockwise cycle, extract the four directed cyclic edge vectors:
$$E_i = V_{(i+1)\%4} - V_i = (\Delta x_i, \Delta y_i) \quad \text{for } i \in \{0, 1, 2, 3\}$$
The apparent directed polar angle of edge $E_i$ in screen coordinates is:
$$\psi_i = \operatorname{atan2}(\Delta y_i, \Delta x_i) \in (-\pi, \pi]$$

##### In-Plane Rotation vs Perspective Distortion Model:
- **Upright Sheet Angle $\theta_{sheet}$:** The true in-plane physical rotation of the document on the scanning surface relative to the image coordinate axes:
  $$\theta_{sheet} = \operatorname{atan2}(P_{TR, y} - P_{TL, y}, P_{TR, x} - P_{TL, x})$$
- **Supported Operational Contract:**
  - In-plane rotation: $|\theta_{sheet}| \le \theta_{contract} = 20.0^\circ$ `[Operational Operating Contract]`.
  - Out-of-plane pitch: $|\alpha| \le 15.0^\circ$ `[Operational Operating Contract]`.
  - Out-of-plane yaw: $|\beta| \le 15.0^\circ$ `[Operational Operating Contract]`.
  *(All conflicting $\pm 25^\circ$ operating requirements and tests are completely removed).*
- **Heuristic Slope Bound Classification:**
  Under perspective projection, depth gradients $\nabla Z$ cause apparent edge direction deflections $\delta\psi_{persp}$. Under the supported operational contract, the apparent top edge directed angle on screen is bounded by:
  $$|\psi_{top}| \le 35.0^\circ \quad \text{[Provisional Engineering Heuristic Bound]}$$
  *(Classified strictly as a provisional heuristic bound, not a mathematical invariant, because it depends on camera focal length and object distance).*

##### Upright Top-Edge Hypothesis Criteria:
An edge $E_k$ qualifies as a candidate **Top Edge** ($TL \to TR$) if:
$$\Delta x_k > 0 \quad \text{and} \quad |\Delta y_k| \le \tan(35^\circ) \cdot \Delta x_k \approx 0.700 \cdot \Delta x_k$$

#### Step 3: Opposite-Edge and Cyclic Consistency Verification
For any candidate top edge $E_k$, all four edges of the cycle must be mutually consistent:
1. **Opposite Edge (Bottom Edge $E_{(k+2)\%4}$):** Must point predominantly leftward:
   $$\Delta x_{(k+2)\%4} < 0 \quad \text{and} \quad |\Delta y_{(k+2)\%4}| \le \tan(35^\circ) \cdot |\Delta x_{(k+2)\%4}|$$
2. **Right Edge ($E_{(k+1)\%4}$):** Must point predominantly downward:
   $$\Delta y_{(k+1)\%4} > 0 \quad \text{and} \quad |\Delta x_{(k+1)\%4}| \le \tan(35^\circ) \cdot \Delta y_{(k+1)\%4}$$
3. **Left Edge ($E_{(k+3)\%4}$):** Must point predominantly upward:
   $$\Delta y_{(k+3)\%4} < 0 \quad \text{and} \quad |\Delta x_{(k+3)\%4}| \le \tan(35^\circ) \cdot |\Delta y_{(k+3)\%4}|$$

#### Step 4: Deterministic Decision Procedure
Every cyclic shift $k \in \{0, 1, 2, 3\}$ is evaluated against Steps 2 and 3:
- **Case 1: Exactly 1 qualifying shift $k$:**
  Accept $V_k$ as $P_{TL}$, $V_{(k+1)\%4}$ as $P_{TR}$, $V_{(k+2)\%4}$ as $P_{BR}$, and $V_{(k+3)\%4}$ as $P_{BL}$. Record `OrientationResolution::UprightPresumed`.
- **Case 2: Exactly 0 qualifying shifts:**
  - Check aspect ratio: If $AR_{quad} > 1.25$ (for portrait template with $AR_{nom} \approx 0.707$), the sheet was fed in landscape orientation ($90^\circ$ or $270^\circ$). Return:
    `AlignmentError::UnsupportedOrientation { detected_aspect: AR_{quad} }`.
  - Otherwise, return `AlignmentError::AmbiguousCorrespondence { reason: "Zero candidate edges satisfy upright slope criteria" }`.
- **Case 3: Multiple (> 1) qualifying shifts:**
  Occurs if the quadrilateral is nearly square and oriented near $45^\circ$. Return:
  `AlignmentError::AmbiguousCorrespondence { reason: "Multiple candidate edges satisfy upright slope criteria" }`.
- **Ambiguity Transition Region ($[35^\circ, 55^\circ]$):**
  Any sheet orientation where edge slopes fall in $[35^\circ, 55^\circ]$ cannot be distinguished as horizontal vs vertical and is deterministically rejected as `AmbiguousCorrespondence`.

### 6.3 Orientation Semantics and the $180^\circ$ Ambiguity Contract

> [!IMPORTANT]
> **Fundamental Mathematical Theorem (Symmetric Fiducials):**
> On templates where all four fiducials are identical solid black squares located at identical symmetric offsets $(x_0, y_0), (1-x_0, y_0), (1-x_0, 1-y_0), (x_0, 1-y_0)$ (such as `synthetic-standard-30q-v1.json`), the marker constellation possesses $C_2$ rotational symmetry.
> **No algorithm observing only the four fiducial markers can mathematically distinguish a $0^\circ$ upright sheet from a $180^\circ$ inverted sheet.**

To ensure semantic integrity, Phase 3B enforces the following explicit taxonomy:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrientationResolution {
    /// Orientation was rigorously resolved from asymmetric fiducial evidence.
    Resolved(Orientation),
    /// Sheet orientation is presumed upright under the <= 20-degree Upright Sheet Contract.
    UprightPresumed,
    /// 180-degree rotation ambiguity cannot be resolved from symmetric fiducials alone.
    Ambiguous180,
    /// Sheet is rotated 90 or 270 degrees (landscape feed), which is unsupported for portrait templates.
    UnsupportedLandscape,
}
```

- **Policy on Symmetric Templates:** Under the Upright Sheet Contract, Phase 3B returns `OrientationResolution::UprightPresumed`. It must **never** report this assumption as `OrientationResolution::Resolved`.
- **Downstream Decoupling:** Downstream stages (Phase 3C or M4) may verify orientation using asymmetric content (such as barcode markers or question text orientation). If the pipeline configuration demands strict proof of orientation, Phase 3B returns `AlignmentError::AmbiguousOrientation`.

---

## 7. Homography Mathematics and Estimation

### 7.1 Coordinate Space Selection

**Decision: Estimate $H$ mapping Scan Pixel Coordinates $(x, y)$ to Canonical Reference Pixel Coordinates $(u, v) \in [0, W_{ref}-1] \times [0, H_{ref}-1]$ `[Proposed Engineering Decision]`.**

#### Mathematical Justification:
1. **Numerical Condition Parity:** Both domain and codomain coordinates are of order $O(10^3)$ pixels. Homogeneous scale factor remains near unity ($s \approx 1.0$), avoiding condition number inflation ($\kappa \times 10^6$) caused by mapping directly to normalized $[0, 1]$.
2. **Direct Phase 3C Warping:** OpenCV's `warpPerspective` operates directly on pixel coordinate grids.
3. **Exact Normalized Mapping:** Normalized template coordinates are recovered analytically with zero bias:
   $$X_{norm} = \frac{u + 0.5}{W_{ref}}, \quad Y_{norm} = \frac{v + 0.5}{H_{ref}}$$

### 7.2 Rigorous Derivation of Continuous Coordinate Mapping

1. **Discrete Pixel Raster:** Dimensions $W \times H$. Integer pixel coordinates $(c, r)$ satisfy $c \in \{0, \dots, W-1\}$ and $r \in \{0, \dots, H-1\}$.
2. **Pixel-Center Convention:** `[Inherited Contract]`
   Integer coordinate $(c, r)$ represents the exact center of pixel $(c, r)$.
3. **Continuous Pixel Extent:**
   Pixel $(c, r)$ covers the continuous area $[c - 0.5, c + 0.5] \times [r - 0.5, r + 0.5]$.
4. **Outer Page Boundaries:** `[Inherited Contract]`
   - Top-left continuous boundary: $(-0.5, -0.5)$.
   - Bottom-right continuous boundary: $(W - 0.5, H - 0.5)$.
   - Total continuous width: $(W - 0.5) - (-0.5) = W$.
   - Total continuous height: $(H - 0.5) - (-0.5) = H$.
5. **Affine Bijection to Normalized Template Space $[0.0, 1.0]$:**
   By template definition (`src/core/mod.rs`), $(0.0, 0.0)$ is the outer top-left corner and $(1.0, 1.0)$ is the outer bottom-right corner. The continuous mapping is:
   $$X_{norm}(u) = \frac{u - (-0.5)}{(W_{ref} - 0.5) - (-0.5)} = \frac{u + 0.5}{W_{ref}} \quad \text{[Mathematical Invariant]}$$
   $$Y_{norm}(v) = \frac{v - (-0.5)}{(H_{ref} - 0.5) - (-0.5)} = \frac{v + 0.5}{H_{ref}} \quad \text{[Mathematical Invariant]}$$

6. **Inverse Canonical Destination Formula:**
   For template marker centers defined in normalized coordinates $(M_x, M_y)$:
   $$u_{dst} = M_x \cdot W_{ref} - 0.5, \quad v_{dst} = M_y \cdot H_{ref} - 0.5 \quad \text{[Mathematical Invariant]}$$

### 7.3 Homography Estimation Algorithm: Normalized DLT via SVD

#### Limitation of $8 \times 8$ Inhomogeneous Parameterization with $h_{33} = 1$:
The parameterization $h_{33} = 1$ forces the projective denominator at scan coordinate $(0, 0)$ to be $w(0, 0) = h_{31}(0) + h_{32}(0) + h_{33} = 1.0$.
This formulation **cannot represent any homography where the camera vanishing line passes through the scan origin $(0, 0)$** (where $h_{33} = 0$). While physical OMR answer sheets should not intersect the vanishing horizon, adversarial test configurations or extreme perspectives with $h_{33} \approx 0$ produce numerical singularities or division-by-zero panics in an $8 \times 8$ solver.

#### Primary Solver: Hartley-Normalized DLT via SVD with FULL_UV `[Proposed Engineering Decision]`

##### Step 1: Hartley Coordinate Pre-Normalization
Given source points $\{P_i = (x_i, y_i)\}_{i=0}^3$ and canonical destination points $\{D_i = (u_i, v_i)\}_{i=0}^3$:
1. Compute centroids:
   $$\bar{\mathbf{x}} = \frac{1}{4} \sum_{i=0}^3 P_i, \quad \bar{\mathbf{u}} = \frac{1}{4} \sum_{i=0}^3 D_i$$
2. Compute mean distances from centroid:
   $$d_{src} = \frac{1}{4} \sum_{i=0}^3 \|P_i - \bar{\mathbf{x}}\|_2, \quad d_{dst} = \frac{1}{4} \sum_{i=0}^3 \|D_i - \bar{\mathbf{u}}\|_2$$
3. Construct similarity normalization matrices:
   $$s_x = \frac{\sqrt{2}}{d_{src}}, \quad s_u = \frac{\sqrt{2}}{d_{dst}}$$
   $$T_{src} = \begin{bmatrix} s_x & 0 & -s_x \bar{x} \\ 0 & s_x & -s_x \bar{y} \\ 0 & 0 & 1 \end{bmatrix}, \quad T_{dst} = \begin{bmatrix} s_u & 0 & -s_u \bar{u} \\ 0 & s_u & -s_u \bar{v} \\ 0 & 0 & 1 \end{bmatrix}$$
4. Compute normalized coordinates:
   $$\tilde{\mathbf{x}}_i = T_{src} [x_i, y_i, 1]^T, \quad \tilde{\mathbf{u}}_i = T_{dst} [u_i, v_i, 1]^T$$

##### Step 2: Form $8 \times 9$ Constraint Matrix $A$
Each correspondence $(\tilde{x}_i, \tilde{y}_i) \leftrightarrow (\tilde{u}_i, \tilde{v}_i)$ yields 2 independent linear constraints:
$$A_{2i} = [0, 0, 0, -\tilde{x}_i, -\tilde{y}_i, -1, \tilde{v}_i \tilde{x}_i, \tilde{v}_i \tilde{y}_i, \tilde{v}_i]$$
$$A_{2i+1} = [\tilde{x}_i, \tilde{y}_i, 1, 0, 0, 0, -\tilde{u}_i \tilde{x}_i, -\tilde{u}_i \tilde{y}_i, -\tilde{u}_i]$$

##### Step 3: Exact SVD Call & Nullspace Extraction
In OpenCV, for an $8 \times 9$ matrix $A$, standard SVD computes only 8 rows of $V^T$. To extract the 9th right-singular vector (the nullspace direction), the `FULL_UV` flag is **mathematically mandatory**.
```rust
use opencv::core::{self, Mat, SVD_Flags, SVD};

let mut w = Mat::default();   // Expected size: 8 x 1 (CV_64FC1)
let mut u = Mat::default();   // Expected size: 8 x 8 (CV_64FC1)
let mut vt = Mat::default();  // Expected size: 9 x 9 (CV_64FC1) with FULL_UV

SVD::compute_ext(
    &a_mat,
    &mut w,
    &mut u,
    &mut vt,
    SVD_Flags::FULL_UV.0 as i32,
)?;
```
- **Matrix Dimensions & Singular Values:**
  - $A$: $8 \times 9$ (`CV_64FC1`), rank at most 8.
  - $W$: $8 \times 1$ (`CV_64FC1`), containing the eight singular values $\sigma_1(A) \ge \sigma_2(A) \ge \dots \ge \sigma_8(A) \ge 0$. An $8 \times 9$ matrix has at most 8 nonzero singular values.
  - $U$: $8 \times 8$ (`CV_64FC1`), orthogonal column basis.
  - $V^T$: $9 \times 9$ (`CV_64FC1`), full orthogonal right-singular matrix.
- **DLT System Conditioning Metric $\kappa(A)$:**
  The 9th singular value $\sigma_9(A) \equiv 0$ is the exact nullspace singular value ($A v_9 = 0$). Dividing by $\sigma_9(A)$ is mathematically undefined (division by zero). Therefore, the numerical conditioning of the linear estimation system is defined strictly as the ratio of the largest to smallest non-nullspace singular values of $A$:
  $$\kappa(A) = \frac{\sigma_1(A)}{\sigma_8(A)} = \frac{*w.\text{at\_2d::<f64>}(0, 0)?}{*w.\text{at\_2d::<f64>}(7, 0)?}$$
  - **Rank Deficiency Gate:** If $\sigma_8(A) < 10^{-7}$, 3 or 4 points are collinear or degenerate. Return:
    `AlignmentError::DegenerateGeometry { reason: "Estimation matrix A is rank-deficient (sigma_8 near zero)" }`.
  - **Numerical Stability Gate:** If $\kappa(A) > 1.0 \times 10^4$ `[Provisional Engineering Choice — Calibration Required Before Release]`, return:
    `AlignmentError::NumericallyUnstableEstimation { condition_number: \kappa(A) }`.
- **Nullspace Vector Extraction:**
  The 9th right-singular vector $v_9$ corresponds to the minimal singular value ($\sigma_9 = 0$). It is extracted directly from the **ninth row (row index 8) of the $9 \times 9$ matrix $V^T$**:
  $$\tilde{\mathbf{h}} = [V^T_{8, 0}, V^T_{8, 1}, V^T_{8, 2}, V^T_{8, 3}, V^T_{8, 4}, V^T_{8, 5}, V^T_{8, 6}, V^T_{8, 7}, V^T_{8, 8}]^T$$
- Reshape $\tilde{\mathbf{h}}$ into $3 \times 3$ matrix $\tilde{H}$.

##### Step 4: Denormalization
Transform back to continuous pixel coordinates:
$$H = T_{dst}^{-1} \tilde{H} T_{src}$$

##### Step 5: Scale Normalization & Sign Convention
1. Scale $H$ by its Frobenius norm: $H \leftarrow \frac{1}{\|H\|_F} H$.
2. Evaluate denominator at the physical sheet centroid $C_{sheet} = \frac{1}{4} \sum P_i$:
   $$w_{center} = h_{31} C_{sheet, x} + h_{32} C_{sheet, y} + h_{33}$$
3. If $w_{center} < 0$, set $H \leftarrow -H$. (Guarantees $w_{center} > 0$).
4. Compute inverse $H^{-1}$. Scale $H^{-1} \leftarrow \frac{1}{\|H^{-1}\|_F} H^{-1}$, and ensure $w_{inv, center} > 0$.

##### Required OpenCV APIs & Dependency Contract:
This solver strictly uses `opencv::core::Mat` and `opencv::core::SVD::compute_ext`, both belonging to `opencv::core`, which is implicitly linked by the existing `Cargo.toml` (`features = ["imgcodecs", "imgproc"]`). No additional crates or features (`calib3d`) are required.

---

## 8. Numerical Stability, Conditioning, and Geometric Validation

```mermaid
flowchart TD
    Est["Normalized DLT via SVD (FULL_UV)"] --> Step1["Step 1: Finite H Check"]
    Step1 --> Step2["Step 2: Invertibility & Finite H_inv Check"]
    Step2 --> Step3["Step 3: Canonical Domain Denominator Check (w_inv > 0)"]
    Step3 --> Step4["Step 4: Physical Page Corner Projection (P_page = H_inv * C_canon)"]
    Step4 --> Step5["Step 5: Physical Sheet Geometry Check (Q_sheet Convexity)"]
    Step5 --> Step6["Step 6: Physical Sheet Denominator Check (d_sheet >= 20 px)"]
    Step7["Step 7: Scan Corner Horizon Check (min_scan_corner_distance)"]
    Step6 --> Step7
    Step7 --> Step8["Step 8: Scale-Invariant DLT Condition Number (kappa(A) <= 1e4)"]
    Step8 --> Step9["Step 9: Cycle Consistency Check (< 1e-3 px)"]
    Step9 --> Valid["Validated AlignmentTransform"]
```

### 8.1 Safe Sequential Validation Order
To prevent computing on NaNs, singular matrices, or inverted mappings, validation must execute in strict sequential order:
1. **Step 1: Finite Coefficient Check on $H$:** Verify $\forall i,j: \neg h_{ij}.\text{is\_nan}() \land \neg h_{ij}.\text{is\_infinite}()$.
2. **Step 2: Scale-Aware Invertibility & Finite $H^{-1}$:**
   Mathematical non-singularity ($\operatorname{rank}(H) = 3$) is a mandatory hard requirement. However, a fixed absolute determinant threshold (such as $|\det(H)| > 10^{-12}$) is fundamentally unreliable across coordinate scales, anisotropic stretches, and valid projective transformations because $\det(\lambda H) = \lambda^3 \det(H)$ scales cubically with global magnitude, and a non-zero determinant does not guarantee well-conditioned invertibility.
   
   To establish scale-invariant numerical invertibility, compute the Singular Value Decomposition of the $3 \times 3$ matrix $H$:
   $$\operatorname{SVD}(H) \implies \sigma_1(H) \ge \sigma_2(H) \ge \sigma_3(H) \ge 0$$
   - **SVD Execution Failure:** If the SVD routine fails to converge or returns an error, reject immediately with:
     `AlignmentError::HomographyComputationFailed("SVD decomposition of H failed during invertibility validation".to_string())`.
   - **Non-Finite Singular Values:** Verify that all singular values are finite:
     $$\forall i \in \{1, 2, 3\}: \neg \sigma_i(H).\text{is\_nan}() \land \neg \sigma_i(H).\text{is\_infinite}()$$
     If any singular value is non-finite, reject with:
     `AlignmentError::ValidationFailed { reason: "Non-finite singular values encountered in homography matrix H".to_string() }`.
   - **Relative Singular-Value Ratio Test:** Evaluate the reciprocal condition number of $H$:
     $$r_{inv}(H) = \frac{\sigma_{min}(H)}{\sigma_{max}(H)} = \frac{\sigma_3(H)}{\sigma_1(H)} > \epsilon_H$$
     where $\epsilon_H = 1.0 \times 10^{-7}$ `[Provisional Numerical Engineering Choice — Calibration Required Before Release]`.
     If $r_{inv}(H) \le \epsilon_H$, the matrix is numerically singular or rank-deficient along at least one projective dimension. Return:
     `AlignmentError::HomographyComputationFailed(format!("Homography matrix H is numerically singular: relative singular ratio sigma_3/sigma_1 = {:.2e} <= epsilon_H", r_{inv}(H)))`.
   - **Inverse Computation & Finite Verification:** Only if $r_{inv}(H) > \epsilon_H$, compute $H^{-1}$. Verify that every element of $H^{-1}$ is finite:
     $$\forall i, j \in \{0, 1, 2\}: \neg h'_{ij}.\text{is\_nan}() \land \neg h'_{ij}.\text{is\_infinite}()$$
     If any entry of $H^{-1}$ is non-finite, return:
     `AlignmentError::HomographyComputationFailed("Inversion produced non-finite coefficients in H_inv".to_string())`.
   
   *(Note on Metric Separation: This Step 2 check strictly measures the mathematical invertibility of the $3 \times 3$ transformation matrix $H$. It is completely separate from Step 8, which evaluates $\kappa(A) = \sigma_1(A)/\sigma_8(A)$ for the $8 \times 9$ DLT constraint matrix $A$ during estimation).*
3. **Step 3: Canonical Domain Denominator Check:** Verify $w_{inv}(u, v) = h'_{31} u + h'_{32} v + h'_{33} > 0$ and $d_{canon, min} \ge 20.0\text{ px}$ at all 4 canonical corners $C_{canon} = [(-0.5, -0.5), (W_{ref}-0.5, -0.5), (W_{ref}-0.5, H_{ref}-0.5), (-0.5, H_{ref}-0.5)]$.
4. **Step 4: Physical Page Corner Projection:** Project canonical page corners back to scan coordinates:
   $$P_{page, k} = H^{-1}(C_{canon, k}) \quad \text{for } k \in \{TL, TR, BR, BL\}$$
5. **Step 5: Physical Sheet Geometry Check:** Verify $\mathcal{Q}_{sheet} = \operatorname{conv}(P_{page, k})$ is strictly convex and its area satisfies $\operatorname{Area}(\mathcal{Q}_{sheet}) \in [0.15, 1.20] \cdot (W_{scan} H_{scan})$.
6. **Step 6: Physical Sheet Denominator Check:** Verify $w(P_{page, k}) > 0$ and $d_{sheet, min} \ge 20.0\text{ px}$ across $\mathcal{Q}_{sheet}$.
7. **Step 7: Scan Corner Horizon Check:** Evaluate $w$ at the 4 outer scan frame corners $S$. Compute `min_scan_corner_vanishing_distance_px`. If negative, set diagnostic warning.
8. **Step 8: Scale-Invariant DLT Condition Number:** Verify $\kappa(A) = \sigma_1(A)/\sigma_8(A) \le 1.0 \times 10^4$. Reject with `AlignmentError::NumericallyUnstableEstimation` if $\kappa(A) > 1.0 \times 10^4$.
9. **Step 9: Cycle Consistency:** Verify $\|H^{-1}(H(P)) - P\|_2 < 10^{-3}\text{ px}$.

### 8.2 Geometric Distance & Vanishing Line Semantics

#### Vanishing Line Equation:
$$L_\infty: \quad h_{31} x + h_{32} y + h_{33} = 0$$

#### Line-Convex Polygon Intersection Theorem `[Mathematical Invariant]`:
Because $w(x, y)$ is affine, its extrema over any compact convex polygon $\mathcal{P}$ strictly occur at the vertices of $\mathcal{P}$.
With global sign normalized such that $w_{center} > 0$:
**$L_\infty$ intersects closed polygon $\mathcal{P}$ if and only if $\min_{V \in \operatorname{vertices}(\mathcal{P})} w(V) \le 0$.**
**$w(x, y) > 0$ strictly across the entire polygon if and only if $\min_{V} w(V) > 0$.**

#### Explicit Metric Distinctions:
- **`min_sheet_vanishing_distance_px`:**
  The true Euclidean distance in scan pixels from the physical sheet boundary $\mathcal{Q}_{sheet}$ to the vanishing line $L_\infty$:
  $$d_{sheet, min} = \min_{k \in \{TL, TR, BR, BL\}} \frac{w(P_{page, k})}{\sqrt{h_{31}^2 + h_{32}^2}}$$
  - **Hard Gate:** If $w(P_{page, k}) \le 0$ or $d_{sheet, min} < 20.0\text{ px}$, return:
    `AlignmentError::InvalidProjectiveDenominator { domain: "physical_sheet", min_distance_px: d_{sheet, min} }`.
- **`min_scan_corner_vanishing_distance_px`:**
  The minimum signed Euclidean distance from the 4 outer corners of the rectangular scan frame $\mathcal{D}_{scan}$ to $L_\infty$:
  $$d_{scan\_corner, min} = \min_{k \in \{1, 2, 3, 4\}} \frac{w(S_k)}{\sqrt{h_{31}^2 + h_{32}^2}}$$
  - If $d_{scan\_corner, min} \le 0$, the vanishing line cuts through the scan frame outside the sheet. Registration succeeds with a diagnostic warning.
- **`horizon_crosses_scan_margin`:** A boolean diagnostic flag set to `true` if $d_{scan\_corner, min} \le 0$ while $d_{sheet, min} \ge 20.0\text{ px}$.
- **`page_corners_outside_scan`:** A boolean diagnostic flag set to `true` if any $P_{page, k}$ falls outside $[-0.5, W_{scan}-0.5] \times [-0.5, H_{scan}-0.5]$. (Permitted for partial page crops where all 4 fiducials are fully visible).

### 8.3 Forward-Inverse Cycle Consistency

Forward-inverse round-trip consistency evaluates:
$$\Delta P = \|H^{-1}(H(P)) - P\|_2$$

- **Clarification of Meaning:** This measures **numerical consistency of the matrix inversion representation**, NOT independent geometric accuracy against physical truth. A geometrically erroneous homography can still achieve near-perfect numerical cycle consistency because $H^{-1} \circ H = I$.
- **Sanity Threshold:** $\Delta P < 10^{-3}\text{ px}$ `[Provisional Numerical Sanity Bound]`.

### 8.4 Independent Validation: Synthetic vs Runtime Separation

#### 1. Synthetic Ground-Truth Verification (Test Harness Only)
- In synthetic integration tests, the ground-truth transformation $H_{true}$ is known.
- The test harness projects 8 internal test landmarks (e.g. bubble grid corners, timing track points) through $H_{true}$ into the synthetic scan image.
- The estimated $H$ maps these points back to canonical space, asserting mean reprojection error:
  $$E_{synthetic} = \frac{1}{K} \sum_{k=1}^K \|H(P_{scan, k}) - P_{canon, k}\|_2 \le 1.00\text{ px} \quad \text{[Provisional Engineering Choice for Synthetic Tests]}$$

#### 2. Runtime Validation (Production Sheet Registration)
- At runtime on an unrectified scan, **no independent internal landmark correspondences exist** prior to Phase 3C rectification and M4 bubble extraction.
- Therefore, runtime validation relies strictly on:
  1. *Hard Invariant Gates:* Finite coefficients, positive cheirality on $\mathcal{Q}_{sheet}$ and $\mathcal{D}_{canon}$, convexity preservation, and scale-aware numerical invertibility ($\sigma_3(H)/\sigma_1(H) > \epsilon_H$).
  2. *Numerical Sanity Check:* Cycle consistency ($< 10^{-3}\text{ px}$).
  3. *Diagnostic Quality Metrics:* Solver-fit residual $RMSE_{fid}$ (numerical fit diagnostic only), DLT system condition number $\kappa(A)$, distance to vanishing line $d_{sheet, min}$, and candidate group score $J(Q)$.

#### Semantic Interpretation of Four-Point Fiducial Residual ($RMSE_{fid}$):
The root-mean-square residual across the four fiducial correspondence points:
$$RMSE_{fid} = \sqrt{\frac{1}{4} \sum_{i=0}^3 \|H(P_{scan, i}) - P_{canon, i}\|_2^2}$$
is strictly a **numerical solver-fit diagnostic**, NOT independent evidence of geometric registration accuracy.
- **Algebraic Exactness:** A projective homography has 8 degrees of freedom, and four point correspondences provide exactly 8 independent linear equations. For any four non-collinear point pairs, an exact algebraic solution exists ($RMSE_{fid} \approx 0$).
- **Lack of Independent Confirmation:** A low $RMSE_{fid}$ confirms only that the numerical solver fitted the 4 chosen correspondence points without numerical divergence. It provides **zero independent evidence** that the interior sheet contents (timing tracks, question bubbles, form boundaries) align with template geometry, nor can it detect whether four erroneous distractor shapes happen to form a mathematically consistent projective quadrilateral.
- **Genuine Geometric Evidence:** True geometric registration accuracy can only be confirmed through independent internal landmarks (such as timing tracks, content landmarks, or known synthetic ground-truth positions $E_{synthetic}$ during automated testing). At runtime, $RMSE_{fid}$ is retained solely as an internal numerical solver-fit diagnostic metric.

---

## 9. Error and Result Contracts

### 9.1 Phase 3A Follow-Up Error Contract (`src/imaging/alignment/error.rs`)
For Phase 3A `DetectorConfig` remediation:
```rust
#[derive(Debug, Error, PartialEq)]
pub enum FiducialError {
    // Existing variants ...
    #[error("Invalid detector configuration: {0}")]
    InvalidConfig(String),
}
```

### 9.2 Complete Phase 3B Error Taxonomy
```rust
use thiserror::Error;

/// Typed errors produced during fiducial correspondence and homography estimation.
#[derive(Debug, Error, PartialEq)]
pub enum AlignmentError {
    #[error("OpenCV contour extraction failed: {0}")]
    ContourExtractionFailed(String),

    #[error("Fiducial moments calculation failed: zero area contour (m00 = 0)")]
    ZeroAreaMoments,

    #[error("Excessive fiducial candidates ({found} > {max}): image contains pathological noise")]
    ExcessiveCandidates { found: usize, max: usize },

    #[error("Insufficient fiducial candidates detected ({found} < 4): cannot perform registration")]
    InsufficientCandidates { found: usize },

    #[error("No geometrically valid 4-fiducial group could be identified from {candidates_evaluated} candidates")]
    NoValidFiducialGroup { candidates_evaluated: usize },

    #[error("Multiple plausible fiducial candidate groups detected: primary score {score_primary:.3} vs secondary score {score_secondary:.3}")]
    MultiplePlausibleGroups { score_primary: f64, score_secondary: f64 },

    #[error("Ambiguous correspondence: {reason}")]
    AmbiguousCorrespondence { reason: String },

    #[error("Ambiguous 180-degree orientation: symmetric fiducials cannot resolve inversion")]
    AmbiguousOrientation,

    #[error("Unsupported page orientation: sheet aspect {detected_aspect:.3} indicates landscape")]
    UnsupportedOrientation { detected_aspect: f64 },

    #[error("Degenerate quadrilateral geometry: {reason}")]
    DegenerateGeometry { reason: String },

    #[error("Projective vanishing plane intersects {domain} domain: min distance = {min_distance_px:.2f} px <= threshold")]
    InvalidProjectiveDenominator { domain: String, min_distance_px: f64 },

    #[error("Numerically unstable homography: condition number {condition_number:.2e} exceeds threshold")]
    NumericallyUnstableEstimation { condition_number: f64 },

    #[error("Homography validation failed: {reason}")]
    ValidationFailed { reason: String },

    #[error("Template registration mismatch: {0}")]
    InvalidTemplateRegistration(String),

    #[error("OpenCV perspective transform computation failed: {0}")]
    HomographyComputationFailed(String),
}
```

### 9.3 Alignment Transform and Diagnostic Quality Contract
```rust
/// Diagnostic quality indicators for registered transformation.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentQualityMetrics {
    /// Hartley-normalized DLT system condition number kappa(A) = sigma_1(A) / sigma_8(A).
    pub condition_number: f64,
    /// Root-mean-square solver-fit residual on the 4 fiducials in canonical pixels.
    /// NOTE: Numerical solver-fit diagnostic only; does not provide independent evidence of geometric registration accuracy.
    pub fiducial_residual_rmse: f64,
    /// Joint geometric confidence score J(Q) of the selected candidate group.
    pub group_confidence_score: f64,
    /// Minimum Euclidean distance in scan pixels from physical sheet boundary to vanishing line.
    pub min_sheet_vanishing_distance_px: f64,
    /// Minimum signed Euclidean distance in scan pixels from outer scan frame corners to vanishing line.
    pub min_scan_corner_vanishing_distance_px: f64,
    /// Whether the vanishing horizon intersects the scan margin outside the sheet.
    pub horizon_crosses_scan_margin: bool,
    /// Whether the projected physical page corners extend outside the scan frame.
    pub page_corners_outside_scan: bool,
}

/// A validated projective geometric transformation.
#[derive(Debug, Clone, PartialEq)]
pub struct AlignmentTransform {
    /// Normalized 3x3 homography matrix mapping scan pixels to canonical pixels.
    pub matrix: [[f64; 3]; 3],
    /// Inverse 3x3 homography matrix mapping canonical pixels to scan pixels.
    pub inverse_matrix: [[f64; 3]; 3],
    /// Resolved page orientation status (never claims an assumption as verified).
    pub orientation: OrientationResolution,
    /// Ordered 4-point correspondence mapping: [(P_scan, MarkerLayout.id, P_canon); 4].
    pub correspondences: [((f64, f64), String, (f64, f64)); 4],
    /// Diagnostic registration quality metrics.
    pub quality: AlignmentQualityMetrics,
}

impl AlignmentTransform {
    /// Maps continuous scan pixel point (x, y) to canonical pixel point (u, v).
    pub fn map_scan_to_canonical(&self, x: f64, y: f64) -> (f64, f64) {
        let u_num = self.matrix[0][0] * x + self.matrix[0][1] * y + self.matrix[0][2];
        let v_num = self.matrix[1][0] * x + self.matrix[1][1] * y + self.matrix[1][2];
        let denom = self.matrix[2][0] * x + self.matrix[2][1] * y + self.matrix[2][2];
        (u_num / denom, v_num / denom)
    }

    /// Maps continuous canonical pixel point (u, v) back to scan pixel point (x, y).
    pub fn map_canonical_to_scan(&self, u: f64, v: f64) -> (f64, f64) {
        let x_num = self.inverse_matrix[0][0] * u + self.inverse_matrix[0][1] * v + self.inverse_matrix[0][2];
        let y_num = self.inverse_matrix[1][0] * u + self.inverse_matrix[1][1] * v + self.inverse_matrix[1][2];
        let denom = self.inverse_matrix[2][0] * u + self.inverse_matrix[2][1] * v + self.inverse_matrix[2][2];
        (x_num / denom, y_num / denom)
    }

    /// Converts canonical pixel coordinate (u, v) to normalized template coordinate [0.0, 1.0].
    pub fn canonical_to_normalized(&self, u: f64, v: f64, ref_w: u32, ref_h: u32) -> (f64, f64) {
        ((u + 0.5) / (ref_w as f64), (v + 0.5) / (ref_h as f64))
    }
}
```

---

## 10. Proposed Module and API Structure

Phase 3B will be organized cleanly under `src/imaging/alignment/`:

```text
src/imaging/alignment/
├── mod.rs               (Public alignment facade & re-exports)
├── detector.rs          (Existing: Phase 3A candidate extraction)
├── error.rs             (Extended: AlignmentError enumeration)
├── grouping.rs          (New: Candidate grouping, combinatorics & joint scoring)
├── correspondence.rs    (New: Cyclic ordering, anchor identification & template mapping)
├── homography.rs        (New: Normalized DLT/SVD with FULL_UV & Hartley condition number kappa(A))
└── validation.rs        (New: Sequential validation pipeline & vanishing distance)
```

---

## 11. Test Strategy and Acceptance Matrix (27 Scenarios)

### Extended Acceptance Matrix

| # | Category | Scenario | Input Construction | Metric | Acceptance Tolerance | Classification |
|---|---|---|---|---|---|---|
| 1 | **Grouping** | Clean 4 markers | Exactly 4 true fiducials | Group count | Returns 4/4 markers | `[Mathematical Invariant]` |
| 2 | **Grouping** | False positives | 4 true markers + 6 distractor squares | Selected quad | 100% true marker group selected | `[Provisional Engineering Choice]` |
| 3 | **Grouping** | Insufficient | 3 markers present | Error return | `InsufficientCandidates { found: 3 }` | `[Inherited Contract]` |
| 4 | **Grouping** | Pathological noise | 40 candidate squares | Error return | `ExcessiveCandidates { found: 40, max: 32 }` | `[Inherited Contract]` |
| 5 | **Grouping** | Competing disjoint | 2 identical rectangular arrangements ($k=0$) | Error return | `MultiplePlausibleGroups` | `[Provisional Engineering Choice]` |
| 6 | **Grouping** | Competing 3 shared | 3 true markers + 2 close candidate 4th corners ($k=3$) | Error return | `MultiplePlausibleGroups` | `[Provisional Engineering Choice]` |
| 7 | **Grouping** | Border-frame distractor | Large sheet border box spanning $97\%$ of image | Selected quad | Rejected by area prior ($S_{area\_prior} = 0.0$) | `[Proposed Engineering Decision]` |
| 8 | **Grouping** | Combinatorial bound | 32 candidate squares | Execution time | Hypothesized $< 10$ ms | `[Benchmark Target - Unverified Hypothesis]` |
| 9 | **Scoring** | Ideal rectangle | Perfect upright rectangle | Parallelism | $S_{parallel} = 1.000$ exactly | `[Mathematical Invariant]` |
| 10 | **Correspondence** | Upright sheet | In-plane tilt $\theta \in [-20.0^\circ, +20.0^\circ]$ | Corner mapping | $TL \to M_{TL}, TR \to M_{TR}, \dots$ | `[Operational Operating Contract]` |
| 11 | **Correspondence** | Landscape feed | $90^\circ$ and $270^\circ$ rotated sheets | Error return | `UnsupportedOrientation` | `[Inherited Contract]` |
| 12 | **Correspondence** | Near-$45^\circ$ feed | Tilt $\theta = 45^\circ \pm 5^\circ$ | Error return | `AmbiguousCorrespondence` | `[Proposed Engineering Decision]` |
| 13 | **Correspondence** | $180^\circ$ feed | Upside-down symmetric template | Status | `OrientationResolution::UprightPresumed` | `[Proposed Engineering Decision]` |
| 14 | **Correspondence** | Perspective + Rotation | $\theta = 20.0^\circ$ with $15.0^\circ$ pitch and $15.0^\circ$ yaw | Corner mapping | Correct $TL \to M_{TL}$ correspondence | `[Operational Operating Contract]` |
| 15 | **Homography** | Identity mapping | $src_i = dst_i$ | Matrix norm | $\|H - I\|_F < 10^{-9}$ | `[Mathematical Invariant]` |
| 16 | **Homography** | Pure translation | Shift $(\Delta x, \Delta y) = (50, -30)$ | Recovery | $\|H(P) - dst\|_2 < 10^{-6}\text{ px}$ | `[Mathematical Invariant]` |
| 17 | **Homography** | In-plane rotation | Rotations $5^\circ, 15^\circ, 20^\circ$ | Recovery | $\|H(P) - dst\|_2 < 10^{-6}\text{ px}$ | `[Mathematical Invariant]` |
| 18 | **Homography** | Anisotropic scale | Scales $s_x = 0.9, s_y = 1.1$ | Recovery | $\|H(P) - dst\|_2 < 10^{-6}\text{ px}$ | `[Mathematical Invariant]` |
| 19 | **Homography** | Keystone perspective | $15^\circ$ out-of-plane pitch/yaw | Recovery | $\|H(P) - dst\|_2 < 10^{-6}\text{ px}$ | `[Mathematical Invariant]` |
| 20 | **Homography** | Zero $h_{33}$ ($h_{33} = 0$) | Vanishing line passes through $(0, 0)$ outside sheet | Recovery | DLT/SVD solves without NaN/singularity | `[Mathematical Invariant]` |
| 21 | **Homography** | Collinear input | Collinear source points ($\sigma_8(A) \approx 0$) | Error return | `DegenerateGeometry` | `[Mathematical Invariant]` |
| 22 | **Homography** | Non-finite input | Correspondence point contains `NaN` | Error return | `DegenerateGeometry` | `[Mathematical Invariant]` |
| 23 | **Homography** | Ill-conditioned system | Extreme distortion ($\kappa(A) > 10^4$) | Error return | `NumericallyUnstableEstimation` | `[Provisional Engineering Choice]` |
| 24 | **Homography** | Singular inverse H | $\sigma_3(H)/\sigma_1(H) \le \epsilon_H$ | Error return | `HomographyComputationFailed` | `[Mathematical Invariant]` |
| 25 | **Validation** | Partial crop (intact markers) | 4 fiducials present, outer $5\%$ margin cropped | Status | `Ok` with `page_corners_outside_scan: true` | `[Proposed Engineering Decision]` |
| 26 | **Validation** | Sheet horizon cross | Horizon crosses physical page boundary | Error return | `InvalidProjectiveDenominator` | `[Mathematical Invariant]` |
| 27 | **Validation** | Margin horizon cross | Horizon crosses scan margin only (no corners cut) | Result status | `Ok` with diagnostic warning | `[Resolved Decision]` |

---

## 12. Performance and Resource Analysis

- **Combinatorial Evaluation:**
  Evaluating $\binom{32}{4} = 35,960$ combinations `[Mathematical Invariant]`.
  *Hypothesized behavior:* Early spatial spread and convexity filtering are hypothesized to discard the vast majority of non-page combinations in $< 10$ CPU cycles each, leaving only a small fraction for scoring. This will be measured directly via criterion benchmarks in Phase 3B.
- **Memory Footprint:**
  Streaming iterators avoid allocating large vectors of 4-tuples. `AlignmentTransform` requires only 144 bytes of matrix data. Total memory impact is negligible ($< 50\text{ KB}$).

---

## 13. Phased Implementation Sequence for Phase 3B

```text
Phase 3B.1: Candidate Grouping & Combinatorics
  ├── Files: src/imaging/alignment/grouping.rs, tests/alignment_grouping_tests.rs
  ├── Deliverables: Streaming combination iterator, convexity gates, joint score J(Q)
  └── Gate: Isolates 4 true fiducials from distractors; rejects < 4 candidates; benchmarks recorded

Phase 3B.2: Correspondence & Orientation Resolution
  ├── Files: src/imaging/alignment/correspondence.rs, tests/alignment_correspondence_tests.rs
  ├── Deliverables: Polar cyclic ordering, directed edge anchor identification, template mapping
  └── Gate: Robust mapping across tilt <= 20 degrees; rejects 45-degree and landscape feeds

Phase 3B.3: Homography Estimation & Validation
  ├── Files: src/imaging/alignment/homography.rs, validation.rs, mod.rs, error.rs, tests/alignment_homography_tests.rs
  ├── Deliverables: Normalized DLT via SVD (FULL_UV), Hartley condition number kappa(A), sequential
  │                 validation pipeline, vanishing distance, synthetic landmark test suite
  └── Gate: Full test suite passes (all 27 acceptance matrix scenarios); 0 warnings
```

---

## 14. Classification of Decisions, Risks, and Open Items

### 14.1 Verified Existing Contracts
1. Pixel-center coordinate convention: integer $(x, y)$ is pixel center.
2. Binary polarity: `0 = ink`, `255 = paper`.
3. Candidate cap: $N \le 32$ retained, $N > 32$ rejected.
4. Continuous page boundary: $[-0.5, W-0.5] \times [-0.5, H-0.5]$.

### 14.2 Mathematical Necessities
1. Affine function extrema occur strictly at convex polygon vertices.
2. 4 identical square fiducials possess $C_2$ rotational symmetry; $180^\circ$ inversion cannot be resolved without external evidence.
3. Strict convexity requires uniform cross-product signs on cyclic edges.
4. Scale-invariant condition number of the DLT constraint matrix $A$ requires Hartley pre-normalization.
5. Inhomogeneous $8 \times 8$ homography solvers with $h_{33} = 1$ cannot represent homographies where the vanishing horizon passes through $(0, 0)$.
6. An $8 \times 9$ matrix has at most 8 nonzero singular values; full $9 \times 9$ $V^T$ nullspace extraction requires OpenCV's `FULL_UV` flag.
7. Projective denominator verification on fiducial centers $\mathcal{Q}_{fid}$ does not cover the outer $5\%$ physical page margins; projection of canonical page corners via $H^{-1}$ is mathematically mandatory.
8. Ideal rectangle parallelism requires comparing undirected line orientations (absolute normalized dot product), not raw opposite cyclic edge vectors.

### 14.3 Proposed Engineering Decisions
1. Estimating $H$ in canonical pixel space $[0, W_{ref}-1] \times [0, H_{ref}-1]$ rather than normalized $[0, 1]$.
2. Exhaustive evaluation of all $\binom{N}{4} \le 35,960$ combinations without early-stopping heuristics.
3. Normalized Direct Linear Transformation (DLT) via SVD with `FULL_UV` as the primary unconstrained homography solver.
4. Supported scan aspect ratio envelope set to $[0.50, 2.00]$.
5. Upright Sheet Contract boundary set strictly to $|\theta_{sheet}| \le 20.0^\circ$.
6. Trapezoidal page area prior $S_{area\_prior}(f_{area})$ to eliminate bias toward larger border frames.

### 14.4 Provisional Thresholds Requiring Empirical Calibration
1. DLT condition number threshold: $\kappa(A) = \sigma_1(A)/\sigma_8(A) \le 1.0 \times 10^4$ `[Provisional Engineering Choice — Calibration Required Before Release]`.
2. Aspect ratio Gaussian bandwidth: $\sigma_{AR} = 0.15$ `[Provisional Engineering Choice — Calibration Required Before Release]`.
3. Ambiguity separation threshold: $\Delta J = 0.10$ `[Provisional Engineering Choice — Calibration Required Before Release]`.
4. Minimum group confidence score: $J_{min} = 0.35$ `[Provisional Engineering Choice — Calibration Required Before Release]`.
5. Spatial spread threshold: $S_{min} = 0.20$ `[Provisional Engineering Choice]`.
6. Vanishing line distance safety threshold: $d_{sheet, min} \ge 20.0\text{ px}$ `[Provisional Engineering Choice]`.
7. Apparent top-edge slope bound: $|\psi_{top}| \le 35.0^\circ$ `[Provisional Engineering Heuristic Bound]`.
8. Relative singular-value invertibility threshold: $\epsilon_H = \sigma_3(H)/\sigma_1(H) > 1.0 \times 10^{-7}$ `[Provisional Numerical Engineering Choice — Calibration Required Before Release]`.

### 14.5 Resolved Design Decisions & Statistical Calibration Roadmap
1. **Vanishing Plane Margin Policy:** A horizon crossing strictly within the empty scan margin outside the sheet generates a diagnostic warning rather than automatic rejection, provided the entire physical sheet domain $\mathcal{Q}_{sheet}$ and canonical domain $\mathcal{D}_{canon}$ are independently verified to be strictly positive with $d_{min} \ge 20.0\text{ px}$.
2. **Statistical Calibration Sample-Size Requirements (Future Production Qualification):**
   To establish a false-positive registration rate $p_{FP} \le 0.1\%$ ($0.001$) with a **two-sided $95\%$ Wilson score confidence interval** ($z = 1.96$):
   The upper bound of the Wilson interval is:
   $$p_{upper} = \frac{\hat{p} + \frac{z^2}{2n} + z \sqrt{\frac{\hat{p}(1-\hat{p})}{n} + \frac{z^2}{4n^2}}}{1 + \frac{z^2}{n}}$$
   - **Case $k = 0$ observed false positives ($\hat{p} = 0$):**
     $$p_{upper} = \frac{z^2}{n + z^2} = \frac{3.8416}{n + 3.8416} \le 0.001 \implies n \ge 3,838\text{ documents}$$
   - **Case $k = 1$ observed false positive ($\hat{p} = 1/n$):**
     Solving $p_{upper} \le 0.001$ requires $n \ge 5,570\text{ documents}$.
   - **Conclusion:** Claiming $p_{FP} \le 0.1\%$ with $n = 1,000$ documents is mathematically impossible (1,000 documents with zero errors only bounds $p_{FP} \le 0.38\%$).
   - **Operational Scope Separation:**
     - The $\ge 4,000$ negative non-OMR document evaluation is a **future statistical calibration roadmap requirement** for commercial/production qualification.
     - It is **explicitly NOT a blocking prerequisite for the academic MVP** or Phase 3B milestone acceptance.
     - Phase 3B milestone acceptance relies on the synthetic and unit test suite across all 27 acceptance scenarios.

---

## 15. Explicit Phase 3B Exit Criteria

Phase 3B will be ready for audit only when:
1. All modules (`grouping.rs`, `correspondence.rs`, `homography.rs`, `validation.rs`, `error.rs`, `mod.rs`) are implemented under `src/imaging/alignment/`.
2. All 27 scenarios in the Extended Test Acceptance Matrix pass with zero failures.
3. Zero OpenCV types leak across domain boundaries.
4. `cargo fmt --check` passes with 0 diffs.
5. `cargo clippy --offline --all-targets -- -D warnings` passes with 0 warnings.
6. Test suite passes cleanly with $\ge 150$ total tests.

---

## 16. Explicit Phase 3C Boundary

Phase 3B strictly terminates upon returning a validated `AlignmentTransform`.
The following belong exclusively to **Phase 3C**:
- Calling `opencv::imgproc::warp_perspective`.
- Allocating canonical `GrayImage` or `BinaryImage` destination buffers.
- Setting `BORDER_CONSTANT` with white border value `255`.
- Sampling response bubble regions of interest (ROIs).
- Emitting diagnostic rectified images.
