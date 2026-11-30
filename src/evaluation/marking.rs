//! Domain models for marking rules and partial-credit policies.

use crate::evaluation::error::MarkingRuleValidationError;
use crate::evaluation::score::Score;
use serde::{Deserialize, Serialize};

/// Partial credit calculation policy for multiple-select questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartialCreditPolicy {
    /// Full marks if exact match, otherwise incorrect penalty (default).
    #[default]
    AllOrNothing,

    /// Proportional marks for correct options if zero incorrect options marked; full penalty if any wrong option marked.
    ProportionalStrict,

    /// Proportional marks for correct options minus proportional deductions for marked incorrect options.
    ProportionalWithPenalty,

    /// Discrete integer steps (+1 point per correct option if no wrong options marked, full penalty on wrong options).
    DiscretePerOption,
}

/// Hierarchical marking rule configuration specifying score awards and penalties.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MarkingRule {
    /// Marks awarded for fully correct response (must be strictly positive).
    pub correct: Score,

    /// Penalty marks configured for incorrect response (must be non-positive).
    pub incorrect: Score,

    /// Marks awarded for unattempted response (must be non-positive, typically 0.000).
    #[serde(default)]
    pub unattempted: Score,

    /// Marks awarded for ambiguous responses (must be non-positive, typically 0.000).
    #[serde(default)]
    pub ambiguous: Score,

    /// Marks awarded for conflicting multiple marks on single-choice questions (must be non-positive).
    #[serde(default)]
    pub multiple: Score,

    /// Partial credit calculation policy for multiple-select questions.
    #[serde(default)]
    pub partial_credit_policy: PartialCreditPolicy,
}

impl Default for MarkingRule {
    fn default() -> Self {
        Self {
            correct: Score::from_millimarks_unchecked(1000), // +1.000
            incorrect: Score::ZERO,
            unattempted: Score::ZERO,
            ambiguous: Score::ZERO,
            multiple: Score::ZERO,
            partial_credit_policy: PartialCreditPolicy::AllOrNothing,
        }
    }
}

impl MarkingRule {
    /// Constructs a standard positive-only marking rule (+1.000 correct, 0.000 incorrect).
    pub fn standard_positive() -> Self {
        Self::default()
    }

    /// Constructs a standard negative-marking rule (e.g. +4.000 correct, -1.000 incorrect).
    pub fn negative_marking(correct: Score, incorrect: Score) -> Self {
        Self {
            correct,
            incorrect,
            unattempted: Score::ZERO,
            ambiguous: Score::ZERO,
            multiple: incorrect,
            partial_credit_policy: PartialCreditPolicy::AllOrNothing,
        }
    }

    /// Constructs a JEE-style multi-select marking rule with discrete step partial credit.
    pub fn jee_advanced_step(correct: Score, incorrect: Score) -> Self {
        Self {
            correct,
            incorrect,
            unattempted: Score::ZERO,
            ambiguous: Score::ZERO,
            multiple: incorrect,
            partial_credit_policy: PartialCreditPolicy::DiscretePerOption,
        }
    }

    /// Validates marking rule score invariants.
    ///
    /// # Invariants
    /// - `correct` must be strictly positive (> 0.000).
    /// - `incorrect` must be non-positive (<= 0.000).
    /// - `unattempted` must be non-positive (<= 0.000).
    /// - `multiple` must be non-positive (<= 0.000).
    /// - `ambiguous` must be non-positive (<= 0.000).
    pub fn validate(&self) -> Result<(), MarkingRuleValidationError> {
        if !self.correct.is_positive() {
            return Err(MarkingRuleValidationError::NonPositiveCorrectScore(
                self.correct,
            ));
        }

        if self.incorrect.is_positive() {
            return Err(MarkingRuleValidationError::PositiveIncorrectScore(
                self.incorrect,
            ));
        }

        if self.unattempted.is_positive() {
            return Err(MarkingRuleValidationError::PositiveUnattemptedScore(
                self.unattempted,
            ));
        }

        if self.multiple.is_positive() {
            return Err(MarkingRuleValidationError::PositiveMultipleScore(
                self.multiple,
            ));
        }

        if self.ambiguous.is_positive() {
            return Err(MarkingRuleValidationError::PositiveAmbiguousScore(
                self.ambiguous,
            ));
        }

        Ok(())
    }
}
