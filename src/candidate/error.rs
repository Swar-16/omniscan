//! Strongly-typed error conditions for candidate ID decoding.

use thiserror::Error;

/// Result alias for candidate decoding operations.
pub type Result<T> = std::result::Result<T, CandidateDecodingError>;

/// Errors that can occur during candidate ID decoding and validation.
#[derive(Debug, Error, PartialEq, Clone)]
pub enum CandidateDecodingError {
    #[error("Missing candidate ID measurement")]
    MissingMeasurement,

    #[error("Incorrect number of candidate ID columns: expected {expected}, found {actual}")]
    IncorrectColumnCount { expected: usize, actual: usize },

    #[error("Incorrect number of bubbles in candidate column {column}: expected {expected}, found {actual}")]
    IncorrectBubbleCount {
        column: usize,
        expected: usize,
        actual: usize,
    },

    #[error("Duplicate column index {column} in candidate measurement")]
    DuplicateColumnIndex { column: usize },

    #[error("Missing column index {expected} in candidate measurement")]
    MissingColumnIndex { expected: usize },

    #[error("Unexpected digit label '{label}' in column {column}: expected single digit '0'..'9'")]
    UnexpectedDigitLabel { column: usize, label: String },

    #[error("Duplicate digit label '{label}' in column {column}")]
    DuplicateDigitLabel { column: usize, label: String },

    #[error("Invalid classifier configuration: {0}")]
    InvalidConfig(String),
}
