//! Assessment evaluation layer for OMNISCAN.
//!
//! Provides the format-independent answer-key domain models, exact fixed-point scoring
//! arithmetic (`Score`), marking policies, programmatic builder, and template semantic validation.

pub mod answer_key;
pub mod builder;
pub mod csv;
pub mod error;
pub mod json;
pub mod marking;
pub mod score;
pub mod validation;

pub use answer_key::{AnswerKey, AnswerKeyQuestion, CURRENT_ANSWER_KEY_SCHEMA_VERSION};
pub use builder::AnswerKeyBuilder;
pub use csv::CsvAnswerKeyConfig;
pub use error::{
    AnswerKeyBuilderError, AnswerKeyCsvError, AnswerKeyJsonError, EvaluationError,
    MarkingRuleValidationError, ScoreError, ScoreParseError,
};
pub use marking::{MarkingRule, PartialCreditPolicy};
pub use score::Score;
pub use validation::{validate_answer_key_against_template, ValidationOptions};
