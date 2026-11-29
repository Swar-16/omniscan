//! Candidate ID digit column classification and six-digit identifier decoding.
//!
//! Milestone M5 Phase 5B implements deterministic column interpretation under strict
//! multiple-mark precedence and assembles canonical six-character identifiers while
//! strictly preserving leading zeros and propagating partial, blank, or ambiguous evidence.

use serde::{Deserialize, Serialize};

use crate::candidate::error::{CandidateDecodingError, Result};
use crate::recognition::classification::{
    classify_bubble, BubbleClassification, ClassificationReason, ClassificationState,
    ClassifierConfig,
};
use crate::recognition::sampling::{BubbleMeasurement, CandidateIdMeasurement};

/// Canonical number of columns in the candidate ID grid.
pub const CANDIDATE_ID_COLUMN_COUNT: usize = 6;

/// Canonical number of digit options per column (digits '0' through '9').
pub const CANDIDATE_ID_DIGITS_PER_COLUMN: usize = 10;

/// Positional interpretation outcome for a single candidate ID digit column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DigitColumnOutcome {
    /// Exactly one digit bubble is confidently filled, remaining 9 blank, margin satisfied.
    Decoded {
        digit: char,
        confidence: f64,
        fill_ratio: f64,
    },
    /// All ten digit bubbles in the column are confidently blank.
    Blank { mean_confidence: f64 },
    /// Two or more digit bubbles are confidently classified as [`ClassificationState::Filled`].
    Multiple {
        digits: Vec<char>,
        confidences: Vec<f64>,
    },
    /// One or more bubbles are uncertain (marginal, erasure, smudge, margin defect, clipping).
    Uncertain {
        reason: ClassificationReason,
        contending_digits: Vec<char>,
    },
}

impl DigitColumnOutcome {
    /// Returns `true` if this column resolved cleanly to a single decoded digit.
    pub fn is_decoded(&self) -> bool {
        matches!(self, Self::Decoded { .. })
    }

    /// Returns `true` if all options in this column were cleanly blank.
    pub fn is_blank(&self) -> bool {
        matches!(self, Self::Blank { .. })
    }

    /// Returns `true` if this column exhibited multiple filled marks.
    pub fn is_multiple(&self) -> bool {
        matches!(self, Self::Multiple { .. })
    }

    /// Returns `true` if this column is uncertain.
    pub fn is_uncertain(&self) -> bool {
        matches!(self, Self::Uncertain { .. })
    }

    /// Returns the decoded digit character if resolved, or `None` otherwise.
    pub fn decoded_digit(&self) -> Option<char> {
        match self {
            Self::Decoded { digit, .. } => Some(*digit),
            _ => None,
        }
    }

    /// Returns a single display character representing this column:
    /// the decoded digit `'0'..='9'`, `'_'` for blank, or `'?'` for multiple/uncertain.
    pub fn display_char(&self) -> char {
        match self {
            Self::Decoded { digit, .. } => *digit,
            Self::Blank { .. } => '_',
            Self::Multiple { .. } | Self::Uncertain { .. } => '?',
        }
    }

    /// Returns the column confidence score in `[0.0, 1.0]`.
    pub fn confidence(&self) -> f64 {
        match self {
            Self::Decoded { confidence, .. } => *confidence,
            Self::Blank { mean_confidence } => *mean_confidence,
            Self::Multiple { .. } | Self::Uncertain { .. } => 0.0,
        }
    }
}

/// Comprehensive classification record for a candidate ID column, retaining original bubble evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassifiedDigitColumn {
    /// Zero-based column index (0 = most significant, 5 = least significant).
    pub column_index: usize,
    /// High-level positional outcome.
    pub outcome: DigitColumnOutcome,
    /// Original M4 classifications for all bubbles in this column.
    pub classifications: Vec<BubbleClassification>,
    /// Winning margin over runner-up, if a single filled bubble was present.
    pub winning_margin: Option<f64>,
}

impl ClassifiedDigitColumn {
    /// Returns `true` if this column resolved cleanly to a single decoded digit.
    pub fn is_decoded(&self) -> bool {
        self.outcome.is_decoded()
    }

    /// Returns the decoded digit character if resolved, or `None` otherwise.
    pub fn digit(&self) -> Option<char> {
        self.outcome.decoded_digit()
    }
}

/// Result of assembling the six candidate ID digit columns into an identifier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecodedCandidateId {
    /// All 6 digit columns resolved cleanly to single numeric digits.
    Complete {
        /// Canonical 6-character identifier string (e.g. `"004271"`), preserving leading zeros.
        candidate_id: String,
        /// Mean confidence score across all six columns in `[0.0, 1.0]`.
        confidence: f64,
        /// Positional array of the six decoded digits.
        digits: [char; CANDIDATE_ID_COLUMN_COUNT],
    },
    /// One or more digit columns could not be cleanly resolved.
    Partial {
        /// 6-character display string with `'?'` for unresolved positions (e.g. `"00?271"`).
        display_code: String,
        /// Explicit positional outcomes across all six columns.
        columns: Vec<DigitColumnOutcome>,
    },
    /// All 6 digit columns were completely blank.
    Blank {
        /// Display string of 6 blanks: `"______"`.
        display_code: String,
    },
}

impl DecodedCandidateId {
    /// Returns `true` if all six columns decoded cleanly.
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Complete { .. })
    }

    /// Returns `true` if decoding was partial (one or more unresolved columns).
    pub fn is_partial(&self) -> bool {
        matches!(self, Self::Partial { .. })
    }

    /// Returns `true` if all six columns were blank.
    pub fn is_blank(&self) -> bool {
        matches!(self, Self::Blank { .. })
    }

    /// Returns the canonical six-digit string if complete, or `None` if partial or blank.
    pub fn candidate_id(&self) -> Option<&str> {
        match self {
            Self::Complete { candidate_id, .. } => Some(candidate_id.as_str()),
            _ => None,
        }
    }

    /// Returns the six-character display code (`candidate_id`, `"00?271"`, or `"______"`).
    pub fn display_code(&self) -> &str {
        match self {
            Self::Complete { candidate_id, .. } => candidate_id.as_str(),
            Self::Partial { display_code, .. } => display_code.as_str(),
            Self::Blank { display_code } => display_code.as_str(),
        }
    }

    /// Returns the overall confidence score, if complete.
    pub fn confidence(&self) -> Option<f64> {
        match self {
            Self::Complete { confidence, .. } => Some(*confidence),
            _ => None,
        }
    }
}

/// Full candidate ID decoding bundle containing the overall result and per-column diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateIdDecodingResult {
    /// Overall optical decoding result.
    pub decoded: DecodedCandidateId,
    /// Detailed diagnostic outcomes and bubble classifications for all columns.
    pub columns: Vec<ClassifiedDigitColumn>,
}

impl CandidateIdDecodingResult {
    /// Returns `true` if all six columns decoded cleanly.
    pub fn is_complete(&self) -> bool {
        self.decoded.is_complete()
    }

    /// Returns the canonical candidate ID string if complete.
    pub fn candidate_id(&self) -> Option<&str> {
        self.decoded.candidate_id()
    }

    /// Returns the 6-character display representation.
    pub fn display_code(&self) -> &str {
        self.decoded.display_code()
    }

    /// Returns the overall confidence if complete.
    pub fn confidence(&self) -> Option<f64> {
        self.decoded.confidence()
    }

    /// Returns the vector of positional column outcomes.
    pub fn column_outcomes(&self) -> Vec<DigitColumnOutcome> {
        self.columns.iter().map(|c| c.outcome.clone()).collect()
    }
}

/// Internal helper to evaluate the 6 precedence rules on a column of digit options.
fn interpret_digit_column(
    options: &[BubbleMeasurement],
    config: &ClassifierConfig,
) -> (DigitColumnOutcome, Vec<BubbleClassification>, Option<f64>) {
    if options.is_empty() {
        return (
            DigitColumnOutcome::Uncertain {
                reason: ClassificationReason::MissingFeatures,
                contending_digits: Vec::new(),
            },
            Vec::new(),
            None,
        );
    }

    // 1. Initial bubble classification using M4's classify_bubble without margin mutation
    let initial_classifications: Vec<BubbleClassification> = options
        .iter()
        .map(|opt| classify_bubble(opt, config))
        .collect();

    // 2. Partition by ClassificationState
    struct FilledEntry {
        digit: char,
        fill: f64,
        confidence: f64,
        index: usize,
    }

    struct BlankEntry {
        confidence: f64,
    }

    struct UncertainEntry {
        digit: char,
        reason: ClassificationReason,
    }

    let mut confidently_filled = Vec::new();
    let mut confidently_blank = Vec::new();
    let mut uncertain = Vec::new();

    for (idx, (opt, class)) in options.iter().zip(&initial_classifications).enumerate() {
        let digit = opt
            .label
            .chars()
            .next()
            .unwrap_or_else(|| (b'0' + (idx as u8)) as char);
        let fill = opt.features.as_ref().map_or(0.0, |f| f.composite_fill);

        match class.state {
            ClassificationState::Filled => {
                confidently_filled.push(FilledEntry {
                    digit,
                    fill,
                    confidence: class.confidence,
                    index: idx,
                });
            }
            ClassificationState::Blank => {
                confidently_blank.push(BlankEntry {
                    confidence: class.confidence,
                });
            }
            ClassificationState::Uncertain => {
                uncertain.push(UncertainEntry {
                    digit,
                    reason: class.reason,
                });
            }
        }
    }

    // 3. Evaluate Decision Precedence

    // Precedence 1: Two or More Confidently Filled
    if confidently_filled.len() >= 2 {
        let digits = confidently_filled.iter().map(|f| f.digit).collect();
        let confidences = confidently_filled.iter().map(|f| f.confidence).collect();
        return (
            DigitColumnOutcome::Multiple {
                digits,
                confidences,
            },
            initial_classifications,
            None,
        );
    }

    // Precedence 2: Exactly One Confidently Filled AND At Least One Uncertain
    if confidently_filled.len() == 1 && !uncertain.is_empty() {
        let primary_reason = uncertain[0].reason;
        let mut contending = vec![confidently_filled[0].digit];
        contending.extend(uncertain.iter().map(|u| u.digit));
        return (
            DigitColumnOutcome::Uncertain {
                reason: primary_reason,
                contending_digits: contending,
            },
            initial_classifications,
            None,
        );
    }

    // Precedence 3: Zero Confidently Filled AND At Least One Uncertain
    if confidently_filled.is_empty() && !uncertain.is_empty() {
        let primary_reason = uncertain[0].reason;
        let contending = uncertain.iter().map(|u| u.digit).collect();
        return (
            DigitColumnOutcome::Uncertain {
                reason: primary_reason,
                contending_digits: contending,
            },
            initial_classifications,
            None,
        );
    }

    // Precedence 4: Exactly One Confidently Filled AND Remaining Nine Confidently Blank
    if confidently_filled.len() == 1 && uncertain.is_empty() {
        let winner = &confidently_filled[0];

        // Margin Verification: determine runner-up fill
        let runner_up_fill = options
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != winner.index)
            .filter_map(|(_, opt)| opt.features.as_ref().map(|f| f.composite_fill))
            .fold(0.0_f64, f64::max);

        let margin = winner.fill - runner_up_fill;

        if margin >= config.min_winning_margin - 1e-9 {
            return (
                DigitColumnOutcome::Decoded {
                    digit: winner.digit,
                    confidence: winner.confidence,
                    fill_ratio: winner.fill,
                },
                initial_classifications,
                Some(margin),
            );
        } else {
            return (
                DigitColumnOutcome::Uncertain {
                    reason: ClassificationReason::InsufficientMargin,
                    contending_digits: vec![winner.digit],
                },
                initial_classifications,
                Some(margin),
            );
        }
    }

    // Precedence 5: All Ten Confidently Blank
    if confidently_blank.len() == options.len() && !confidently_blank.is_empty() {
        let mean_conf = confidently_blank.iter().map(|b| b.confidence).sum::<f64>()
            / (confidently_blank.len() as f64);
        return (
            DigitColumnOutcome::Blank {
                mean_confidence: mean_conf.clamp(0.0, 1.0),
            },
            initial_classifications,
            None,
        );
    }

    // Fallback
    (
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::MarginalFill,
            contending_digits: Vec::new(),
        },
        initial_classifications,
        None,
    )
}

/// Classifies a column of 10 digit options and returns its [`DigitColumnOutcome`].
pub fn classify_digit_column(
    options: &[BubbleMeasurement],
    config: &ClassifierConfig,
) -> DigitColumnOutcome {
    let (outcome, _, _) = interpret_digit_column(options, config);
    outcome
}

/// Classifies a candidate ID column and returns a complete [`ClassifiedDigitColumn`]
/// including original M4 bubble classifications and margin evidence.
pub fn classify_digit_column_full(
    column_index: usize,
    options: &[BubbleMeasurement],
    config: &ClassifierConfig,
) -> Result<ClassifiedDigitColumn> {
    config
        .validate()
        .map_err(|e| CandidateDecodingError::InvalidConfig(e.to_string()))?;

    if options.len() != CANDIDATE_ID_DIGITS_PER_COLUMN {
        return Err(CandidateDecodingError::IncorrectBubbleCount {
            column: column_index,
            expected: CANDIDATE_ID_DIGITS_PER_COLUMN,
            actual: options.len(),
        });
    }

    // Validate digit labels
    let mut seen_digits = [false; CANDIDATE_ID_DIGITS_PER_COLUMN];
    for opt in options {
        if opt.label.len() != 1 {
            return Err(CandidateDecodingError::UnexpectedDigitLabel {
                column: column_index,
                label: opt.label.clone(),
            });
        }
        let ch = opt.label.chars().next().unwrap();
        if !ch.is_ascii_digit() {
            return Err(CandidateDecodingError::UnexpectedDigitLabel {
                column: column_index,
                label: opt.label.clone(),
            });
        }
        let val = (ch as u8 - b'0') as usize;
        if seen_digits[val] {
            return Err(CandidateDecodingError::DuplicateDigitLabel {
                column: column_index,
                label: opt.label.clone(),
            });
        }
        seen_digits[val] = true;
    }

    let (outcome, classifications, winning_margin) = interpret_digit_column(options, config);

    Ok(ClassifiedDigitColumn {
        column_index,
        outcome,
        classifications,
        winning_margin,
    })
}

/// Validates structural integrity of a [`CandidateIdMeasurement`] and returns columns sorted by index.
fn validate_and_order_columns(
    measurement: &CandidateIdMeasurement,
) -> Result<Vec<&crate::recognition::sampling::DigitColumnMeasurement>> {
    if measurement.columns.len() != CANDIDATE_ID_COLUMN_COUNT {
        return Err(CandidateDecodingError::IncorrectColumnCount {
            expected: CANDIDATE_ID_COLUMN_COUNT,
            actual: measurement.columns.len(),
        });
    }

    let mut sorted_cols: Vec<_> = measurement.columns.iter().collect();
    sorted_cols.sort_by_key(|c| c.column_index);

    let mut seen_indices = [false; CANDIDATE_ID_COLUMN_COUNT];
    for col in &sorted_cols {
        if col.column_index >= CANDIDATE_ID_COLUMN_COUNT {
            return Err(CandidateDecodingError::DuplicateColumnIndex {
                column: col.column_index,
            });
        }
        if seen_indices[col.column_index] {
            return Err(CandidateDecodingError::DuplicateColumnIndex {
                column: col.column_index,
            });
        }
        seen_indices[col.column_index] = true;
    }

    for (expected, seen) in seen_indices.iter().enumerate() {
        if !*seen {
            return Err(CandidateDecodingError::MissingColumnIndex { expected });
        }
    }

    Ok(sorted_cols)
}

/// Decodes a candidate ID measurement into a full [`CandidateIdDecodingResult`].
pub fn decode_candidate_id_full(
    measurement: &CandidateIdMeasurement,
    config: &ClassifierConfig,
) -> Result<CandidateIdDecodingResult> {
    config
        .validate()
        .map_err(|e| CandidateDecodingError::InvalidConfig(e.to_string()))?;

    let ordered_columns = validate_and_order_columns(measurement)?;

    let mut classified_columns = Vec::with_capacity(CANDIDATE_ID_COLUMN_COUNT);
    for col in ordered_columns {
        let classified = classify_digit_column_full(col.column_index, &col.options, config)?;
        classified_columns.push(classified);
    }

    // Assemble overall DecodedCandidateId
    let all_decoded = classified_columns.iter().all(|c| c.is_decoded());
    let all_blank = classified_columns.iter().all(|c| c.outcome.is_blank());

    let decoded = if all_decoded {
        let mut digits = [' '; CANDIDATE_ID_COLUMN_COUNT];
        let mut sum_conf = 0.0;
        let mut id_str = String::with_capacity(CANDIDATE_ID_COLUMN_COUNT);

        for (i, c) in classified_columns.iter().enumerate() {
            let digit = c
                .digit()
                .expect("Digit must exist when all_decoded is true");
            digits[i] = digit;
            id_str.push(digit);
            sum_conf += c.outcome.confidence();
        }

        let mean_conf = (sum_conf / (CANDIDATE_ID_COLUMN_COUNT as f64)).clamp(0.0, 1.0);

        DecodedCandidateId::Complete {
            candidate_id: id_str,
            confidence: mean_conf,
            digits,
        }
    } else if all_blank {
        DecodedCandidateId::Blank {
            display_code: "______".to_string(),
        }
    } else {
        let mut display_code = String::with_capacity(CANDIDATE_ID_COLUMN_COUNT);
        let mut outcomes = Vec::with_capacity(CANDIDATE_ID_COLUMN_COUNT);

        for c in &classified_columns {
            outcomes.push(c.outcome.clone());
            display_code.push(c.outcome.display_char());
        }

        DecodedCandidateId::Partial {
            display_code,
            columns: outcomes,
        }
    };

    Ok(CandidateIdDecodingResult {
        decoded,
        columns: classified_columns,
    })
}

/// Decodes an optional candidate ID measurement from a sheet measurement.
///
/// Returns `Ok(None)` if `measurement` is `None` (e.g. templates without a candidate ID grid).
/// If `measurement` is `Some(meas)`, returns `Ok(Some(decoded))` or a validation error.
pub fn decode_optional_candidate_id(
    measurement: Option<&CandidateIdMeasurement>,
    config: &ClassifierConfig,
) -> Result<Option<DecodedCandidateId>> {
    match measurement {
        Some(meas) => decode_candidate_id_with_config(meas, config).map(Some),
        None => Ok(None),
    }
}

/// Decodes an optional candidate ID measurement, requiring it to be present.
///
/// Returns `Err(CandidateDecodingError::MissingMeasurement)` if `measurement` is `None`.
pub fn decode_required_candidate_id(
    measurement: Option<&CandidateIdMeasurement>,
    config: &ClassifierConfig,
) -> Result<DecodedCandidateId> {
    match measurement {
        Some(meas) => decode_candidate_id_with_config(meas, config),
        None => Err(CandidateDecodingError::MissingMeasurement),
    }
}

/// Decodes a candidate ID measurement using a custom [`ClassifierConfig`].
pub fn decode_candidate_id_with_config(
    measurement: &CandidateIdMeasurement,
    config: &ClassifierConfig,
) -> Result<DecodedCandidateId> {
    let result = decode_candidate_id_full(measurement, config)?;
    Ok(result.decoded)
}

/// Decodes a candidate ID measurement using the default [`ClassifierConfig`].
pub fn decode_candidate_id(measurement: &CandidateIdMeasurement) -> Result<DecodedCandidateId> {
    decode_candidate_id_with_config(measurement, &ClassifierConfig::default())
}
