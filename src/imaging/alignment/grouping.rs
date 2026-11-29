//! Candidate grouping, combinatorial enumeration, geometric pruning, and joint scoring.
//!
//! In accordance with Milestone M3 Phase 3B.1, this module is responsible for selecting the true
//! 4-fiducial quadrilateral from $N \in [0, 32]$ detected candidates via:
//! 1. Streaming combinatorial enumeration without heap allocation of 4-tuples.
//! 2. Multi-stage geometric pruning (spatial spread, strict convexity, non-collinearity, feasible aspect ratio).
//! 3. Deterministic joint geometric scoring $J(Q) = S_{aspect} \times S_{parallel} \times S_{shape} \times S_{area\_prior}$.
//! 4. Rigorous winner acceptance ($J_1^* \ge J_{min}$) and competing-group ambiguity detection ($(J_1^* - J_2^*) \ge \Delta J$).

use crate::imaging::alignment::detector::FiducialCandidate;
use crate::imaging::alignment::error::AlignmentError;

/// Streaming iterator generating combinations of 4 indices from $N$ items.
///
/// Generates combinations in lexicographical order in-place without heap allocations.
/// For $N = 32$, this generates all $\binom{32}{4} = 35,960$ combinations.
#[derive(Debug, Clone)]
pub struct CombinationIterator {
    n: usize,
    indices: [usize; 4],
    first: bool,
    done: bool,
    remaining: usize,
}

impl CombinationIterator {
    /// Creates a new streaming combination iterator for choosing 4 indices from `n` items.
    ///
    /// If `n < 4`, the iterator yields zero combinations.
    pub fn new(n: usize) -> Self {
        let remaining = if n >= 4 {
            (n * (n - 1) * (n - 2) * (n - 3)) / 24
        } else {
            0
        };

        Self {
            n,
            indices: [0, 1, 2, 3],
            first: true,
            done: n < 4,
            remaining,
        }
    }

    /// Returns the total number of combinations for $\binom{n}{4}$.
    #[inline]
    pub fn total_combinations(n: usize) -> usize {
        if n >= 4 {
            (n * (n - 1) * (n - 2) * (n - 3)) / 24
        } else {
            0
        }
    }
}

impl Iterator for CombinationIterator {
    type Item = [usize; 4];

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }

        if self.first {
            self.first = false;
            self.remaining = self.remaining.saturating_sub(1);
            return Some(self.indices);
        }

        // Find rightmost index that can be incremented
        let mut i = 3;
        loop {
            if self.indices[i] < self.n - (4 - i) {
                self.indices[i] += 1;
                for j in (i + 1)..4 {
                    self.indices[j] = self.indices[j - 1] + 1;
                }
                self.remaining = self.remaining.saturating_sub(1);
                return Some(self.indices);
            }
            if i == 0 {
                self.done = true;
                return None;
            }
            i -= 1;
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for CombinationIterator {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

/// Configuration parameters for candidate grouping, geometric pruning, and joint scoring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupingConfig {
    /// Minimum horizontal and vertical bounding span fraction relative to scan frame (default: 0.20).
    pub min_span_fraction: f64,
    /// Minimum triangle area in pixels formed by any 3 consecutive cyclic points (default: 100.0).
    pub min_triangle_area: f64,
    /// Minimum feasible quadrilateral aspect ratio under perspective (default: 0.40).
    pub min_quad_aspect_ratio: f64,
    /// Maximum feasible quadrilateral aspect ratio under perspective (default: 1.40).
    pub max_quad_aspect_ratio: f64,
    /// Nominal template fiducial aspect ratio (width / height) (default: 0.7070).
    pub nominal_aspect_ratio: f64,
    /// Gaussian bandwidth sigma for aspect ratio scoring (default: 0.15).
    pub aspect_ratio_sigma: f64,
    /// Universal minimum winning group score threshold J_min (default: 0.35).
    pub min_group_score: f64,
    /// Minimum score margin Delta_J between primary and secondary groups to resolve ambiguity (default: 0.10).
    pub ambiguity_margin: f64,
    /// Lower bound where area prior score reaches 0.0 (default: 0.10).
    pub area_prior_min_zero: f64,
    /// Lower bound where area prior score reaches 1.0 plateau (default: 0.20).
    pub area_prior_min_full: f64,
    /// Upper bound where area prior score remains 1.0 before decaying (default: 0.88).
    pub area_prior_max_full: f64,
    /// Upper bound where area prior score reaches 0.0 to reject border frames (default: 0.96).
    pub area_prior_max_zero: f64,
    /// Maximum surviving candidate count before rejecting as pathological noise (default: 32).
    pub max_candidates: usize,
}

impl Default for GroupingConfig {
    fn default() -> Self {
        Self {
            min_span_fraction: 0.20,
            min_triangle_area: 100.0,
            min_quad_aspect_ratio: 0.40,
            max_quad_aspect_ratio: 1.40,
            nominal_aspect_ratio: 0.7070,
            aspect_ratio_sigma: 0.15,
            min_group_score: 0.35,
            ambiguity_margin: 0.10,
            area_prior_min_zero: 0.10,
            area_prior_min_full: 0.20,
            area_prior_max_full: 0.88,
            area_prior_max_zero: 0.96,
            max_candidates: 32,
        }
    }
}

impl GroupingConfig {
    /// Validates all configuration parameters, returning an error if any parameter is invalid.
    pub fn validate(&self) -> Result<(), AlignmentError> {
        if !self.min_span_fraction.is_finite()
            || self.min_span_fraction <= 0.0
            || self.min_span_fraction > 1.0
        {
            return Err(AlignmentError::InvalidConfig(format!(
                "min_span_fraction must be in (0.0, 1.0], got {}",
                self.min_span_fraction
            )));
        }

        if !self.min_triangle_area.is_finite() || self.min_triangle_area < 0.0 {
            return Err(AlignmentError::InvalidConfig(format!(
                "min_triangle_area must be non-negative and finite, got {}",
                self.min_triangle_area
            )));
        }

        if !self.min_quad_aspect_ratio.is_finite() || self.min_quad_aspect_ratio <= 0.0 {
            return Err(AlignmentError::InvalidConfig(format!(
                "min_quad_aspect_ratio must be strictly positive and finite, got {}",
                self.min_quad_aspect_ratio
            )));
        }

        if !self.max_quad_aspect_ratio.is_finite()
            || self.max_quad_aspect_ratio < self.min_quad_aspect_ratio
        {
            return Err(AlignmentError::InvalidConfig(format!(
                "max_quad_aspect_ratio must be >= min_quad_aspect_ratio, got min={}, max={}",
                self.min_quad_aspect_ratio, self.max_quad_aspect_ratio
            )));
        }

        if !self.nominal_aspect_ratio.is_finite() || self.nominal_aspect_ratio <= 0.0 {
            return Err(AlignmentError::InvalidConfig(format!(
                "nominal_aspect_ratio must be strictly positive and finite, got {}",
                self.nominal_aspect_ratio
            )));
        }

        if !self.aspect_ratio_sigma.is_finite() || self.aspect_ratio_sigma <= 0.0 {
            return Err(AlignmentError::InvalidConfig(format!(
                "aspect_ratio_sigma must be strictly positive and finite, got {}",
                self.aspect_ratio_sigma
            )));
        }

        if !self.min_group_score.is_finite()
            || self.min_group_score < 0.0
            || self.min_group_score > 1.0
        {
            return Err(AlignmentError::InvalidConfig(format!(
                "min_group_score must be in [0.0, 1.0], got {}",
                self.min_group_score
            )));
        }

        if !self.ambiguity_margin.is_finite()
            || self.ambiguity_margin < 0.0
            || self.ambiguity_margin > 1.0
        {
            return Err(AlignmentError::InvalidConfig(format!(
                "ambiguity_margin must be in [0.0, 1.0], got {}",
                self.ambiguity_margin
            )));
        }

        if !self.area_prior_min_zero.is_finite()
            || !self.area_prior_min_full.is_finite()
            || !self.area_prior_max_full.is_finite()
            || !self.area_prior_max_zero.is_finite()
        {
            return Err(AlignmentError::InvalidConfig(
                "area prior thresholds must all be finite".to_string(),
            ));
        }

        if self.area_prior_min_zero < 0.0
            || self.area_prior_min_zero >= self.area_prior_min_full
            || self.area_prior_min_full > self.area_prior_max_full
            || self.area_prior_max_full >= self.area_prior_max_zero
            || self.area_prior_max_zero > 1.0
        {
            return Err(AlignmentError::InvalidConfig(format!(
                "area prior thresholds must satisfy 0.0 <= min_zero ({}) < min_full ({}) <= max_full ({}) < max_zero ({}) <= 1.0",
                self.area_prior_min_zero, self.area_prior_min_full, self.area_prior_max_full, self.area_prior_max_zero
            )));
        }

        if self.max_candidates < 4 {
            return Err(AlignmentError::InvalidConfig(format!(
                "max_candidates must be >= 4, got {}",
                self.max_candidates
            )));
        }

        Ok(())
    }
}

/// A selected group of four fiducial candidates with joint geometric scoring metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedFiducialGroup {
    /// Indices of the four selected candidates in the original input candidate slice.
    pub indices: [usize; 4],
    /// The four selected candidates ordered cyclically clockwise by polar angle around their centroid.
    pub candidates: [FiducialCandidate; 4],
    /// Joint geometric confidence score $J(Q) \in [0.0, 1.0]$.
    pub score: f64,
    /// Aspect ratio component score $S_{aspect} \in (0.0, 1.0]$.
    pub aspect_score: f64,
    /// Parallelism component score $S_{parallel} \in [0.0, 1.0]$.
    pub parallelism_score: f64,
    /// Clamped candidate shape component score $S_{shape} \in [0.0, 1.0]$.
    pub shape_score: f64,
    /// Trapezoidal area prior component score $S_{area\_prior} \in [0.0, 1.0]$.
    pub area_prior_score: f64,
    /// Quadrilateral aspect ratio (mean width / mean height).
    pub quad_aspect_ratio: f64,
    /// Bounding box span $(\Delta X, \Delta Y)$ in image pixels.
    pub bounding_span: (f64, f64),
    /// Quadrilateral polygon area in square pixels.
    pub quad_area: f64,
}

/// Internal lightweight representation of an evaluated candidate group during combinatorial search.
#[derive(Debug, Clone, Copy)]
struct ScoredGroupMetadata {
    indices: [usize; 4],
    perm: [usize; 4],
    score: f64,
    aspect_score: f64,
    parallelism_score: f64,
    shape_score: f64,
    area_prior_score: f64,
    quad_aspect_ratio: f64,
    bounding_span: (f64, f64),
    quad_area: f64,
}

/// Orders four 2D points into a strictly clockwise cyclic polygon via polar angles around their centroid.
///
/// In screen coordinates ($+X$ right, $+Y$ down), ascending polar angle sort yields clockwise ordering.
/// Returns the ordered points along with the permutation indices from the original 4-tuple.
pub fn order_points_clockwise(points: [(f64, f64); 4]) -> ([(f64, f64); 4], [usize; 4]) {
    let cx = (points[0].0 + points[1].0 + points[2].0 + points[3].0) * 0.25;
    let cy = (points[0].1 + points[1].1 + points[2].1 + points[3].1) * 0.25;

    let mut indexed_angles: [(usize, f64); 4] = [
        (0, (points[0].1 - cy).atan2(points[0].0 - cx)),
        (1, (points[1].1 - cy).atan2(points[1].0 - cx)),
        (2, (points[2].1 - cy).atan2(points[2].0 - cx)),
        (3, (points[3].1 - cy).atan2(points[3].0 - cx)),
    ];

    // Sort by polar angle ascending (strictly deterministic with f64::total_cmp)
    indexed_angles.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));

    let perm = [
        indexed_angles[0].0,
        indexed_angles[1].0,
        indexed_angles[2].0,
        indexed_angles[3].0,
    ];

    let ordered = [
        points[perm[0]],
        points[perm[1]],
        points[perm[2]],
        points[perm[3]],
    ];

    (ordered, perm)
}

/// Evaluates Gate 1: Spatial Spread & Bounding Span.
///
/// Returns `Some((delta_x, delta_y))` if bounding spans satisfy the minimum span fraction,
/// or `None` if the candidates are too tightly clustered.
#[inline]
pub fn check_spatial_spread(
    points: &[(f64, f64); 4],
    image_width: f64,
    image_height: f64,
    min_span_fraction: f64,
) -> Option<(f64, f64)> {
    let mut min_x = points[0].0;
    let mut max_x = points[0].0;
    let mut min_y = points[0].1;
    let mut max_y = points[0].1;

    for p in &points[1..] {
        if p.0 < min_x {
            min_x = p.0;
        }
        if p.0 > max_x {
            max_x = p.0;
        }
        if p.1 < min_y {
            min_y = p.1;
        }
        if p.1 > max_y {
            max_y = p.1;
        }
    }

    let delta_x = max_x - min_x;
    let delta_y = max_y - min_y;

    if delta_x >= min_span_fraction * image_width && delta_y >= min_span_fraction * image_height {
        Some((delta_x, delta_y))
    } else {
        None
    }
}

/// Evaluates Gate 2: Quadrilateral Convexity and Non-Collinearity.
///
/// Points must be cyclically ordered.
/// Returns `Some(quad_area)` if the quadrilateral is strictly convex and all sub-triangles
/// exceed the non-collinearity threshold, or `None` otherwise.
#[inline]
pub fn check_convexity_and_collinearity(
    pts: &[(f64, f64); 4],
    min_triangle_area: f64,
) -> Option<f64> {
    // Check for coincident or near-coincident vertices
    const MIN_VERTEX_DIST_SQ: f64 = 1.0; // minimum 1 pixel Euclidean separation
    for i in 0..4 {
        for j in (i + 1)..4 {
            let dx = pts[i].0 - pts[j].0;
            let dy = pts[i].1 - pts[j].1;
            if dx * dx + dy * dy < MIN_VERTEX_DIST_SQ {
                return None;
            }
        }
    }

    let e = [
        (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1),
        (pts[2].0 - pts[1].0, pts[2].1 - pts[1].1),
        (pts[3].0 - pts[2].0, pts[3].1 - pts[2].1),
        (pts[0].0 - pts[3].0, pts[0].1 - pts[3].1),
    ];

    // Compute 2D cross-products: z_i = e_{i,x} * e_{(i+1)%4,y} - e_{i,y} * e_{(i+1)%4,x}
    let z = [
        e[0].0 * e[1].1 - e[0].1 * e[1].0,
        e[1].0 * e[2].1 - e[1].1 * e[2].0,
        e[2].0 * e[3].1 - e[2].1 * e[3].0,
        e[3].0 * e[0].1 - e[3].1 * e[0].0,
    ];

    // Strict Convexity: All 4 cross-products must have identical non-zero strict sign
    let all_positive = z[0] > 0.0 && z[1] > 0.0 && z[2] > 0.0 && z[3] > 0.0;
    let all_negative = z[0] < 0.0 && z[1] < 0.0 && z[2] < 0.0 && z[3] < 0.0;

    if !(all_positive || all_negative) {
        return None;
    }

    // Non-Collinearity: Every sub-triangle area = 0.5 * |z_i| >= min_triangle_area
    for &zi in &z {
        let tri_area = 0.5 * zi.abs();
        if tri_area < min_triangle_area {
            return None;
        }
    }

    // Convex polygon area via shoelace formula
    let quad_area = 0.5
        * ((pts[0].0 * pts[1].1 - pts[0].1 * pts[1].0)
            + (pts[1].0 * pts[2].1 - pts[1].1 * pts[2].0)
            + (pts[2].0 * pts[3].1 - pts[2].1 * pts[3].0)
            + (pts[3].0 * pts[0].1 - pts[3].1 * pts[0].0))
            .abs();

    Some(quad_area)
}

/// Evaluates Gate 3: Feasible Aspect Ratio Bound under perspective.
///
/// Points must be ordered cyclically clockwise $[V_0, V_1, V_2, V_3]$.
/// Returns `Some(aspect_ratio)` if in $[min, max]$, or `None` if rejected.
#[inline]
pub fn check_aspect_ratio_bound(pts: &[(f64, f64); 4], min_ar: f64, max_ar: f64) -> Option<f64> {
    let edge_len = [
        ((pts[1].0 - pts[0].0).powi(2) + (pts[1].1 - pts[0].1).powi(2)).sqrt(),
        ((pts[2].0 - pts[1].0).powi(2) + (pts[2].1 - pts[1].1).powi(2)).sqrt(),
        ((pts[3].0 - pts[2].0).powi(2) + (pts[3].1 - pts[2].1).powi(2)).sqrt(),
        ((pts[0].0 - pts[3].0).powi(2) + (pts[0].1 - pts[3].1).powi(2)).sqrt(),
    ];

    // Determine whether edge 0 is predominantly horizontal or vertical
    let e0_dx = (pts[1].0 - pts[0].0).abs();
    let e0_dy = (pts[1].1 - pts[0].1).abs();

    let (mean_w, mean_h) = if e0_dx >= e0_dy {
        // Edge 0 and Edge 2 are width (horizontal), Edge 1 and Edge 3 are height (vertical)
        (
            0.5 * (edge_len[0] + edge_len[2]),
            0.5 * (edge_len[1] + edge_len[3]),
        )
    } else {
        // Edge 0 and Edge 2 are height (vertical), Edge 1 and Edge 3 are width (horizontal)
        (
            0.5 * (edge_len[1] + edge_len[3]),
            0.5 * (edge_len[0] + edge_len[2]),
        )
    };

    if mean_h <= 1e-6 {
        return None;
    }

    let ar = mean_w / mean_h;
    if ar >= min_ar && ar <= max_ar {
        Some(ar)
    } else {
        None
    }
}

/// Evaluates Gate 4: Joint Geometric Scoring Function $J(Q)$.
///
/// Returns `(score, s_aspect, s_parallel, s_shape, s_area_prior)`.
#[inline]
pub fn compute_joint_score(
    pts: &[(f64, f64); 4],
    candidates: &[&FiducialCandidate; 4],
    quad_aspect_ratio: f64,
    quad_area: f64,
    image_width: f64,
    image_height: f64,
    config: &GroupingConfig,
) -> (f64, f64, f64, f64, f64) {
    // 1. Aspect score S_aspect
    let ar_diff = quad_aspect_ratio - config.nominal_aspect_ratio;
    let s_aspect = (-0.5 * (ar_diff / config.aspect_ratio_sigma).powi(2))
        .exp()
        .clamp(0.0, 1.0);

    // 2. Parallelism score S_parallel via absolute normalized dot product
    let e = [
        (pts[1].0 - pts[0].0, pts[1].1 - pts[0].1),
        (pts[2].0 - pts[1].0, pts[2].1 - pts[1].1),
        (pts[3].0 - pts[2].0, pts[3].1 - pts[2].1),
        (pts[0].0 - pts[3].0, pts[0].1 - pts[3].1),
    ];

    let norm_e0 = (e[0].0 * e[0].0 + e[0].1 * e[0].1).sqrt();
    let norm_e2 = (e[2].0 * e[2].0 + e[2].1 * e[2].1).sqrt();
    let norm_e1 = (e[1].0 * e[1].0 + e[1].1 * e[1].1).sqrt();
    let norm_e3 = (e[3].0 * e[3].0 + e[3].1 * e[3].1).sqrt();

    let p0 = if norm_e0 > 1e-9 && norm_e2 > 1e-9 {
        let dot = (e[0].0 * e[2].0 + e[0].1 * e[2].1).abs();
        (dot / (norm_e0 * norm_e2)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let p1 = if norm_e1 > 1e-9 && norm_e3 > 1e-9 {
        let dot = (e[1].0 * e[3].0 + e[1].1 * e[3].1).abs();
        (dot / (norm_e1 * norm_e3)).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let s_parallel = (p0 * p1).clamp(0.0, 1.0);

    // 3. Clamped candidate shape score S_shape
    let mut shape_sum = 0.0;
    for cand in candidates {
        let sol = cand.solidity.clamp(0.0, 1.0);
        let ar_penalty = (1.0 - (cand.aspect_ratio - 1.0).abs()).clamp(0.0, 1.0);
        shape_sum += sol * ar_penalty;
    }
    let s_shape = (0.25 * shape_sum).clamp(0.0, 1.0);

    // 4. Trapezoidal area prior S_area_prior
    let f_area = quad_area / (image_width * image_height);
    let s_area_prior = if f_area < config.area_prior_min_zero {
        0.0
    } else if f_area < config.area_prior_min_full {
        (f_area - config.area_prior_min_zero)
            / (config.area_prior_min_full - config.area_prior_min_zero)
    } else if f_area <= config.area_prior_max_full {
        1.0
    } else if f_area <= config.area_prior_max_zero {
        1.0 - (f_area - config.area_prior_max_full)
            / (config.area_prior_max_zero - config.area_prior_max_full)
    } else {
        0.0
    }
    .clamp(0.0, 1.0);

    // Composite joint score
    let j_score = (s_aspect * s_parallel * s_shape * s_area_prior).clamp(0.0, 1.0);

    (j_score, s_aspect, s_parallel, s_shape, s_area_prior)
}

/// Selects the optimal four-fiducial group using the default [`GroupingConfig`].
pub fn select_fiducial_group(
    candidates: &[FiducialCandidate],
    image_width: u32,
    image_height: u32,
) -> Result<SelectedFiducialGroup, AlignmentError> {
    select_fiducial_group_with_config(
        candidates,
        image_width,
        image_height,
        &GroupingConfig::default(),
    )
}

/// Selects the optimal four-fiducial group from detected candidates using the provided configuration.
///
/// # Errors
/// Returns an [`AlignmentError`] if:
/// - Configuration parameters are invalid (`InvalidConfig`).
/// - Image dimensions are non-positive (`InvalidConfig`).
/// - Any candidate contains non-finite or invalid geometric properties (`DegenerateGeometry`).
/// - Candidate count is excessive ($N > \text{max\_candidates}$, default: 32) (`ExcessiveCandidates`).
/// - Candidate count is insufficient ($N < 4$) (`InsufficientCandidates`).
/// - No candidate group passes geometric pruning or meets $J_{min}$ (`NoValidFiducialGroup`).
/// - Competing candidate groups fail score-gap separation $\Delta J$ (`MultiplePlausibleGroups`).
pub fn select_fiducial_group_with_config(
    candidates: &[FiducialCandidate],
    image_width: u32,
    image_height: u32,
    config: &GroupingConfig,
) -> Result<SelectedFiducialGroup, AlignmentError> {
    // 1. Validate configuration
    config.validate()?;

    // 2. Validate image dimensions
    if image_width == 0 || image_height == 0 {
        return Err(AlignmentError::InvalidConfig(format!(
            "image dimensions must be non-zero: got {}x{}",
            image_width, image_height
        )));
    }

    let img_w = image_width as f64;
    let img_h = image_height as f64;

    // 3. Candidate count gates
    let n = candidates.len();
    if n > config.max_candidates {
        return Err(AlignmentError::ExcessiveCandidates {
            found: n,
            max: config.max_candidates,
        });
    }
    if n < 4 {
        return Err(AlignmentError::InsufficientCandidates { found: n });
    }

    // 4. Validate all candidate centroids and properties for finite numbers
    for (idx, cand) in candidates.iter().enumerate() {
        if !cand.center.0.is_finite()
            || !cand.center.1.is_finite()
            || !cand.area.is_finite()
            || !cand.aspect_ratio.is_finite()
            || !cand.solidity.is_finite()
            || cand.area < 0.0
            || cand.aspect_ratio <= 0.0
            || cand.solidity < 0.0
        {
            return Err(AlignmentError::DegenerateGeometry {
                reason: format!(
                    "candidate {} contains non-finite or non-positive geometric properties: center=({:?}, {:?}), area={:?}, aspect_ratio={:?}, solidity={:?}",
                    idx, cand.center.0, cand.center.1, cand.area, cand.aspect_ratio, cand.solidity
                ),
            });
        }
    }

    // 5. Exhaustive streaming evaluation over all C(N, 4) candidate combinations
    let mut best_group: Option<ScoredGroupMetadata> = None;
    let mut second_best_group: Option<ScoredGroupMetadata> = None;

    let combinations = CombinationIterator::new(n);

    for combo in combinations {
        let pts_raw = [
            candidates[combo[0]].center,
            candidates[combo[1]].center,
            candidates[combo[2]].center,
            candidates[combo[3]].center,
        ];

        // Gate 1: Spatial Spread & Bounding Span
        let bounding_span =
            match check_spatial_spread(&pts_raw, img_w, img_h, config.min_span_fraction) {
                Some(span) => span,
                None => continue,
            };

        // Polar sort around centroid to establish clockwise cyclic sequence
        let (pts_cw, perm) = order_points_clockwise(pts_raw);

        // Gate 2: Strict Convexity and Non-Collinearity
        let quad_area = match check_convexity_and_collinearity(&pts_cw, config.min_triangle_area) {
            Some(area) => area,
            None => continue,
        };

        // Gate 3: Feasible Aspect Ratio Bound
        let quad_ar = match check_aspect_ratio_bound(
            &pts_cw,
            config.min_quad_aspect_ratio,
            config.max_quad_aspect_ratio,
        ) {
            Some(ar) => ar,
            None => continue,
        };

        // Build array of ordered candidate references corresponding to clockwise vertices
        let cands_cw: [&FiducialCandidate; 4] = [
            &candidates[combo[perm[0]]],
            &candidates[combo[perm[1]]],
            &candidates[combo[perm[2]]],
            &candidates[combo[perm[3]]],
        ];

        // Gate 4: Joint Geometric Scoring
        let (j_score, s_aspect, s_parallel, s_shape, s_area_prior) =
            compute_joint_score(&pts_cw, &cands_cw, quad_ar, quad_area, img_w, img_h, config);

        if !j_score.is_finite() || j_score <= 0.0 {
            continue;
        }

        // Fast-path: check if j_score is competitive with current top-2
        if let Some(second) = &second_best_group {
            if j_score <= second.score {
                continue;
            }
        }

        let scored = ScoredGroupMetadata {
            indices: combo,
            perm,
            score: j_score,
            aspect_score: s_aspect,
            parallelism_score: s_parallel,
            shape_score: s_shape,
            area_prior_score: s_area_prior,
            quad_aspect_ratio: quad_ar,
            bounding_span,
            quad_area,
        };

        // Update top-2 candidate groups
        match &best_group {
            None => {
                best_group = Some(scored);
            }
            Some(best) => {
                if scored.score > best.score {
                    second_best_group = best_group.take();
                    best_group = Some(scored);
                } else if match &second_best_group {
                    None => true,
                    Some(second) => scored.score > second.score,
                } {
                    second_best_group = Some(scored);
                }
            }
        }
    }

    // 6. Winner Selection & Competing Group Ambiguity Decision Procedure
    let q1 = match best_group {
        Some(g) => g,
        None => {
            return Err(AlignmentError::NoValidFiducialGroup {
                candidates_evaluated: n,
            });
        }
    };

    // Step 1: Universal Minimum Winning Score Requirement (applies in ALL cases)
    if q1.score < config.min_group_score {
        return Err(AlignmentError::NoValidFiducialGroup {
            candidates_evaluated: n,
        });
    }

    // Step 2: Score-Gap Ambiguity Test (applied only when J_1 >= J_min and J_2 exists)
    if let Some(q2) = second_best_group {
        let score_gap = q1.score - q2.score;
        if score_gap < config.ambiguity_margin {
            return Err(AlignmentError::MultiplePlausibleGroups {
                score_primary: q1.score,
                score_secondary: q2.score,
            });
        }
    }

    // 7. Return uniquely accepted winning group with ordered candidates constructed once
    let ordered_candidates = [
        candidates[q1.indices[q1.perm[0]]].clone(),
        candidates[q1.indices[q1.perm[1]]].clone(),
        candidates[q1.indices[q1.perm[2]]].clone(),
        candidates[q1.indices[q1.perm[3]]].clone(),
    ];

    Ok(SelectedFiducialGroup {
        indices: q1.indices,
        candidates: ordered_candidates,
        score: q1.score,
        aspect_score: q1.aspect_score,
        parallelism_score: q1.parallelism_score,
        shape_score: q1.shape_score,
        area_prior_score: q1.area_prior_score,
        quad_aspect_ratio: q1.quad_aspect_ratio,
        bounding_span: q1.bounding_span,
        quad_area: q1.quad_area,
    })
}
