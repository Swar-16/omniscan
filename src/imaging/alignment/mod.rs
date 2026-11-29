//! Sheet alignment and geometric registration subsystem.
//!
//! Exposes fiducial candidate detection, filtering, candidate grouping, and subpixel localization.
//! Native OpenCV operations are strictly encapsulated behind the imaging adapter boundary.

pub mod detector;
pub mod error;
pub mod grouping;

pub use detector::{
    detect_fiducial_candidates, detect_fiducial_candidates_with_config, DetectorConfig,
    FiducialCandidate, MAX_SURVIVING_CANDIDATES,
};
pub use error::{AlignmentError, FiducialError};
pub use grouping::{
    select_fiducial_group, select_fiducial_group_with_config, CombinationIterator, GroupingConfig,
    SelectedFiducialGroup,
};
