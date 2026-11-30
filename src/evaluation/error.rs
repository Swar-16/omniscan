//! Error types for the evaluation and answer-key domain.

use crate::evaluation::score::Score;
use thiserror::Error;

/// Error variants for fixed-point Score range violations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScoreError {
    #[error("Score millimarks {millimarks} out of supported range [{min}, {max}]")]
    OutOfRange { millimarks: i64, min: i64, max: i64 },
}

/// Error variants encountered during pure-integer ASCII decimal parsing.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScoreParseError {
    #[error("Cannot parse Score from empty string")]
    Empty,

    #[error("Invalid character '{character}' at index {position} while parsing score '{value}'")]
    InvalidDigit {
        value: String,
        character: char,
        position: usize,
    },

    #[error("Score value '{value}' specifies more than {max_decimals} decimal places")]
    ExcessPrecision { value: String, max_decimals: usize },

    #[error("Integer overflow encountered while parsing score '{value}'")]
    Overflow { value: String },
}

/// Validation errors for marking rule configuration constraints.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MarkingRuleValidationError {
    #[error("Marking rule 'correct' score must be strictly positive (> 0.000), got {0}")]
    NonPositiveCorrectScore(Score),

    #[error("Marking rule 'incorrect' penalty score must be non-positive (<= 0.000), got {0}")]
    PositiveIncorrectScore(Score),

    #[error("Marking rule 'unattempted' score must be non-positive (<= 0.000), got {0}")]
    PositiveUnattemptedScore(Score),

    #[error("Marking rule 'multiple' score must be non-positive (<= 0.000), got {0}")]
    PositiveMultipleScore(Score),

    #[error("Marking rule 'ambiguous' score must be non-positive (<= 0.000), got {0}")]
    PositiveAmbiguousScore(Score),
}

/// Errors encountered while programmatically constructing an answer key with `AnswerKeyBuilder`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnswerKeyBuilderError {
    #[error("Missing required field 'key_id' in AnswerKeyBuilder")]
    MissingKeyId,

    #[error("Field 'key_id' cannot be blank in AnswerKeyBuilder")]
    EmptyKeyId,

    #[error("Missing required field 'template_id' in AnswerKeyBuilder")]
    MissingTemplateId,

    #[error("Field 'template_id' cannot be blank in AnswerKeyBuilder")]
    EmptyTemplateId,

    #[error("Duplicate question_id '{0}' encountered while building AnswerKey")]
    DuplicateQuestionId(String),

    #[error("Question '{0}' specifies empty correct options")]
    EmptyCorrectOptions(String),

    #[error("Question '{question_id}' specifies duplicate option label '{option}'")]
    DuplicateOptionLabel { question_id: String, option: String },

    #[error("Invalid default marking rule: {0}")]
    InvalidDefaultMarkingRule(#[from] MarkingRuleValidationError),

    #[error("Invalid marking rule for question '{question_id}': {source}")]
    InvalidQuestionMarkingRule {
        question_id: String,
        source: MarkingRuleValidationError,
    },
}

/// Comprehensive error enumeration for answer-key validation and evaluation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EvaluationError {
    #[error("Unsupported answer key schema version {version}. Expected {expected}")]
    UnsupportedSchemaVersion { version: u32, expected: u32 },

    #[error("Answer key template_id '{key_template_id}' does not match template '{template_id}'")]
    TemplateMismatch {
        key_template_id: String,
        template_id: String,
    },

    #[error("Answer key references unknown question '{question_id}' not present in template")]
    UnknownQuestion { question_id: String },

    #[error("Answer key for question '{question_id}' references unknown option '{option}'")]
    UnknownOption { question_id: String, option: String },

    #[error("Answer key for question '{question_id}' specifies duplicate option '{option}'")]
    DuplicateOptionInKey { question_id: String, option: String },

    #[error("Answer key for question '{question_id}' specifies empty correct options")]
    EmptyCorrectOptions { question_id: String },

    #[error(
        "Template question '{question_id}' is missing from answer key (strict completeness mode)"
    )]
    MissingQuestion { question_id: String },

    #[error("Question '{question_id}' is SingleChoice but answer key specifies multiple options: {options:?}")]
    InvalidSingleChoiceKeys {
        question_id: String,
        options: Vec<String>,
    },

    #[error("Duplicate question_id '{question_id}' at line {line} (previously defined at line {original_line})")]
    DuplicateQuestionId {
        question_id: String,
        line: usize,
        original_line: usize,
    },

    #[error("Invalid marking rule for question '{question_id}': {message}")]
    InvalidMarkingRule {
        question_id: String,
        message: String,
    },

    #[error("JSON answer key error: {0}")]
    Json(#[from] AnswerKeyJsonError),

    #[error("CSV answer key error: {0}")]
    Csv(#[from] AnswerKeyCsvError),

    #[error("Score error: {0}")]
    Score(#[from] ScoreError),

    #[error("Score parse error: {0}")]
    ScoreParse(#[from] ScoreParseError),

    #[error("Answer key builder error: {0}")]
    Builder(#[from] AnswerKeyBuilderError),

    #[error("Marking rule validation error: {0}")]
    MarkingRule(#[from] MarkingRuleValidationError),

    #[error("Evaluation configuration error: {0}")]
    Config(String),
}

/// Errors encountered during JSON answer-key deserialization and structural validation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnswerKeyJsonError {
    #[error("JSON syntax error{}: {message}", format_json_position(.line, .column))]
    Syntax {
        message: String,
        line: Option<usize>,
        column: Option<usize>,
    },

    #[error("Unsupported schema version {version}. Expected {expected}")]
    UnsupportedSchemaVersion { version: u32, expected: u32 },

    #[error("Missing required field '{field}' in JSON answer key")]
    MissingField { field: String },

    #[error("Field '{field}' cannot be blank in JSON answer key")]
    EmptyField { field: String },

    #[error("Duplicate question_id '{question_id}' encountered in JSON answer key")]
    DuplicateQuestionId { question_id: String },

    #[error("Question '{question_id}' specifies empty correct_options")]
    EmptyCorrectOptions { question_id: String },

    #[error("Question '{question_id}' specifies empty option token")]
    EmptyOptionToken { question_id: String },

    #[error("Question '{question_id}' specifies duplicate option label '{option}'")]
    DuplicateOptionLabel { question_id: String, option: String },

    #[error("Invalid default marking rule in JSON: {source}")]
    InvalidDefaultMarkingRule {
        #[from]
        source: MarkingRuleValidationError,
    },

    #[error("Invalid marking rule for question '{question_id}' in JSON: {source}")]
    InvalidQuestionMarkingRule {
        question_id: String,
        source: MarkingRuleValidationError,
    },

    #[error("Score error in JSON: {0}")]
    Score(#[from] ScoreError),

    #[error("Score parse error in JSON: {0}")]
    ScoreParse(#[from] ScoreParseError),

    #[error("I/O error reading JSON answer key: {message}")]
    IoError { message: String },
}

impl From<serde_json::Error> for AnswerKeyJsonError {
    fn from(err: serde_json::Error) -> Self {
        if err.is_io() {
            AnswerKeyJsonError::IoError {
                message: err.to_string(),
            }
        } else {
            AnswerKeyJsonError::Syntax {
                message: err.to_string(),
                line: Some(err.line()),
                column: Some(err.column()),
            }
        }
    }
}

fn format_json_position(line: &Option<usize>, column: &Option<usize>) -> String {
    match (line, column) {
        (Some(l), Some(c)) => format!(" at line {l}, column {c}"),
        (Some(l), None) => format!(" at line {l}"),
        _ => String::new(),
    }
}

/// Errors encountered during CSV answer-key parsing and structural validation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnswerKeyCsvError {
    #[error("Line {line}: duplicate header '{header}'")]
    DuplicateHeader { header: String, line: usize },

    #[error("Line {line}: missing required header(s): {}", missing_headers.join(", "))]
    MissingRequiredHeader {
        missing_headers: Vec<String>,
        line: usize,
    },

    #[error("Line {line}: empty question_id")]
    EmptyQuestionId { line: usize },

    #[error("Line {line}: question '{question_id}' specifies empty correct_options")]
    EmptyCorrectOptions { line: usize, question_id: String },

    #[error("Line {line}: empty option token in question '{question_id}'")]
    EmptyOptionToken { line: usize, question_id: String },

    #[error("Line {line}: duplicate option label '{option}' in question '{question_id}'")]
    DuplicateOptionLabel {
        line: usize,
        question_id: String,
        option: String,
    },

    #[error("Line {line}: mixed option delimiters (both ';' and ',') in question '{question_id}'")]
    MixedOptionDelimiters { line: usize, question_id: String },

    #[error("Duplicate question_id '{question_id}' at line {line} (previously defined at line {original_line})")]
    DuplicateQuestionId {
        question_id: String,
        line: usize,
        original_line: usize,
    },

    #[error("Line {line}: invalid record length: expected {expected} fields, found {actual}")]
    InvalidRecordLength {
        line: usize,
        expected: usize,
        actual: usize,
    },

    #[error("Answer key CSV contains no data records")]
    NoRecordsFound,

    #[error("Line {line}: UTF-8 decoding error: {message}")]
    Utf8Error { line: usize, message: String },

    #[error("CSV parsing error at line {}: {message}", line.map(|l| l.to_string()).unwrap_or_else(|| "unknown".to_string()))]
    CsvSyntax {
        line: Option<usize>,
        message: String,
    },

    #[error(
        "Line {line}: invalid score for field '{field}' in question '{question_id}': {source}"
    )]
    InvalidScore {
        line: usize,
        question_id: String,
        field: String,
        source: ScoreParseError,
    },

    #[error("Line {line}: invalid marking rule for question '{question_id}': {source}")]
    InvalidMarkingRule {
        line: usize,
        question_id: String,
        source: MarkingRuleValidationError,
    },

    #[error("I/O error reading answer key CSV: {message}")]
    IoError { message: String },
}
