//! Fiducial correspondence and page orientation resolution subsystem.
//!
//! Maps geometrically grouped fiducial candidate coordinates to canonical template
//! markers. Enforces strict separation between geometric cyclic ordering and semantic
//! corner identity, ensuring that page orientation is never claimed as resolved without
//! explicit asymmetric evidence.

use crate::core::Orientation;
use crate::imaging::alignment::error::AlignmentError;
use crate::layout::Template;
use serde::{Deserialize, Serialize};

/// Maximum allowable apparent top-edge slope on screen under the supported
/// operating contract (|theta_sheet| <= 20 deg, pitch <= 15 deg, yaw <= 15 deg).
/// tan(35 degrees) = 0.7002075382097097.
pub const MAX_UPRIGHT_EDGE_SLOPE: f64 = 0.700_207_538_209_709_7;

/// Aspect ratio cutoff for detecting unsupported landscape feeds on portrait templates.
pub const LANDSCAPE_ASPECT_RATIO_THRESHOLD: f64 = 1.25;

/// Resolved page orientation status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrientationResolution {
    /// Orientation was rigorously resolved from asymmetric fiducial or document evidence.
    ResolvedFromEvidence(Orientation),
    /// Sheet orientation is presumed upright under the <= 20-degree Upright Sheet Contract.
    UprightPresumed,
    /// 180-degree rotation ambiguity cannot be resolved from symmetric fiducials alone.
    Ambiguous180,
    /// Sheet is rotated 90 or 270 degrees (landscape feed), which is unsupported for portrait templates.
    UnsupportedLandscape,
}

impl OrientationResolution {
    /// Returns true if orientation is presumed upright under the <= 20 deg contract.
    pub fn is_upright_presumed(&self) -> bool {
        matches!(self, Self::UprightPresumed)
    }

    /// Returns true if orientation was verified from independent asymmetric evidence.
    pub fn is_resolved_from_evidence(&self) -> bool {
        matches!(self, Self::ResolvedFromEvidence(_))
    }
}

/// Canonical corner identifiers for a 4-point quadrilateral.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CanonicalCorner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl CanonicalCorner {
    pub fn id(&self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::TopRight => "top_right",
            Self::BottomRight => "bottom_right",
            Self::BottomLeft => "bottom_left",
        }
    }
}

/// A single correspondence entry: (P_scan, MarkerId, P_canon).
pub type CorrespondenceEntry = ((f64, f64), String, (f64, f64));

/// A pair of 2D points: (P_scan, P_canon).
pub type PointPair = ((f64, f64), (f64, f64));

/// An established correspondence between 4 scan points and template target points.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderedCorrespondence {
    /// 4 correspondences in cyclic order: (P_scan, MarkerId, P_canon)
    /// Ordered strictly as [TopLeft, TopRight, BottomRight, BottomLeft].
    pub pairs: [CorrespondenceEntry; 4],
    /// Orientation resolution result.
    pub orientation: OrientationResolution,
}

impl OrderedCorrespondence {
    /// Returns the scan coordinates for the 4 corners: [TL, TR, BR, BL].
    pub fn scan_points(&self) -> [(f64, f64); 4] {
        [
            self.pairs[0].0,
            self.pairs[1].0,
            self.pairs[2].0,
            self.pairs[3].0,
        ]
    }

    /// Returns the canonical destination coordinates for the 4 corners: [TL, TR, BR, BL].
    pub fn canonical_points(&self) -> [(f64, f64); 4] {
        [
            self.pairs[0].2,
            self.pairs[1].2,
            self.pairs[2].2,
            self.pairs[3].2,
        ]
    }

    /// Returns the correspondence pairs as ((x_scan, y_scan), (u_canon, v_canon)).
    pub fn point_pairs(&self) -> [PointPair; 4] {
        [
            (self.pairs[0].0, self.pairs[0].2),
            (self.pairs[1].0, self.pairs[1].2),
            (self.pairs[2].0, self.pairs[2].2),
            (self.pairs[3].0, self.pairs[3].2),
        ]
    }
}

/// Determines the semantic corner sequence [TL, TR, BR, BL] from 4 clockwise-ordered points.
///
/// Returns an array of indices `[idx_tl, idx_tr, idx_br, idx_bl]` into `points`.
///
/// # Errors
/// Returns [`AlignmentError`] if:
/// - Any candidate coordinate is non-finite (`DegenerateGeometry`).
/// - The quadrilateral aspect ratio indicates a landscape feed (`UnsupportedOrientation`).
/// - Zero or multiple candidate shifts satisfy the upright slope criteria (`AmbiguousCorrespondence`).
pub fn find_upright_corner_order(points: &[(f64, f64); 4]) -> Result<[usize; 4], AlignmentError> {
    for (i, p) in points.iter().enumerate() {
        if !p.0.is_finite() || !p.1.is_finite() {
            return Err(AlignmentError::DegenerateGeometry {
                reason: format!(
                    "Point {} contains non-finite coordinates: ({:?}, {:?})",
                    i, p.0, p.1
                ),
            });
        }
    }

    // Extract 4 directed cyclic edge vectors
    let edges = [
        (points[1].0 - points[0].0, points[1].1 - points[0].1),
        (points[2].0 - points[1].0, points[2].1 - points[1].1),
        (points[3].0 - points[2].0, points[3].1 - points[2].1),
        (points[0].0 - points[3].0, points[0].1 - points[3].1),
    ];

    let edge_lens = [
        (edges[0].0 * edges[0].0 + edges[0].1 * edges[0].1).sqrt(),
        (edges[1].0 * edges[1].0 + edges[1].1 * edges[1].1).sqrt(),
        (edges[2].0 * edges[2].0 + edges[2].1 * edges[2].1).sqrt(),
        (edges[3].0 * edges[3].0 + edges[3].1 * edges[3].1).sqrt(),
    ];

    for &len in &edge_lens {
        if len <= 1e-6 {
            return Err(AlignmentError::DegenerateGeometry {
                reason: "Quadrilateral contains zero-length or coincident edges".to_string(),
            });
        }
    }

    let mut valid_shifts = Vec::new();

    for k in 0..4 {
        let e_top = edges[k];
        let e_right = edges[(k + 1) % 4];
        let e_bottom = edges[(k + 2) % 4];
        let e_left = edges[(k + 3) % 4];

        // 1. Top edge: points predominantly rightward (+X)
        let top_ok = e_top.0 > 0.0 && e_top.1.abs() <= MAX_UPRIGHT_EDGE_SLOPE * e_top.0;

        // 2. Bottom edge: points predominantly leftward (-X)
        let bottom_ok =
            e_bottom.0 < 0.0 && e_bottom.1.abs() <= MAX_UPRIGHT_EDGE_SLOPE * (-e_bottom.0);

        // 3. Right edge: points predominantly downward (+Y in screen coords)
        let right_ok = e_right.1 > 0.0 && e_right.0.abs() <= MAX_UPRIGHT_EDGE_SLOPE * e_right.1;

        // 4. Left edge: points predominantly upward (-Y in screen coords)
        let left_ok = e_left.1 < 0.0 && e_left.0.abs() <= MAX_UPRIGHT_EDGE_SLOPE * (-e_left.1);

        if top_ok && bottom_ok && right_ok && left_ok {
            // Check candidate aspect ratio: width / height
            let w_cand = 0.5 * (edge_lens[k] + edge_lens[(k + 2) % 4]);
            let h_cand = 0.5 * (edge_lens[(k + 1) % 4] + edge_lens[(k + 3) % 4]);
            if h_cand > 1e-6 {
                let ar_cand = w_cand / h_cand;
                // For portrait template (AR ~ 0.707), upright feed must have AR <= 1.25
                if ar_cand <= LANDSCAPE_ASPECT_RATIO_THRESHOLD {
                    valid_shifts.push(k);
                }
            }
        }
    }

    match valid_shifts.len() {
        1 => {
            let k = valid_shifts[0];
            Ok([k, (k + 1) % 4, (k + 2) % 4, (k + 3) % 4])
        }
        0 => {
            // Check if any edge is predominantly horizontal (|dy| <= tan(35 deg) * |dx|)
            // and orthogonal edge is vertical, indicating a landscape feed (90 or 270 deg)
            let mut landscape_ar = None;
            for i in 0..4 {
                let e_h = edges[i];
                let e_v = edges[(i + 1) % 4];
                if e_h.1.abs() <= MAX_UPRIGHT_EDGE_SLOPE * e_h.0.abs()
                    && e_v.0.abs() <= MAX_UPRIGHT_EDGE_SLOPE * e_v.1.abs()
                {
                    let w = 0.5 * (edge_lens[i] + edge_lens[(i + 2) % 4]);
                    let h = 0.5 * (edge_lens[(i + 1) % 4] + edge_lens[(i + 3) % 4]);
                    let ar = w / h.max(1e-6);
                    if ar > LANDSCAPE_ASPECT_RATIO_THRESHOLD {
                        landscape_ar = Some(ar);
                        break;
                    }
                }
            }

            if let Some(ar) = landscape_ar {
                Err(AlignmentError::UnsupportedOrientation {
                    detected_aspect: ar,
                })
            } else {
                Err(AlignmentError::AmbiguousCorrespondence {
                    reason: "Zero candidate edges satisfy upright slope criteria".to_string(),
                })
            }
        }
        _ => Err(AlignmentError::AmbiguousCorrespondence {
            reason: "Multiple candidate edges satisfy upright slope criteria".to_string(),
        }),
    }
}

/// Establishes correspondence between 4 detected clockwise points and custom target markers.
pub fn establish_correspondence_from_targets(
    ordered_points: &[(f64, f64); 4],
    ref_width: u32,
    ref_height: u32,
    targets: &[(&str, (f64, f64))],
) -> Result<OrderedCorrespondence, AlignmentError> {
    if targets.len() != 4 {
        return Err(AlignmentError::InvalidTemplateRegistration(format!(
            "Expected exactly 4 target markers, found {}",
            targets.len()
        )));
    }

    let order = find_upright_corner_order(ordered_points)?;

    // Look up target coordinates for TL, TR, BR, BL
    let find_target = |id: &str| -> Result<(f64, f64), AlignmentError> {
        targets
            .iter()
            .find(|(name, _)| *name == id)
            .map(|(_, norm_pt)| {
                // Continuous pixel center formula: u = M_x * W_ref - 0.5, v = M_y * H_ref - 0.5
                (
                    norm_pt.0 * ref_width as f64 - 0.5,
                    norm_pt.1 * ref_height as f64 - 0.5,
                )
            })
            .ok_or_else(|| {
                AlignmentError::InvalidTemplateRegistration(format!(
                    "Missing expected target marker '{}'",
                    id
                ))
            })
    };

    let dst_tl = find_target(CanonicalCorner::TopLeft.id())?;
    let dst_tr = find_target(CanonicalCorner::TopRight.id())?;
    let dst_br = find_target(CanonicalCorner::BottomRight.id())?;
    let dst_bl = find_target(CanonicalCorner::BottomLeft.id())?;

    let pairs = [
        (
            ordered_points[order[0]],
            CanonicalCorner::TopLeft.id().to_string(),
            dst_tl,
        ),
        (
            ordered_points[order[1]],
            CanonicalCorner::TopRight.id().to_string(),
            dst_tr,
        ),
        (
            ordered_points[order[2]],
            CanonicalCorner::BottomRight.id().to_string(),
            dst_br,
        ),
        (
            ordered_points[order[3]],
            CanonicalCorner::BottomLeft.id().to_string(),
            dst_bl,
        ),
    ];

    Ok(OrderedCorrespondence {
        pairs,
        orientation: OrientationResolution::UprightPresumed,
    })
}

/// Establishes correspondence between 4 detected clockwise points and template fiducials.
pub fn establish_correspondence(
    ordered_points: &[(f64, f64); 4],
    template: &Template,
) -> Result<OrderedCorrespondence, AlignmentError> {
    let targets: Vec<(&str, (f64, f64))> = template
        .registration
        .markers
        .iter()
        .map(|m| (m.id.as_str(), (m.center.x, m.center.y)))
        .collect();

    establish_correspondence_from_targets(
        ordered_points,
        template.page.reference_width,
        template.page.reference_height,
        &targets,
    )
}
