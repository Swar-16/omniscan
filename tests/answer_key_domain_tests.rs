use omniscan::evaluation::{
    AnswerKey, AnswerKeyBuilderError, AnswerKeyQuestion, MarkingRule, MarkingRuleValidationError,
    PartialCreditPolicy, Score, ScoreError, ScoreParseError, CURRENT_ANSWER_KEY_SCHEMA_VERSION,
};
use std::str::FromStr;

#[test]
fn test_01_score_try_from_millimarks_bounds() {
    // Valid boundary and typical values
    assert_eq!(Score::try_from_millimarks(0).unwrap().millimarks(), 0);
    assert_eq!(
        Score::try_from_millimarks(1_000).unwrap().millimarks(),
        1_000
    );
    assert_eq!(
        Score::try_from_millimarks(-1_000).unwrap().millimarks(),
        -1_000
    );
    assert_eq!(
        Score::try_from_millimarks(Score::MAX_MILLIMARKS)
            .unwrap()
            .millimarks(),
        100_000_000_000
    );
    assert_eq!(
        Score::try_from_millimarks(Score::MIN_MILLIMARKS)
            .unwrap()
            .millimarks(),
        -100_000_000_000
    );

    // Out-of-range values
    let err_high = Score::try_from_millimarks(Score::MAX_MILLIMARKS + 1).unwrap_err();
    assert_eq!(
        err_high,
        ScoreError::OutOfRange {
            millimarks: 100_000_000_001,
            min: Score::MIN_MILLIMARKS,
            max: Score::MAX_MILLIMARKS,
        }
    );

    let err_low = Score::try_from_millimarks(Score::MIN_MILLIMARKS - 1).unwrap_err();
    assert_eq!(
        err_low,
        ScoreError::OutOfRange {
            millimarks: -100_000_000_001,
            min: Score::MIN_MILLIMARKS,
            max: Score::MAX_MILLIMARKS,
        }
    );

    assert!(Score::try_from_millimarks(i64::MAX).is_err());
    assert!(Score::try_from_millimarks(i64::MIN).is_err());
}

#[test]
fn test_02_score_parse_ascii_decimal_valid() {
    // Pure integer inputs
    assert_eq!(Score::parse_ascii_decimal("4").unwrap().millimarks(), 4000);
    assert_eq!(Score::parse_ascii_decimal("+4").unwrap().millimarks(), 4000);
    assert_eq!(
        Score::parse_ascii_decimal("-1").unwrap().millimarks(),
        -1000
    );

    // One fractional digit
    assert_eq!(
        Score::parse_ascii_decimal("4.0").unwrap().millimarks(),
        4000
    );
    assert_eq!(Score::parse_ascii_decimal("0.5").unwrap().millimarks(), 500);
    assert_eq!(
        Score::parse_ascii_decimal("-0.5").unwrap().millimarks(),
        -500
    );

    // Two fractional digits
    assert_eq!(
        Score::parse_ascii_decimal("4.25").unwrap().millimarks(),
        4250
    );
    assert_eq!(
        Score::parse_ascii_decimal("-1.75").unwrap().millimarks(),
        -1750
    );
    assert_eq!(
        Score::parse_ascii_decimal("0.10").unwrap().millimarks(),
        100
    );

    // Exactly three fractional digits
    assert_eq!(
        Score::parse_ascii_decimal("4.125").unwrap().millimarks(),
        4125
    );
    assert_eq!(
        Score::parse_ascii_decimal("-1.333").unwrap().millimarks(),
        -1333
    );
    assert_eq!(Score::parse_ascii_decimal("0.001").unwrap().millimarks(), 1);
    assert_eq!(
        Score::parse_ascii_decimal("-0.001").unwrap().millimarks(),
        -1
    );

    // Boundary values
    assert_eq!(
        Score::parse_ascii_decimal("100000000")
            .unwrap()
            .millimarks(),
        100_000_000_000
    );
    assert_eq!(
        Score::parse_ascii_decimal("-100000000")
            .unwrap()
            .millimarks(),
        -100_000_000_000
    );
    assert_eq!(
        Score::parse_ascii_decimal("100000000.000")
            .unwrap()
            .millimarks(),
        100_000_000_000
    );
    assert_eq!(
        Score::parse_ascii_decimal("-100000000.000")
            .unwrap()
            .millimarks(),
        -100_000_000_000
    );

    // Whitespace trimming
    assert_eq!(
        Score::parse_ascii_decimal("  +2.500  ")
            .unwrap()
            .millimarks(),
        2500
    );
}

#[test]
fn test_03_score_parse_ascii_decimal_zero_and_negative_zero() {
    let variants = [
        "0",
        "+0",
        "-0",
        "0.0",
        "-0.0",
        "0.000",
        "-0.000",
        "  -0.000  ",
    ];
    for v in variants {
        let score = Score::parse_ascii_decimal(v).unwrap();
        assert_eq!(score, Score::ZERO);
        assert_eq!(score.millimarks(), 0);
        assert!(score.is_zero());
        assert!(!score.is_negative());
        assert!(!score.is_positive());
        assert_eq!(score.to_decimal_string(), "0.000");
    }
}

#[test]
fn test_04_score_parse_ascii_decimal_excess_precision_rejection() {
    let err1 = Score::parse_ascii_decimal("4.1255").unwrap_err();
    assert_eq!(
        err1,
        ScoreParseError::ExcessPrecision {
            value: "4.1255".to_string(),
            max_decimals: 3,
        }
    );

    let err2 = Score::parse_ascii_decimal("0.0001").unwrap_err();
    assert_eq!(
        err2,
        ScoreParseError::ExcessPrecision {
            value: "0.0001".to_string(),
            max_decimals: 3,
        }
    );

    let err3 = Score::parse_ascii_decimal("-1.23456").unwrap_err();
    assert_eq!(
        err3,
        ScoreParseError::ExcessPrecision {
            value: "-1.23456".to_string(),
            max_decimals: 3,
        }
    );
}

#[test]
fn test_05_score_parse_ascii_decimal_invalid_syntax() {
    assert_eq!(Score::parse_ascii_decimal(""), Err(ScoreParseError::Empty));
    assert_eq!(
        Score::parse_ascii_decimal("   "),
        Err(ScoreParseError::Empty)
    );

    assert!(matches!(
        Score::parse_ascii_decimal("+"),
        Err(ScoreParseError::InvalidDigit { character: '+', .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("-"),
        Err(ScoreParseError::InvalidDigit { character: '-', .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("abc"),
        Err(ScoreParseError::InvalidDigit { .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("4.a"),
        Err(ScoreParseError::InvalidDigit { character: 'a', .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("--1"),
        Err(ScoreParseError::InvalidDigit { character: '-', .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("1.2.3"),
        Err(ScoreParseError::InvalidDigit { character: '.', .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal(".5"),
        Err(ScoreParseError::InvalidDigit { character: '.', .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("4."),
        Err(ScoreParseError::InvalidDigit { character: '.', .. })
    ));
}

#[test]
fn test_06_score_parse_ascii_decimal_overflow() {
    assert!(matches!(
        Score::parse_ascii_decimal("100000001"),
        Err(ScoreParseError::Overflow { .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("-100000001"),
        Err(ScoreParseError::Overflow { .. })
    ));
    assert!(matches!(
        Score::parse_ascii_decimal("9999999999999999999999999999"),
        Err(ScoreParseError::Overflow { .. })
    ));
}

#[test]
fn test_07_score_to_decimal_string_and_display() {
    assert_eq!(
        Score::try_from_millimarks(4000)
            .unwrap()
            .to_decimal_string(),
        "4.000"
    );
    assert_eq!(
        Score::try_from_millimarks(-1000)
            .unwrap()
            .to_decimal_string(),
        "-1.000"
    );
    assert_eq!(
        Score::try_from_millimarks(250).unwrap().to_decimal_string(),
        "0.250"
    );
    assert_eq!(
        Score::try_from_millimarks(-500)
            .unwrap()
            .to_decimal_string(),
        "-0.500"
    );
    assert_eq!(
        Score::try_from_millimarks(1).unwrap().to_decimal_string(),
        "0.001"
    );
    assert_eq!(
        Score::try_from_millimarks(-1).unwrap().to_decimal_string(),
        "-0.001"
    );
    assert_eq!(
        Score::try_from_millimarks(0).unwrap().to_decimal_string(),
        "0.000"
    );
    assert_eq!(
        Score::try_from_millimarks(Score::MIN_MILLIMARKS)
            .unwrap()
            .to_decimal_string(),
        "-100000000.000"
    );

    // Display trait matches to_decimal_string
    let s = Score::try_from_millimarks(3500).unwrap();
    assert_eq!(format!("{s}"), "3.500");

    // FromStr matches parse_ascii_decimal
    let from_str = Score::from_str("3.500").unwrap();
    assert_eq!(from_str, s);
}

#[test]
fn test_08_score_checked_arithmetic() {
    let s1 = Score::try_from_millimarks(1500).unwrap();
    let s2 = Score::try_from_millimarks(2500).unwrap();

    assert_eq!(
        s1.checked_add(s2).unwrap(),
        Score::try_from_millimarks(4000).unwrap()
    );
    assert_eq!(
        s1.checked_sub(s2).unwrap(),
        Score::try_from_millimarks(-1000).unwrap()
    );

    // Boundary overflow protection
    let max = Score::try_from_millimarks(Score::MAX_MILLIMARKS).unwrap();
    let one = Score::try_from_millimarks(1).unwrap();
    assert_eq!(max.checked_add(one), None);

    let min = Score::try_from_millimarks(Score::MIN_MILLIMARKS).unwrap();
    assert_eq!(min.checked_sub(one), None);

    // Negation
    assert_eq!(
        s1.checked_neg().unwrap(),
        Score::try_from_millimarks(-1500).unwrap()
    );
    assert_eq!(min.checked_neg(), Some(max));
    assert_eq!(max.checked_neg(), Some(min));
    assert_eq!(
        Score::try_from_millimarks(-1000)
            .unwrap()
            .checked_neg()
            .unwrap(),
        Score::try_from_millimarks(1000).unwrap()
    );
}

#[test]
fn test_09_marking_rule_validation() {
    let default_rule = MarkingRule::default();
    assert!(default_rule.validate().is_ok());

    let standard = MarkingRule::standard_positive();
    assert!(standard.validate().is_ok());

    let negative = MarkingRule::negative_marking(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );
    assert!(negative.validate().is_ok());

    let jee = MarkingRule::jee_advanced_step(
        Score::try_from_millimarks(4000).unwrap(),
        Score::try_from_millimarks(-2000).unwrap(),
    );
    assert!(jee.validate().is_ok());
    assert_eq!(
        jee.partial_credit_policy,
        PartialCreditPolicy::DiscretePerOption
    );

    // Invalid: correct score is 0
    let invalid_correct_zero = MarkingRule {
        correct: Score::ZERO,
        ..default_rule.clone()
    };
    assert_eq!(
        invalid_correct_zero.validate().unwrap_err(),
        MarkingRuleValidationError::NonPositiveCorrectScore(Score::ZERO)
    );

    // Invalid: incorrect score is positive
    let invalid_incorrect_pos = MarkingRule {
        incorrect: Score::try_from_millimarks(1000).unwrap(),
        ..default_rule.clone()
    };
    assert_eq!(
        invalid_incorrect_pos.validate().unwrap_err(),
        MarkingRuleValidationError::PositiveIncorrectScore(
            Score::try_from_millimarks(1000).unwrap()
        )
    );

    // Invalid: unattempted score is positive
    let invalid_unattempted_pos = MarkingRule {
        unattempted: Score::try_from_millimarks(500).unwrap(),
        ..default_rule.clone()
    };
    assert_eq!(
        invalid_unattempted_pos.validate().unwrap_err(),
        MarkingRuleValidationError::PositiveUnattemptedScore(
            Score::try_from_millimarks(500).unwrap()
        )
    );

    // Invalid: multiple score is positive
    let invalid_multiple_pos = MarkingRule {
        multiple: Score::try_from_millimarks(100).unwrap(),
        ..default_rule.clone()
    };
    assert_eq!(
        invalid_multiple_pos.validate().unwrap_err(),
        MarkingRuleValidationError::PositiveMultipleScore(Score::try_from_millimarks(100).unwrap())
    );

    // Invalid: ambiguous score is positive
    let invalid_ambiguous_pos = MarkingRule {
        ambiguous: Score::try_from_millimarks(100).unwrap(),
        ..default_rule
    };
    assert_eq!(
        invalid_ambiguous_pos.validate().unwrap_err(),
        MarkingRuleValidationError::PositiveAmbiguousScore(
            Score::try_from_millimarks(100).unwrap()
        )
    );
}

#[test]
fn test_10_answer_key_builder_basic() {
    let key = AnswerKey::builder("math-final-2026", "standard_exam_v1")
        .name("Mathematics Final 2026")
        .description("Cohort A Master Key")
        .default_marking(MarkingRule::negative_marking(
            Score::try_from_millimarks(4000).unwrap(),
            Score::try_from_millimarks(-1000).unwrap(),
        ))
        .add_question_direct("Q1", vec!["B".to_string()])
        .unwrap()
        .add_question(
            AnswerKeyQuestion::new("Q2", vec!["A".to_string(), "C".to_string()])
                .with_marking_rule(MarkingRule::jee_advanced_step(
                    Score::try_from_millimarks(5000).unwrap(),
                    Score::try_from_millimarks(-2000).unwrap(),
                ))
                .with_explanation("Calculus fundamental theorem"),
        )
        .unwrap()
        .build()
        .unwrap();

    assert_eq!(key.schema_version, CURRENT_ANSWER_KEY_SCHEMA_VERSION);
    assert_eq!(key.key_id, "math-final-2026");
    assert_eq!(key.template_id, "standard_exam_v1");
    assert_eq!(key.name.as_deref(), Some("Mathematics Final 2026"));
    assert_eq!(key.question_count(), 2);
    assert!(!key.is_empty());

    let q1 = key.get_question("Q1").expect("Q1 must exist");
    assert_eq!(q1.correct_options, vec!["B"]);
    assert_eq!(q1.marking_rule, None);

    let q2 = key.get_question("Q2").expect("Q2 must exist");
    assert_eq!(q2.correct_options, vec!["A", "C"]);
    assert!(q2.marking_rule.is_some());
    assert_eq!(
        q2.explanation.as_deref(),
        Some("Calculus fundamental theorem")
    );

    assert_eq!(key.get_question("Q99"), None);
}

#[test]
fn test_11_answer_key_builder_rejection_rules() {
    // Duplicate question ID rejection
    let builder = AnswerKey::builder("key-1", "temp-1")
        .add_question_direct("Q1", vec!["A".to_string()])
        .unwrap();
    let err = builder
        .add_question_direct("Q1", vec!["B".to_string()])
        .unwrap_err();
    assert_eq!(
        err,
        AnswerKeyBuilderError::DuplicateQuestionId("Q1".to_string())
    );

    // Empty key_id rejection
    let err_empty_key = AnswerKey::builder("   ", "temp-1").build().unwrap_err();
    assert_eq!(err_empty_key, AnswerKeyBuilderError::EmptyKeyId);

    // Empty template_id rejection
    let err_empty_temp = AnswerKey::builder("key-1", "").build().unwrap_err();
    assert_eq!(err_empty_temp, AnswerKeyBuilderError::EmptyTemplateId);

    // Empty correct options rejection
    let err_empty_opts = AnswerKey::builder("key-1", "temp-1")
        .add_question_direct("Q1", vec![])
        .unwrap()
        .build()
        .unwrap_err();
    assert_eq!(
        err_empty_opts,
        AnswerKeyBuilderError::EmptyCorrectOptions("Q1".to_string())
    );

    // Duplicate option label within question rejection
    let err_dup_opt = AnswerKey::builder("key-1", "temp-1")
        .add_question_direct(
            "Q1",
            vec!["A".to_string(), "B".to_string(), "A".to_string()],
        )
        .unwrap()
        .build()
        .unwrap_err();
    assert_eq!(
        err_dup_opt,
        AnswerKeyBuilderError::DuplicateOptionLabel {
            question_id: "Q1".to_string(),
            option: "A".to_string(),
        }
    );

    // Invalid question marking rule override rejection
    let invalid_rule = MarkingRule {
        correct: Score::ZERO,
        ..MarkingRule::default()
    };
    let err_invalid_rule = AnswerKey::builder("key-1", "temp-1")
        .add_question_with_rule("Q1", vec!["A".to_string()], invalid_rule)
        .unwrap()
        .build()
        .unwrap_err();
    assert!(matches!(
        err_invalid_rule,
        AnswerKeyBuilderError::InvalidQuestionMarkingRule { .. }
    ));
}
