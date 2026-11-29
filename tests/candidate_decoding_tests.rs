//! Comprehensive test suite for OMNISCAN Milestone M5 Phase 5B:
//! Candidate ID Digit Decoding & Aggregation.
//!
//! Validates digit decoding across all digits 0-9, six-position assembly,
//! leading-zero preservation, all-blank detection, partial and multiple-mark handling,
//! strict multiple-mark precedence over margin demotion, winning margin checks,
//! structural validation, input-order invariance, and M4 question invariance.

use omniscan::candidate::{
    classify_digit_column, classify_digit_column_full, decode_candidate_id,
    decode_candidate_id_full, decode_candidate_id_with_config, decode_optional_candidate_id,
    decode_required_candidate_id, CandidateDecodingError, DecodedCandidateId, DigitColumnOutcome,
    CANDIDATE_ID_COLUMN_COUNT,
};
use omniscan::imaging::buffer::{BinaryImage, GrayImage};
use omniscan::layout::Template;
use omniscan::recognition::{
    aggregate_sheet, measure_sheet, resolve_sheet_geometry, BackgroundStatus, BubbleFeatures,
    BubbleMeasurement, ClassificationReason, ClassifierConfig, DigitColumnMeasurement,
    MeasurementStatus,
};

// ---------------------------------------------------------------------------
// Test Fixture Helpers
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn mock_bubble(
    label: &str,
    status: MeasurementStatus,
    composite_fill: f64,
    contrast_fill: f64,
    binary_fill: f64,
    variance: f64,
    symmetry: Option<f64>,
    bg_status: BackgroundStatus,
) -> BubbleMeasurement {
    let features = if status == MeasurementStatus::InteriorClipped
        || status == MeasurementStatus::InsufficientResolution
    {
        None
    } else {
        Some(BubbleFeatures {
            label: label.to_string(),
            interior_mean: 255.0 * (1.0 - contrast_fill),
            background_mean: 255.0,
            background_status: bg_status,
            optical_contrast: 255.0 * contrast_fill,
            contrast_fill_ratio: contrast_fill,
            binary_fill_ratio: binary_fill,
            interior_variance: variance,
            quadrant_symmetry: symmetry,
            centroid_shift_px: Some(0.1),
            composite_fill,
            interior_sample_count: 350,
            background_sample_count: 500,
        })
    };

    BubbleMeasurement {
        label: label.to_string(),
        status,
        features,
        warning: None,
    }
}

fn mock_clean_bubble(label: &str, fill: f64) -> BubbleMeasurement {
    if fill >= 0.35 {
        // Confidently Filled
        mock_bubble(
            label,
            MeasurementStatus::Valid,
            fill,
            fill,
            fill,
            10.0,
            Some(0.95),
            BackgroundStatus::LocalClean,
        )
    } else if fill <= 0.15 {
        // Confidently Blank
        mock_bubble(
            label,
            MeasurementStatus::Valid,
            fill,
            fill,
            fill,
            5.0,
            None,
            BackgroundStatus::LocalClean,
        )
    } else {
        // Marginal / Uncertain
        mock_bubble(
            label,
            MeasurementStatus::Valid,
            fill,
            fill,
            fill,
            12.0,
            Some(0.90),
            BackgroundStatus::LocalClean,
        )
    }
}

fn mock_column_options(
    filled_digits: &[u8],
    blank_fill: f64,
    filled_fill: f64,
) -> Vec<BubbleMeasurement> {
    let mut options = Vec::with_capacity(10);
    for digit in 0..10 {
        let label = digit.to_string();
        let fill = if filled_digits.contains(&digit) {
            filled_fill
        } else {
            blank_fill
        };
        options.push(mock_clean_bubble(&label, fill));
    }
    options
}

fn mock_digit_column(
    col_idx: usize,
    filled_digits: &[u8],
    blank_fill: f64,
    filled_fill: f64,
) -> DigitColumnMeasurement {
    DigitColumnMeasurement {
        column_index: col_idx,
        options: mock_column_options(filled_digits, blank_fill, filled_fill),
    }
}

fn mock_candidate_measurement(
    id: &str,
    column_filled_digits: &[Option<u8>],
) -> omniscan::recognition::CandidateIdMeasurement {
    assert_eq!(column_filled_digits.len(), CANDIDATE_ID_COLUMN_COUNT);
    let mut columns = Vec::with_capacity(CANDIDATE_ID_COLUMN_COUNT);
    for (col_idx, filled) in column_filled_digits.iter().enumerate() {
        let filled_slice: &[u8] = match filled {
            Some(d) => std::slice::from_ref(d),
            None => &[],
        };
        columns.push(mock_digit_column(col_idx, filled_slice, 0.04, 0.85));
    }

    omniscan::recognition::CandidateIdMeasurement {
        id: id.to_string(),
        columns,
    }
}

// =========================================================================
// 1. Single Digit Decoding (0 through 9) and Row Mapping
// =========================================================================

#[test]
fn test_01_every_digit_from_0_through_9_can_be_decoded() {
    let config = ClassifierConfig::default();

    for target_digit in 0..=9 {
        let options = mock_column_options(&[target_digit], 0.03, 0.88);
        let outcome = classify_digit_column(&options, &config);

        match outcome {
            DigitColumnOutcome::Decoded {
                digit,
                confidence,
                fill_ratio,
            } => {
                let expected_char = (b'0' + target_digit) as char;
                assert_eq!(
                    digit, expected_char,
                    "Decoded digit must match target digit {target_digit}"
                );
                assert!(
                    confidence > 0.70,
                    "Confidence should be high for clean mark"
                );
                assert!((fill_ratio - 0.88).abs() < 1e-6);
            }
            other => panic!("Expected Decoded outcome for digit {target_digit}, got {other:?}"),
        }
    }
}

#[test]
fn test_02_correct_digit_to_row_mapping() {
    let config = ClassifierConfig::default();

    // Verify row indices 0..9 correspond to digits '0'..'9'
    for row_idx in 0..10 {
        let options = mock_column_options(&[row_idx as u8], 0.02, 0.80);
        let classified = classify_digit_column_full(0, &options, &config)
            .expect("Classification should succeed");

        assert_eq!(
            classified.digit(),
            Some((b'0' + row_idx as u8) as char),
            "Row index {row_idx} must map to digit '{}'",
            row_idx
        );
        assert!(classified.is_decoded());
    }
}

// =========================================================================
// 2. Six-Position Identifier Assembly & Ordering
// =========================================================================

#[test]
fn test_03_column_ordering_most_to_least_significant() {
    // Column 0 is MSB, Column 5 is LSB
    let digits = [Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)];
    let meas = mock_candidate_measurement("cid_order", &digits);

    let decoded = decode_candidate_id(&meas).expect("Decoding must succeed");
    assert_eq!(
        decoded.candidate_id(),
        Some("123456"),
        "Columns 0..5 must assemble in MSB to LSB order '123456'"
    );
}

#[test]
fn test_04_complete_six_digit_identifier() {
    let digits = [Some(7), Some(8), Some(9), Some(0), Some(1), Some(2)];
    let meas = mock_candidate_measurement("cid_clean", &digits);

    let result = decode_candidate_id_full(&meas, &ClassifierConfig::default())
        .expect("Decoding must succeed");

    assert!(result.is_complete());
    assert_eq!(result.candidate_id(), Some("789012"));
    assert_eq!(result.display_code(), "789012");
    assert!(result.confidence().unwrap() > 0.70);
    assert_eq!(result.columns.len(), 6);

    for (col_idx, col) in result.columns.iter().enumerate() {
        assert_eq!(col.column_index, col_idx);
        assert!(col.is_decoded());
        assert_eq!(col.classifications.len(), 10);
    }
}

#[test]
fn test_05_leading_zero_preservation() {
    // Crucial requirement: leading zeros must NEVER be stripped
    let test_cases = [
        (
            [Some(0), Some(0), Some(1), Some(0), Some(2), Some(7)],
            "001027",
        ),
        (
            [Some(0), Some(0), Some(0), Some(0), Some(0), Some(0)],
            "000000",
        ),
        (
            [Some(0), Some(0), Some(0), Some(0), Some(0), Some(1)],
            "000001",
        ),
        (
            [Some(0), Some(9), Some(8), Some(7), Some(6), Some(5)],
            "098765",
        ),
    ];

    for (digits, expected_str) in test_cases {
        let meas = mock_candidate_measurement("cid_zeros", &digits);
        let decoded = decode_candidate_id(&meas).expect("Decoding must succeed");

        match &decoded {
            DecodedCandidateId::Complete {
                candidate_id,
                digits: arr,
                ..
            } => {
                assert_eq!(candidate_id, expected_str);
                assert_eq!(candidate_id.len(), 6);
                let reconstructed: String = arr.iter().collect();
                assert_eq!(reconstructed, expected_str);
            }
            other => panic!("Expected Complete for {expected_str}, got {other:?}"),
        }
    }
}

// =========================================================================
// 3. Blank and Partial Outcomes
// =========================================================================

#[test]
fn test_06_all_six_columns_blank_outcome() {
    let digits = [None, None, None, None, None, None];
    let meas = mock_candidate_measurement("cid_blank", &digits);

    let decoded = decode_candidate_id(&meas).expect("Decoding must succeed");
    assert!(decoded.is_blank());
    assert!(!decoded.is_complete());
    assert_eq!(decoded.display_code(), "______");
    assert_eq!(decoded.candidate_id(), None);
}

#[test]
fn test_07_partial_identifier_with_one_uncertain_column() {
    let mut columns = Vec::new();
    // Col 0: '0', Col 1: '0', Col 2: Uncertain (smudge), Col 3: '2', Col 4: '7', Col 5: '1'
    for col_idx in 0..6 {
        if col_idx == 2 {
            // Column 2 has an uncertain bubble at digit 4 (marginal fill 0.25)
            let mut options = Vec::new();
            for d in 0..10 {
                let fill = if d == 4 { 0.25 } else { 0.03 };
                options.push(mock_clean_bubble(&d.to_string(), fill));
            }
            columns.push(DigitColumnMeasurement {
                column_index: col_idx,
                options,
            });
        } else {
            let digit = match col_idx {
                0 => 0,
                1 => 0,
                3 => 2,
                4 => 7,
                5 => 1,
                _ => unreachable!(),
            };
            columns.push(mock_digit_column(col_idx, &[digit], 0.03, 0.85));
        }
    }

    let meas = omniscan::recognition::CandidateIdMeasurement {
        id: "cid_partial".to_string(),
        columns,
    };

    let decoded = decode_candidate_id(&meas).expect("Decoding should succeed");
    assert!(decoded.is_partial());
    assert_eq!(decoded.display_code(), "00?271");
    assert_eq!(decoded.candidate_id(), None);

    if let DecodedCandidateId::Partial { columns, .. } = decoded {
        assert_eq!(columns.len(), 6);
        assert!(columns[0].is_decoded());
        assert!(columns[1].is_decoded());
        assert!(columns[2].is_uncertain());
        assert!(columns[3].is_decoded());
        assert!(columns[4].is_decoded());
        assert!(columns[5].is_decoded());
    }
}

#[test]
fn test_07b_partial_display_distinguishes_blank_and_uncertain_or_multiple() {
    // Specifically tests that partial display strings distinguish:
    // Decoded digit -> digit character ('0'..'9')
    // Blank column -> '_'
    // Uncertain or Multiple column -> '?'
    // Example: 0, 0, Blank, 2, Multiple, 1 -> "00_2?1"
    let columns = vec![
        // Col 0: Decoded '0'
        mock_digit_column(0, &[0], 0.03, 0.85),
        // Col 1: Decoded '0'
        mock_digit_column(1, &[0], 0.03, 0.85),
        // Col 2: Cleanly Blank
        mock_digit_column(2, &[], 0.03, 0.85),
        // Col 3: Decoded '2'
        mock_digit_column(3, &[2], 0.03, 0.85),
        // Col 4: Multiple filled marks (digits 5 and 8)
        mock_digit_column(4, &[5, 8], 0.03, 0.85),
        // Col 5: Decoded '1'
        mock_digit_column(5, &[1], 0.03, 0.85),
    ];

    let meas = omniscan::recognition::CandidateIdMeasurement {
        id: "cid_partial_distinction".to_string(),
        columns,
    };

    let decoded = decode_candidate_id(&meas).expect("Decoding must succeed");
    assert!(decoded.is_partial(), "Must be Partial outcome");
    assert!(!decoded.is_complete());
    assert!(!decoded.is_blank());
    assert_eq!(
        decoded.display_code(),
        "00_2?1",
        "Partial display code must produce '00_2?1' distinguishing '_' for Blank and '?' for Multiple"
    );

    if let DecodedCandidateId::Partial { columns: cols, .. } = decoded {
        assert_eq!(cols.len(), 6);
        assert_eq!(cols[0].display_char(), '0');
        assert_eq!(cols[1].display_char(), '0');
        assert_eq!(cols[2].display_char(), '_');
        assert_eq!(cols[3].display_char(), '2');
        assert_eq!(cols[4].display_char(), '?');
        assert_eq!(cols[5].display_char(), '1');
    }
}

#[test]
fn test_08_partial_identifier_with_multiple_marked_column() {
    let mut columns = Vec::new();
    for col_idx in 0..6 {
        if col_idx == 3 {
            // Column 3 has digits 2 and 8 filled
            columns.push(mock_digit_column(col_idx, &[2, 8], 0.03, 0.85));
        } else {
            let digit = col_idx as u8;
            columns.push(mock_digit_column(col_idx, &[digit], 0.03, 0.85));
        }
    }

    let meas = omniscan::recognition::CandidateIdMeasurement {
        id: "cid_multi".to_string(),
        columns,
    };

    let decoded = decode_candidate_id(&meas).expect("Decoding should succeed");
    assert!(decoded.is_partial());
    assert_eq!(decoded.display_code(), "012?45");

    if let DecodedCandidateId::Partial { columns, .. } = decoded {
        assert!(columns[3].is_multiple());
        if let DigitColumnOutcome::Multiple { digits, .. } = &columns[3] {
            assert_eq!(digits, &['2', '8']);
        }
    }
}

// =========================================================================
// 4. Decision Semantics & Multiple-Mark Precedence
// =========================================================================

#[test]
fn test_09_two_or_more_filled_bubbles_always_produce_multiple() {
    let config = ClassifierConfig::default();

    // 2 filled bubbles
    let opt2 = mock_column_options(&[1, 5], 0.02, 0.80);
    let out2 = classify_digit_column(&opt2, &config);
    assert!(out2.is_multiple());
    if let DigitColumnOutcome::Multiple { digits, .. } = out2 {
        assert_eq!(digits, vec!['1', '5']);
    }

    // 3 filled bubbles
    let opt3 = mock_column_options(&[0, 4, 9], 0.02, 0.80);
    let out3 = classify_digit_column(&opt3, &config);
    assert!(out3.is_multiple());
    if let DigitColumnOutcome::Multiple { digits, .. } = out3 {
        assert_eq!(digits, vec!['0', '4', '9']);
    }
}

#[test]
fn test_10_multiple_detection_takes_precedence_over_winning_margin() {
    let config = ClassifierConfig::default();

    // Bubble 2 is heavily filled (0.92)
    // Bubble 7 is also filled (0.40 >= filled_threshold 0.35)
    // The margin is 0.92 - 0.40 = 0.52 >= min_winning_margin (0.15).
    // Under naive single-winner logic with margin, Bubble 2 might win!
    // But under Precedence 1, two Confidently Filled bubbles MUST emit Multiple!
    let mut options = Vec::new();
    for d in 0..10 {
        let fill = if d == 2 {
            0.92
        } else if d == 7 {
            0.40
        } else {
            0.02
        };
        options.push(mock_clean_bubble(&d.to_string(), fill));
    }

    let outcome = classify_digit_column(&options, &config);
    assert!(
        outcome.is_multiple(),
        "Multiple detection must take precedence over winning margin: got {outcome:?}"
    );

    if let DigitColumnOutcome::Multiple { digits, .. } = outcome {
        assert_eq!(digits, vec!['2', '7']);
    }
}

#[test]
fn test_11_one_filled_plus_uncertain_produces_uncertain() {
    let config = ClassifierConfig::default();

    // Digit 3 is filled (0.85)
    // Digit 8 is uncertain (marginal fill 0.22, deadband)
    let mut options = Vec::new();
    for d in 0..10 {
        let fill = if d == 3 {
            0.85
        } else if d == 8 {
            0.22
        } else {
            0.02
        };
        options.push(mock_clean_bubble(&d.to_string(), fill));
    }

    let outcome = classify_digit_column(&options, &config);
    assert!(
        outcome.is_uncertain(),
        "Filled + Uncertain must produce Uncertain: got {outcome:?}"
    );

    if let DigitColumnOutcome::Uncertain {
        reason,
        contending_digits,
    } = outcome
    {
        assert_eq!(reason, ClassificationReason::MarginalFill);
        assert_eq!(contending_digits, vec!['3', '8']);
    }
}

#[test]
fn test_12a_winning_margin_0_14_below_threshold_0_15_produces_uncertain() {
    // Tests margin 0.14 with frozen min_winning_margin = 0.15:
    // Config: min_winning_margin = 0.15, filled_threshold = 0.28, blank_threshold = 0.14
    // Winner Digit 4: fill 0.28 (Filled)
    // Runner-up Digit 9: fill 0.14 (Blank)
    // Margin is exactly 0.28 - 0.14 = 0.14 < 0.15 -> Uncertain(InsufficientMargin)
    let config = ClassifierConfig {
        min_winning_margin: 0.15,
        filled_threshold: 0.28,
        blank_threshold: 0.14,
        ..Default::default()
    };

    let mut options = Vec::new();
    for d in 0..10 {
        let fill = if d == 4 {
            0.28
        } else if d == 9 {
            0.14
        } else {
            0.02
        };
        options.push(mock_clean_bubble(&d.to_string(), fill));
    }

    let outcome = classify_digit_column(&options, &config);
    assert!(
        outcome.is_uncertain(),
        "Margin 0.14 < 0.15 must produce Uncertain: got {outcome:?}"
    );

    if let DigitColumnOutcome::Uncertain {
        reason,
        contending_digits,
    } = outcome
    {
        assert_eq!(reason, ClassificationReason::InsufficientMargin);
        assert_eq!(contending_digits, vec!['4']);
    }
}

#[test]
fn test_12b_winning_margin_exactly_0_15_produces_decoded() {
    // Tests margin exactly 0.15 with frozen min_winning_margin = 0.15:
    // Config: min_winning_margin = 0.15, filled_threshold = 0.28, blank_threshold = 0.14
    // Winner Digit 4: fill 0.29 (Filled)
    // Runner-up Digit 9: fill 0.14 (Blank)
    // Margin is exactly 0.29 - 0.14 = 0.15 == min_winning_margin -> Decoded
    let config = ClassifierConfig {
        min_winning_margin: 0.15,
        filled_threshold: 0.28,
        blank_threshold: 0.14,
        ..Default::default()
    };

    let mut options = Vec::new();
    for d in 0..10 {
        let fill = if d == 4 {
            0.29
        } else if d == 9 {
            0.14
        } else {
            0.02
        };
        options.push(mock_clean_bubble(&d.to_string(), fill));
    }

    let outcome = classify_digit_column(&options, &config);
    assert!(
        outcome.is_decoded(),
        "Margin exactly 0.15 == min_winning_margin must produce Decoded: got {outcome:?}"
    );

    if let DigitColumnOutcome::Decoded { digit, .. } = outcome {
        assert_eq!(digit, '4');
    }
}

#[test]
fn test_12c_winning_margin_greater_than_0_15_produces_decoded() {
    // Tests margin strictly greater than 0.15 with frozen min_winning_margin = 0.15:
    // Case 1: Near-boundary margin 0.16 (0.30 - 0.14)
    let config_near = ClassifierConfig {
        min_winning_margin: 0.15,
        filled_threshold: 0.28,
        blank_threshold: 0.14,
        ..Default::default()
    };

    let mut options_near = Vec::new();
    for d in 0..10 {
        let fill = if d == 4 {
            0.30
        } else if d == 9 {
            0.14
        } else {
            0.02
        };
        options_near.push(mock_clean_bubble(&d.to_string(), fill));
    }

    let outcome_near = classify_digit_column(&options_near, &config_near);
    assert!(
        outcome_near.is_decoded(),
        "Margin 0.16 > 0.15 must produce Decoded: got {outcome_near:?}"
    );
    if let DigitColumnOutcome::Decoded { digit, .. } = outcome_near {
        assert_eq!(digit, '4');
    }

    // Case 2: Standard default configuration (min_winning_margin = 0.15, filled = 0.35, blank = 0.15)
    // Margin is 0.85 - 0.05 = 0.80 >> 0.15
    let config_default = ClassifierConfig::default();
    let options_default = mock_column_options(&[4], 0.05, 0.85);
    let outcome_default = classify_digit_column(&options_default, &config_default);
    assert!(outcome_default.is_decoded());
    if let DigitColumnOutcome::Decoded { digit, .. } = outcome_default {
        assert_eq!(digit, '4');
    }
}

#[test]
fn test_13_all_ten_blank_produces_blank() {
    let config = ClassifierConfig::default();
    let options = mock_column_options(&[], 0.02, 0.85);

    let outcome = classify_digit_column(&options, &config);
    assert!(outcome.is_blank());
    if let DigitColumnOutcome::Blank { mean_confidence } = outcome {
        assert!(mean_confidence > 0.80);
    }
}

// =========================================================================
// 5. Structural Validation & Edge Cases
// =========================================================================

#[test]
fn test_14_missing_or_incorrect_column_count() {
    let config = ClassifierConfig::default();

    // 5 columns instead of 6
    let digits = [Some(0), Some(1), Some(2), Some(3), Some(4)];
    let mut columns = Vec::new();
    for (i, d) in digits.iter().enumerate() {
        columns.push(mock_digit_column(i, &[d.unwrap()], 0.03, 0.85));
    }
    let meas = omniscan::recognition::CandidateIdMeasurement {
        id: "short_cid".to_string(),
        columns,
    };

    let err = decode_candidate_id_with_config(&meas, &config).unwrap_err();
    assert_eq!(
        err,
        CandidateDecodingError::IncorrectColumnCount {
            expected: 6,
            actual: 5,
        }
    );
}

#[test]
fn test_15_incorrect_bubble_count_in_column() {
    let config = ClassifierConfig::default();

    // Column 2 has 9 bubbles instead of 10
    let mut columns = Vec::new();
    for col_idx in 0..6 {
        let mut options = mock_column_options(&[col_idx as u8], 0.03, 0.85);
        if col_idx == 2 {
            options.pop(); // now 9 options
        }
        columns.push(DigitColumnMeasurement {
            column_index: col_idx,
            options,
        });
    }

    let meas = omniscan::recognition::CandidateIdMeasurement {
        id: "bad_bubble_count".to_string(),
        columns,
    };

    let err = decode_candidate_id_with_config(&meas, &config).unwrap_err();
    assert_eq!(
        err,
        CandidateDecodingError::IncorrectBubbleCount {
            column: 2,
            expected: 10,
            actual: 9,
        }
    );
}

#[test]
fn test_16_duplicate_or_unexpected_digit_labels() {
    let config = ClassifierConfig::default();

    // Column with unexpected label "A"
    let mut options_bad_label = mock_column_options(&[0], 0.03, 0.85);
    options_bad_label[5].label = "A".to_string();
    let err_bad_label = classify_digit_column_full(0, &options_bad_label, &config).unwrap_err();
    assert!(matches!(
        err_bad_label,
        CandidateDecodingError::UnexpectedDigitLabel { .. }
    ));

    // Column with duplicate label "0"
    let mut options_dup_label = mock_column_options(&[0], 0.03, 0.85);
    options_dup_label[1].label = "0".to_string();
    let err_dup_label = classify_digit_column_full(0, &options_dup_label, &config).unwrap_err();
    assert!(matches!(
        err_dup_label,
        CandidateDecodingError::DuplicateDigitLabel { .. }
    ));
}

#[test]
fn test_17_input_order_invariance() {
    // Columns provided in scrambled order: [3, 0, 5, 1, 4, 2]
    // The decoded identifier must STILL be ordered from column 0 to column 5: "012345"
    let scrambled_order = [3, 0, 5, 1, 4, 2];
    let mut columns = Vec::new();

    for &col_idx in &scrambled_order {
        let digit = col_idx as u8;
        columns.push(mock_digit_column(col_idx, &[digit], 0.03, 0.85));
    }

    let meas = omniscan::recognition::CandidateIdMeasurement {
        id: "scrambled_cid".to_string(),
        columns,
    };

    let decoded = decode_candidate_id(&meas).expect("Input-order invariance must succeed");
    assert_eq!(
        decoded.candidate_id(),
        Some("012345"),
        "Scrambled input columns must resolve in ascending column index order '012345'"
    );
}

// =========================================================================
// 6. Clipped Geometry Uncertainty Propagation
// =========================================================================

#[test]
fn test_18_interior_clipped_bubble_propagates_uncertainty() {
    let config = ClassifierConfig::default();

    // Column 0 has digit 0 clipped (InteriorClipped) and all other digits blank
    let mut options = Vec::new();
    for d in 0..10 {
        if d == 0 {
            options.push(mock_bubble(
                "0",
                MeasurementStatus::InteriorClipped,
                0.0,
                0.0,
                0.0,
                0.0,
                None,
                BackgroundStatus::Unreliable,
            ));
        } else {
            options.push(mock_clean_bubble(&d.to_string(), 0.03));
        }
    }

    let outcome = classify_digit_column(&options, &config);
    assert!(outcome.is_uncertain());
    if let DigitColumnOutcome::Uncertain {
        reason,
        contending_digits,
    } = outcome
    {
        assert_eq!(reason, ClassificationReason::InteriorClipped);
        assert_eq!(contending_digits, vec!['0']);
    }
}

// =========================================================================
// 7. Full Sheet & M4 Invariance Regression Test
// =========================================================================

#[test]
fn test_19_full_sheet_decoding_and_m4_invariance() {
    let template_json = include_str!("../configs/templates/synthetic-standard-30q-v1.json");
    let template = Template::from_json_str(template_json).expect("Template parsing must succeed");
    let w = 2480;
    let h = 3508;

    let sheet_geom =
        resolve_sheet_geometry(&template, w, h).expect("Geometry resolution must succeed");
    let gray = GrayImage::new(w, h, vec![240; (w * h) as usize]).unwrap();
    let bin = BinaryImage::new(w, h, vec![255; (w * h) as usize]).unwrap();

    let measurement = measure_sheet(&sheet_geom, &gray, &bin).expect("Measurement must succeed");
    let cid_meas = measurement
        .candidate_id
        .as_ref()
        .expect("Candidate measurement must exist");

    // All bubbles in clean white image are blank
    let decoded = decode_candidate_id(cid_meas).expect("Candidate decoding must succeed");
    assert!(
        decoded.is_blank(),
        "All-blank paper candidate ID must produce Blank"
    );
    assert_eq!(decoded.display_code(), "______");

    // Check question responses are also unaffected
    let classifications =
        omniscan::recognition::classify_sheet(&measurement, &ClassifierConfig::default());
    let responses =
        aggregate_sheet(&measurement, &classifications).expect("Aggregation must succeed");
    assert_eq!(responses.responses.len(), 30);
    for q in &responses.responses {
        assert_eq!(q.status, omniscan::recognition::ResponseStatus::Blank);
    }
}

// =========================================================================
// 8. Missing Data and Structural Error Semantics
// =========================================================================

#[test]
fn test_20_missing_data_and_structural_error_semantics() {
    let config = ClassifierConfig::default();

    // 1. Missing candidate measurement returns Ok(None) for optional API
    let optional_res = decode_optional_candidate_id(None, &config)
        .expect("Optional decoding on None must succeed with Ok(None)");
    assert_eq!(optional_res, None);

    // 2. Missing candidate measurement returns Err(MissingMeasurement) for required API
    let required_res = decode_required_candidate_id(None, &config);
    assert_eq!(
        required_res.unwrap_err(),
        CandidateDecodingError::MissingMeasurement
    );

    // 3. Duplicate column index error
    let mut dup_col_measurement = Vec::new();
    for col_idx in 0..6 {
        // Col 1 repeated twice, Col 5 missing
        let idx = if col_idx == 5 { 1 } else { col_idx };
        dup_col_measurement.push(mock_digit_column(idx, &[idx as u8], 0.03, 0.85));
    }
    let meas_dup = omniscan::recognition::CandidateIdMeasurement {
        id: "dup_col".to_string(),
        columns: dup_col_measurement,
    };
    let err_dup = decode_candidate_id_with_config(&meas_dup, &config).unwrap_err();
    assert_eq!(
        err_dup,
        CandidateDecodingError::DuplicateColumnIndex { column: 1 }
    );

    // 4. Missing column index error (e.g. index 6 used instead of index 5)
    let mut oob_col_measurement = Vec::new();
    for col_idx in 0..6 {
        let idx = if col_idx == 5 { 6 } else { col_idx };
        oob_col_measurement.push(mock_digit_column(idx, &[0], 0.03, 0.85));
    }
    let meas_oob = omniscan::recognition::CandidateIdMeasurement {
        id: "oob_col".to_string(),
        columns: oob_col_measurement,
    };
    let err_oob = decode_candidate_id_with_config(&meas_oob, &config).unwrap_err();
    assert_eq!(
        err_oob,
        CandidateDecodingError::DuplicateColumnIndex { column: 6 }
    );

    // 5. Verify ordinary uncertain, blank, and partial responses are NOT fatal errors
    let blank_meas = mock_candidate_measurement("blank_ok", &[None, None, None, None, None, None]);
    let blank_dec = decode_candidate_id(&blank_meas);
    assert!(blank_dec.is_ok(), "Blank grid must not be a fatal error");

    let partial_meas = mock_candidate_measurement(
        "partial_ok",
        &[Some(0), Some(1), None, Some(3), Some(4), Some(5)],
    );
    let partial_dec = decode_candidate_id(&partial_meas);
    assert!(
        partial_dec.is_ok(),
        "Partial grid must not be a fatal error"
    );
}
