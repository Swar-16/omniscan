//! Bubble classification, dual-threshold hysteresis models, and quality gating.
//!
//! Milestone M4 Phase 4C: Classifies individual option bubble measurements into discrete
//! [`ClassificationState`] values ([`ClassificationState::Blank`], [`ClassificationState::Filled`],
//! or [`ClassificationState::Uncertain`]) based on frozen dual-threshold hysteresis, background
//! reliability gating, interior variance gating, quadrant symmetry gating, evidence disparity
//! checks, and option winning margins.
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this module
//! is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

use serde::{Deserialize, Serialize};

use crate::recognition::error::{RecognitionError, Result};
use crate::recognition::sampling::{
    BackgroundStatus, BubbleMeasurement, MeasurementStatus, QuestionMeasurement, SheetMeasurement,
};

/// Discrete classification state of an individual option bubble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationState {
    /// Bubble is clean and unmarked.
    Blank,
    /// Mark clearly exceeds fill criteria and satisfies topological uniformity.
    Filled,
    /// Mark falls in uncertain hysteresis deadband, exhibits high spatial variance or asymmetry,
    /// has contradictory measurements, or suffers from invalid geometry/background.
    Uncertain,
}

impl ClassificationState {
    /// Whether this state represents an unmarked bubble.
    #[inline]
    pub fn is_blank(&self) -> bool {
        matches!(self, Self::Blank)
    }

    /// Whether this state represents a positively filled mark.
    #[inline]
    pub fn is_filled(&self) -> bool {
        matches!(self, Self::Filled)
    }

    /// Whether this state represents an ambiguous or uncertain mark requiring review.
    #[inline]
    pub fn is_uncertain(&self) -> bool {
        matches!(self, Self::Uncertain)
    }
}

/// Explicit, auditable reason for a bubble's classification decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationReason {
    /// Bubble composite fill is below blank threshold with low variance and clean background.
    ClearBlank,
    /// Bubble composite fill is at or above filled threshold with low variance and good symmetry.
    ClearFilled,
    /// Composite fill falls within intermediate hysteresis deadband (blank_threshold, filled_threshold).
    MarginalFill,
    /// High interior luminance variance indicates smudge, stain, or incomplete erasure.
    HighInteriorVariance,
    /// Asymmetric fill distribution suggests cross-out, checkmark, or stray mark.
    AsymmetricMark,
    /// Optical contrast and binary foreground fill contradict each other.
    ConflictingEvidence,
    /// Background paper baseline is unreliable or missing.
    UnreliableBackground,
    /// Bubble interior sampling region is clipped by the image boundary.
    InteriorClipped,
    /// Sampling resolution is below minimum pixel area or radius requirements.
    InsufficientResolution,
    /// Feature payload is missing from the measurement record.
    MissingFeatures,
    /// Candidate bubble fill is ambiguous due to insufficient margin against competing options.
    InsufficientMargin,
}

impl ClassificationReason {
    /// Human-readable explanation of this classification reason.
    pub fn description(&self) -> &'static str {
        match self {
            Self::ClearBlank => "Bubble fill is below blank threshold with low variance",
            Self::ClearFilled => {
                "Bubble fill meets or exceeds filled threshold with uniform coverage"
            }
            Self::MarginalFill => "Bubble fill lies within intermediate hysteresis deadband",
            Self::HighInteriorVariance => {
                "High interior luminance variance indicates smudge or incomplete erasure"
            }
            Self::AsymmetricMark => {
                "Asymmetric fill distribution suggests cross-out, checkmark, or stray stroke"
            }
            Self::ConflictingEvidence => {
                "Optical contrast and binary fill evidence strongly contradict each other"
            }
            Self::UnreliableBackground => {
                "Local and section paper background reflectance estimates are unreliable"
            }
            Self::InteriorClipped => "Bubble interior sampling disk is clipped by image boundary",
            Self::InsufficientResolution => {
                "Sampling resolution is below minimum pixel area or radius requirements"
            }
            Self::MissingFeatures => "Measurement record is missing required feature payload",
            Self::InsufficientMargin => {
                "Candidate fill is ambiguous due to insufficient margin against competing options"
            }
        }
    }
}

/// Fully classified option bubble with decision state, reason, confidence, and review recommendation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BubbleClassification {
    /// Option label (e.g. "A").
    pub label: String,
    /// Discrete classification state.
    pub state: ClassificationState,
    /// Auditable reason for this classification decision.
    pub reason: ClassificationReason,
    /// Decision confidence score normalized to `[0.0, 1.0]`.
    pub confidence: f64,
    /// Whether human proctor verification is recommended.
    pub review_recommended: bool,
}

impl BubbleClassification {
    /// Whether this classified bubble is blank.
    #[inline]
    pub fn is_blank(&self) -> bool {
        self.state.is_blank()
    }

    /// Whether this classified bubble is filled.
    #[inline]
    pub fn is_filled(&self) -> bool {
        self.state.is_filled()
    }

    /// Whether this classified bubble is uncertain.
    #[inline]
    pub fn is_uncertain(&self) -> bool {
        self.state.is_uncertain()
    }
}

/// Configuration parameters for bubble classification and quality gating.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClassifierConfig {
    /// Upper bound on composite fill ratio to classify as blank (default: 0.15).
    pub blank_threshold: f64,
    /// Lower bound on composite fill ratio to classify as filled (default: 0.35).
    pub filled_threshold: f64,
    /// Maximum interior luminance variance before flagging smudge or incomplete erasure (default: 650.0).
    pub max_interior_variance: f64,
    /// Minimum quadrant symmetry ratio for filled marks (default: 0.50).
    pub min_quadrant_symmetry: f64,
    /// Maximum permitted absolute disparity between contrast fill and binary fill (default: 0.40).
    pub max_evidence_disparity: f64,
    /// Minimum required difference between the top candidate and runner-up in option groups (default: 0.15).
    pub min_winning_margin: f64,
}

impl Default for ClassifierConfig {
    fn default() -> Self {
        Self {
            blank_threshold: 0.15,
            filled_threshold: 0.35,
            max_interior_variance: 650.0,
            min_quadrant_symmetry: 0.50,
            max_evidence_disparity: 0.40,
            min_winning_margin: 0.15,
        }
    }
}

impl ClassifierConfig {
    /// Validates classifier configuration parameters against finite numbers and valid domains.
    pub fn validate(&self) -> Result<()> {
        if !self.blank_threshold.is_finite()
            || !self.filled_threshold.is_finite()
            || !self.max_interior_variance.is_finite()
            || !self.min_quadrant_symmetry.is_finite()
            || !self.max_evidence_disparity.is_finite()
            || !self.min_winning_margin.is_finite()
        {
            return Err(RecognitionError::InvalidConfig(
                "ClassifierConfig parameters must all be finite numbers".to_string(),
            ));
        }
        if self.blank_threshold < 0.0 || self.blank_threshold > 1.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "blank_threshold must be in [0.0, 1.0], found {:.3}",
                self.blank_threshold
            )));
        }
        if self.filled_threshold < 0.0 || self.filled_threshold > 1.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "filled_threshold must be in [0.0, 1.0], found {:.3}",
                self.filled_threshold
            )));
        }
        if self.blank_threshold > self.filled_threshold {
            return Err(RecognitionError::InvalidConfig(format!(
                "blank_threshold ({:.3}) cannot exceed filled_threshold ({:.3})",
                self.blank_threshold, self.filled_threshold
            )));
        }
        if self.max_interior_variance <= 0.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "max_interior_variance must be > 0.0, found {:.1}",
                self.max_interior_variance
            )));
        }
        if self.min_quadrant_symmetry < 0.0 || self.min_quadrant_symmetry > 1.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "min_quadrant_symmetry must be in [0.0, 1.0], found {:.3}",
                self.min_quadrant_symmetry
            )));
        }
        if self.max_evidence_disparity < 0.0 || self.max_evidence_disparity > 1.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "max_evidence_disparity must be in [0.0, 1.0], found {:.3}",
                self.max_evidence_disparity
            )));
        }
        if self.min_winning_margin <= 0.0 || self.min_winning_margin > 1.0 {
            return Err(RecognitionError::InvalidConfig(format!(
                "min_winning_margin must be in (0.0, 1.0], found {:.3}",
                self.min_winning_margin
            )));
        }
        Ok(())
    }
}

/// Classifies an individual bubble measurement using dual-threshold hysteresis and quality gating.
///
/// # Rules & Evaluation Order
/// 1. **Measurement Validity:** If the measurement is `InteriorClipped`, `InsufficientResolution`,
///    `UnreliableBackground`, or if features are missing, the bubble is classified as `Uncertain`.
/// 2. **Background Status:** If `background_status == BackgroundStatus::Unreliable`, returns `Uncertain`.
/// 3. **Contradictory Evidence:** If `|contrast_fill_ratio - binary_fill_ratio| > max_evidence_disparity`,
///    returns `Uncertain` with [`ClassificationReason::ConflictingEvidence`].
/// 4. **Interior Variance Gate:** If `interior_variance > max_interior_variance`, returns `Uncertain`
///    with [`ClassificationReason::HighInteriorVariance`] (indicates incomplete erasure or smudge).
/// 5. **Hysteresis Decision:**
///    - `composite_fill <= blank_threshold`: Classified as [`ClassificationState::Blank`]
///      with [`ClassificationReason::ClearBlank`] and confidence `clamp(1.0 - (fill / blank_thresh), 0.0, 1.0)`.
///    - `composite_fill >= filled_threshold`: Checked against `min_quadrant_symmetry`. If symmetric,
///      classified as [`ClassificationState::Filled`] with [`ClassificationReason::ClearFilled`].
///      If asymmetric, classified as [`ClassificationState::Uncertain`] with [`ClassificationReason::AsymmetricMark`].
///    - `blank_threshold < composite_fill < filled_threshold`: Classified as
///      [`ClassificationState::Uncertain`] with [`ClassificationReason::MarginalFill`].
pub fn classify_bubble(
    measurement: &BubbleMeasurement,
    config: &ClassifierConfig,
) -> BubbleClassification {
    // 1. Measurement validity first
    match measurement.status {
        MeasurementStatus::InteriorClipped => {
            return BubbleClassification {
                label: measurement.label.clone(),
                state: ClassificationState::Uncertain,
                reason: ClassificationReason::InteriorClipped,
                confidence: 0.0,
                review_recommended: true,
            };
        }
        MeasurementStatus::InsufficientResolution => {
            return BubbleClassification {
                label: measurement.label.clone(),
                state: ClassificationState::Uncertain,
                reason: ClassificationReason::InsufficientResolution,
                confidence: 0.0,
                review_recommended: true,
            };
        }
        MeasurementStatus::UnreliableBackground => {
            return BubbleClassification {
                label: measurement.label.clone(),
                state: ClassificationState::Uncertain,
                reason: ClassificationReason::UnreliableBackground,
                confidence: 0.0,
                review_recommended: true,
            };
        }
        MeasurementStatus::Valid | MeasurementStatus::AnnulusClippedRecovered => {}
    }

    // 2. Presence of extracted features
    let features = match &measurement.features {
        Some(f) => f,
        None => {
            return BubbleClassification {
                label: measurement.label.clone(),
                state: ClassificationState::Uncertain,
                reason: ClassificationReason::MissingFeatures,
                confidence: 0.0,
                review_recommended: true,
            };
        }
    };

    // 3. Background reliability check
    if features.background_status == BackgroundStatus::Unreliable {
        return BubbleClassification {
            label: measurement.label.clone(),
            state: ClassificationState::Uncertain,
            reason: ClassificationReason::UnreliableBackground,
            confidence: 0.0,
            review_recommended: true,
        };
    }

    // 4. Conflicting optical vs binary evidence check
    let disparity = (features.contrast_fill_ratio - features.binary_fill_ratio).abs();
    if disparity > config.max_evidence_disparity {
        return BubbleClassification {
            label: measurement.label.clone(),
            state: ClassificationState::Uncertain,
            reason: ClassificationReason::ConflictingEvidence,
            confidence: 0.0,
            review_recommended: true,
        };
    }

    // 5. High interior luminance variance check (smudge / incomplete erasure)
    if features.interior_variance > config.max_interior_variance {
        return BubbleClassification {
            label: measurement.label.clone(),
            state: ClassificationState::Uncertain,
            reason: ClassificationReason::HighInteriorVariance,
            confidence: 0.0,
            review_recommended: true,
        };
    }

    // 6. Hysteresis evaluation on composite fill
    let fill = features.composite_fill;

    if fill <= config.blank_threshold {
        let span = config.blank_threshold;
        let confidence = if span > 1e-6 {
            (1.0 - (fill / span)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        BubbleClassification {
            label: measurement.label.clone(),
            state: ClassificationState::Blank,
            reason: ClassificationReason::ClearBlank,
            confidence,
            review_recommended: false,
        }
    } else if fill >= config.filled_threshold {
        // Check quadrant symmetry gating if available
        if let Some(sym) = features.quadrant_symmetry {
            if sym < config.min_quadrant_symmetry {
                return BubbleClassification {
                    label: measurement.label.clone(),
                    state: ClassificationState::Uncertain,
                    reason: ClassificationReason::AsymmetricMark,
                    confidence: 0.0,
                    review_recommended: true,
                };
            }
        }

        let span = 1.0 - config.filled_threshold;
        let raw_conf = if span > 1e-6 {
            (fill - config.filled_threshold) / span
        } else {
            1.0
        };
        let sym_factor = features.quadrant_symmetry.unwrap_or(1.0).clamp(0.0, 1.0);
        let confidence = (raw_conf * sym_factor).clamp(0.0, 1.0);

        BubbleClassification {
            label: measurement.label.clone(),
            state: ClassificationState::Filled,
            reason: ClassificationReason::ClearFilled,
            confidence,
            review_recommended: false,
        }
    } else {
        // Intermediate deadband (blank_threshold, filled_threshold)
        BubbleClassification {
            label: measurement.label.clone(),
            state: ClassificationState::Uncertain,
            reason: ClassificationReason::MarginalFill,
            confidence: 0.0,
            review_recommended: true,
        }
    }
}

/// Classifies all bubble options for a question, applying winning-margin disambiguation.
///
/// When multiple candidate marks compete in the same question, the top candidate must lead
/// the runner-up by at least `config.min_winning_margin`. If the margin is insufficient,
/// the competing candidates are marked [`ClassificationState::Uncertain`] with
/// [`ClassificationReason::InsufficientMargin`].
pub fn classify_options(
    options: &[BubbleMeasurement],
    config: &ClassifierConfig,
) -> Vec<BubbleClassification> {
    let mut results: Vec<BubbleClassification> = options
        .iter()
        .map(|opt| classify_bubble(opt, config))
        .collect();

    if options.len() <= 1 {
        return results;
    }

    // Collect valid candidate options with their composite fill values
    let mut scored: Vec<(usize, f64)> = options
        .iter()
        .enumerate()
        .filter_map(|(idx, opt)| opt.features.as_ref().map(|f| (idx, f.composite_fill)))
        .collect();

    if scored.len() < 2 {
        return results;
    }

    // Sort descending by composite_fill
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let (top_idx, top_fill) = scored[0];
    let (runner_idx, runner_fill) = scored[1];

    // Margin condition:
    // If top option reaches filled threshold and runner-up is above blank threshold,
    // they must be separated by at least min_winning_margin.
    if top_fill >= config.filled_threshold
        && runner_fill > config.blank_threshold
        && (top_fill - runner_fill) < config.min_winning_margin
    {
        if results[top_idx].state == ClassificationState::Filled {
            results[top_idx].state = ClassificationState::Uncertain;
            results[top_idx].reason = ClassificationReason::InsufficientMargin;
            results[top_idx].confidence = 0.0;
            results[top_idx].review_recommended = true;
        }
        if results[runner_idx].state == ClassificationState::Filled {
            results[runner_idx].state = ClassificationState::Uncertain;
            results[runner_idx].reason = ClassificationReason::InsufficientMargin;
            results[runner_idx].confidence = 0.0;
            results[runner_idx].review_recommended = true;
        }
    }

    results
}

/// Classifies all options within a question measurement.
pub fn classify_question(
    question: &QuestionMeasurement,
    config: &ClassifierConfig,
) -> Vec<BubbleClassification> {
    classify_options(&question.options, config)
}

/// Classifies all options across all questions in a sheet measurement.
///
/// Returns a vector of tuples `(question_id, option_classifications)`.
pub fn classify_sheet(
    sheet: &SheetMeasurement,
    config: &ClassifierConfig,
) -> Vec<(String, Vec<BubbleClassification>)> {
    sheet
        .questions
        .iter()
        .map(|q| (q.question_id.clone(), classify_question(q, config)))
        .collect()
}
