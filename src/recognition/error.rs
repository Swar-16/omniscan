//! Typed error definitions for OMNISCAN recognition and geometry resolution.

use thiserror::Error;

/// Result alias for recognition subsystem operations.
pub type Result<T> = std::result::Result<T, RecognitionError>;

/// Strongly-typed error conditions produced during bubble geometry resolution.
#[derive(Debug, Error, PartialEq)]
pub enum RecognitionError {
    #[error("Invalid raster dimensions {width}x{height}: dimensions must be > 0 and <= {max}")]
    InvalidRasterDimensions { width: u32, height: u32, max: u32 },

    #[error(
        "Non-finite coordinate detected in bubble geometry for question '{question}', option '{option}': center=({x}, {y}), radius={radius}"
    )]
    NonFiniteGeometry {
        question: String,
        option: String,
        x: f64,
        y: f64,
        radius: f64,
    },

    #[error(
        "Normalized center coordinates for question '{question}', option '{option}' must be within [0.0, 1.0]: found ({x}, {y})"
    )]
    InvalidNormalizedCoordinate {
        question: String,
        option: String,
        x: f64,
        y: f64,
    },

    #[error(
        "Invalid bubble radius {radius} for question '{question}', option '{option}': radius must be strictly positive"
    )]
    InvalidRadius {
        question: String,
        option: String,
        radius: f64,
    },

    #[error("Invalid geometry configuration: {0}")]
    InvalidConfig(String),

    #[error("Unsupported shape geometry: {0}")]
    UnsupportedShapeGeometry(String),

    #[error(
        "Insufficient sampling resolution for question '{question}', option '{option}': interior extent {interior_extent_px:.2} px < {min_extent_px:.2} px (interior area {interior_area_px:.1} px² < {min_area_px:.1} px²)"
    )]
    InsufficientSamplingResolution {
        question: String,
        option: String,
        interior_extent_px: f64,
        min_extent_px: f64,
        interior_area_px: f64,
        min_area_px: f64,
    },

    #[error("Integer coordinate conversion overflow: {0}")]
    CoordinateOverflow(String),

    #[error(
        "Empty ROI intersection with raster bounds {raster_width}x{raster_height} for question '{question}', option '{option}': raw bounding box [{raw_u_min}, {raw_u_max}] x [{raw_v_min}, {raw_v_max}] lies completely outside the image"
    )]
    EmptyRoiIntersection {
        question: String,
        option: String,
        raw_u_min: i64,
        raw_u_max: i64,
        raw_v_min: i64,
        raw_v_max: i64,
        raster_width: u32,
        raster_height: u32,
    },

    #[error("Invalid pixel rectangle [{u_min}, {u_max}] x [{v_min}, {v_max}]: {reason}")]
    InvalidPixelRect {
        u_min: u32,
        v_min: u32,
        u_max: u32,
        v_max: u32,
        reason: String,
    },

    #[error("Template inconsistency: {0}")]
    TemplateMismatch(String),

    #[error(
        "Image dimensions mismatch: expected {expected_w}x{expected_h}, found {actual_w}x{actual_h}"
    )]
    ImageDimensionsMismatch {
        expected_w: u32,
        expected_h: u32,
        actual_w: u32,
        actual_h: u32,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display_formatting() {
        let err = RecognitionError::InvalidRasterDimensions {
            width: 0,
            height: 100,
            max: 15_000,
        };
        assert!(err.to_string().contains("Invalid raster dimensions 0x100"));

        let dim_err = RecognitionError::ImageDimensionsMismatch {
            expected_w: 2480,
            expected_h: 3508,
            actual_w: 1000,
            actual_h: 1000,
        };
        assert!(dim_err
            .to_string()
            .contains("expected 2480x3508, found 1000x1000"));

        let res_err = RecognitionError::InsufficientSamplingResolution {
            question: "Q1".to_string(),
            option: "A".to_string(),
            interior_extent_px: 2.1,
            min_extent_px: 3.0,
            interior_area_px: 13.8,
            min_area_px: 28.0,
        };
        assert!(res_err.to_string().contains("Q1"));
        assert!(res_err.to_string().contains("2.10 px < 3.00 px"));

        let norm_err = RecognitionError::InvalidNormalizedCoordinate {
            question: "Q2".to_string(),
            option: "B".to_string(),
            x: -0.05,
            y: 0.5,
        };
        assert!(norm_err.to_string().contains("Q2"));
        assert!(norm_err.to_string().contains("(-0.05, 0.5)"));

        let roi_err = RecognitionError::EmptyRoiIntersection {
            question: "Q3".to_string(),
            option: "C".to_string(),
            raw_u_min: 1050,
            raw_u_max: 1100,
            raw_v_min: 50,
            raw_v_max: 100,
            raster_width: 1000,
            raster_height: 1000,
        };
        assert!(roi_err.to_string().contains("Empty ROI intersection"));
        assert!(roi_err.to_string().contains("1000x1000"));

        let rect_err = RecognitionError::InvalidPixelRect {
            u_min: 50,
            v_min: 10,
            u_max: 20,
            v_max: 10,
            reason: "u_min must be <= u_max".to_string(),
        };
        assert!(rect_err.to_string().contains("Invalid pixel rectangle"));
    }
}
