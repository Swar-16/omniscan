//! Candidate roster mapping, CSV ingestion, and identity resolution.
//!
//! Milestone M5 Phase 5C: Ingests external candidate mapping CSV files using RFC 4180 parsing,
//! validates schema constraints and uniqueness invariants (with line-numbered duplicate detection),
//! indexes records in memory, and resolves optically decoded candidate IDs into verified administrative
//! identities.
//!
//! # Pure Rust Mandate
//! In accordance with OMNISCAN architectural guidelines (ADR-002, ADR-005, ADR-015), this module
//! is implemented entirely in safe, deterministic Rust without OpenCV dependencies.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::candidate::decoding::{
    DecodedCandidateId, DigitColumnOutcome, CANDIDATE_ID_COLUMN_COUNT,
};
use crate::candidate::error::{CandidateMappingError, MappingResult};
use crate::recognition::classification::ClassificationReason;

/// Maximum allowable byte length for a candidate roll number.
pub const MAX_ROLL_NUMBER_BYTES: usize = 64;

/// Required length of a candidate ID in characters.
pub const CANDIDATE_ID_LENGTH: usize = 6;

/// A single student entry in the candidate roster mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateRecord {
    /// Exactly six-digit ASCII numeric identifier (preserves leading zeroes).
    pub candidate_id: String,
    /// Administrative roll or registration number (1..=64 bytes).
    pub roll_number: String,
    /// Optional student display name (trimmed; empty becomes `None`).
    pub name: Option<String>,
}

/// Backward compatibility alias for CandidateRecord.
pub type CandidateMappingEntry = CandidateRecord;

/// In-memory indexed candidate roster mapping.
///
/// Provides $O(1)$ lookups by candidate ID and roll number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CandidateMapping {
    /// Primary index: candidate_id -> CandidateRecord
    by_candidate_id: HashMap<String, CandidateRecord>,
    /// Secondary index for duplicate detection: roll_number -> (candidate_id, line_number)
    by_roll_number: HashMap<String, (String, usize)>,
    /// Preserved insertion order of records
    records: Vec<CandidateRecord>,
}

impl CandidateMapping {
    /// Loads and validates a candidate roster mapping from a file path.
    pub fn from_path<P: AsRef<Path>>(path: P) -> MappingResult<Self> {
        let path_ref = path.as_ref();
        let file = std::fs::File::open(path_ref).map_err(|e| CandidateMappingError::IoError {
            path: Some(path_ref.display().to_string()),
            message: e.to_string(),
        })?;
        Self::from_csv_reader(file)
    }

    /// Alias for `from_path` matching blueprint naming.
    pub fn from_file<P: AsRef<Path>>(path: P) -> MappingResult<Self> {
        Self::from_path(path)
    }

    /// Loads and validates a candidate roster mapping from an in-memory string.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(csv_data: &str) -> MappingResult<Self> {
        Self::from_csv_reader(csv_data.as_bytes())
    }

    /// Alias for `from_csv_reader`.
    pub fn from_reader<R: Read>(reader: R) -> MappingResult<Self> {
        Self::from_csv_reader(reader)
    }

    /// Ingests and strictly validates a candidate roster from an RFC 4180 CSV reader.
    ///
    /// # Validation Invariants
    /// 1. Headers must contain `candidate_id` and `roll_number` (case-insensitive).
    /// 2. Header `name` is optional. Extra unknown columns are ignored.
    /// 3. Duplicate headers (case-insensitive) are rejected with line number 1.
    /// 4. Empty and whitespace-only trailing records are ignored.
    /// 5. Missing required fields in data rows trigger `InvalidRecordLength`.
    /// 6. Empty or header-only files trigger `NoRecordsFound`.
    /// 7. Duplicate `candidate_id` and duplicate `roll_number` trigger fatal errors identifying
    ///    both the current and original line numbers.
    /// 8. Validation is atomic: on error, no partial mapping is constructed.
    pub fn from_csv_reader<R: Read>(reader: R) -> MappingResult<Self> {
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
            return Err(CandidateMappingError::NoRecordsFound);
        }

        // Validate headers and find required column indices
        let mut candidate_id_col = None;
        let mut roll_number_col = None;
        let mut name_col = None;

        let mut seen_headers = HashSet::new();

        for (idx, raw_header) in headers.iter().enumerate() {
            // Strip optional UTF-8 BOM from the first or any header
            let cleaned = raw_header
                .strip_prefix('\u{feff}')
                .unwrap_or(raw_header)
                .trim();
            let lower = cleaned.to_lowercase();

            if !seen_headers.insert(lower.clone()) {
                return Err(CandidateMappingError::DuplicateHeader {
                    header: cleaned.to_string(),
                    line: 1,
                });
            }

            match lower.as_str() {
                "candidate_id" => candidate_id_col = Some(idx),
                "roll_number" => roll_number_col = Some(idx),
                "name" => name_col = Some(idx),
                _ => {} // extra unknown columns safely ignored
            }
        }

        let mut missing_headers = Vec::new();
        if candidate_id_col.is_none() {
            missing_headers.push("candidate_id".to_string());
        }
        if roll_number_col.is_none() {
            missing_headers.push("roll_number".to_string());
        }
        if !missing_headers.is_empty() {
            return Err(CandidateMappingError::MissingRequiredHeader {
                missing_headers,
                line: 1,
            });
        }

        let candidate_id_idx = candidate_id_col.unwrap();
        let roll_number_idx = roll_number_col.unwrap();
        let header_count = headers.len();

        let mut by_candidate_id = HashMap::new();
        let mut by_roll_number = HashMap::new();
        let mut candidate_id_lines = HashMap::new();
        let mut records = Vec::new();

        let mut line_counter = 1;

        for record_res in csv_reader.records() {
            line_counter += 1;
            let record = record_res.map_err(|e| convert_csv_error(&e, line_counter))?;

            let line = record
                .position()
                .map(|p| p.line() as usize)
                .unwrap_or(line_counter);
            line_counter = line;

            // Skip empty or whitespace-only rows
            let is_empty_row = record.iter().all(|field| field.trim().is_empty());
            if is_empty_row {
                continue;
            }

            // Check record length against expected header count (reject both too few and too many fields)
            if record.len() != header_count {
                return Err(CandidateMappingError::InvalidRecordLength {
                    line,
                    expected: header_count,
                    actual: record.len(),
                });
            }

            // 1. Validate candidate_id
            let raw_candidate_id = &record[candidate_id_idx];
            let candidate_id = raw_candidate_id.trim();

            if candidate_id.len() != CANDIDATE_ID_LENGTH
                || !candidate_id.chars().all(|c| c.is_ascii_digit())
            {
                let reason = if candidate_id.len() < CANDIDATE_ID_LENGTH {
                    format!(
                        "identifier too short (expected {} digits, found {})",
                        CANDIDATE_ID_LENGTH,
                        candidate_id.len()
                    )
                } else if candidate_id.len() > CANDIDATE_ID_LENGTH {
                    format!(
                        "identifier too long (expected {} digits, found {})",
                        CANDIDATE_ID_LENGTH,
                        candidate_id.len()
                    )
                } else {
                    "must contain only ASCII decimal digits".to_string()
                };

                return Err(CandidateMappingError::InvalidCandidateId {
                    candidate_id: candidate_id.to_string(),
                    line,
                    reason,
                });
            }

            // 2. Validate roll_number
            let raw_roll_number = &record[roll_number_idx];
            let roll_number = raw_roll_number.trim();

            if roll_number.is_empty() {
                return Err(CandidateMappingError::EmptyRollNumber { line });
            }

            if roll_number.len() > MAX_ROLL_NUMBER_BYTES {
                return Err(CandidateMappingError::RollNumberTooLong {
                    line,
                    length: roll_number.len(),
                    max: MAX_ROLL_NUMBER_BYTES,
                });
            }

            // 3. Extract optional name
            let name = name_col.and_then(|idx| {
                let trimmed = record[idx].trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            });

            // 4. Duplicate candidate_id check
            if let Some(&orig_line) = candidate_id_lines.get(candidate_id) {
                return Err(CandidateMappingError::DuplicateCandidateId {
                    candidate_id: candidate_id.to_string(),
                    line,
                    original_line: orig_line,
                });
            }

            // 5. Duplicate roll_number check
            if let Some((_, orig_line)) = by_roll_number.get(roll_number) {
                return Err(CandidateMappingError::DuplicateRollNumber {
                    roll_number: roll_number.to_string(),
                    line,
                    original_line: *orig_line,
                });
            }

            candidate_id_lines.insert(candidate_id.to_string(), line);
            by_roll_number.insert(roll_number.to_string(), (candidate_id.to_string(), line));

            let entry = CandidateRecord {
                candidate_id: candidate_id.to_string(),
                roll_number: roll_number.to_string(),
                name,
            };

            by_candidate_id.insert(candidate_id.to_string(), entry.clone());
            records.push(entry);
        }

        if records.is_empty() {
            return Err(CandidateMappingError::NoRecordsFound);
        }

        Ok(Self {
            by_candidate_id,
            by_roll_number,
            records,
        })
    }

    /// Look up a candidate record by six-digit candidate ID string.
    pub fn lookup(&self, candidate_id: &str) -> Option<&CandidateRecord> {
        self.by_candidate_id.get(candidate_id)
    }

    /// Total number of unique candidate records in the mapping.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// True if the mapping contains no records.
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// True if the specified candidate ID exists in the mapping.
    pub fn contains_candidate_id(&self, candidate_id: &str) -> bool {
        self.by_candidate_id.contains_key(candidate_id)
    }

    /// True if the specified roll number exists in the mapping.
    pub fn contains_roll_number(&self, roll_number: &str) -> bool {
        self.by_roll_number.contains_key(roll_number)
    }

    /// Iterator over all candidate records in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &CandidateRecord> {
        self.records.iter()
    }

    /// Look up a candidate record by roll number.
    pub fn get_by_roll_number(&self, roll_number: &str) -> Option<&CandidateRecord> {
        self.by_roll_number
            .get(roll_number)
            .and_then(|(cid, _)| self.lookup(cid))
    }
}

impl std::str::FromStr for CandidateMapping {
    type Err = CandidateMappingError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_csv_reader(s.as_bytes())
    }
}

/// Category of ambiguity encountered during candidate ID decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbiguousIdentityReason {
    /// Two or more filled marks detected in one or more digit columns.
    ConflictingMarks,
    /// Optical contrast and binary foreground fill contradict each other.
    ConflictingEvidence,
    /// Fill metric in the marginal region between blank and filled thresholds.
    MarginalFill,
    /// Erasure characteristics detected (non-uniform quadrant symmetry or center void).
    SuspectedErasure,
    /// Single filled mark present, but margin over runner-up bubble is below threshold.
    InsufficientWinningMargin,
}

/// Category of unresolvable candidate ID condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnresolvedIdentityReason {
    /// Entire candidate ID grid is completely blank.
    AllBlank,
    /// Digits are incomplete or omitted.
    IncompleteDigits,
    /// Bubble geometry was clipped by the image boundary.
    BoundaryClipped,
    /// Bubble image resolution was insufficient for sampling.
    InsufficientResolution,
    /// Background paper baseline is unreliable or missing.
    UnreliableBackground,
    /// Feature payload is missing from the measurement record.
    MissingFeatures,
}

/// High-level candidate identity outcome category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateIdentityStatus {
    /// Confidently decoded and verified against candidate roster.
    Resolved,
    /// Confidently decoded, but no roster mapping was supplied.
    DecodedOnly,
    /// Confidently decoded, but identifier is absent from supplied roster.
    UnknownCode,
    /// Conflicting, marginal, or erased marks prevent confident identification.
    Ambiguous,
    /// Grid is entirely blank, unattempted, clipped, or omitted.
    Unresolved,
}

/// Structured outcome of candidate identity resolution.
///
/// Distinguishes optical reading outcomes from administrative roster lookup results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CandidateIdentityResult {
    /// Complete ID decoded and matched a unique record in mapping file.
    Resolved {
        candidate_id: String,
        roll_number: String,
        name: Option<String>,
        confidence: f64,
    },
    /// Complete ID decoded, but no mapping file was provided.
    DecodedOnly {
        candidate_id: String,
        confidence: f64,
    },
    /// Complete ID decoded and mapping supplied, but ID is absent from roster.
    UnknownCode {
        candidate_id: String,
        confidence: f64,
    },
    /// Ambiguous marks prevent confident identification.
    Ambiguous {
        display_code: String,
        reason: AmbiguousIdentityReason,
        columns: Vec<DigitColumnOutcome>,
    },
    /// Unresolved, blank, or clipped candidate marks.
    Unresolved {
        display_code: String,
        reason: UnresolvedIdentityReason,
        columns: Vec<DigitColumnOutcome>,
    },
}

impl CandidateIdentityResult {
    /// Returns the high-level identity status variant.
    pub fn status(&self) -> CandidateIdentityStatus {
        match self {
            Self::Resolved { .. } => CandidateIdentityStatus::Resolved,
            Self::DecodedOnly { .. } => CandidateIdentityStatus::DecodedOnly,
            Self::UnknownCode { .. } => CandidateIdentityStatus::UnknownCode,
            Self::Ambiguous { .. } => CandidateIdentityStatus::Ambiguous,
            Self::Unresolved { .. } => CandidateIdentityStatus::Unresolved,
        }
    }

    /// Indicates whether this candidate identity condition flags human proctor review.
    ///
    /// Per the M5 specification:
    /// - `Resolved`: false (clean match)
    /// - `DecodedOnly`: false (clean decode, mapping omitted)
    /// - `UnknownCode`: true (clean decode, unmapped code)
    /// - `Ambiguous`: true (optical conflict or marginal mark)
    /// - `Unresolved`: true (unattempted or defective grid)
    pub fn review_required(&self) -> bool {
        match self {
            Self::Resolved { .. } | Self::DecodedOnly { .. } => false,
            Self::UnknownCode { .. } | Self::Ambiguous { .. } | Self::Unresolved { .. } => true,
        }
    }

    /// Returns candidate ID if decoded cleanly.
    pub fn candidate_id(&self) -> Option<&str> {
        match self {
            Self::Resolved { candidate_id, .. }
            | Self::DecodedOnly { candidate_id, .. }
            | Self::UnknownCode { candidate_id, .. } => Some(candidate_id),
            Self::Ambiguous { .. } | Self::Unresolved { .. } => None,
        }
    }

    /// Returns roll number if resolved against roster.
    pub fn roll_number(&self) -> Option<&str> {
        match self {
            Self::Resolved { roll_number, .. } => Some(roll_number),
            _ => None,
        }
    }

    /// Returns candidate name if resolved and name was present.
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Resolved { name, .. } => name.as_deref(),
            _ => None,
        }
    }
}

/// Converts an underlying CSV error into a typed CandidateMappingError.
fn convert_csv_error(e: &csv::Error, fallback_line: usize) -> CandidateMappingError {
    let line = e
        .position()
        .map(|p| p.line() as usize)
        .unwrap_or(fallback_line);
    if e.is_io_error() {
        CandidateMappingError::IoError {
            path: None,
            message: e.to_string(),
        }
    } else {
        let msg = e.to_string();
        if msg.to_lowercase().contains("utf-8") || msg.to_lowercase().contains("utf8") {
            CandidateMappingError::Utf8Error { line, message: msg }
        } else {
            CandidateMappingError::CsvError {
                line: Some(line),
                message: msg,
            }
        }
    }
}

/// Resolves optical candidate ID decoding against an optional roster mapping.
///
/// # Behavior
/// | Candidate decoding | Mapping supplied? | Expected identity |
/// | :--- | :---: | :--- |
/// | Complete ID found in mapping | Yes | `Resolved` |
/// | Complete ID absent from mapping | Yes | `UnknownCode` |
/// | Complete ID | No | `DecodedOnly` |
/// | Partial ID (ambiguous mark) | Either | `Ambiguous` |
/// | Partial ID (measurement defect / incomplete) | Either | `Unresolved` |
/// | Blank ID | Either | `Unresolved` |
pub fn resolve_candidate_identity(
    decoded: &DecodedCandidateId,
    mapping: Option<&CandidateMapping>,
) -> CandidateIdentityResult {
    match decoded {
        DecodedCandidateId::Complete {
            candidate_id,
            confidence,
            ..
        } => {
            if let Some(mapping) = mapping {
                if let Some(record) = mapping.lookup(candidate_id) {
                    CandidateIdentityResult::Resolved {
                        candidate_id: candidate_id.clone(),
                        roll_number: record.roll_number.clone(),
                        name: record.name.clone(),
                        confidence: *confidence,
                    }
                } else {
                    CandidateIdentityResult::UnknownCode {
                        candidate_id: candidate_id.clone(),
                        confidence: *confidence,
                    }
                }
            } else {
                CandidateIdentityResult::DecodedOnly {
                    candidate_id: candidate_id.clone(),
                    confidence: *confidence,
                }
            }
        }
        DecodedCandidateId::Partial {
            display_code,
            columns,
        } => {
            // 1. Inspect columns for insufficient measurement quality (physical boundary clipping or resolution defects)
            let mut measurement_defect = None;
            for col in columns {
                if let DigitColumnOutcome::Uncertain { reason: r, .. } = col {
                    match r {
                        ClassificationReason::InteriorClipped => {
                            measurement_defect = Some(UnresolvedIdentityReason::BoundaryClipped);
                            break;
                        }
                        ClassificationReason::InsufficientResolution
                            if measurement_defect.is_none() =>
                        {
                            measurement_defect =
                                Some(UnresolvedIdentityReason::InsufficientResolution);
                        }
                        ClassificationReason::UnreliableBackground
                            if measurement_defect.is_none() =>
                        {
                            measurement_defect =
                                Some(UnresolvedIdentityReason::UnreliableBackground);
                        }
                        ClassificationReason::MissingFeatures if measurement_defect.is_none() => {
                            measurement_defect = Some(UnresolvedIdentityReason::MissingFeatures);
                        }
                        _ => {}
                    }
                }
            }

            if let Some(reason) = measurement_defect {
                return CandidateIdentityResult::Unresolved {
                    display_code: display_code.clone(),
                    reason,
                    columns: columns.clone(),
                };
            }

            // 2. Inspect columns for ambiguous marks (conflicting marks, erasures, marginal fill, margin defects)
            let mut ambiguity_reason = None;
            let has_multiple = columns
                .iter()
                .any(|c| matches!(c, DigitColumnOutcome::Multiple { .. }));

            if has_multiple {
                ambiguity_reason = Some(AmbiguousIdentityReason::ConflictingMarks);
            } else {
                for col in columns {
                    if let DigitColumnOutcome::Uncertain { reason: r, .. } = col {
                        let mapped = match r {
                            ClassificationReason::ConflictingEvidence => {
                                AmbiguousIdentityReason::ConflictingEvidence
                            }
                            ClassificationReason::InsufficientMargin => {
                                AmbiguousIdentityReason::InsufficientWinningMargin
                            }
                            ClassificationReason::HighInteriorVariance
                            | ClassificationReason::AsymmetricMark => {
                                AmbiguousIdentityReason::SuspectedErasure
                            }
                            ClassificationReason::MarginalFill => {
                                AmbiguousIdentityReason::MarginalFill
                            }
                            ClassificationReason::ClearBlank
                            | ClassificationReason::ClearFilled => {
                                AmbiguousIdentityReason::MarginalFill
                            }
                            ClassificationReason::InteriorClipped
                            | ClassificationReason::InsufficientResolution
                            | ClassificationReason::UnreliableBackground
                            | ClassificationReason::MissingFeatures => unreachable!(),
                        };
                        ambiguity_reason = Some(mapped);
                        break;
                    }
                }
            }

            if let Some(reason) = ambiguity_reason {
                CandidateIdentityResult::Ambiguous {
                    display_code: display_code.clone(),
                    reason,
                    columns: columns.clone(),
                }
            } else {
                // 3. Incomplete identifier: no measurement defects, no multiple marks, and no uncertain marks,
                // but decoding was Partial (some columns Decoded, some Blank).
                CandidateIdentityResult::Unresolved {
                    display_code: display_code.clone(),
                    reason: UnresolvedIdentityReason::IncompleteDigits,
                    columns: columns.clone(),
                }
            }
        }
        DecodedCandidateId::Blank { display_code } => CandidateIdentityResult::Unresolved {
            display_code: display_code.clone(),
            reason: UnresolvedIdentityReason::AllBlank,
            columns: vec![
                DigitColumnOutcome::Blank {
                    mean_confidence: 1.0
                };
                CANDIDATE_ID_COLUMN_COUNT
            ],
        },
    }
}

/// Resolves optical candidate ID decoding when a roster mapping is definitely provided.
pub fn resolve_candidate_identity_with_mapping(
    decoded: &DecodedCandidateId,
    mapping: &CandidateMapping,
) -> CandidateIdentityResult {
    resolve_candidate_identity(decoded, Some(mapping))
}

/// Resolves optional candidate ID decoding (e.g. for templates without candidate section).
pub fn resolve_optional_candidate_identity(
    decoded: Option<&DecodedCandidateId>,
    mapping: Option<&CandidateMapping>,
) -> Option<CandidateIdentityResult> {
    decoded.map(|d| resolve_candidate_identity(d, mapping))
}
