//! Candidate identification and mapping subsystem.
//!
//! Milestone M5 delivers candidate ID bubble grid decoding, positional column interpretation,
//! strict multiple-mark precedence, six-digit identifier assembly with leading-zero preservation,
//! and (in Phase 5C) external CSV roster reconciliation.

pub mod decoding;
pub mod error;
pub mod mapping;

pub use decoding::{
    classify_digit_column, classify_digit_column_full, decode_candidate_id,
    decode_candidate_id_full, decode_candidate_id_with_config, decode_optional_candidate_id,
    decode_required_candidate_id, CandidateIdDecodingResult, ClassifiedDigitColumn,
    DecodedCandidateId, DigitColumnOutcome, CANDIDATE_ID_COLUMN_COUNT,
    CANDIDATE_ID_DIGITS_PER_COLUMN,
};
pub use error::{
    CandidateDecodingError, CandidateMappingError, MappingError, MappingResult, Result,
};
pub use mapping::{
    resolve_candidate_identity, resolve_candidate_identity_with_mapping,
    resolve_optional_candidate_identity, AmbiguousIdentityReason, CandidateIdentityResult,
    CandidateIdentityStatus, CandidateMapping, CandidateMappingEntry, CandidateRecord,
    UnresolvedIdentityReason, CANDIDATE_ID_LENGTH, MAX_ROLL_NUMBER_BYTES,
};
