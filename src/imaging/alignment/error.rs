//! Typed errors for sheet alignment and fiducial candidate detection.

use thiserror::Error;

/// Typed errors produced during individual fiducial candidate detection.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FiducialError {
    #[error("OpenCV contour extraction failed: {0}")]
    ContourExtractionFailed(String),

    #[error("Fiducial moments calculation failed: zero area contour (m00 = 0)")]
    ZeroAreaMoments,

    #[error("Excessive fiducial candidates ({found} > {max}): image contains pathological noise or texture")]
    ExcessiveCandidates { found: usize, max: usize },

    #[error("Invalid detector configuration: {0}")]
    InvalidConfig(String),
}

/// Typed errors produced during fiducial correspondence, candidate grouping, and homography estimation.
#[derive(Debug, Error, PartialEq)]
pub enum AlignmentError {
    #[error("OpenCV contour extraction failed: {0}")]
    ContourExtractionFailed(String),

    #[error("Fiducial moments calculation failed: zero area contour (m00 = 0)")]
    ZeroAreaMoments,

    #[error("Excessive fiducial candidates ({found} > {max}): image contains pathological noise")]
    ExcessiveCandidates { found: usize, max: usize },

    #[error(
        "Insufficient fiducial candidates detected ({found} < 4): cannot perform registration"
    )]
    InsufficientCandidates { found: usize },

    #[error("No geometrically valid 4-fiducial group could be identified from {candidates_evaluated} candidates")]
    NoValidFiducialGroup { candidates_evaluated: usize },

    #[error("Multiple plausible fiducial candidate groups detected: primary score {score_primary:.3} vs secondary score {score_secondary:.3}")]
    MultiplePlausibleGroups {
        score_primary: f64,
        score_secondary: f64,
    },

    #[error("Ambiguous correspondence: {reason}")]
    AmbiguousCorrespondence { reason: String },

    #[error("Ambiguous 180-degree orientation: symmetric fiducials cannot resolve inversion")]
    AmbiguousOrientation,

    #[error("Unsupported page orientation: sheet aspect {detected_aspect:.3} indicates landscape")]
    UnsupportedOrientation { detected_aspect: f64 },

    #[error("Degenerate quadrilateral geometry: {reason}")]
    DegenerateGeometry { reason: String },

    #[error("Projective vanishing plane intersects {domain} domain: min distance = {min_distance_px:.2} px <= threshold")]
    InvalidProjectiveDenominator {
        domain: String,
        min_distance_px: f64,
    },

    #[error("Numerically unstable homography: condition number {condition_number:.2e} exceeds threshold")]
    NumericallyUnstableEstimation { condition_number: f64 },

    #[error("Homography validation failed: {reason}")]
    ValidationFailed { reason: String },

    #[error("Template registration mismatch: {0}")]
    InvalidTemplateRegistration(String),

    #[error("OpenCV perspective transform computation failed: {0}")]
    HomographyComputationFailed(String),

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

impl From<FiducialError> for AlignmentError {
    fn from(err: FiducialError) -> Self {
        match err {
            FiducialError::ContourExtractionFailed(msg) => {
                AlignmentError::ContourExtractionFailed(msg)
            }
            FiducialError::ZeroAreaMoments => AlignmentError::ZeroAreaMoments,
            FiducialError::ExcessiveCandidates { found, max } => {
                AlignmentError::ExcessiveCandidates { found, max }
            }
            FiducialError::InvalidConfig(msg) => AlignmentError::InvalidConfig(msg),
        }
    }
}
