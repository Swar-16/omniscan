//! Comprehensive test suite for Phase 6B: JSON & CSV Answer-Key Ingestion.
//!
//! Covers:
//! - Score Serde: canonical decimal strings, integer/float rejection, bounds, negative zero.
//! - JSON Ingestion: schema v1, roundtrip, default/per-question rules, explanations, errors.
//! - CSV Ingestion: RFC 4180, multi-option grammar (semicolon and quoted comma), BOM/CRLF,
//!   physical line numbers for duplicate questions, error conditions, and template validation.

use omniscan::evaluation::{
    AnswerKey, AnswerKeyCsvError, AnswerKeyJsonError, CsvAnswerKeyConfig, EvaluationError,
    MarkingRule, PartialCreditPolicy, Score, ValidationOptions,
};
use omniscan::layout::Template;
use std::fs;

// ============================================================================
// 1. SCORE SERDE TESTS
// ============================================================================

#[test]
fn test_01_score_serde_valid_decimal_strings() {
    let cases = [
        ("4.000", 4000),
        ("-1.000", -1000),
        ("0.250", 250),
        ("0.000", 0),
        ("1.333", 1333),
        ("+2.500", 2500),
        ("100.000", 100_000),
    ];

    for (json_str, expected_millimarks) in cases {
        let json = format!("\"{json_str}\"");
        let score: Score = serde_json::from_str(&json).expect("valid score JSON string");
        assert_eq!(score.millimarks(), expected_millimarks);

        let serialized = serde_json::to_string(&score).expect("serialize score");
        let expected_canonical = format!(
            "\"{}\"",
            Score::try_from_millimarks(expected_millimarks).unwrap()
        );
        assert_eq!(serialized, expected_canonical);
    }
}

#[test]
fn test_02_score_serde_negative_zero_normalization() {
    let score: Score = serde_json::from_str("\"-0.000\"").expect("parse -0.000");
    assert_eq!(score, Score::ZERO);
    assert_eq!(score.millimarks(), 0);

    let serialized = serde_json::to_string(&score).expect("serialize zero");
    assert_eq!(serialized, "\"0.000\"");
}

#[test]
fn test_03_score_serde_boundaries() {
    let min_score: Score =
        serde_json::from_str("\"-100000000.000\"").expect("parse min score string");
    assert_eq!(min_score.millimarks(), Score::MIN_MILLIMARKS);

    let max_score: Score =
        serde_json::from_str("\"100000000.000\"").expect("parse max score string");
    assert_eq!(max_score.millimarks(), Score::MAX_MILLIMARKS);

    assert_eq!(
        serde_json::to_string(&min_score).unwrap(),
        "\"-100000000.000\""
    );
    assert_eq!(
        serde_json::to_string(&max_score).unwrap(),
        "\"100000000.000\""
    );
}

#[test]
fn test_04_score_serde_excess_precision_rejection() {
    let cases = ["\"4.0001\"", "\"0.1234\"", "\"-1.0000\""];
    for case in cases {
        let res: Result<Score, _> = serde_json::from_str(case);
        assert!(res.is_err(), "excess precision '{case}' must be rejected");
        let err_msg = res.unwrap_err().to_string();
        assert!(err_msg.contains("more than 3 decimal places") || err_msg.contains("precision"));
    }
}

#[test]
fn test_05_score_serde_invalid_decimal_strings() {
    let cases = ["\"abc\"", "\"\"", "\"4..0\"", "\"1.2.3\"", "\"   \""];
    for case in cases {
        let res: Result<Score, _> = serde_json::from_str(case);
        assert!(res.is_err(), "invalid string '{case}' must be rejected");
    }
}

#[test]
fn test_06_score_serde_out_of_range_rejection() {
    let cases = [
        "\"100000000.001\"",
        "\"-100000000.001\"",
        "\"999999999.000\"",
    ];
    for case in cases {
        let res: Result<Score, _> = serde_json::from_str(case);
        assert!(res.is_err(), "out-of-range '{case}' must be rejected");
    }
}

#[test]
fn test_07_score_serde_raw_json_integer_rejection() {
    let cases = ["4", "0", "-1", "1000"];
    for case in cases {
        let res: Result<Score, _> = serde_json::from_str(case);
        assert!(res.is_err(), "raw JSON integer '{case}' must be rejected");
        let err_msg = res.unwrap_err().to_string();
        assert!(
            err_msg.contains("invalid type: integer")
                || err_msg.contains("expected a decimal string"),
            "Error should identify invalid type integer, got: {err_msg}"
        );
    }
}

#[test]
fn test_08_score_serde_raw_json_floating_point_rejection() {
    let cases = ["4.0", "0.25", "-1.0", "1.333", "-0.0"];
    for case in cases {
        let res: Result<Score, _> = serde_json::from_str(case);
        assert!(
            res.is_err(),
            "raw JSON floating-point '{case}' must be rejected"
        );
        let err_msg = res.unwrap_err().to_string();
        assert!(
            err_msg.contains("invalid type: floating point")
                || err_msg.contains("expected a decimal string"),
            "Error should identify invalid type float, got: {err_msg}"
        );
    }
}

#[test]
fn test_09_score_serde_canonical_serialization_formatting() {
    let s = Score::try_from_millimarks(4000).unwrap();
    assert_eq!(serde_json::to_string(&s).unwrap(), "\"4.000\"");

    let s = Score::try_from_millimarks(-1000).unwrap();
    assert_eq!(serde_json::to_string(&s).unwrap(), "\"-1.000\"");

    let s = Score::try_from_millimarks(250).unwrap();
    assert_eq!(serde_json::to_string(&s).unwrap(), "\"0.250\"");

    let s = Score::try_from_millimarks(0).unwrap();
    assert_eq!(serde_json::to_string(&s).unwrap(), "\"0.000\"");
}

// ============================================================================
// 2. JSON ANSWER-KEY INGESTION & ROUNDTRIP TESTS
// ============================================================================

#[test]
fn test_10_json_valid_answer_key_roundtrip() {
    let json_data = r#"{
  "schema_version": 1,
  "key_id": "math-final-2026",
  "template_id": "synthetic-standard-30q-v1",
  "name": "Mathematics Final Examination 2026",
  "description": "Authoritative key for exam cohort A",
  "default_marking": {
    "correct": "4.000",
    "incorrect": "-1.000",
    "unattempted": "0.000",
    "ambiguous": "0.000",
    "multiple": "-1.000",
    "partial_credit_policy": "all_or_nothing"
  },
  "questions": [
    {
      "question_id": "Q01",
      "correct_options": ["B"],
      "explanation": "Calculus fundamental theorem"
    },
    {
      "question_id": "Q02",
      "correct_options": ["A", "C"],
      "marking_rule": {
        "correct": "5.000",
        "incorrect": "-2.000",
        "unattempted": "0.000",
        "ambiguous": "0.000",
        "multiple": "-2.000",
        "partial_credit_policy": "proportional_strict"
      }
    }
  ]
}"#;

    let key = AnswerKey::from_json_str(json_data).expect("deserialize valid JSON key");
    assert_eq!(key.schema_version, 1);
    assert_eq!(key.key_id, "math-final-2026");
    assert_eq!(key.template_id, "synthetic-standard-30q-v1");
    assert_eq!(
        key.name.as_deref(),
        Some("Mathematics Final Examination 2026")
    );
    assert_eq!(
        key.description.as_deref(),
        Some("Authoritative key for exam cohort A")
    );
    assert_eq!(key.questions.len(), 2);

    let q1 = &key.questions[0];
    assert_eq!(q1.question_id, "Q01");
    assert_eq!(q1.correct_options, vec!["B"]);
    assert_eq!(
        q1.explanation.as_deref(),
        Some("Calculus fundamental theorem")
    );
    assert!(q1.marking_rule.is_none());

    let q2 = &key.questions[1];
    assert_eq!(q2.question_id, "Q02");
    assert_eq!(q2.correct_options, vec!["A", "C"]);
    let q2_rule = q2.marking_rule.as_ref().unwrap();
    assert_eq!(q2_rule.correct.millimarks(), 5000);
    assert_eq!(q2_rule.incorrect.millimarks(), -2000);
    assert_eq!(
        q2_rule.partial_credit_policy,
        PartialCreditPolicy::ProportionalStrict
    );

    // Round-trip test
    let serialized = key.to_json_pretty().expect("serialize key");
    let roundtripped = AnswerKey::from_json_str(&serialized).expect("roundtrip deserialize");
    assert_eq!(key, roundtripped);
}

#[test]
fn test_11_json_all_four_partial_credit_policies() {
    let policies = [
        ("all_or_nothing", PartialCreditPolicy::AllOrNothing),
        (
            "proportional_strict",
            PartialCreditPolicy::ProportionalStrict,
        ),
        (
            "proportional_with_penalty",
            PartialCreditPolicy::ProportionalWithPenalty,
        ),
        (
            "discrete_per_option",
            PartialCreditPolicy::DiscretePerOption,
        ),
    ];

    for (policy_str, policy_enum) in policies {
        let json = format!(
            r#"{{
  "schema_version": 1,
  "key_id": "test-key",
  "template_id": "t1",
  "default_marking": {{
    "correct": "4.000",
    "incorrect": "-1.000",
    "unattempted": "0.000",
    "ambiguous": "0.000",
    "multiple": "-1.000",
    "partial_credit_policy": "{policy_str}"
  }},
  "questions": [
    {{
      "question_id": "Q1",
      "correct_options": ["A"]
    }}
  ]
}}"#
        );

        let key = AnswerKey::from_json_str(&json).expect("valid policy JSON");
        assert_eq!(key.default_marking.partial_credit_policy, policy_enum);

        let reserialized = key.to_json_string().unwrap();
        assert!(reserialized.contains(&format!("\"{}\"", policy_str)));
        let back = AnswerKey::from_json_str(&reserialized).unwrap();
        assert_eq!(back.default_marking.partial_credit_policy, policy_enum);
    }
}

#[test]
fn test_12_json_rejection_of_missing_required_fields() {
    // Missing key_id
    let json_missing_key_id = r#"{
  "schema_version": 1,
  "template_id": "t1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" },
  "questions": []
}"#;
    assert!(AnswerKey::from_json_str(json_missing_key_id).is_err());

    // Missing template_id
    let json_missing_template_id = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" },
  "questions": []
}"#;
    assert!(AnswerKey::from_json_str(json_missing_template_id).is_err());

    // Missing questions
    let json_missing_questions = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" }
}"#;
    assert!(AnswerKey::from_json_str(json_missing_questions).is_err());
}

#[test]
fn test_13_json_rejection_of_unsupported_schema_version() {
    let json_v2 = r#"{
  "schema_version": 2,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" },
  "questions": [{ "question_id": "Q1", "correct_options": ["A"] }]
}"#;
    let res = AnswerKey::from_json_str(json_v2);
    assert!(matches!(
        res,
        Err(EvaluationError::Json(
            AnswerKeyJsonError::UnsupportedSchemaVersion {
                version: 2,
                expected: 1
            }
        ))
    ));
}

#[test]
fn test_14_json_rejection_of_duplicate_question_id() {
    let json_dup = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" },
  "questions": [
    { "question_id": "Q1", "correct_options": ["A"] },
    { "question_id": "Q1", "correct_options": ["B"] }
  ]
}"#;
    let res = AnswerKey::from_json_str(json_dup);
    assert!(matches!(
        res,
        Err(EvaluationError::Json(
            AnswerKeyJsonError::DuplicateQuestionId { .. }
        ))
    ));
}

#[test]
fn test_15_json_rejection_of_empty_correct_options() {
    let json_empty = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" },
  "questions": [
    { "question_id": "Q1", "correct_options": [] }
  ]
}"#;
    let res = AnswerKey::from_json_str(json_empty);
    assert!(matches!(
        res,
        Err(EvaluationError::Json(
            AnswerKeyJsonError::EmptyCorrectOptions { .. }
        ))
    ));
}

#[test]
fn test_16_json_rejection_of_duplicate_option_labels() {
    let json_dup_opt = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": "1.000", "incorrect": "0.000" },
  "questions": [
    { "question_id": "Q1", "correct_options": ["A", "B", "A"] }
  ]
}"#;
    let res = AnswerKey::from_json_str(json_dup_opt);
    assert!(matches!(
        res,
        Err(EvaluationError::Json(
            AnswerKeyJsonError::DuplicateOptionLabel { .. }
        ))
    ));
}

#[test]
fn test_17_json_rejection_of_raw_numeric_score() {
    let json_numeric = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": 4.0, "incorrect": -1.0 },
  "questions": [
    { "question_id": "Q1", "correct_options": ["A"] }
  ]
}"#;
    let res = AnswerKey::from_json_str(json_numeric);
    assert!(res.is_err(), "raw numeric score in JSON must be rejected");
}

#[test]
fn test_18_json_rejection_of_invalid_marking_rule() {
    // Non-positive correct score
    let json_invalid_rule = r#"{
  "schema_version": 1,
  "key_id": "k1",
  "template_id": "t1",
  "default_marking": { "correct": "0.000", "incorrect": "-1.000" },
  "questions": [
    { "question_id": "Q1", "correct_options": ["A"] }
  ]
}"#;
    let res = AnswerKey::from_json_str(json_invalid_rule);
    assert!(matches!(
        res,
        Err(EvaluationError::Json(
            AnswerKeyJsonError::InvalidDefaultMarkingRule { .. }
        ))
    ));
}

// ============================================================================
// 3. CSV ANSWER-KEY INGESTION TESTS
// ============================================================================

#[test]
fn test_19_csv_valid_single_choice() {
    let csv_data = "question_id,correct_options\nQ1,A\nQ2,B\nQ3,C\n";
    let key = AnswerKey::from_csv_str(csv_data, "template_standard").expect("parse standard CSV");

    assert_eq!(key.schema_version, 1);
    assert_eq!(key.template_id, "template_standard");
    assert_eq!(key.key_id, "template_standard-key");
    assert_eq!(key.questions.len(), 3);
    assert_eq!(key.questions[0].question_id, "Q1");
    assert_eq!(key.questions[0].correct_options, vec!["A"]);
    assert_eq!(key.questions[1].question_id, "Q2");
    assert_eq!(key.questions[1].correct_options, vec!["B"]);
    assert_eq!(key.questions[2].question_id, "Q3");
    assert_eq!(key.questions[2].correct_options, vec!["C"]);
}

#[test]
fn test_20_csv_valid_multi_select_semicolon() {
    let csv_data = "question_id,correct_options\nQ1,A;C\nQ2,A;B;D\n";
    let key = AnswerKey::from_csv_str(csv_data, "t1").expect("parse semicolon CSV");

    assert_eq!(key.questions[0].correct_options, vec!["A", "C"]);
    assert_eq!(key.questions[1].correct_options, vec!["A", "B", "D"]);
}

#[test]
fn test_21_csv_valid_multi_select_quoted_comma() {
    let csv_data = "question_id,correct_options\nQ1,\"A,C\"\nQ2,\"A,B,D\"\n";
    let key = AnswerKey::from_csv_str(csv_data, "t1").expect("parse quoted comma CSV");

    assert_eq!(key.questions[0].correct_options, vec!["A", "C"]);
    assert_eq!(key.questions[1].correct_options, vec!["A", "B", "D"]);
}

#[test]
fn test_22_csv_whitespace_trimming() {
    let csv_data = "  question_id  ,  correct_options  \n  Q1  ,\" A , C \"\n  Q2  ,  B ; D  \n";
    let key = AnswerKey::from_csv_str(csv_data, "t1").expect("parse whitespace CSV");

    assert_eq!(key.questions[0].question_id, "Q1");
    assert_eq!(key.questions[0].correct_options, vec!["A", "C"]);
    assert_eq!(key.questions[1].question_id, "Q2");
    assert_eq!(key.questions[1].correct_options, vec!["B", "D"]);
}

#[test]
fn test_23_csv_optional_columns_and_overrides() {
    let csv_data = "question_id,correct_options,marks_correct,marks_incorrect,explanation\n\
Q1,B,,,Single Choice Calculus\n\
Q2,\"A,C\",5.000,-2.000,Multi-select quoted comma\n\
Q3,A;C;D,4.000,-1.000,Multi-select semicolon\n\
Q4,True,,,Boolean option\n";

    let key = AnswerKey::from_csv_str(csv_data, "t1").expect("parse full CSV");
    assert_eq!(key.questions.len(), 4);

    let q1 = &key.questions[0];
    assert_eq!(q1.question_id, "Q1");
    assert_eq!(q1.correct_options, vec!["B"]);
    assert!(q1.marking_rule.is_none());
    assert_eq!(q1.explanation.as_deref(), Some("Single Choice Calculus"));

    let q2 = &key.questions[1];
    assert_eq!(q2.question_id, "Q2");
    assert_eq!(q2.correct_options, vec!["A", "C"]);
    let r2 = q2.marking_rule.as_ref().unwrap();
    assert_eq!(r2.correct.millimarks(), 5000);
    assert_eq!(r2.incorrect.millimarks(), -2000);
    assert_eq!(q2.explanation.as_deref(), Some("Multi-select quoted comma"));

    let q3 = &key.questions[2];
    assert_eq!(q3.question_id, "Q3");
    let r3 = q3.marking_rule.as_ref().unwrap();
    assert_eq!(r3.correct.millimarks(), 4000);
    assert_eq!(r3.incorrect.millimarks(), -1000);

    let q4 = &key.questions[3];
    assert_eq!(q4.question_id, "Q4");
    assert_eq!(q4.correct_options, vec!["True"]);
    assert!(q4.marking_rule.is_none());
    assert_eq!(q4.explanation.as_deref(), Some("Boolean option"));
}

#[test]
fn test_24_csv_windows_crlf_and_utf8_bom() {
    let csv_data = "\u{feff}question_id,correct_options\r\nQ1,A\r\nQ2,B\r\n";
    let key = AnswerKey::from_csv_str(csv_data, "t1").expect("parse BOM and CRLF");

    assert_eq!(key.questions.len(), 2);
    assert_eq!(key.questions[0].question_id, "Q1");
    assert_eq!(key.questions[1].question_id, "Q2");
}

#[test]
fn test_25_csv_header_aliases() {
    let csv_data = "id,answer\nQ1,A\nQ2,B\n";
    let key = AnswerKey::from_csv_str(csv_data, "t1").expect("parse aliases");
    assert_eq!(key.questions.len(), 2);

    let csv_data_2 = "question,keys\nQ1,A\nQ2,B\n";
    let key_2 = AnswerKey::from_csv_str(csv_data_2, "t1").expect("parse aliases 2");
    assert_eq!(key_2.questions.len(), 2);
}

#[test]
fn test_26_csv_missing_required_headers_rejection() {
    let csv_data = "id,response\nQ1,A\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(
            AnswerKeyCsvError::MissingRequiredHeader { line: 1, .. }
        ))
    ));
}

#[test]
fn test_27_csv_duplicate_headers_rejection() {
    let csv_data = "question_id,correct_options,QUESTION_ID\nQ1,A,Q1\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(AnswerKeyCsvError::DuplicateHeader {
            line: 1,
            ..
        }))
    ));
}

#[test]
fn test_28_csv_duplicate_question_id_physical_line_reporting() {
    let csv_data = "question_id,correct_options\nQ1,B\nQ2,C\nQ1,D\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    match res {
        Err(EvaluationError::Csv(AnswerKeyCsvError::DuplicateQuestionId {
            question_id,
            line,
            original_line,
        })) => {
            assert_eq!(question_id, "Q1");
            assert_eq!(line, 4);
            assert_eq!(original_line, 2);
        }
        other => panic!("expected DuplicateQuestionId with lines 4 and 2, got: {other:?}"),
    }
}

#[test]
fn test_29_csv_duplicate_question_id_with_multiline_record() {
    let csv_data = "question_id,correct_options,explanation\n\
Q1,B,\"Line 1 of explanation\nLine 2 of explanation\"\n\
Q2,C,Single line\n\
Q1,D,Duplicate on line 5\n";

    let res = AnswerKey::from_csv_str(csv_data, "t1");
    match res {
        Err(EvaluationError::Csv(AnswerKeyCsvError::DuplicateQuestionId {
            question_id,
            line,
            original_line,
        })) => {
            assert_eq!(question_id, "Q1");
            assert_eq!(original_line, 2);
            assert_eq!(line, 5);
        }
        other => panic!("expected DuplicateQuestionId with lines 5 and 2, got: {other:?}"),
    }
}

#[test]
fn test_30_csv_empty_question_id_rejection() {
    let csv_data = "question_id,correct_options\n  ,A\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(AnswerKeyCsvError::EmptyQuestionId {
            line: 2
        }))
    ));
}

#[test]
fn test_31_csv_empty_correct_options_rejection() {
    let csv_data = "question_id,correct_options\nQ1,   \n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(
            AnswerKeyCsvError::EmptyCorrectOptions { line: 2, .. }
        ))
    ));
}

#[test]
fn test_32_csv_empty_option_token_rejection() {
    // Semicolon empty token
    let csv_data_1 = "question_id,correct_options\nQ1,A;;C\n";
    let res_1 = AnswerKey::from_csv_str(csv_data_1, "t1");
    assert!(matches!(
        res_1,
        Err(EvaluationError::Csv(AnswerKeyCsvError::EmptyOptionToken {
            line: 2,
            ..
        }))
    ));

    // Quoted comma empty token
    let csv_data_2 = "question_id,correct_options\nQ1,\"A,,C\"\n";
    let res_2 = AnswerKey::from_csv_str(csv_data_2, "t1");
    assert!(matches!(
        res_2,
        Err(EvaluationError::Csv(AnswerKeyCsvError::EmptyOptionToken {
            line: 2,
            ..
        }))
    ));

    // Trailing delimiter
    let csv_data_3 = "question_id,correct_options\nQ1,A;\n";
    let res_3 = AnswerKey::from_csv_str(csv_data_3, "t1");
    assert!(matches!(
        res_3,
        Err(EvaluationError::Csv(AnswerKeyCsvError::EmptyOptionToken {
            line: 2,
            ..
        }))
    ));
}

#[test]
fn test_33_csv_duplicate_option_label_rejection() {
    let csv_data = "question_id,correct_options\nQ1,\"A,B,A\"\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(
            AnswerKeyCsvError::DuplicateOptionLabel {
                line: 2,
                option,
                ..
            }
        )) if option == "A"
    ));
}

#[test]
fn test_34_csv_mixed_delimiters_rejection() {
    let csv_data = "question_id,correct_options\nQ1,\"A;B,C\"\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(
            AnswerKeyCsvError::MixedOptionDelimiters { line: 2, .. }
        ))
    ));
}

#[test]
fn test_35_csv_invalid_record_length_rejection() {
    let csv_data = "question_id,correct_options\nQ1,A,extra_value\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(
            AnswerKeyCsvError::InvalidRecordLength {
                line: 2,
                expected: 2,
                actual: 3
            }
        ))
    ));
}

#[test]
fn test_36_csv_no_records_found_rejection() {
    let csv_data = "question_id,correct_options\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(AnswerKeyCsvError::NoRecordsFound))
    ));
}

#[test]
fn test_37_csv_invalid_score_override_rejection() {
    let csv_data = "question_id,correct_options,marks_correct\nQ1,A,not_a_number\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(AnswerKeyCsvError::InvalidScore {
            line: 2,
            field,
            ..
        })) if field == "marks_correct"
    ));
}

#[test]
fn test_38_csv_invalid_marking_rule_override_rejection() {
    // Non-positive correct score override
    let csv_data = "question_id,correct_options,marks_correct\nQ1,A,-5.000\n";
    let res = AnswerKey::from_csv_str(csv_data, "t1");
    assert!(matches!(
        res,
        Err(EvaluationError::Csv(
            AnswerKeyCsvError::InvalidMarkingRule { line: 2, .. }
        ))
    ));
}

#[test]
fn test_39_csv_custom_configuration() {
    let csv_data = "question_id,correct_options\nQ1,A\n";
    let custom_rule = MarkingRule::negative_marking(
        Score::try_from_millimarks(3000).unwrap(),
        Score::try_from_millimarks(-1000).unwrap(),
    );

    let config = CsvAnswerKeyConfig::new("template_xyz")
        .with_key_id("custom-key-id")
        .with_name("Midterm Exam")
        .with_description("Cohort B")
        .with_default_marking(custom_rule.clone());

    let key = AnswerKey::from_csv_str_with_config(csv_data, &config).expect("parse with config");
    assert_eq!(key.key_id, "custom-key-id");
    assert_eq!(key.template_id, "template_xyz");
    assert_eq!(key.name.as_deref(), Some("Midterm Exam"));
    assert_eq!(key.description.as_deref(), Some("Cohort B"));
    assert_eq!(key.default_marking, custom_rule);
}

// ============================================================================
// 4. CROSS-VALIDATION OF INGESTED KEYS AGAINST SYNTHETIC TEMPLATE
// ============================================================================

#[test]
fn test_40_csv_ingestion_validates_against_synthetic_template() {
    let template_path = "configs/templates/synthetic-standard-30q-v1.json";
    let template_json = fs::read_to_string(template_path).expect("read synthetic template");
    let template: Template =
        serde_json::from_str(&template_json).expect("deserialize synthetic template");

    // Generate CSV for all 30 questions matching synthetic template
    let mut csv = String::from("question_id,correct_options\n");
    for i in 1..=30 {
        let opt = match i % 4 {
            1 => "A",
            2 => "B",
            3 => "C",
            _ => "D",
        };
        csv.push_str(&format!("Q{i:02},{opt}\n"));
    }

    let key = AnswerKey::from_csv_str(&csv, &template.template_id).expect("parse CSV");
    let val_res = key.validate_against_template(&template, &ValidationOptions::STRICT);
    assert!(
        val_res.is_ok(),
        "Ingested CSV key must validate cleanly against reference template: {val_res:?}"
    );

    // Also convert key to JSON, deserialize back, and validate against template
    let json_str = key.to_json_pretty().expect("to JSON");
    let roundtripped_key = AnswerKey::from_json_str(&json_str).expect("from JSON");
    let val_json_res =
        roundtripped_key.validate_against_template(&template, &ValidationOptions::STRICT);
    assert!(
        val_json_res.is_ok(),
        "Roundtripped JSON key must validate cleanly: {val_json_res:?}"
    );
}
