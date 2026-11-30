//! JSON serialization and deserialization for assessment answer keys.
//!
//! Provides strict, deterministic JSON serialization and ingestion conforming to
//! the authoritative M6 answer-key schema version 1.

use std::collections::HashSet;
use std::io::Read;

use crate::evaluation::answer_key::{AnswerKey, CURRENT_ANSWER_KEY_SCHEMA_VERSION};
use crate::evaluation::error::AnswerKeyJsonError;

/// Serializes an `AnswerKey` to a compact JSON string.
pub fn to_json_string(key: &AnswerKey) -> Result<String, AnswerKeyJsonError> {
    serde_json::to_string(key).map_err(AnswerKeyJsonError::from)
}

/// Serializes an `AnswerKey` to a formatted, pretty-printed JSON string.
pub fn to_json_pretty(key: &AnswerKey) -> Result<String, AnswerKeyJsonError> {
    serde_json::to_string_pretty(key).map_err(AnswerKeyJsonError::from)
}

/// Deserializes and structurally validates an `AnswerKey` from a JSON string.
///
/// # Validation
/// - Enforces `schema_version == CURRENT_ANSWER_KEY_SCHEMA_VERSION` (1).
/// - Enforces non-empty `key_id` and `template_id`.
/// - Enforces uniqueness of `question_id` within the key.
/// - Enforces non-empty `correct_options` without empty or duplicate tokens.
/// - Validates marking rule invariants for default rule and any question overrides.
pub fn from_json_str(json: &str) -> Result<AnswerKey, AnswerKeyJsonError> {
    let key: AnswerKey = serde_json::from_str(json).map_err(AnswerKeyJsonError::from)?;
    validate_json_answer_key_structure(&key)?;
    Ok(key)
}

/// Deserializes and structurally validates an `AnswerKey` from a generic reader.
pub fn from_json_reader<R: Read>(reader: R) -> Result<AnswerKey, AnswerKeyJsonError> {
    let key: AnswerKey = serde_json::from_reader(reader).map_err(AnswerKeyJsonError::from)?;
    validate_json_answer_key_structure(&key)?;
    Ok(key)
}

/// Validates internal domain invariants of an unverified parsed `AnswerKey`.
fn validate_json_answer_key_structure(key: &AnswerKey) -> Result<(), AnswerKeyJsonError> {
    if key.schema_version != CURRENT_ANSWER_KEY_SCHEMA_VERSION {
        return Err(AnswerKeyJsonError::UnsupportedSchemaVersion {
            version: key.schema_version,
            expected: CURRENT_ANSWER_KEY_SCHEMA_VERSION,
        });
    }

    if key.key_id.trim().is_empty() {
        return Err(AnswerKeyJsonError::EmptyField {
            field: "key_id".to_string(),
        });
    }

    if key.template_id.trim().is_empty() {
        return Err(AnswerKeyJsonError::EmptyField {
            field: "template_id".to_string(),
        });
    }

    key.default_marking
        .validate()
        .map_err(|source| AnswerKeyJsonError::InvalidDefaultMarkingRule { source })?;

    let mut seen_question_ids = HashSet::new();
    for q in &key.questions {
        let trimmed_qid = q.question_id.trim();
        if trimmed_qid.is_empty() {
            return Err(AnswerKeyJsonError::EmptyField {
                field: "question_id".to_string(),
            });
        }

        if !seen_question_ids.insert(q.question_id.clone()) {
            return Err(AnswerKeyJsonError::DuplicateQuestionId {
                question_id: q.question_id.clone(),
            });
        }

        if q.correct_options.is_empty() {
            return Err(AnswerKeyJsonError::EmptyCorrectOptions {
                question_id: q.question_id.clone(),
            });
        }

        let mut seen_options = HashSet::new();
        for opt in &q.correct_options {
            let trimmed_opt = opt.trim();
            if trimmed_opt.is_empty() {
                return Err(AnswerKeyJsonError::EmptyOptionToken {
                    question_id: q.question_id.clone(),
                });
            }
            if !seen_options.insert(trimmed_opt.to_string()) {
                return Err(AnswerKeyJsonError::DuplicateOptionLabel {
                    question_id: q.question_id.clone(),
                    option: opt.clone(),
                });
            }
        }

        if let Some(ref rule) = q.marking_rule {
            rule.validate()
                .map_err(|source| AnswerKeyJsonError::InvalidQuestionMarkingRule {
                    question_id: q.question_id.clone(),
                    source,
                })?;
        }
    }

    Ok(())
}
