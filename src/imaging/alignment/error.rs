//! Typed errors for fiducial candidate detection.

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
}

