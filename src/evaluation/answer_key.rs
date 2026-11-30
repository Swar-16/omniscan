//! In-memory domain representation of assessment answer keys.
//!
//! Provides strongly-typed, serialization-independent answer-key representations.

use crate::evaluation::builder::AnswerKeyBuilder;
use crate::evaluation::csv::{self, CsvAnswerKeyConfig};
use crate::evaluation::error::EvaluationError;
use crate::evaluation::json;
use crate::evaluation::marking::MarkingRule;
use crate::evaluation::validation::{validate_answer_key_against_template, ValidationOptions};
use crate::layout::Template;
use serde::{Deserialize, Serialize};

/// Authoritative schema version for answer keys.
pub const CURRENT_ANSWER_KEY_SCHEMA_VERSION: u32 = 1;

/// Ground-truth answer expectation and optional marking override for an individual question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerKeyQuestion {
    /// Target question identifier matching `QuestionLayout::question_id`.
    pub question_id: String,

    /// Non-empty set of authoritative correct option labels (e.g. `["B"]` or `["A", "C"]`).
    pub correct_options: Vec<String>,

    /// Optional per-question marking rule override. If `None`, `default_marking` is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marking_rule: Option<MarkingRule>,

    /// Optional human-readable pedagogical explanation or solution notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
}

impl AnswerKeyQuestion {
    /// Creates a new question expectation with default marking rule and no explanation.
    pub fn new(question_id: impl Into<String>, correct_options: Vec<String>) -> Self {
        Self {
            question_id: question_id.into(),
            correct_options,
            marking_rule: None,
            explanation: None,
        }
    }

    /// Attaches a per-question marking rule override.
    pub fn with_marking_rule(mut self, rule: MarkingRule) -> Self {
        self.marking_rule = Some(rule);
        self
    }

    /// Attaches an optional explanation string.
    pub fn with_explanation(mut self, explanation: impl Into<String>) -> Self {
        self.explanation = Some(explanation.into());
        self
    }
}

/// Authoritative assessment answer key containing expected options and marking rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerKey {
    /// Schema version of the answer key contract (must equal 1).
    pub schema_version: u32,

    /// Unique identifier for this answer key.
    pub key_id: String,

    /// Target template identifier matching `Template::template_id`.
    pub template_id: String,

    /// Optional human-readable title (e.g. "Mathematics Final 2026").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,

    /// Optional detailed description or cohort notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// Default marking rule applied to all questions without explicit overrides.
    pub default_marking: MarkingRule,

    /// Ordered collection of expected question answers.
    pub questions: Vec<AnswerKeyQuestion>,
}

impl AnswerKey {
    /// Returns a fluent builder for programmatic answer key assembly.
    pub fn builder(key_id: impl Into<String>, template_id: impl Into<String>) -> AnswerKeyBuilder {
        AnswerKeyBuilder::new(key_id, template_id)
    }

    /// Serializes this answer key into a compact JSON string.
    pub fn to_json_string(&self) -> Result<String, EvaluationError> {
        Ok(json::to_json_string(self)?)
    }

    /// Serializes this answer key into a pretty-printed JSON string.
    pub fn to_json_pretty(&self) -> Result<String, EvaluationError> {
        Ok(json::to_json_pretty(self)?)
    }

    /// Deserializes and structurally validates an answer key from a JSON string.
    pub fn from_json_str(json: &str) -> Result<Self, EvaluationError> {
        Ok(json::from_json_str(json)?)
    }

    /// Deserializes and structurally validates an answer key from a reader.
    pub fn from_json_reader<R: std::io::Read>(reader: R) -> Result<Self, EvaluationError> {
        Ok(json::from_json_reader(reader)?)
    }

    /// Parses an answer key from an RFC 4180 CSV string with default configuration.
    pub fn from_csv_str(csv_data: &str, template_id: &str) -> Result<Self, EvaluationError> {
        let config = CsvAnswerKeyConfig::new(template_id);
        Ok(csv::parse_csv_answer_key_str(csv_data, &config)?)
    }

    /// Parses an answer key from an RFC 4180 CSV string with explicit configuration.
    pub fn from_csv_str_with_config(
        csv_data: &str,
        config: &CsvAnswerKeyConfig,
    ) -> Result<Self, EvaluationError> {
        Ok(csv::parse_csv_answer_key_str(csv_data, config)?)
    }

    /// Parses an answer key from an RFC 4180 CSV reader with default configuration.
    pub fn from_csv_reader<R: std::io::Read>(
        reader: R,
        template_id: &str,
    ) -> Result<Self, EvaluationError> {
        let config = CsvAnswerKeyConfig::new(template_id);
        Ok(csv::parse_csv_answer_key(reader, &config)?)
    }

    /// Parses an answer key from an RFC 4180 CSV reader with explicit configuration.
    pub fn from_csv_reader_with_config<R: std::io::Read>(
        reader: R,
        config: &CsvAnswerKeyConfig,
    ) -> Result<Self, EvaluationError> {
        Ok(csv::parse_csv_answer_key(reader, config)?)
    }

    /// Retrieves the answer key configuration for a specific question ID, if present.
    pub fn get_question(&self, question_id: &str) -> Option<&AnswerKeyQuestion> {
        self.questions.iter().find(|q| q.question_id == question_id)
    }

    /// Returns the total number of keyed questions.
    pub fn question_count(&self) -> usize {
        self.questions.len()
    }

    /// Returns `true` if the answer key contains no questions.
    pub fn is_empty(&self) -> bool {
        self.questions.is_empty()
    }

    /// Semantically cross-validates this answer key against a sheet template.
    pub fn validate_against_template(
        &self,
        template: &Template,
        options: &ValidationOptions,
    ) -> Result<(), EvaluationError> {
        validate_answer_key_against_template(self, template, options)
    }
}
