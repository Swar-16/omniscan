//! Bubble sampling, multi-feature extraction, and boundary-immune background estimation.
//!
//! Milestone M4 Phase 4B: Extracts optical contrast, binary foreground density, interior
//! luminance variance, 4-quadrant topological symmetry, and optical centroid shift from the
//! canonical rectified sheet image using Phase 4A resolved geometries.
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this module
//! is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::imaging::buffer::{BinaryImage, GrayImage};
use crate::layout::QuestionType;
use crate::recognition::error::{RecognitionError, Result};
use crate::recognition::geometry::{
    BoundaryContainment, ResolvedBubbleGeometry, ResolvedSheetGeometry,
};

/// Reliability status of local paper background reflectance estimation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundStatus {
    /// Local annulus passed quality checks (sufficient samples and low variance) and was trimmed.
    LocalClean,
    /// Local annulus was clipped or contaminated; fell back to section-level paper baseline.
    SectionFallback,
    /// Background could not be determined reliably (no clean local annulus and no section baseline).
    Unreliable,
}

/// Measurement validity and boundary status for a single bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementStatus {
    /// Bubble geometry is safe and measurement succeeded with high reliability.
    Valid,
    /// Annulus is clipped by raster edge, but background was reliably measured or recovered.
    AnnulusClippedRecovered,
    /// Background is unreliable (corrupted, high variance, or clipped without clean section baseline).
    UnreliableBackground,
    /// Bubble interior is clipped by raster boundary; mark cannot be measured reliably.
    InteriorClipped,
    /// Sampling resolution is insufficient (interior area or radius too small).
    InsufficientResolution,
}

/// Extracted raw optical, binary, and topological features for a single bubble.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BubbleFeatures {
    /// Option label (e.g. "A").
    pub label: String,
    /// Mean 8-bit luminance inside eroded interior region `[0.0, 255.0]`.
    pub interior_mean: f64,
    /// Estimated 8-bit background paper reflectance `[0.0, 255.0]`.
    pub background_mean: f64,
    /// Status of the background measurement.
    pub background_status: BackgroundStatus,
    /// Absolute optical contrast: `background_mean - interior_mean`.
    /// Positive values indicate darker markings relative to background.
    pub optical_contrast: f64,
    /// Relative optical contrast fill ratio in `[0.0, 1.0]`: `1.0 - (interior / background)`.
    pub contrast_fill_ratio: f64,
    /// Binarized dark pixel fill ratio in `[0.0, 1.0]` (fraction of pixels == 0).
    pub binary_fill_ratio: f64,
    /// Population variance of interior luminance.
    pub interior_variance: f64,
    /// 4-quadrant topological symmetry: `min(F_Qk) / max(F_Qk)`.
    /// `None` if maximum quadrant fill is near zero (unmarked bubble).
    pub quadrant_symmetry: Option<f64>,
    /// Optical centroid offset from geometric center in pixels.
    /// `None` if interior darkening contrast is insufficient to determine a meaningful centroid.
    pub centroid_shift_px: Option<f64>,
    /// Composite fill metric combining continuous optical contrast and binary fill ratio:
    /// `w_c * contrast_fill_ratio + w_b * binary_fill_ratio`.
    pub composite_fill: f64,
    /// Number of valid pixels sampled inside the interior region.
    pub interior_sample_count: usize,
    /// Number of valid clean pixels sampled in the background annulus.
    pub background_sample_count: usize,
}

/// Complete measurement record for an individual bubble option.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BubbleMeasurement {
    /// Option label (e.g. "A").
    pub label: String,
    /// Measurement quality and validity status.
    pub status: MeasurementStatus,
    /// Extracted features. Present if interior is measurable (i.e. not `InteriorClipped`).
    pub features: Option<BubbleFeatures>,
    /// Diagnostic warning message if measurement quality was degraded or invalid.
    pub warning: Option<String>,
}

impl BubbleMeasurement {
    /// Whether this bubble's measurement is valid for downstream classification.
    #[inline]
    pub fn is_valid(&self) -> bool {
        matches!(
            self.status,
            MeasurementStatus::Valid | MeasurementStatus::AnnulusClippedRecovered
        )
    }

    /// Access the extracted features if available.
    #[inline]
    pub fn features(&self) -> Option<&BubbleFeatures> {
        self.features.as_ref()
    }
}

/// Measurement results for all options belonging to a single question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionMeasurement {
    pub question_id: String,
    pub question_number: u32,
    pub question_type: QuestionType,
    pub section_id: String,
    pub options: Vec<BubbleMeasurement>,
}

impl QuestionMeasurement {
    /// Retrieves a bubble measurement by its option label (e.g. "A").
    pub fn get_option(&self, label: &str) -> Option<&BubbleMeasurement> {
        self.options.iter().find(|o| o.label == label)
    }

    /// Whether all options in this question produced valid, reliable measurements.
    pub fn is_valid(&self) -> bool {
        self.options.iter().all(|o| o.is_valid())
    }
}

/// Measurement results for a single candidate ID digit column (10 digit options).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DigitColumnMeasurement {
    pub column_index: usize,
    pub options: Vec<BubbleMeasurement>,
}

impl DigitColumnMeasurement {
    /// Retrieves a bubble measurement by its digit value (0..=9).
    pub fn get_digit(&self, digit: u8) -> Option<&BubbleMeasurement> {
        let label = digit.to_string();
        self.options.iter().find(|o| o.label == label)
    }

    /// Whether all digit options in this column produced valid measurements.
    pub fn is_valid(&self) -> bool {
        self.options.iter().all(|o| o.is_valid())
    }
}

/// Complete measurement container for the candidate ID grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateIdMeasurement {
    pub id: String,
    pub columns: Vec<DigitColumnMeasurement>,
}

impl CandidateIdMeasurement {
    /// Total number of digit columns.
    #[inline]
    pub fn column_count(&self) -> usize {
        self.columns.len()
    }

    /// Total number of bubble measurements.
    #[inline]
    pub fn total_bubbles(&self) -> usize {
        self.columns.iter().map(|c| c.options.len()).sum()
    }

    /// Retrieves column measurements by column index.
    pub fn get_column(&self, column_index: usize) -> Option<&DigitColumnMeasurement> {
        self.columns.iter().find(|c| c.column_index == column_index)
    }

    /// Iterates over all bubble measurements in the candidate ID grid.
    pub fn all_bubbles(&self) -> impl Iterator<Item = (usize, &BubbleMeasurement)> {
        self.columns
            .iter()
            .flat_map(|col| col.options.iter().map(move |b| (col.column_index, b)))
    }

    /// Whether all bubbles in the grid have valid measurements.
    pub fn is_valid(&self) -> bool {
        self.columns.iter().all(|c| c.is_valid())
    }
}

/// Complete sheet-level measurement container encompassing questions and optional candidate ID grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetMeasurement {
    pub template_id: String,
    #[serde(default)]
    pub candidate_id: Option<CandidateIdMeasurement>,
    pub questions: Vec<QuestionMeasurement>,
}

impl SheetMeasurement {
    /// Total number of assessment questions.
    #[inline]
    pub fn total_questions(&self) -> usize {
        self.questions.len()
    }

    /// Total number of individual option bubbles across all questions.
    #[inline]
    pub fn total_bubbles(&self) -> usize {
        self.questions.iter().map(|q| q.options.len()).sum()
    }

    /// Total number of candidate ID bubble measurements, if present.
    #[inline]
    pub fn total_candidate_bubbles(&self) -> usize {
        self.candidate_id.as_ref().map_or(0, |c| c.total_bubbles())
    }

    /// Retrieves question measurements by `question_id`.
    pub fn get_question(&self, question_id: &str) -> Option<&QuestionMeasurement> {
        self.questions.iter().find(|q| q.question_id == question_id)
    }

    /// Retrieves an individual option bubble measurement by question ID and option label.
    pub fn get_bubble(&self, question_id: &str, label: &str) -> Option<&BubbleMeasurement> {
        self.get_question(question_id)?.get_option(label)
    }

    /// Iterates over all bubbles yielding `(question_id, bubble_measurement)`.
    pub fn all_bubbles(&self) -> impl Iterator<Item = (&str, &BubbleMeasurement)> {
        self.questions
            .iter()
            .flat_map(|q| q.options.iter().map(move |b| (q.question_id.as_str(), b)))
    }

    /// Whether every bubble across questions and candidate ID grid has a valid measurement.
    pub fn is_valid(&self) -> bool {
        self.questions.iter().all(|q| q.is_valid())
            && self.candidate_id.as_ref().is_none_or(|c| c.is_valid())
    }
}

/// Configuration parameters for concentric sampling, background estimation, and feature extraction.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SamplingConfig {
    /// Weight assigned to optical contrast fill ratio in composite fill (default: 0.60).
    pub contrast_weight: f64,
    /// Weight assigned to binary fill ratio in composite fill (default: 0.40).
    pub binary_weight: f64,
    /// Minimum acceptable clean background pixel count (default: 20).
    pub min_background_samples: usize,
    /// Maximum permitted background standard deviation before flagging high variance (default: 25.0).
    pub max_background_std_dev: f64,
    /// Fraction of lowest intensity background samples discarded during lower-tail trimming (default: 0.30).
    pub background_trim_percentile: f64,
    /// Dimensionless normalized distance threshold `mu` below which candidate pixels are masked
    /// by neighboring bubbles (default: 1.60, corresponding to the outer sampling boundary `beta_out`).
    pub neighbor_exclusion_factor: f64,
    /// Minimum average darkening per pixel required to compute a meaningful optical centroid (default: 5.0).
    pub min_centroid_contrast: f64,
}

impl Default for SamplingConfig {
    fn default() -> Self {
        Self {
            contrast_weight: 0.60,
            binary_weight: 0.40,
            min_background_samples: 20,
            max_background_std_dev: 25.0,
            background_trim_percentile: 0.30,
            neighbor_exclusion_factor: 1.60,
            min_centroid_contrast: 5.0,
        }
    }
}

impl SamplingConfig {
    /// Validates configuration parameters against finite numbers and valid domain ranges.
    pub fn validate(&self) -> Result<()> {
        if !self.contrast_weight.is_finite()
            || !self.binary_weight.is_finite()
            || self.contrast_weight < 0.0
            || self.binary_weight < 0.0
            || (self.contrast_weight + self.binary_weight) <= 0.0
        {
            return Err(RecognitionError::InvalidConfig(format!(
                "Composite weights must be finite, non-negative, with sum > 0: contrast={}, binary={}",
                self.contrast_weight, self.binary_weight
            )));
        }
        if self.min_background_samples < 1 {
            return Err(RecognitionError::InvalidConfig(
                "min_background_samples must be at least 1".to_string(),
            ));
        }
        if !self.max_background_std_dev.is_finite() || self.max_background_std_dev <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "max_background_std_dev must be a finite float > 0.0, found {:.2}",
                self.max_background_std_dev
            )));
        }
        if !self.background_trim_percentile.is_finite()
            || self.background_trim_percentile < 0.0
            || self.background_trim_percentile >= 0.90
        {
            return Err(RecognitionError::InvalidConfig(format!(
                "background_trim_percentile must be a finite float in [0.0, 0.90), found {:.2}",
                self.background_trim_percentile
            )));
        }
        if !self.neighbor_exclusion_factor.is_finite() || self.neighbor_exclusion_factor <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "neighbor_exclusion_factor must be a finite float > 0.0, found {:.2}",
                self.neighbor_exclusion_factor
            )));
        }
        if !self.min_centroid_contrast.is_finite() || self.min_centroid_contrast <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "min_centroid_contrast must be a finite float > 0.0, found {:.2}",
                self.min_centroid_contrast
            )));
        }
        Ok(())
    }
}

/// Measures an individual option bubble using canonical grayscale and binary raster buffers.
///
/// Implements concentric interior/deadband/background sampling, geometric neighbor masking,
/// lower-tail background trimming, same-section baseline fallback, and multi-feature calculation.
pub fn measure_bubble(
    bubble: &ResolvedBubbleGeometry,
    gray_image: &GrayImage,
    binary_image: &BinaryImage,
    neighbor_bubbles: &[&ResolvedBubbleGeometry],
    section_baseline: Option<f64>,
    config: &SamplingConfig,
) -> Result<BubbleMeasurement> {
    config.validate()?;

    // 1. Dimensional sanity check
    if gray_image.width() != binary_image.width() || gray_image.height() != binary_image.height() {
        return Err(RecognitionError::ImageDimensionsMismatch {
            expected_w: gray_image.width(),
            expected_h: gray_image.height(),
            actual_w: binary_image.width(),
            actual_h: binary_image.height(),
        });
    }

    // 2. Immediate check for InteriorClipped geometry
    if bubble.containment == BoundaryContainment::InteriorClipped {
        return Ok(BubbleMeasurement {
            label: bubble.label.clone(),
            status: MeasurementStatus::InteriorClipped,
            features: None,
            warning: Some("Bubble interior sampling zone is clipped by sheet boundary".to_string()),
        });
    }

    let w = gray_image.width();
    let h = gray_image.height();

    // 3. Filter candidate neighbor bubbles whose bounding box overlaps the current bubble's box
    let active_neighbors: Vec<&ResolvedBubbleGeometry> = neighbor_bubbles
        .iter()
        .copied()
        .filter(|n| {
            !std::ptr::eq(*n, bubble)
                && ((n.center.x - bubble.center.x).abs() > 1e-6
                    || (n.center.y - bubble.center.y).abs() > 1e-6)
                && n.bounding_box.overlaps(&bubble.bounding_box)
        })
        .collect();

    // 4. Pixel accumulation across sampling zones
    let mut interior_pixels: Vec<(u32, u32, u8, u8)> = Vec::new();
    let mut bg_samples: Vec<u8> = Vec::new();

    let bbox = &bubble.bounding_box;
    let u_min = bbox.u_min.min(w.saturating_sub(1));
    let u_max = bbox.u_max.min(w.saturating_sub(1));
    let v_min = bbox.v_min.min(h.saturating_sub(1));
    let v_max = bbox.v_max.min(h.saturating_sub(1));

    for v in v_min..=v_max {
        for u in u_min..=u_max {
            if bubble.is_interior(u, v) {
                if let (Some(g), Some(b)) =
                    (gray_image.get_pixel(u, v), binary_image.get_pixel(u, v))
                {
                    interior_pixels.push((u, v, g, b));
                }
            } else if bubble.is_background(u, v) {
                // Check geometric neighbor bubble masking
                let mut masked = false;
                for n in &active_neighbors {
                    if n.bounding_box.contains(u, v)
                        && n.normalized_distance(u, v) <= config.neighbor_exclusion_factor
                    {
                        masked = true;
                        break;
                    }
                }
                if !masked {
                    if let Some(g) = gray_image.get_pixel(u, v) {
                        bg_samples.push(g);
                    }
                }
            }
        }
    }

    // 5. Handle empty or insufficient interior pixels
    let interior_sample_count = interior_pixels.len();
    if interior_sample_count == 0 {
        return Ok(BubbleMeasurement {
            label: bubble.label.clone(),
            status: MeasurementStatus::InteriorClipped,
            features: None,
            warning: Some("Interior sampling zone contains zero sampled pixels".to_string()),
        });
    }

    // 6. Interior Grayscale Luminance & Variance
    let interior_sum: f64 = interior_pixels.iter().map(|(_, _, g, _)| *g as f64).sum();
    let interior_mean = interior_sum / (interior_sample_count as f64);

    let interior_variance = interior_pixels
        .iter()
        .map(|(_, _, g, _)| {
            let diff = (*g as f64) - interior_mean;
            diff * diff
        })
        .sum::<f64>()
        / (interior_sample_count as f64);

    // 7. Binary Fill Ratio (0 = foreground ink, 255 = background paper)
    let foreground_count = interior_pixels
        .iter()
        .filter(|(_, _, _, b)| *b == 0)
        .count();
    let binary_fill_ratio = (foreground_count as f64) / (interior_sample_count as f64);

    // 8. 4-Quadrant Topological Symmetry
    let (u_c, v_c) = (bubble.center.x, bubble.center.y);
    let mut q_total = [0usize; 4];
    let mut q_dark = [0usize; 4];

    for &(u, v, _, b) in &interior_pixels {
        let dx = (u as f64) - u_c;
        let dy = (v as f64) - v_c;
        let q_idx = match (dx >= 0.0, dy <= 0.0) {
            (true, true) => 0,   // Q1: top-right
            (false, true) => 1,  // Q2: top-left
            (false, false) => 2, // Q3: bottom-left
            (true, false) => 3,  // Q4: bottom-right
        };
        q_total[q_idx] += 1;
        if b == 0 {
            q_dark[q_idx] += 1;
        }
    }

    let q_fills: [f64; 4] = [
        if q_total[0] > 0 {
            q_dark[0] as f64 / q_total[0] as f64
        } else {
            0.0
        },
        if q_total[1] > 0 {
            q_dark[1] as f64 / q_total[1] as f64
        } else {
            0.0
        },
        if q_total[2] > 0 {
            q_dark[2] as f64 / q_total[2] as f64
        } else {
            0.0
        },
        if q_total[3] > 0 {
            q_dark[3] as f64 / q_total[3] as f64
        } else {
            0.0
        },
    ];

    let max_q = q_fills.iter().copied().fold(0.0, f64::max);
    let min_q = q_fills.iter().copied().fold(1.0, f64::min);
    let quadrant_symmetry = if max_q < 1e-4 {
        None
    } else {
        Some((min_q / max_q).clamp(0.0, 1.0))
    };

    // 9. Background Reflectance Estimation & Reliability Gate
    let expected_bg_area = bubble.shape_geometry.background_area_px();
    let min_required_bg = config
        .min_background_samples
        .max((0.25 * expected_bg_area).floor() as usize);
    let background_sample_count = bg_samples.len();

    let bg_mean: f64;
    let bg_status: BackgroundStatus;

    if background_sample_count >= min_required_bg {
        bg_samples.sort_unstable();
        // Lower-tail trimming: discard the lowest 30% of samples (dark ink lines, borders)
        let trim_count =
            ((background_sample_count as f64) * config.background_trim_percentile).round() as usize;
        let surviving = &bg_samples[trim_count..];

        if surviving.is_empty() {
            bg_mean = 255.0;
            bg_status = BackgroundStatus::Unreliable;
        } else {
            let surv_sum: f64 = surviving.iter().map(|&x| x as f64).sum();
            let surv_mean = surv_sum / (surviving.len() as f64);
            let surv_var: f64 = surviving
                .iter()
                .map(|&x| {
                    let diff = (x as f64) - surv_mean;
                    diff * diff
                })
                .sum::<f64>()
                / (surviving.len() as f64);
            let surv_std = surv_var.sqrt();

            if surv_std <= config.max_background_std_dev {
                bg_mean = surv_mean;
                bg_status = BackgroundStatus::LocalClean;
            } else if let Some(base) = section_baseline {
                bg_mean = base;
                bg_status = BackgroundStatus::SectionFallback;
            } else {
                bg_mean = surv_mean;
                bg_status = BackgroundStatus::Unreliable;
            }
        }
    } else if let Some(base) = section_baseline {
        bg_mean = base;
        bg_status = BackgroundStatus::SectionFallback;
    } else {
        bg_mean = if bg_samples.is_empty() {
            255.0
        } else {
            bg_samples.iter().map(|&x| x as f64).sum::<f64>() / (bg_samples.len() as f64)
        };
        bg_status = BackgroundStatus::Unreliable;
    }

    // 10. Optical Centroid Shift
    let mut total_w = 0.0;
    let mut sum_wu = 0.0;
    let mut sum_wv = 0.0;

    for &(u, v, g, _) in &interior_pixels {
        let w = (bg_mean - (g as f64)).max(0.0);
        total_w += w;
        sum_wu += w * (u as f64);
        sum_wv += w * (v as f64);
    }

    let mean_darkening = total_w / (interior_sample_count as f64);
    let centroid_shift_px = if total_w < 1e-6 || mean_darkening < config.min_centroid_contrast {
        None
    } else {
        let cu = sum_wu / total_w;
        let cv = sum_wv / total_w;
        let dist = ((cu - u_c).powi(2) + (cv - v_c).powi(2)).sqrt();
        Some(dist)
    };

    // 11. Optical Contrast & Composite Fill
    let optical_contrast = bg_mean - interior_mean;
    let contrast_fill_ratio = (1.0 - (interior_mean / bg_mean.max(1.0))).clamp(0.0, 1.0);
    let total_weight = config.contrast_weight + config.binary_weight;
    let composite_fill = if total_weight > 0.0 {
        ((config.contrast_weight * contrast_fill_ratio)
            + (config.binary_weight * binary_fill_ratio))
            / total_weight
    } else {
        0.0
    };

    // 12. Determine Final Measurement Status
    let status = match (bubble.containment, bg_status) {
        (BoundaryContainment::InteriorClipped, _) => MeasurementStatus::InteriorClipped,
        (_, BackgroundStatus::Unreliable) => MeasurementStatus::UnreliableBackground,
        (BoundaryContainment::AnnulusClipped, _) => MeasurementStatus::AnnulusClippedRecovered,
        (BoundaryContainment::Safe, _) => MeasurementStatus::Valid,
    };

    let warning = match status {
        MeasurementStatus::Valid => None,
        MeasurementStatus::AnnulusClippedRecovered => {
            Some("Background annulus is partially clipped by sheet boundary; background recovered successfully".to_string())
        }
        MeasurementStatus::UnreliableBackground => {
            Some("Background reflectance is unreliable due to contamination or clipping".to_string())
        }
        MeasurementStatus::InteriorClipped => {
            Some("Interior sampling region is clipped by sheet boundary".to_string())
        }
        MeasurementStatus::InsufficientResolution => {
            Some("Sampling resolution is insufficient".to_string())
        }
    };

    let features = BubbleFeatures {
        label: bubble.label.clone(),
        interior_mean,
        background_mean: bg_mean,
        background_status: bg_status,
        optical_contrast,
        contrast_fill_ratio,
        binary_fill_ratio,
        interior_variance,
        quadrant_symmetry,
        centroid_shift_px,
        composite_fill,
        interior_sample_count,
        background_sample_count,
    };

    Ok(BubbleMeasurement {
        label: bubble.label.clone(),
        status,
        features: Some(features),
        warning,
    })
}

/// Helper to estimate the clean paper baseline for a section.
///
/// Collects local clean background means from all options in the section and returns
/// the median value. Returns `None` if no clean local background is available.
pub fn estimate_section_background(
    bubbles: &[&ResolvedBubbleGeometry],
    gray_image: &GrayImage,
    all_bubbles: &[&ResolvedBubbleGeometry],
    config: &SamplingConfig,
) -> Option<f64> {
    let mut clean_means: Vec<f64> = Vec::new();

    let w = gray_image.width();
    let h = gray_image.height();

    for b in bubbles {
        if b.containment == BoundaryContainment::InteriorClipped {
            continue;
        }

        let bbox = &b.bounding_box;
        let u_min = bbox.u_min.min(w.saturating_sub(1));
        let u_max = bbox.u_max.min(w.saturating_sub(1));
        let v_min = bbox.v_min.min(h.saturating_sub(1));
        let v_max = bbox.v_max.min(h.saturating_sub(1));

        let active_neighbors: Vec<&ResolvedBubbleGeometry> = all_bubbles
            .iter()
            .copied()
            .filter(|n| {
                !std::ptr::eq(*n, *b)
                    && ((n.center.x - b.center.x).abs() > 1e-6
                        || (n.center.y - b.center.y).abs() > 1e-6)
                    && n.bounding_box.overlaps(&b.bounding_box)
            })
            .collect();

        let mut bg_samples: Vec<u8> = Vec::new();
        for v in v_min..=v_max {
            for u in u_min..=u_max {
                if b.is_background(u, v) {
                    let mut masked = false;
                    for n in &active_neighbors {
                        if n.bounding_box.contains(u, v)
                            && n.normalized_distance(u, v) <= config.neighbor_exclusion_factor
                        {
                            masked = true;
                            break;
                        }
                    }
                    if !masked {
                        if let Some(g) = gray_image.get_pixel(u, v) {
                            bg_samples.push(g);
                        }
                    }
                }
            }
        }

        let expected_bg_area = b.shape_geometry.background_area_px();
        let min_required_bg = config
            .min_background_samples
            .max((0.25 * expected_bg_area).floor() as usize);

        if bg_samples.len() >= min_required_bg {
            bg_samples.sort_unstable();
            let trim_count =
                ((bg_samples.len() as f64) * config.background_trim_percentile).round() as usize;
            let surviving = &bg_samples[trim_count..];
            if !surviving.is_empty() {
                let mean =
                    surviving.iter().map(|&x| x as f64).sum::<f64>() / (surviving.len() as f64);
                let var = surviving
                    .iter()
                    .map(|&x| {
                        let d = (x as f64) - mean;
                        d * d
                    })
                    .sum::<f64>()
                    / (surviving.len() as f64);
                let std = var.sqrt();
                if std <= config.max_background_std_dev {
                    clean_means.push(mean);
                }
            }
        }
    }

    if clean_means.is_empty() {
        None
    } else {
        clean_means.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = clean_means[clean_means.len() / 2];
        Some(median)
    }
}

/// Helper to estimate the clean paper baseline for the candidate ID grid.
///
/// Collects local clean background means from unclipped options in the candidate grid and
/// returns the median value if at least 3 eligible clean bubbles exist. Returns `None` if
/// fewer than 3 clean bubbles are available (zero unsafe global page fallback).
pub fn estimate_candidate_section_baseline(
    candidate_bubbles: &[&ResolvedBubbleGeometry],
    all_bubbles: &[&ResolvedBubbleGeometry],
    gray_image: &GrayImage,
    config: &SamplingConfig,
) -> Option<f64> {
    let mut clean_means: Vec<f64> = Vec::new();

    let w = gray_image.width();
    let h = gray_image.height();

    for b in candidate_bubbles {
        // Exclude clipped bubbles from baseline eligibility
        if b.containment == BoundaryContainment::InteriorClipped
            || b.containment == BoundaryContainment::AnnulusClipped
        {
            continue;
        }

        let bbox = &b.bounding_box;
        let u_min = bbox.u_min.min(w.saturating_sub(1));
        let u_max = bbox.u_max.min(w.saturating_sub(1));
        let v_min = bbox.v_min.min(h.saturating_sub(1));
        let v_max = bbox.v_max.min(h.saturating_sub(1));

        let active_neighbors: Vec<&ResolvedBubbleGeometry> = all_bubbles
            .iter()
            .copied()
            .filter(|n| {
                !std::ptr::eq(*n, *b)
                    && ((n.center.x - b.center.x).abs() > 1e-6
                        || (n.center.y - b.center.y).abs() > 1e-6)
                    && n.bounding_box.overlaps(&b.bounding_box)
            })
            .collect();

        let mut bg_samples: Vec<u8> = Vec::new();
        for v in v_min..=v_max {
            for u in u_min..=u_max {
                if b.is_background(u, v) {
                    let mut masked = false;
                    for n in &active_neighbors {
                        if n.bounding_box.contains(u, v)
                            && n.normalized_distance(u, v) <= config.neighbor_exclusion_factor
                        {
                            masked = true;
                            break;
                        }
                    }
                    if !masked {
                        if let Some(g) = gray_image.get_pixel(u, v) {
                            bg_samples.push(g);
                        }
                    }
                }
            }
        }

        let expected_bg_area = b.shape_geometry.background_area_px();
        let min_required_bg = config
            .min_background_samples
            .max((0.25 * expected_bg_area).floor() as usize);

        if bg_samples.len() >= min_required_bg {
            bg_samples.sort_unstable();
            let trim_count =
                ((bg_samples.len() as f64) * config.background_trim_percentile).round() as usize;
            let surviving = &bg_samples[trim_count..];
            if !surviving.is_empty() {
                let mean =
                    surviving.iter().map(|&x| x as f64).sum::<f64>() / (surviving.len() as f64);
                let var = surviving
                    .iter()
                    .map(|&x| {
                        let d = (x as f64) - mean;
                        d * d
                    })
                    .sum::<f64>()
                    / (surviving.len() as f64);
                let std = var.sqrt();
                if std <= config.max_background_std_dev {
                    clean_means.push(mean);
                }
            }
        }
    }

    // Require at least 3 eligible clean bubbles across candidate grid
    if clean_means.len() < 3 {
        None
    } else {
        clean_means.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = clean_means[clean_means.len() / 2];
        Some(median)
    }
}

/// Measures all bubbles across all questions in a resolved sheet with default configuration.
pub fn measure_sheet(
    sheet_geometry: &ResolvedSheetGeometry,
    gray_image: &GrayImage,
    binary_image: &BinaryImage,
) -> Result<SheetMeasurement> {
    measure_sheet_with_config(
        sheet_geometry,
        gray_image,
        binary_image,
        &SamplingConfig::default(),
    )
}

/// Measures all bubbles across all questions in a resolved sheet with custom sampling configuration.
pub fn measure_sheet_with_config(
    sheet_geometry: &ResolvedSheetGeometry,
    gray_image: &GrayImage,
    binary_image: &BinaryImage,
    config: &SamplingConfig,
) -> Result<SheetMeasurement> {
    config.validate()?;

    // 1. Validate image raster dimensions against geometry
    let (exp_w, exp_h) = sheet_geometry.canonical_dimensions;
    if gray_image.width() != exp_w
        || gray_image.height() != exp_h
        || binary_image.width() != exp_w
        || binary_image.height() != exp_h
    {
        return Err(RecognitionError::ImageDimensionsMismatch {
            expected_w: exp_w,
            expected_h: exp_h,
            actual_w: gray_image.width(),
            actual_h: gray_image.height(),
        });
    }

    // 2. Pre-collect all bubbles for neighborhood query (questions + candidate ID)
    let mut all_bubbles: Vec<&ResolvedBubbleGeometry> = sheet_geometry
        .questions
        .iter()
        .flat_map(|q| q.options.iter())
        .collect();
    if let Some(ref cid) = sheet_geometry.candidate_id {
        all_bubbles.extend(cid.all_bubbles());
    }

    // 3. Group questions by section and estimate section baselines
    let mut section_bubbles: HashMap<&str, Vec<&ResolvedBubbleGeometry>> = HashMap::new();
    for q in &sheet_geometry.questions {
        let entry = section_bubbles.entry(q.section_id.as_str()).or_default();
        for opt in &q.options {
            entry.push(opt);
        }
    }

    let mut section_baselines: HashMap<&str, Option<f64>> = HashMap::new();
    for (sec_id, bubbles) in &section_bubbles {
        let baseline = estimate_section_background(bubbles, gray_image, &all_bubbles, config);
        section_baselines.insert(sec_id, baseline);
    }

    // 4. Measure candidate ID bubbles if candidate grid is present
    let candidate_measurement = match &sheet_geometry.candidate_id {
        Some(cid_geom) => {
            let cid_bubbles: Vec<&ResolvedBubbleGeometry> = cid_geom.all_bubbles().collect();
            let candidate_baseline =
                estimate_candidate_section_baseline(&cid_bubbles, &all_bubbles, gray_image, config);

            let mut column_measurements = Vec::with_capacity(cid_geom.columns.len());
            for col in &cid_geom.columns {
                let mut option_measurements = Vec::with_capacity(col.digits.len());
                for digit in &col.digits {
                    let measurement = measure_bubble(
                        &digit.geometry,
                        gray_image,
                        binary_image,
                        &all_bubbles,
                        candidate_baseline,
                        config,
                    )?;
                    option_measurements.push(measurement);
                }
                column_measurements.push(DigitColumnMeasurement {
                    column_index: col.column_index,
                    options: option_measurements,
                });
            }

            Some(CandidateIdMeasurement {
                id: cid_geom.id.clone(),
                columns: column_measurements,
            })
        }
        None => None,
    };

    // 5. Measure each question and its options deterministically
    let mut question_measurements = Vec::with_capacity(sheet_geometry.questions.len());

    for q in &sheet_geometry.questions {
        let baseline = section_baselines
            .get(q.section_id.as_str())
            .copied()
            .flatten();

        let mut option_measurements = Vec::with_capacity(q.options.len());
        for opt in &q.options {
            let measurement = measure_bubble(
                opt,
                gray_image,
                binary_image,
                &all_bubbles,
                baseline,
                config,
            )?;
            option_measurements.push(measurement);
        }

        question_measurements.push(QuestionMeasurement {
            question_id: q.question_id.clone(),
            question_number: q.question_number,
            question_type: q.question_type,
            section_id: q.section_id.clone(),
            options: option_measurements,
        });
    }

    Ok(SheetMeasurement {
        template_id: sheet_geometry.template_id.clone(),
        candidate_id: candidate_measurement,
        questions: question_measurements,
    })
}
