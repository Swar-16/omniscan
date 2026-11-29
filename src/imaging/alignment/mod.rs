//! Sheet alignment and geometric registration subsystem.
//!
//! Exposes fiducial candidate detection, filtering, candidate grouping, and subpixel localization.
//! Native OpenCV operations are strictly encapsulated behind the imaging adapter boundary.

pub mod correspondence;
pub mod detector;
pub mod error;
pub mod grouping;
pub mod homography;
pub mod pipeline;
pub mod validation;

pub use correspondence::{
    establish_correspondence, establish_correspondence_from_targets, find_upright_corner_order,
    CanonicalCorner, CorrespondenceEntry, OrderedCorrespondence, OrientationResolution, PointPair,
    LANDSCAPE_ASPECT_RATIO_THRESHOLD, MAX_UPRIGHT_EDGE_SLOPE,
};
pub use detector::{
    detect_fiducial_candidates, detect_fiducial_candidates_with_config, DetectorConfig,
    FiducialCandidate, MAX_SURVIVING_CANDIDATES,
};
pub use error::{AlignmentError, FiducialError};
pub use grouping::{
    select_fiducial_group, select_fiducial_group_with_config, CombinationIterator, GroupingConfig,
    SelectedFiducialGroup,
};
pub use homography::{
    estimate_homography, HomographyResult, EPSILON_H_INVERTIBILITY, MAX_DLT_CONDITION_NUMBER,
};
pub use pipeline::{
    align_and_rectify, align_and_rectify_binary, align_and_rectify_with_binary,
    execute_process_command, AlignmentPipelineConfig, AlignmentPipelineError,
    AlignmentPipelineResult, BinarizationStrategy, BinaryAlignmentPipelineResult,
    PipelineDiagnostics, PipelineStageTimings, ProcessAlignmentDiagnostics, ProcessCommandConfig,
    ProcessCommandResult, ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION,
};
pub use validation::{
    validate_and_build_transform, AlignmentQualityMetrics, AlignmentTransform,
    MAX_CYCLE_CONSISTENCY_ERROR_PX, MAX_SHEET_AREA_FRACTION, MIN_SAFE_VANISHING_DISTANCE_PX,
    MIN_SHEET_AREA_FRACTION,
};

/// End-to-end alignment pipeline combining candidate grouping, correspondence,
/// homography estimation, and sequential validation into an [`AlignmentTransform`].
pub fn compute_alignment_transform(
    selected_group: &SelectedFiducialGroup,
    template: &crate::layout::Template,
    scan_width: u32,
    scan_height: u32,
) -> Result<AlignmentTransform, AlignmentError> {
    let ordered_pts = [
        selected_group.candidates[0].center,
        selected_group.candidates[1].center,
        selected_group.candidates[2].center,
        selected_group.candidates[3].center,
    ];

    let correspondence = establish_correspondence(&ordered_pts, template)?;
    let homography = estimate_homography(&correspondence.point_pairs())?;

    validate_and_build_transform(
        homography,
        correspondence,
        selected_group.score,
        (scan_width, scan_height),
        (
            template.page.reference_width,
            template.page.reference_height,
        ),
    )
}
