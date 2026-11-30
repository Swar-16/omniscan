use omniscan::core::{Orientation, Point2D, Size2D};
use omniscan::evaluation::{
    validate_answer_key_against_template, AnswerKey, AnswerKeyQuestion, EvaluationError,
    MarkingRule, Score, ValidationOptions, CURRENT_ANSWER_KEY_SCHEMA_VERSION,
};
use omniscan::layout::{
    MarkerLayout, MarkerShape, OptionLayout, OptionShape, PageLayout, QuestionLayout, QuestionType,
    RegistrationLayout, RegistrationStrategy, SectionLayout, Template,
};
use std::path::PathBuf;

/// Helper to synthesize a minimal, valid template in memory for unit testing.
fn make_test_template(
    template_id: &str,
    questions: Vec<(&str, QuestionType, Vec<&str>)>,
) -> Template {
    let mut question_layouts = Vec::new();
    for (i, (q_id, q_type, options)) in questions.into_iter().enumerate() {
        let opt_layouts = options
            .into_iter()
            .enumerate()
            .map(|(opt_idx, label)| OptionLayout {
                label: label.to_string(),
                center: Point2D::new(100.0 + (opt_idx as f64) * 30.0, 100.0 + (i as f64) * 40.0),
                radius: 10.0,
                shape: OptionShape::Circle,
            })
            .collect();

        question_layouts.push(QuestionLayout {
            question_id: q_id.to_string(),
            question_number: (i + 1) as u32,
            question_type: q_type,
            options: opt_layouts,
        });
    }

    Template {
        schema_version: 1,
        template_id: template_id.to_string(),
        name: "Test Template".to_string(),
        description: "Synthetic test template".to_string(),
        page: PageLayout {
            reference_width: 1000,
            reference_height: 1400,
            aspect_ratio: 1.4,
            orientation: Orientation::Portrait,
        },
        registration: RegistrationLayout {
            strategy: RegistrationStrategy::FiducialMarkers,
            markers: vec![
                MarkerLayout {
                    id: "tl".to_string(),
                    center: Point2D::new(50.0, 50.0),
                    size: Size2D::new(20.0, 20.0),
                    shape: MarkerShape::Square,
                },
                MarkerLayout {
                    id: "tr".to_string(),
                    center: Point2D::new(950.0, 50.0),
                    size: Size2D::new(20.0, 20.0),
                    shape: MarkerShape::Square,
                },
                MarkerLayout {
                    id: "bl".to_string(),
                    center: Point2D::new(50.0, 1350.0),
                    size: Size2D::new(20.0, 20.0),
                    shape: MarkerShape::Square,
                },
                MarkerLayout {
                    id: "br".to_string(),
                    center: Point2D::new(950.0, 1350.0),
                    size: Size2D::new(20.0, 20.0),
                    shape: MarkerShape::Square,
                },
            ],
        },
        candidate_id: None,
        sections: vec![SectionLayout {
            section_id: "sec_main".to_string(),
            name: "Main Section".to_string(),
            columns: 1,
            questions: question_layouts,
        }],
    }
}

#[test]
fn test_01_valid_key_matching_template_passes() {
    let template = make_test_template(
        "exam_v1",
        vec![
            ("Q1", QuestionType::SingleChoice, vec!["A", "B", "C", "D"]),
            ("Q2", QuestionType::SingleChoice, vec!["A", "B", "C", "D"]),
            ("Q3", QuestionType::MultipleSelect, vec!["A", "B", "C", "D"]),
        ],
    );

    let key = AnswerKey::builder("key_v1", "exam_v1")
        .add_question_direct("Q1", vec!["B".to_string()])
        .unwrap()
        .add_question_direct("Q2", vec!["A".to_string()])
        .unwrap()
        .add_question_direct("Q3", vec!["A".to_string(), "C".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let res = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT);
    assert!(res.is_ok());

    // Also via method on AnswerKey
    assert!(key
        .validate_against_template(&template, &ValidationOptions::STRICT)
        .is_ok());
}

#[test]
fn test_02_template_id_mismatch_rejection() {
    let template = make_test_template(
        "exam_actual_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B"])],
    );

    let key = AnswerKey::builder("key_v1", "exam_different_v2")
        .add_question_direct("Q1", vec!["A".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::TemplateMismatch {
            key_template_id: "exam_different_v2".to_string(),
            template_id: "exam_actual_v1".to_string(),
        }
    );

    // Permitted if strict_template_id is disabled
    let relaxed_opts = ValidationOptions {
        strict_template_id: false,
        ..ValidationOptions::STRICT
    };
    assert!(validate_answer_key_against_template(&key, &template, &relaxed_opts).is_ok());
}

#[test]
fn test_03_unknown_question_id_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B"])],
    );

    let key = AnswerKey::builder("key_v1", "exam_v1")
        .add_question_direct("Q1", vec!["A".to_string()])
        .unwrap()
        .add_question_direct("Q99", vec!["B".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::PARTIAL)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::UnknownQuestion {
            question_id: "Q99".to_string(),
        }
    );
}

#[test]
fn test_04_unknown_option_label_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B", "C", "D"])],
    );

    let key = AnswerKey::builder("key_v1", "exam_v1")
        .add_question_direct("Q1", vec!["E".to_string()]) // 'E' does not exist in template
        .unwrap()
        .build()
        .unwrap();

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::UnknownOption {
            question_id: "Q1".to_string(),
            option: "E".to_string(),
        }
    );
}

#[test]
fn test_05_single_choice_multiple_options_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B", "C", "D"])],
    );

    let key = AnswerKey::builder("key_v1", "exam_v1")
        .add_question_direct("Q1", vec!["A".to_string(), "B".to_string()])
        .unwrap()
        .build()
        .unwrap();

    // In strict mode: rejected
    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::InvalidSingleChoiceKeys {
            question_id: "Q1".to_string(),
            options: vec!["A".to_string(), "B".to_string()],
        }
    );

    // With allow_alternative_keys: accepted
    let alt_opts = ValidationOptions {
        allow_alternative_keys: true,
        ..ValidationOptions::STRICT
    };
    assert!(validate_answer_key_against_template(&key, &template, &alt_opts).is_ok());
}

#[test]
fn test_06_strict_completeness_missing_question_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![
            ("Q1", QuestionType::SingleChoice, vec!["A", "B"]),
            ("Q2", QuestionType::SingleChoice, vec!["A", "B"]),
        ],
    );

    // Answer key omits Q2
    let key = AnswerKey::builder("key_v1", "exam_v1")
        .add_question_direct("Q1", vec!["A".to_string()])
        .unwrap()
        .build()
        .unwrap();

    // Strict mode requires all questions
    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::MissingQuestion {
            question_id: "Q2".to_string(),
        }
    );

    // Partial mode allows omitting Q2
    assert!(
        validate_answer_key_against_template(&key, &template, &ValidationOptions::PARTIAL).is_ok()
    );
}

#[test]
fn test_07_unsupported_schema_version_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B"])],
    );

    let key = AnswerKey::builder("key_v1", "exam_v1")
        .schema_version(99)
        .add_question_direct("Q1", vec!["A".to_string()])
        .unwrap()
        .build()
        .unwrap();

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::UnsupportedSchemaVersion {
            version: 99,
            expected: CURRENT_ANSWER_KEY_SCHEMA_VERSION,
        }
    );
}

#[test]
fn test_08_duplicate_option_in_key_question_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::MultipleSelect, vec!["A", "B", "C"])],
    );

    // Construct AnswerKey with duplicate option directly to test validation check
    let key = AnswerKey {
        schema_version: 1,
        key_id: "key_v1".to_string(),
        template_id: "exam_v1".to_string(),
        name: None,
        description: None,
        default_marking: MarkingRule::default(),
        questions: vec![AnswerKeyQuestion {
            question_id: "Q1".to_string(),
            correct_options: vec!["A".to_string(), "B".to_string(), "A".to_string()],
            marking_rule: None,
            explanation: None,
        }],
    };

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::DuplicateOptionInKey {
            question_id: "Q1".to_string(),
            option: "A".to_string(),
        }
    );
}

#[test]
fn test_09_duplicate_question_id_in_key_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B"])],
    );

    // Construct AnswerKey with duplicate question ID directly to test validation check
    let key = AnswerKey {
        schema_version: 1,
        key_id: "key_v1".to_string(),
        template_id: "exam_v1".to_string(),
        name: None,
        description: None,
        default_marking: MarkingRule::default(),
        questions: vec![
            AnswerKeyQuestion::new("Q1", vec!["A".to_string()]),
            AnswerKeyQuestion::new("Q1", vec!["B".to_string()]),
        ],
    };

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::DuplicateQuestionId {
            question_id: "Q1".to_string(),
            line: 0,
            original_line: 0,
        }
    );
}

#[test]
fn test_10_empty_correct_options_rejection() {
    let template = make_test_template(
        "exam_v1",
        vec![("Q1", QuestionType::SingleChoice, vec!["A", "B"])],
    );

    let key = AnswerKey {
        schema_version: 1,
        key_id: "key_v1".to_string(),
        template_id: "exam_v1".to_string(),
        name: None,
        description: None,
        default_marking: MarkingRule::default(),
        questions: vec![AnswerKeyQuestion::new("Q1", vec![])],
    };

    let err = validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT)
        .unwrap_err();
    assert_eq!(
        err,
        EvaluationError::EmptyCorrectOptions {
            question_id: "Q1".to_string(),
        }
    );
}

#[test]
fn test_11_full_validation_against_synthetic_reference_template() {
    let template_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("configs")
        .join("templates")
        .join("synthetic-standard-30q-v1.json");

    let template = Template::from_file(&template_path).expect("Template file must load");
    assert_eq!(template.template_id, "synthetic-standard-30q-v1");

    // Build complete answer key for all 30 questions
    let mut builder = AnswerKey::builder("key-30q-v1", "synthetic-standard-30q-v1")
        .name("30-Question Synthetic Reference Key")
        .default_marking(MarkingRule::negative_marking(
            Score::try_from_millimarks(4000).unwrap(),
            Score::try_from_millimarks(-1000).unwrap(),
        ));

    let options_pattern = ["A", "B", "C", "D"];
    for i in 1..=30 {
        let q_id = format!("Q{i:02}");
        let correct_opt = options_pattern[(i - 1) % 4].to_string();
        builder = builder
            .add_question_direct(q_id, vec![correct_opt])
            .unwrap();
    }

    let key = builder.build().unwrap();
    assert_eq!(key.question_count(), 30);

    // Validate strictly against the real template
    let validation_result =
        validate_answer_key_against_template(&key, &template, &ValidationOptions::STRICT);
    assert!(
        validation_result.is_ok(),
        "Validation failed: {:?}",
        validation_result.err()
    );
}
