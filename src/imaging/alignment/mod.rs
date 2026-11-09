//! Sheet alignment and geometric registration subsystem.
//!
//! Exposes fiducial candidate detection, filtering, and subpixel localization.
//! Native OpenCV operations are strictly encapsulated behind the imaging adapter boundary.

pub mod detector;
pub mod error;

pub use detector::{
    detect_fiducial_candidates, detect_fiducial_candidates_with_config, DetectorConfig,
    FiducialCandidate, MAX_SURVIVING_CANDIDATES,
};
pub use error::FiducialError;

