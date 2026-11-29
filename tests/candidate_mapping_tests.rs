//! Integration tests for candidate roster mapping and candidate identity resolution.
//!
//! Milestone M5 Phase 5C: Validates RFC 4180 CSV parsing, strict schema validation,
//! case-insensitive duplicate headers, duplicate ID/roll number detection with dual line numbers,
//! atomic validation, and candidate identity resolution across all optical decoding states.

use omniscan::candidate::{
    resolve_candidate_identity, resolve_candidate_identity_with_mapping,
    resolve_optional_candidate_identity, AmbiguousIdentityReason, CandidateIdentityResult,
    CandidateIdentityStatus, CandidateMapping, CandidateMappingError, DecodedCandidateId,
    DigitColumnOutcome, UnresolvedIdentityReason, CANDIDATE_ID_COLUMN_COUNT,
};
use omniscan::recognition::classification::ClassificationReason;

#[test]
fn test_01_valid_mapping_with_all_three_columns() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-2026-042,Alice Smith\n\
               123456,ROLL-2026-101,Bob Johnson\n";

    let mapping = CandidateMapping::from_str(csv).expect("valid CSV should parse");
    assert_eq!(mapping.len(), 2);
    assert!(!mapping.is_empty());

    let r1 = mapping.lookup("004271").expect("004271 should exist");
    assert_eq!(r1.candidate_id, "004271");
    assert_eq!(r1.roll_number, "ROLL-2026-042");
    assert_eq!(r1.name.as_deref(), Some("Alice Smith"));

    let r2 = mapping.lookup("123456").expect("123456 should exist");
    assert_eq!(r2.candidate_id, "123456");
    assert_eq!(r2.roll_number, "ROLL-2026-101");
    assert_eq!(r2.name.as_deref(), Some("Bob Johnson"));
}

#[test]
fn test_02_valid_mapping_without_optional_name() {
    let csv = "candidate_id,roll_number\n\
               004271,ROLL-2026-042\n\
               123456,ROLL-2026-101\n";

    let mapping = CandidateMapping::from_str(csv).expect("valid CSV without name should parse");
    assert_eq!(mapping.len(), 2);

    let r1 = mapping.lookup("004271").unwrap();
    assert_eq!(r1.roll_number, "ROLL-2026-042");
    assert_eq!(r1.name, None);

    let r2 = mapping.lookup("123456").unwrap();
    assert_eq!(r2.roll_number, "ROLL-2026-101");
    assert_eq!(r2.name, None);
}

#[test]
fn test_03_case_insensitive_headers() {
    let csv = "CANDIDATE_ID,Roll_Number,Name\n\
               004271,ROLL-001,Charlie\n";

    let mapping = CandidateMapping::from_str(csv).expect("case-insensitive headers should parse");
    assert_eq!(mapping.len(), 1);
    let r = mapping.lookup("004271").unwrap();
    assert_eq!(r.roll_number, "ROLL-001");
    assert_eq!(r.name.as_deref(), Some("Charlie"));
}

#[test]
fn test_04_duplicate_headers_rejected() {
    let csv = "candidate_id,roll_number,Candidate_ID\n\
               004271,ROLL-001,004271\n";

    let err = CandidateMappingError::DuplicateHeader {
        header: "Candidate_ID".to_string(),
        line: 1,
    };
    match CandidateMapping::from_str(csv) {
        Err(CandidateMappingError::DuplicateHeader { header, line }) => {
            assert_eq!(line, 1);
            assert_eq!(header.to_lowercase(), "candidate_id");
        }
        other => panic!("expected DuplicateHeader error, got {:?}", other),
    }

    assert_eq!(err.to_string(), "Line 1: duplicate header 'Candidate_ID'");
}

#[test]
fn test_05_missing_required_headers() {
    let csv_missing_roll = "candidate_id,name\n004271,Alice\n";
    match CandidateMapping::from_str(csv_missing_roll) {
        Err(CandidateMappingError::MissingRequiredHeader {
            missing_headers,
            line,
        }) => {
            assert_eq!(line, 1);
            assert_eq!(missing_headers, vec!["roll_number"]);
        }
        other => panic!(
            "expected MissingRequiredHeader for roll_number, got {:?}",
            other
        ),
    }

    let csv_missing_both = "first_name,last_name\nAlice,Smith\n";
    match CandidateMapping::from_str(csv_missing_both) {
        Err(CandidateMappingError::MissingRequiredHeader {
            missing_headers,
            line,
        }) => {
            assert_eq!(line, 1);
            assert!(missing_headers.contains(&"candidate_id".to_string()));
            assert!(missing_headers.contains(&"roll_number".to_string()));
        }
        other => panic!("expected MissingRequiredHeader for both, got {:?}", other),
    }
}

#[test]
fn test_06_invalid_candidate_ids() {
    // Too short (5 digits)
    let csv_short = "candidate_id,roll_number\n00427,ROLL-001\n";
    assert!(matches!(
        CandidateMapping::from_str(csv_short),
        Err(CandidateMappingError::InvalidCandidateId { line: 2, .. })
    ));

    // Too long (7 digits)
    let csv_long = "candidate_id,roll_number\n0042719,ROLL-001\n";
    assert!(matches!(
        CandidateMapping::from_str(csv_long),
        Err(CandidateMappingError::InvalidCandidateId { line: 2, .. })
    ));

    // Non-ASCII digits
    let csv_alpha = "candidate_id,roll_number\n00427A,ROLL-001\n";
    assert!(matches!(
        CandidateMapping::from_str(csv_alpha),
        Err(CandidateMappingError::InvalidCandidateId { line: 2, .. })
    ));

    // Whitespace inside
    let csv_space = "candidate_id,roll_number\n00 271,ROLL-001\n";
    assert!(matches!(
        CandidateMapping::from_str(csv_space),
        Err(CandidateMappingError::InvalidCandidateId { line: 2, .. })
    ));

    // Negative sign
    let csv_neg = "candidate_id,roll_number\n-04271,ROLL-001\n";
    assert!(matches!(
        CandidateMapping::from_str(csv_neg),
        Err(CandidateMappingError::InvalidCandidateId { line: 2, .. })
    ));
}

#[test]
fn test_07_empty_roll_number() {
    let csv = "candidate_id,roll_number,name\n\
               004271,   ,Alice Smith\n";

    assert_eq!(
        CandidateMapping::from_str(csv),
        Err(CandidateMappingError::EmptyRollNumber { line: 2 })
    );
}

#[test]
fn test_08_roll_number_longer_than_64_bytes() {
    let long_roll = "A".repeat(65);
    let csv = format!(
        "candidate_id,roll_number,name\n004271,{},Alice\n",
        long_roll
    );

    assert_eq!(
        CandidateMapping::from_str(&csv),
        Err(CandidateMappingError::RollNumberTooLong {
            line: 2,
            length: 65,
            max: 64,
        })
    );

    // Exactly 64 bytes should pass
    let exact_64 = "B".repeat(64);
    let csv_valid = format!("candidate_id,roll_number,name\n004271,{},Alice\n", exact_64);
    let mapping = CandidateMapping::from_str(&csv_valid).expect("64-byte roll number is valid");
    assert_eq!(mapping.len(), 1);
}

#[test]
fn test_09_empty_name_maps_to_none() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,\n\
               123456,ROLL-002,   \n";

    let mapping = CandidateMapping::from_str(csv).expect("valid CSV with empty names");
    assert_eq!(mapping.lookup("004271").unwrap().name, None);
    assert_eq!(mapping.lookup("123456").unwrap().name, None);
}

#[test]
fn test_10_extra_columns_ignored() {
    let csv = "candidate_id,roll_number,name,email,faculty,status\n\
               004271,ROLL-001,Alice,alice@example.com,Science,Active\n";

    let mapping = CandidateMapping::from_str(csv).expect("extra columns should be ignored");
    assert_eq!(mapping.len(), 1);
    let r = mapping.lookup("004271").unwrap();
    assert_eq!(r.candidate_id, "004271");
    assert_eq!(r.roll_number, "ROLL-001");
    assert_eq!(r.name.as_deref(), Some("Alice"));
}

#[test]
fn test_11_quoted_names_containing_commas() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,\"Smith, Jr., Alice\"\n";

    let mapping = CandidateMapping::from_str(csv).expect("quoted name with commas");
    let r = mapping.lookup("004271").unwrap();
    assert_eq!(r.name.as_deref(), Some("Smith, Jr., Alice"));
}

#[test]
fn test_12_quoted_fields_containing_escaped_quotes() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,\"Robert \"\"Bob\"\" Johnson\"\n";

    let mapping = CandidateMapping::from_str(csv).expect("escaped quotes in name");
    let r = mapping.lookup("004271").unwrap();
    assert_eq!(r.name.as_deref(), Some("Robert \"Bob\" Johnson"));
}

#[test]
fn test_13_empty_and_whitespace_only_trailing_rows() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice\n\
               \n\
                  ,   ,   \n\
                  \n";

    let mapping = CandidateMapping::from_str(csv).expect("trailing blank rows ignored");
    assert_eq!(mapping.len(), 1);
}

#[test]
fn test_14_malformed_record_lengths() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001\n";

    assert_eq!(
        CandidateMapping::from_str(csv),
        Err(CandidateMappingError::InvalidRecordLength {
            line: 2,
            expected: 3,
            actual: 2,
        })
    );
}

#[test]
fn test_15_empty_and_header_only_files() {
    // Completely empty string
    assert_eq!(
        CandidateMapping::from_str(""),
        Err(CandidateMappingError::NoRecordsFound)
    );

    // Header only
    assert_eq!(
        CandidateMapping::from_str("candidate_id,roll_number,name\n"),
        Err(CandidateMappingError::NoRecordsFound)
    );

    // Header with trailing whitespace only
    assert_eq!(
        CandidateMapping::from_str("candidate_id,roll_number\n\n   \n"),
        Err(CandidateMappingError::NoRecordsFound)
    );
}

#[test]
fn test_16_duplicate_candidate_id_reports_both_line_numbers() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice\n\
               123456,ROLL-002,Bob\n\
               004271,ROLL-003,Charlie\n";

    let err = CandidateMapping::from_str(csv).expect_err("duplicate candidate_id must fail");
    assert_eq!(
        err,
        CandidateMappingError::DuplicateCandidateId {
            candidate_id: "004271".to_string(),
            line: 4,
            original_line: 2,
        }
    );

    assert_eq!(
        err.to_string(),
        "Duplicate candidate_id '004271' at line 4 (previously defined at line 2)"
    );
}

#[test]
fn test_17_duplicate_roll_number_reports_both_line_numbers() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice\n\
               123456,ROLL-002,Bob\n\
               987654,ROLL-001,Charlie\n";

    let err = CandidateMapping::from_str(csv).expect_err("duplicate roll_number must fail");
    assert_eq!(
        err,
        CandidateMappingError::DuplicateRollNumber {
            roll_number: "ROLL-001".to_string(),
            line: 4,
            original_line: 2,
        }
    );

    assert_eq!(
        err.to_string(),
        "Duplicate roll_number 'ROLL-001' at line 4 (previously defined at line 2)"
    );
}

#[test]
fn test_18_leading_zero_candidate_id_preservation() {
    let csv = "candidate_id,roll_number,name\n\
               000000,ROLL-000,Zero\n\
               000042,ROLL-042,FortyTwo\n\
               004271,ROLL-4271,Standard\n";

    let mapping = CandidateMapping::from_str(csv).expect("leading zeros valid");
    assert!(mapping.contains_candidate_id("000000"));
    assert!(mapping.contains_candidate_id("000042"));
    assert!(mapping.contains_candidate_id("004271"));
    assert!(!mapping.contains_candidate_id("42"));
    assert!(!mapping.contains_candidate_id("0"));

    let r = mapping.lookup("000042").unwrap();
    assert_eq!(r.candidate_id, "000042");
    assert_eq!(r.roll_number, "ROLL-042");
}

#[test]
fn test_19_complete_id_resolves_to_matching_roster_entry() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-2026-042,Alice Smith\n";
    let mapping = CandidateMapping::from_str(csv).unwrap();

    let decoded = DecodedCandidateId::Complete {
        candidate_id: "004271".to_string(),
        confidence: 0.95,
        digits: ['0', '0', '4', '2', '7', '1'],
    };

    let result = resolve_candidate_identity(&decoded, Some(&mapping));

    assert_eq!(result.status(), CandidateIdentityStatus::Resolved);
    assert!(!result.review_required());
    assert_eq!(result.candidate_id(), Some("004271"));
    assert_eq!(result.roll_number(), Some("ROLL-2026-042"));
    assert_eq!(result.name(), Some("Alice Smith"));

    match result {
        CandidateIdentityResult::Resolved {
            candidate_id,
            roll_number,
            name,
            confidence,
        } => {
            assert_eq!(candidate_id, "004271");
            assert_eq!(roll_number, "ROLL-2026-042");
            assert_eq!(name.as_deref(), Some("Alice Smith"));
            assert!((confidence - 0.95).abs() < 1e-6);
        }
        other => panic!("expected Resolved, got {:?}", other),
    }

    // Direct resolver helper
    let result_direct = resolve_candidate_identity_with_mapping(&decoded, &mapping);
    assert_eq!(result_direct.status(), CandidateIdentityStatus::Resolved);
}

#[test]
fn test_20_complete_id_absent_from_mapping_becomes_unknown_code() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-2026-042,Alice Smith\n";
    let mapping = CandidateMapping::from_str(csv).unwrap();

    let decoded = DecodedCandidateId::Complete {
        candidate_id: "999999".to_string(),
        confidence: 0.92,
        digits: ['9', '9', '9', '9', '9', '9'],
    };

    let result = resolve_candidate_identity(&decoded, Some(&mapping));

    assert_eq!(result.status(), CandidateIdentityStatus::UnknownCode);
    assert!(result.review_required());
    assert_eq!(result.candidate_id(), Some("999999"));
    assert_eq!(result.roll_number(), None);
    assert_eq!(result.name(), None);

    match result {
        CandidateIdentityResult::UnknownCode {
            candidate_id,
            confidence,
        } => {
            assert_eq!(candidate_id, "999999");
            assert!((confidence - 0.92).abs() < 1e-6);
        }
        other => panic!("expected UnknownCode, got {:?}", other),
    }
}

#[test]
fn test_21_complete_id_without_mapping_becomes_decoded_only() {
    let decoded = DecodedCandidateId::Complete {
        candidate_id: "004271".to_string(),
        confidence: 0.95,
        digits: ['0', '0', '4', '2', '7', '1'],
    };

    let result = resolve_candidate_identity(&decoded, None);

    assert_eq!(result.status(), CandidateIdentityStatus::DecodedOnly);
    assert!(!result.review_required());
    assert_eq!(result.candidate_id(), Some("004271"));
    assert_eq!(result.roll_number(), None);
    assert_eq!(result.name(), None);

    match result {
        CandidateIdentityResult::DecodedOnly {
            candidate_id,
            confidence,
        } => {
            assert_eq!(candidate_id, "004271");
            assert!((confidence - 0.95).abs() < 1e-6);
        }
        other => panic!("expected DecodedOnly, got {:?}", other),
    }
}

#[test]
fn test_22_partial_id_becomes_ambiguous() {
    let csv = "candidate_id,roll_number\n004271,ROLL-001\n";
    let mapping = CandidateMapping::from_str(csv).unwrap();

    // 1. Partial due to conflicting marks
    let columns_multiple = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Multiple {
            digits: vec!['4', '5'],
            confidences: vec![0.8, 0.75],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded_multiple = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns: columns_multiple,
    };

    let res_multiple = resolve_candidate_identity(&decoded_multiple, Some(&mapping));
    assert_eq!(res_multiple.status(), CandidateIdentityStatus::Ambiguous);
    assert!(res_multiple.review_required());
    assert_eq!(res_multiple.candidate_id(), None);

    match res_multiple {
        CandidateIdentityResult::Ambiguous {
            display_code,
            reason,
            columns,
        } => {
            assert_eq!(display_code, "00?271");
            assert_eq!(reason, AmbiguousIdentityReason::ConflictingMarks);
            assert_eq!(columns.len(), 6);
        }
        other => panic!("expected Ambiguous, got {:?}", other),
    }

    // 2. Partial due to insufficient margin
    let columns_margin = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::InsufficientMargin,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded_margin = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns: columns_margin,
    };

    let res_margin = resolve_candidate_identity(&decoded_margin, None);
    assert_eq!(res_margin.status(), CandidateIdentityStatus::Ambiguous);
    assert!(res_margin.review_required());

    match res_margin {
        CandidateIdentityResult::Ambiguous { reason, .. } => {
            assert_eq!(reason, AmbiguousIdentityReason::InsufficientWinningMargin);
        }
        other => panic!(
            "expected Ambiguous with InsufficientWinningMargin, got {:?}",
            other
        ),
    }

    // 3. Partial due to suspected erasure
    let columns_erasure = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::HighInteriorVariance,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded_erasure = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns: columns_erasure,
    };

    let res_erasure = resolve_candidate_identity(&decoded_erasure, Some(&mapping));
    match res_erasure {
        CandidateIdentityResult::Ambiguous { reason, .. } => {
            assert_eq!(reason, AmbiguousIdentityReason::SuspectedErasure);
        }
        other => panic!("expected Ambiguous with SuspectedErasure, got {:?}", other),
    }
}

#[test]
fn test_23_blank_id_becomes_unresolved() {
    let decoded = DecodedCandidateId::Blank {
        display_code: "______".to_string(),
    };

    let result = resolve_candidate_identity(&decoded, None);

    assert_eq!(result.status(), CandidateIdentityStatus::Unresolved);
    assert!(result.review_required());
    assert_eq!(result.candidate_id(), None);
    assert_eq!(result.roll_number(), None);
    assert_eq!(result.name(), None);

    match result {
        CandidateIdentityResult::Unresolved {
            display_code,
            reason,
            columns,
        } => {
            assert_eq!(display_code, "______");
            assert_eq!(reason, UnresolvedIdentityReason::AllBlank);
            assert_eq!(columns.len(), CANDIDATE_ID_COLUMN_COUNT);
            assert!(columns.iter().all(|c| c.is_blank()));
        }
        other => panic!("expected Unresolved, got {:?}", other),
    }
}

#[test]
fn test_24_mapping_validation_is_atomic() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice\n\
               123456,ROLL-002,Bob\n\
               12345,ROLL-003,Charlie\n"; // Invalid ID on row 3

    let res = CandidateMapping::from_str(csv);
    assert!(res.is_err());
    match res {
        Err(CandidateMappingError::InvalidCandidateId { line, .. }) => {
            assert_eq!(line, 4); // Line 1 is header, Line 4 is 3rd data row
        }
        other => panic!("expected InvalidCandidateId error, got {:?}", other),
    }
}

#[test]
fn test_25_windows_crlf_and_excel_utf8_bom_headers() {
    let csv = "\u{feff}candidate_id,roll_number,name\r\n\
               004271,ROLL-001,Alice\r\n\
               123456,ROLL-002,Bob\r\n";

    let mapping = CandidateMapping::from_str(csv).expect("BOM and CRLF should parse cleanly");
    assert_eq!(mapping.len(), 2);
    let r1 = mapping.lookup("004271").unwrap();
    assert_eq!(r1.roll_number, "ROLL-001");
    assert_eq!(r1.name.as_deref(), Some("Alice"));
}

#[test]
fn test_26_duplicate_student_names_permitted() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice Smith\n\
               123456,ROLL-002,Alice Smith\n";

    let mapping = CandidateMapping::from_str(csv).expect("duplicate names are permitted");
    assert_eq!(mapping.len(), 2);
    assert_eq!(
        mapping.lookup("004271").unwrap().name.as_deref(),
        Some("Alice Smith")
    );
    assert_eq!(
        mapping.lookup("123456").unwrap().name.as_deref(),
        Some("Alice Smith")
    );
}

#[test]
fn test_27_optional_candidate_identity_resolution() {
    let csv = "candidate_id,roll_number\n004271,ROLL-001\n";
    let mapping = CandidateMapping::from_str(csv).unwrap();

    let none_res = resolve_optional_candidate_identity(None, Some(&mapping));
    assert_eq!(none_res, None);

    let decoded = DecodedCandidateId::Complete {
        candidate_id: "004271".to_string(),
        confidence: 0.95,
        digits: ['0', '0', '4', '2', '7', '1'],
    };
    let some_res = resolve_optional_candidate_identity(Some(&decoded), Some(&mapping));
    assert!(some_res.is_some());
    assert_eq!(
        some_res.unwrap().status(),
        CandidateIdentityStatus::Resolved
    );
}

#[test]
fn test_28_from_path_and_from_file_io() {
    let temp_dir = std::env::temp_dir();
    let file_path = temp_dir.join("omniscan_test_roster.csv");

    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice\n";
    std::fs::write(&file_path, csv).expect("write temp file");

    let m1 = CandidateMapping::from_path(&file_path).expect("from_path should succeed");
    assert_eq!(m1.len(), 1);

    let m2 = CandidateMapping::from_file(&file_path).expect("from_file should succeed");
    assert_eq!(m2.len(), 1);

    let _ = std::fs::remove_file(&file_path);

    // Non-existent file error
    let missing_path = temp_dir.join("omniscan_non_existent_roster_12345.csv");
    let err = CandidateMapping::from_path(&missing_path).expect_err("missing file should fail");
    assert!(matches!(err, CandidateMappingError::IoError { .. }));
}

#[test]
fn test_29_partial_with_interior_clipped_bubble_becomes_unresolved_boundary_clipped() {
    let columns = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::InteriorClipped,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns,
    };

    let result = resolve_candidate_identity(&decoded, None);
    assert_eq!(result.status(), CandidateIdentityStatus::Unresolved);
    assert!(result.review_required());

    match result {
        CandidateIdentityResult::Unresolved {
            display_code,
            reason,
            columns,
        } => {
            assert_eq!(display_code, "00?271");
            assert_eq!(reason, UnresolvedIdentityReason::BoundaryClipped);
            assert_eq!(columns.len(), 6);
        }
        other => panic!("expected Unresolved(BoundaryClipped), got {:?}", other),
    }
}

#[test]
fn test_30_partial_with_insufficient_resolution_bubble_becomes_unresolved() {
    let columns = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::InsufficientResolution,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns,
    };

    let result = resolve_candidate_identity(&decoded, None);
    assert_eq!(result.status(), CandidateIdentityStatus::Unresolved);
    assert!(result.review_required());

    match result {
        CandidateIdentityResult::Unresolved {
            display_code,
            reason,
            ..
        } => {
            assert_eq!(display_code, "00?271");
            assert_eq!(reason, UnresolvedIdentityReason::InsufficientResolution);
        }
        other => panic!(
            "expected Unresolved(InsufficientResolution), got {:?}",
            other
        ),
    }
}

#[test]
fn test_31_partial_with_unreliable_background_becomes_unresolved_unreliable_background() {
    let columns = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::UnreliableBackground,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns,
    };

    let result = resolve_candidate_identity(&decoded, None);
    assert_eq!(result.status(), CandidateIdentityStatus::Unresolved);
    assert!(result.review_required());

    match result {
        CandidateIdentityResult::Unresolved { reason, .. } => {
            assert_eq!(reason, UnresolvedIdentityReason::UnreliableBackground);
        }
        other => panic!("expected Unresolved(UnreliableBackground), got {:?}", other),
    }
}

#[test]
fn test_32_partial_with_conflicting_evidence_becomes_ambiguous_conflicting_evidence() {
    let columns = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::ConflictingEvidence,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns,
    };

    let result = resolve_candidate_identity(&decoded, None);
    assert_eq!(result.status(), CandidateIdentityStatus::Ambiguous);
    assert!(result.review_required());

    match result {
        CandidateIdentityResult::Ambiguous { reason, .. } => {
            assert_eq!(reason, AmbiguousIdentityReason::ConflictingEvidence);
        }
        other => panic!("expected Ambiguous(ConflictingEvidence), got {:?}", other),
    }
}

#[test]
fn test_33_partial_with_incomplete_digits_only_becomes_unresolved_incomplete_digits() {
    let columns = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Blank {
            mean_confidence: 1.0,
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded = DecodedCandidateId::Partial {
        display_code: "00_271".to_string(),
        columns,
    };

    let result = resolve_candidate_identity(&decoded, None);
    assert_eq!(result.status(), CandidateIdentityStatus::Unresolved);
    assert!(result.review_required());

    match result {
        CandidateIdentityResult::Unresolved {
            display_code,
            reason,
            columns,
        } => {
            assert_eq!(display_code, "00_271");
            assert_eq!(reason, UnresolvedIdentityReason::IncompleteDigits);
            assert_eq!(columns.len(), 6);
        }
        other => panic!("expected Unresolved(IncompleteDigits), got {:?}", other),
    }
}

#[test]
fn test_34_csv_record_with_too_many_fields_rejected() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice,ExtraField\n";

    assert_eq!(
        CandidateMapping::from_str(csv),
        Err(CandidateMappingError::InvalidRecordLength {
            line: 2,
            expected: 3,
            actual: 4,
        })
    );
}

#[test]
fn test_35_csv_quoted_field_with_embedded_newlines_tracks_physical_line_numbers() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,\"Alice\n\
               Middle\n\
               Smith\"\n\
               004271,ROLL-002,Bob\n";

    let err = CandidateMapping::from_str(csv).expect_err("duplicate candidate_id must fail");
    assert_eq!(
        err,
        CandidateMappingError::DuplicateCandidateId {
            candidate_id: "004271".to_string(),
            line: 5,
            original_line: 2,
        }
    );
}

#[test]
fn test_36_whitespace_row_with_spaces_and_commas_only_ignored() {
    let csv = "candidate_id,roll_number,name\n\
               004271,ROLL-001,Alice\n\
                  ,   ,   \n\
               123456,ROLL-002,Bob\n";

    let mapping = CandidateMapping::from_str(csv).expect("spaces and commas only row ignored");
    assert_eq!(mapping.len(), 2);
    assert!(mapping.contains_candidate_id("004271"));
    assert!(mapping.contains_candidate_id("123456"));
}

#[test]
fn test_37_partial_with_missing_features_becomes_unresolved_missing_features() {
    let columns = vec![
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '0',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::MissingFeatures,
            contending_digits: vec!['4'],
        },
        DigitColumnOutcome::Decoded {
            digit: '2',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '7',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
        DigitColumnOutcome::Decoded {
            digit: '1',
            confidence: 0.9,
            fill_ratio: 0.85,
        },
    ];

    let decoded = DecodedCandidateId::Partial {
        display_code: "00?271".to_string(),
        columns,
    };

    let result = resolve_candidate_identity(&decoded, None);
    assert_eq!(result.status(), CandidateIdentityStatus::Unresolved);
    assert!(result.review_required());

    match result {
        CandidateIdentityResult::Unresolved { reason, .. } => {
            assert_eq!(reason, UnresolvedIdentityReason::MissingFeatures);
        }
        other => panic!("expected Unresolved(MissingFeatures), got {:?}", other),
    }
}

#[test]
fn test_38_all_eight_reasons_are_mutually_distinct() {
    fn make_partial(col2: DigitColumnOutcome) -> DecodedCandidateId {
        DecodedCandidateId::Partial {
            display_code: "00?271".to_string(),
            columns: vec![
                DigitColumnOutcome::Decoded {
                    digit: '0',
                    confidence: 0.9,
                    fill_ratio: 0.85,
                },
                DigitColumnOutcome::Decoded {
                    digit: '0',
                    confidence: 0.9,
                    fill_ratio: 0.85,
                },
                col2,
                DigitColumnOutcome::Decoded {
                    digit: '2',
                    confidence: 0.9,
                    fill_ratio: 0.85,
                },
                DigitColumnOutcome::Decoded {
                    digit: '7',
                    confidence: 0.9,
                    fill_ratio: 0.85,
                },
                DigitColumnOutcome::Decoded {
                    digit: '1',
                    confidence: 0.9,
                    fill_ratio: 0.85,
                },
            ],
        }
    }

    // 1. Conflicting marks
    let r1 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Multiple {
            digits: vec!['4', '5'],
            confidences: vec![0.8, 0.75],
        }),
        None,
    );
    assert!(matches!(
        r1,
        CandidateIdentityResult::Ambiguous {
            reason: AmbiguousIdentityReason::ConflictingMarks,
            ..
        }
    ));

    // 2. Conflicting evidence
    let r2 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::ConflictingEvidence,
            contending_digits: vec!['4'],
        }),
        None,
    );
    assert!(matches!(
        r2,
        CandidateIdentityResult::Ambiguous {
            reason: AmbiguousIdentityReason::ConflictingEvidence,
            ..
        }
    ));

    // 3. Unreliable background
    let r3 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::UnreliableBackground,
            contending_digits: vec!['4'],
        }),
        None,
    );
    assert!(matches!(
        r3,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::UnreliableBackground,
            ..
        }
    ));

    // 4. Missing features
    let r4 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::MissingFeatures,
            contending_digits: vec!['4'],
        }),
        None,
    );
    assert!(matches!(
        r4,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::MissingFeatures,
            ..
        }
    ));

    // 5. Insufficient resolution
    let r5 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::InsufficientResolution,
            contending_digits: vec!['4'],
        }),
        None,
    );
    assert!(matches!(
        r5,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::InsufficientResolution,
            ..
        }
    ));

    // 6. Interior boundary clipping
    let r6 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Uncertain {
            reason: ClassificationReason::InteriorClipped,
            contending_digits: vec!['4'],
        }),
        None,
    );
    assert!(matches!(
        r6,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::BoundaryClipped,
            ..
        }
    ));

    // 7. Incomplete digits
    let r7 = resolve_candidate_identity(
        &make_partial(DigitColumnOutcome::Blank {
            mean_confidence: 1.0,
        }),
        None,
    );
    assert!(matches!(
        r7,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::IncompleteDigits,
            ..
        }
    ));

    // 8. All-blank identifier
    let r8 = resolve_candidate_identity(
        &DecodedCandidateId::Blank {
            display_code: "______".to_string(),
        },
        None,
    );
    assert!(matches!(
        r8,
        CandidateIdentityResult::Unresolved {
            reason: UnresolvedIdentityReason::AllBlank,
            ..
        }
    ));

    // Ensure all 8 reasons produce their expected distinct status
    assert_eq!(r1.status(), CandidateIdentityStatus::Ambiguous);
    assert_eq!(r2.status(), CandidateIdentityStatus::Ambiguous);
    assert_eq!(r3.status(), CandidateIdentityStatus::Unresolved);
    assert_eq!(r4.status(), CandidateIdentityStatus::Unresolved);
    assert_eq!(r5.status(), CandidateIdentityStatus::Unresolved);
    assert_eq!(r6.status(), CandidateIdentityStatus::Unresolved);
    assert_eq!(r7.status(), CandidateIdentityStatus::Unresolved);
    assert_eq!(r8.status(), CandidateIdentityStatus::Unresolved);
}
