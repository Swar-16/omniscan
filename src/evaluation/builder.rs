//! Programmatic fluent builder for constructing validated in-memory answer keys.

use crate::evaluation::answer_key::{
    AnswerKey, AnswerKeyQuestion, CURRENT_ANSWER_KEY_SCHEMA_VERSION,
};
use crate::evaluation::error::AnswerKeyBuilderError;
use crate::evaluation::marking::MarkingRule;
use std::collections::HashSet;

/// Fluent builder for constructing `AnswerKey` domain instances.
#[derive(Debug, Clone)]
pub struct AnswerKeyBuilder {
    schema_version: u32,
    key_id: String,
    template_id: String,
    name: Option<String>,
    description: Option<String>,
    default_marking: MarkingRule,
    questions: Vec<AnswerKeyQuestion>,
    seen_question_ids: HashSet<String>,
}

impl AnswerKeyBuilder {
    /// Creates a new builder initialized with mandatory key and template identifiers.
    pub fn new(key_id: impl Into<String>, template_id: impl Into<String>) -> Self {
        Self {
            schema_version: CURRENT_ANSWER_KEY_SCHEMA_VERSION,
            key_id: key_id.into(),
            template_id: template_id.into(),
            name: None,
            description: None,
            default_marking: MarkingRule::default(),
            questions: Vec::new(),
            seen_question_ids: HashSet::new(),
        }
    }

    /// Sets the answer key schema version (defaults to 1).
    pub fn schema_version(mut self, version: u32) -> Self {
        self.schema_version = version;
        self
    }

    /// Sets an optional human-readable name for the answer key.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets an optional detailed description for the answer key.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the default marking rule applied to questions without individual overrides.
    pub fn default_marking(mut self, rule: MarkingRule) -> Self {
        self.default_marking = rule;
        self
    }

    /// Adds a pre-constructed `AnswerKeyQuestion`, verifying uniqueness of `question_id`.
    pub fn add_question(
        mut self,
        question: AnswerKeyQuestion,
    ) -> Result<Self, AnswerKeyBuilderError> {
        let trimmed_id = question.question_id.trim();
        if trimmed_id.is_empty() {
            return Err(AnswerKeyBuilderError::EmptyKeyId);
        }

        if !self.seen_question_ids.insert(trimmed_id.to_string()) {
            return Err(AnswerKeyBuilderError::DuplicateQuestionId(
                trimmed_id.to_string(),
            ));
        }

        self.questions.push(question);
        Ok(self)
    }

    /// Convenience method to add a question with default marking rule.
    pub fn add_question_direct(
        self,
        question_id: impl Into<String>,
        correct_options: Vec<String>,
    ) -> Result<Self, AnswerKeyBuilderError> {
        self.add_question(AnswerKeyQuestion::new(question_id, correct_options))
    }

    /// Convenience method to add a question with an explicit marking rule override.
    pub fn add_question_with_rule(
        self,
        question_id: impl Into<String>,
        correct_options: Vec<String>,
        rule: MarkingRule,
    ) -> Result<Self, AnswerKeyBuilderError> {
        self.add_question(
            AnswerKeyQuestion::new(question_id, correct_options).with_marking_rule(rule),
        )
    }

    /// Validates internal consistency and builds the authoritative `AnswerKey`.
    pub fn build(self) -> Result<AnswerKey, AnswerKeyBuilderError> {
        let trimmed_key_id = self.key_id.trim();
        if trimmed_key_id.is_empty() {
            return Err(AnswerKeyBuilderError::EmptyKeyId);
        }

        let trimmed_template_id = self.template_id.trim();
        if trimmed_template_id.is_empty() {
            return Err(AnswerKeyBuilderError::EmptyTemplateId);
        }

        // Validate default marking rule
        self.default_marking
            .validate()
            .map_err(AnswerKeyBuilderError::InvalidDefaultMarkingRule)?;

        // Validate each question
        for q in &self.questions {
            if q.correct_options.is_empty() {
                return Err(AnswerKeyBuilderError::EmptyCorrectOptions(
                    q.question_id.clone(),
                ));
            }

            // Check for duplicate options within the same question (e.g. ["A", "A"])
            let mut seen_options = HashSet::new();
            for opt in &q.correct_options {
                let trimmed_opt = opt.trim();
                if trimmed_opt.is_empty() {
                    return Err(AnswerKeyBuilderError::EmptyCorrectOptions(
                        q.question_id.clone(),
                    ));
                }
                if !seen_options.insert(trimmed_opt.to_string()) {
                    return Err(AnswerKeyBuilderError::DuplicateOptionLabel {
                        question_id: q.question_id.clone(),
                        option: trimmed_opt.to_string(),
                    });
                }
            }

            // Validate question-level marking rule if provided
            if let Some(ref rule) = q.marking_rule {
                rule.validate().map_err(|source| {
                    AnswerKeyBuilderError::InvalidQuestionMarkingRule {
                        question_id: q.question_id.clone(),
                        source,
                    }
                })?;
            }
        }

        Ok(AnswerKey {
            schema_version: self.schema_version,
            key_id: trimmed_key_id.to_string(),
            template_id: trimmed_template_id.to_string(),
            name: self.name,
            description: self.description,
            default_marking: self.default_marking,
            questions: self.questions,
        })
    }
}
