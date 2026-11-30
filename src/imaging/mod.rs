//! Imaging module for OMNISCAN.
//!
//! Exposes project-owned raster image abstractions, pixel formats, and memory-safe buffers.
//! All OpenCV operations are strictly isolated behind imaging adapters and never leak
//! into domain contracts or public interfaces (ADR-002, ADR-005).

pub mod alignment;
pub mod buffer;
pub mod diagnostics;
pub mod opencv_adapter;
pub mod overlay;
pub mod pipeline;
pub mod preprocessing;
pub mod rectification;

pub use alignment::{
    align_and_rectify, align_and_rectify_binary, align_and_rectify_with_binary,
    detect_fiducial_candidates, detect_fiducial_candidates_with_config, execute_process_command,
    AlignmentPipelineConfig, AlignmentPipelineError, AlignmentPipelineResult, BinarizationStrategy,
    BinaryAlignmentPipelineResult, DetectorConfig, FiducialCandidate, FiducialError,
    PipelineDiagnostics, PipelineStageTimings, ProcessAlignmentDiagnostics, ProcessCommandConfig,
    ProcessCommandResult, ALIGNMENT_DIAGNOSTICS_SCHEMA_VERSION, MAX_SURVIVING_CANDIDATES,
};

pub use buffer::{
    BinaryImage, GrayImage, ImageBuffer, PixelFormat, MAX_IMAGE_DIMENSION, MAX_IMAGE_PIXEL_BYTES,
};
pub use diagnostics::{
    compute_latency_stats, BenchmarkSummary, LatencyStats, PreprocessingDiagnostics,
    TimingBreakdown, PREPROCESSING_DIAGNOSTICS_SCHEMA_VERSION,
};
pub use opencv_adapter::{
    decode_gray_image, decode_image, decode_image_with_order, is_supported_format,
    save_binary_image, save_gray_image, save_image, ColorOrder,
};
pub use overlay::{
    render_debug_overlay, render_debug_overlay_full, render_debug_overlay_with_candidate,
    render_debug_overlay_with_config, OverlayConfig,
};
pub use pipeline::{execute_preprocess, PreprocessConfig, PreprocessResult};
pub use preprocessing::{
    adaptive_gaussian_threshold, adaptive_gaussian_threshold_default, otsu_threshold,
    otsu_threshold_with_level, to_grayscale, AdaptiveGaussianParams,
};
pub use rectification::{
    rectify_binary_image, rectify_gray_image, rectify_image, BorderMode, InterpolationMode,
    RectificationConfig, RectificationDiagnostics, RectificationError, RectifiedImage,
};
