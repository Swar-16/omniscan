//! Strongly-typed error conditions for candidate ID decoding and roster mapping.

use thiserror::Error;

/// Result alias for candidate decoding operations.
pub type Result<T> = std::result::Result<T, CandidateDecodingError>;

/// Result alias for candidate roster mapping operations.
pub type MappingResult<T> = std::result::Result<T, CandidateMappingError>;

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

/// Errors that can occur during candidate roster CSV parsing and validation.
#[derive(Debug, Error, PartialEq, Clone)]
pub enum CandidateMappingError {
    #[error("Line {line}: duplicate header '{header}'")]
    DuplicateHeader { header: String, line: usize },

    #[error("Line {line}: missing required header(s): {}", missing_headers.join(", "))]
    MissingRequiredHeader {
        missing_headers: Vec<String>,
        line: usize,
    },

    #[error("Line {line}: invalid candidate ID '{candidate_id}': {reason}")]
    InvalidCandidateId {
        candidate_id: String,
        line: usize,
        reason: String,
    },

    #[error("Line {line}: empty roll number")]
    EmptyRollNumber { line: usize },

    #[error(
        "Line {line}: roll number length ({length} bytes) exceeds maximum limit ({max} bytes)"
    )]
    RollNumberTooLong {
        line: usize,
        length: usize,
        max: usize,
    },

    #[error("Duplicate candidate_id '{candidate_id}' at line {line} (previously defined at line {original_line})")]
    DuplicateCandidateId {
        candidate_id: String,
        line: usize,
        original_line: usize,
    },

    #[error("Duplicate roll_number '{roll_number}' at line {line} (previously defined at line {original_line})")]
    DuplicateRollNumber {
        roll_number: String,
        line: usize,
        original_line: usize,
    },

    #[error("Line {line}: invalid record length: expected {expected} fields, found {actual}")]
    InvalidRecordLength {
        line: usize,
        expected: usize,
        actual: usize,
    },

    #[error("Candidate mapping contains no data records")]
    NoRecordsFound,

    #[error("Line {line}: UTF-8 decoding error: {message}")]
    Utf8Error { line: usize, message: String },

    #[error("CSV parsing error at line {}: {message}", line.map(|l| l.to_string()).unwrap_or_else(|| "unknown".to_string()))]
    CsvError {
        line: Option<usize>,
        message: String,
    },

    #[error("I/O error reading candidate mapping{}: {message}", path.as_ref().map(|p| format!(" from '{}'", p)).unwrap_or_default())]
    IoError {
        path: Option<String>,
        message: String,
    },
}

/// Backward compatibility alias for CandidateMappingError.
pub type MappingError = CandidateMappingError;
