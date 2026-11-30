//! RFC 4180 CSV parser and ingestion for assessment answer keys.
//!
//! Provides strict, deterministic CSV parsing conforming to RFC 4180, supporting
//! both semicolon (`A;C;D`) and quoted comma (`"A,C,D"`) multi-option grammars,
//! line-numbered duplicate detection, optional per-question score overrides,
//! and atomic validation.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use crate::evaluation::answer_key::{
    AnswerKey, AnswerKeyQuestion, CURRENT_ANSWER_KEY_SCHEMA_VERSION,
};
use crate::evaluation::error::AnswerKeyCsvError;
use crate::evaluation::marking::MarkingRule;
use crate::evaluation::score::Score;

/// Configuration options for assembling an `AnswerKey` from CSV input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvAnswerKeyConfig {
    /// Unique identifier for the answer key (defaults to `{template_id}-key`).
    pub key_id: String,

    /// Target template identifier matching `Template::template_id`.
    pub template_id: String,

    /// Optional human-readable name.
    pub name: Option<String>,

    /// Optional detailed description.
    pub description: Option<String>,

    /// Default marking rule applied to questions without CSV mark overrides.
    pub default_marking: MarkingRule,
}

impl CsvAnswerKeyConfig {
    /// Creates a configuration with the given `template_id` and default marking rule.
    pub fn new(template_id: impl Into<String>) -> Self {
        let t_id = template_id.into();
        let key_id = format!("{t_id}-key");
        Self {
            key_id,
            template_id: t_id,
            name: None,
            description: None,
            default_marking: MarkingRule::default(),
        }
    }

    /// Sets an explicit `key_id`.
    pub fn with_key_id(mut self, key_id: impl Into<String>) -> Self {
        self.key_id = key_id.into();
        self
    }

    /// Sets an optional human-readable name.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets an optional detailed description.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the default marking rule.
    pub fn with_default_marking(mut self, default_marking: MarkingRule) -> Self {
        self.default_marking = default_marking;
        self
    }
}

/// Parses an `AnswerKey` from a CSV string using the provided configuration.
pub fn parse_csv_answer_key_str(
    csv_data: &str,
    config: &CsvAnswerKeyConfig,
) -> Result<AnswerKey, AnswerKeyCsvError> {
    parse_csv_answer_key(csv_data.as_bytes(), config)
}

/// Parses an `AnswerKey` from an RFC 4180 CSV reader using the provided configuration.
pub fn parse_csv_answer_key<R: Read>(
    reader: R,
    config: &CsvAnswerKeyConfig,
) -> Result<AnswerKey, AnswerKeyCsvError> {
    config
        .default_marking
        .validate()
        .map_err(|source| AnswerKeyCsvError::InvalidMarkingRule {
            line: 1,
            question_id: "<default>".to_string(),
            source,
        })?;

    let questions = parse_csv_questions(reader, &config.default_marking)?;

    Ok(AnswerKey {
        schema_version: CURRENT_ANSWER_KEY_SCHEMA_VERSION,
        key_id: config.key_id.clone(),
        template_id: config.template_id.clone(),
        name: config.name.clone(),
        description: config.description.clone(),
        default_marking: config.default_marking.clone(),
        questions,
    })
}

/// Ingests and strictly validates question records from an RFC 4180 CSV reader.
pub fn parse_csv_questions<R: Read>(
    reader: R,
    default_marking: &MarkingRule,
) -> Result<Vec<AnswerKeyQuestion>, AnswerKeyCsvError> {
    let mut csv_reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::None)
        .from_reader(reader);

    let headers = csv_reader
        .headers()
        .map_err(|e| convert_csv_error(&e, 1))?
        .clone();

    if headers.is_empty() {
        return Err(AnswerKeyCsvError::NoRecordsFound);
    }

    let mut question_id_col = None;
    let mut correct_options_col = None;
    let mut marks_correct_col = None;
    let mut marks_incorrect_col = None;
    let mut marks_unattempted_col = None;
    let mut explanation_col = None;

    let mut seen_headers = HashSet::new();

    for (idx, raw_header) in headers.iter().enumerate() {
        let cleaned = raw_header
            .strip_prefix('\u{feff}')
            .unwrap_or(raw_header)
            .trim();
        let lower = cleaned.to_lowercase();

        if !seen_headers.insert(lower.clone()) {
            return Err(AnswerKeyCsvError::DuplicateHeader {
                header: cleaned.to_string(),
                line: 1,
            });
        }

        match lower.as_str() {
            "question_id" | "question" | "id" => question_id_col = Some(idx),
            "correct_options" | "correct_option" | "answer" | "keys" => {
                correct_options_col = Some(idx)
            }
            "marks_correct" | "mark_correct" | "marks" | "points" => marks_correct_col = Some(idx),
            "marks_incorrect" | "mark_incorrect" | "penalty" => marks_incorrect_col = Some(idx),
            "marks_unattempted" | "unattempted" => marks_unattempted_col = Some(idx),
            "explanation" | "notes" | "solution" => explanation_col = Some(idx),
            _ => {} // extra unknown columns safely ignored
        }
    }

    let mut missing_headers = Vec::new();
    if question_id_col.is_none() {
        missing_headers.push("question_id".to_string());
    }
    if correct_options_col.is_none() {
        missing_headers.push("correct_options".to_string());
    }
    if !missing_headers.is_empty() {
        return Err(AnswerKeyCsvError::MissingRequiredHeader {
            missing_headers,
            line: 1,
        });
    }

    let question_id_idx = question_id_col.unwrap();
    let correct_options_idx = correct_options_col.unwrap();
    let header_count = headers.len();

    let mut seen_question_ids: HashMap<String, usize> = HashMap::new();
    let mut questions = Vec::new();
    let mut line_counter = 1;

    for record_res in csv_reader.records() {
        line_counter += 1;
        let record = record_res.map_err(|e| convert_csv_error(&e, line_counter))?;

        let line = record
            .position()
            .map(|p| p.line() as usize)
            .unwrap_or(line_counter);
        line_counter = line;

        // Skip completely empty or whitespace-only records
        if record.iter().all(|field| field.trim().is_empty()) {
            continue;
        }

        if record.len() != header_count {
            return Err(AnswerKeyCsvError::InvalidRecordLength {
                line,
                expected: header_count,
                actual: record.len(),
            });
        }

        // 1. Validate question_id
        let raw_qid = &record[question_id_idx];
        let qid = raw_qid.trim();
        if qid.is_empty() {
            return Err(AnswerKeyCsvError::EmptyQuestionId { line });
        }

        // Duplicate question ID check (reporting physical line numbers)
        if let Some(&orig_line) = seen_question_ids.get(qid) {
            return Err(AnswerKeyCsvError::DuplicateQuestionId {
                question_id: qid.to_string(),
                line,
                original_line: orig_line,
            });
        }
        seen_question_ids.insert(qid.to_string(), line);

        // 2. Validate and parse correct_options
        let raw_options = &record[correct_options_idx];
        let trimmed_options = raw_options.trim();
        if trimmed_options.is_empty() {
            return Err(AnswerKeyCsvError::EmptyCorrectOptions {
                line,
                question_id: qid.to_string(),
            });
        }

        let correct_options = parse_csv_correct_options(trimmed_options, line, qid)?;

        // 3. Optional per-question score overrides
        let mut custom_marks_correct = None;
        let mut custom_marks_incorrect = None;
        let mut custom_marks_unattempted = None;

        if let Some(idx) = marks_correct_col {
            let field_val = record[idx].trim();
            if !field_val.is_empty() {
                let score = Score::parse_ascii_decimal(field_val).map_err(|source| {
                    AnswerKeyCsvError::InvalidScore {
                        line,
                        question_id: qid.to_string(),
                        field: "marks_correct".to_string(),
                        source,
                    }
                })?;
                custom_marks_correct = Some(score);
            }
        }

        if let Some(idx) = marks_incorrect_col {
            let field_val = record[idx].trim();
            if !field_val.is_empty() {
                let score = Score::parse_ascii_decimal(field_val).map_err(|source| {
                    AnswerKeyCsvError::InvalidScore {
                        line,
                        question_id: qid.to_string(),
                        field: "marks_incorrect".to_string(),
                        source,
                    }
                })?;
                custom_marks_incorrect = Some(score);
            }
        }

        if let Some(idx) = marks_unattempted_col {
            let field_val = record[idx].trim();
            if !field_val.is_empty() {
                let score = Score::parse_ascii_decimal(field_val).map_err(|source| {
                    AnswerKeyCsvError::InvalidScore {
                        line,
                        question_id: qid.to_string(),
                        field: "marks_unattempted".to_string(),
                        source,
                    }
                })?;
                custom_marks_unattempted = Some(score);
            }
        }

        let marking_rule = if custom_marks_correct.is_some()
            || custom_marks_incorrect.is_some()
            || custom_marks_unattempted.is_some()
        {
            let incorrect_score = custom_marks_incorrect.unwrap_or(default_marking.incorrect);
            let rule = MarkingRule {
                correct: custom_marks_correct.unwrap_or(default_marking.correct),
                incorrect: incorrect_score,
                unattempted: custom_marks_unattempted.unwrap_or(default_marking.unattempted),
                ambiguous: default_marking.ambiguous,
                multiple: incorrect_score,
                partial_credit_policy: default_marking.partial_credit_policy,
            };
            rule.validate()
                .map_err(|source| AnswerKeyCsvError::InvalidMarkingRule {
                    line,
                    question_id: qid.to_string(),
                    source,
                })?;
            Some(rule)
        } else {
            None
        };

        // 4. Optional explanation
        let explanation = explanation_col.and_then(|idx| {
            let exp = record[idx].trim();
            if exp.is_empty() {
                None
            } else {
                Some(exp.to_string())
            }
        });

        questions.push(AnswerKeyQuestion {
            question_id: qid.to_string(),
            correct_options,
            marking_rule,
            explanation,
        });
    }

    if questions.is_empty() {
        return Err(AnswerKeyCsvError::NoRecordsFound);
    }

    Ok(questions)
}

/// Parses and validates multi-select correct option tokens from a CSV cell.
///
/// Supports semicolon separation (`A;C;D`) and quoted comma separation (`"A,C,D"`).
/// Rejects mixed delimiters, empty tokens, and duplicate options within a question.
fn parse_csv_correct_options(
    raw: &str,
    line: usize,
    question_id: &str,
) -> Result<Vec<String>, AnswerKeyCsvError> {
    let has_semicolon = raw.contains(';');
    let has_comma = raw.contains(',');

    if has_semicolon && has_comma {
        return Err(AnswerKeyCsvError::MixedOptionDelimiters {
            line,
            question_id: question_id.to_string(),
        });
    }

    let tokens: Vec<&str> = if has_semicolon {
        raw.split(';').collect()
    } else if has_comma {
        raw.split(',').collect()
    } else {
        vec![raw]
    };

    let mut result = Vec::with_capacity(tokens.len());
    let mut seen = HashSet::with_capacity(tokens.len());

    for raw_tok in tokens {
        let tok = raw_tok.trim();
        if tok.is_empty() {
            return Err(AnswerKeyCsvError::EmptyOptionToken {
                line,
                question_id: question_id.to_string(),
            });
        }

        if !seen.insert(tok.to_string()) {
            return Err(AnswerKeyCsvError::DuplicateOptionLabel {
                line,
                question_id: question_id.to_string(),
                option: tok.to_string(),
            });
        }

        result.push(tok.to_string());
    }

    Ok(result)
}

/// Converts an underlying `csv::Error` into a typed `AnswerKeyCsvError`.
fn convert_csv_error(e: &csv::Error, fallback_line: usize) -> AnswerKeyCsvError {
    let line = e
        .position()
        .map(|p| p.line() as usize)
        .unwrap_or(fallback_line);
    if e.is_io_error() {
        AnswerKeyCsvError::IoError {
            message: e.to_string(),
        }
    } else {
        let msg = e.to_string();
        if msg.to_lowercase().contains("utf-8") || msg.to_lowercase().contains("utf8") {
            AnswerKeyCsvError::Utf8Error { line, message: msg }
        } else {
            AnswerKeyCsvError::CsvSyntax {
                line: Some(line),
                message: msg,
            }
        }
    }
}
