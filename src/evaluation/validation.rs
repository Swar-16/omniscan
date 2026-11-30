//! Semantic cross-validation of an `AnswerKey` against a canonical sheet `Template`.

use crate::evaluation::answer_key::{AnswerKey, CURRENT_ANSWER_KEY_SCHEMA_VERSION};
use crate::evaluation::error::EvaluationError;
use crate::layout::{QuestionType, Template};
use std::collections::{HashMap, HashSet};

/// Configuration options controlling answer key template validation behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValidationOptions {
    /// If `true`, all questions defined in the template must be present in the answer key.
    pub require_all_questions: bool,

    /// If `true`, `answer_key.template_id` must match `template.template_id`.
    pub strict_template_id: bool,

    /// If `true`, allows multiple correct options on `QuestionType::SingleChoice` questions.
    pub allow_alternative_keys: bool,
}

impl Default for ValidationOptions {
    fn default() -> Self {
        Self {
            require_all_questions: true,
            strict_template_id: true,
            allow_alternative_keys: false,
        }
    }
}

impl ValidationOptions {
    /// Strict validation configuration: enforces template ID match, completeness, and single-choice uniqueness.
    pub const STRICT: Self = Self {
        require_all_questions: true,
        strict_template_id: true,
        allow_alternative_keys: false,
    };

    /// Partial validation configuration: permits partial answer keys while retaining template ID and option checks.
    pub const PARTIAL: Self = Self {
        require_all_questions: false,
        strict_template_id: true,
        allow_alternative_keys: false,
    };
}

/// Semantically cross-validates an `AnswerKey` against a canonical `Template`.
///
/// # Validation Invariants
/// 1. Schema version must equal 1 (`CURRENT_ANSWER_KEY_SCHEMA_VERSION`).
/// 2. If `options.strict_template_id` is set, `key.template_id` must match `template.template_id`.
/// 3. The answer key must not contain duplicate question IDs.
/// 4. Every question declared in the answer key must exist in the template.
/// 5. Every question in the answer key must specify at least one valid correct option.
/// 6. A question's correct options set must not contain duplicate option tokens.
/// 7. Every option label in `correct_options` must match an option label on that question in the template.
/// 8. Single-choice questions must not specify multiple options unless `options.allow_alternative_keys` is enabled.
/// 9. In strict mode (`options.require_all_questions`), every template question must be present in the answer key.
/// 10. Default and per-question marking rules must satisfy score range and sign constraints.
pub fn validate_answer_key_against_template(
    key: &AnswerKey,
    template: &Template,
    options: &ValidationOptions,
) -> Result<(), EvaluationError> {
    // 1. Schema version validation
    if key.schema_version != CURRENT_ANSWER_KEY_SCHEMA_VERSION {
        return Err(EvaluationError::UnsupportedSchemaVersion {
            version: key.schema_version,
            expected: CURRENT_ANSWER_KEY_SCHEMA_VERSION,
        });
    }

    // 2. Template ID matching
    if options.strict_template_id && key.template_id != template.template_id {
        return Err(EvaluationError::TemplateMismatch {
            key_template_id: key.template_id.clone(),
            template_id: template.template_id.clone(),
        });
    }

    // 3. Validate default marking rule
    key.default_marking
        .validate()
        .map_err(|e| EvaluationError::Config(format!("Invalid default marking rule: {e}")))?;

    // 4. Build template questions index
    let mut template_questions = HashMap::new();
    for section in &template.sections {
        for q in &section.questions {
            template_questions.insert(q.question_id.as_str(), q);
        }
    }

    // 5. Validate key questions against template and check for duplicates in key
    let mut seen_key_question_ids = HashSet::new();
    for q in &key.questions {
        // Duplicate question ID detection in key
        if !seen_key_question_ids.insert(q.question_id.as_str()) {
            return Err(EvaluationError::DuplicateQuestionId {
                question_id: q.question_id.clone(),
                line: 0,
                original_line: 0,
            });
        }

        // Question existence in template
        let template_q = template_questions
            .get(q.question_id.as_str())
            .ok_or_else(|| EvaluationError::UnknownQuestion {
                question_id: q.question_id.clone(),
            })?;

        // Non-empty correct options
        if q.correct_options.is_empty() {
            return Err(EvaluationError::EmptyCorrectOptions {
                question_id: q.question_id.clone(),
            });
        }

        // Check for duplicate options in key question
        let mut seen_options = HashSet::new();
        for opt in &q.correct_options {
            if !seen_options.insert(opt.as_str()) {
                return Err(EvaluationError::DuplicateOptionInKey {
                    question_id: q.question_id.clone(),
                    option: opt.clone(),
                });
            }
        }

        // Option label legitimacy matching template question options
        let valid_labels: HashSet<&str> = template_q
            .options
            .iter()
            .map(|opt| opt.label.as_str())
            .collect();

        for opt in &q.correct_options {
            if !valid_labels.contains(opt.as_str()) {
                return Err(EvaluationError::UnknownOption {
                    question_id: q.question_id.clone(),
                    option: opt.clone(),
                });
            }
        }

        // SingleChoice question compatibility
        if template_q.question_type == QuestionType::SingleChoice
            && q.correct_options.len() > 1
            && !options.allow_alternative_keys
        {
            return Err(EvaluationError::InvalidSingleChoiceKeys {
                question_id: q.question_id.clone(),
                options: q.correct_options.clone(),
            });
        }

        // Validate per-question marking rule override if present
        if let Some(ref rule) = q.marking_rule {
            rule.validate()
                .map_err(|e| EvaluationError::InvalidMarkingRule {
                    question_id: q.question_id.clone(),
                    message: e.to_string(),
                })?;
        }
    }

    // 6. Completeness validation: check if all template questions are keyed
    if options.require_all_questions {
        for &t_id in template_questions.keys() {
            if !seen_key_question_ids.contains(t_id) {
                return Err(EvaluationError::MissingQuestion {
                    question_id: t_id.to_string(),
                });
            }
        }
    }

    Ok(())
}
