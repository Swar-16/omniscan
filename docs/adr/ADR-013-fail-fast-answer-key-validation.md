# ADR-013: Fail-Fast Answer-Key and Template Validation

- **Status:** Accepted

## Context
Answer keys authored in JSON or CSV may contain semantic defects: unknown question IDs, invalid option labels (e.g. option 'E' on a question defining only 'A' through 'D'), missing questions, or mismatching template identifiers.

If these configuration errors are only detected mid-pipeline after expensive image decoding, perspective rectification, and bubble classification have executed, system resources are wasted and user feedback is delayed. Furthermore, a partially invalid answer key must never produce an ambiguous, half-evaluated output artifact.

## Decision
Enforce strict, fail-fast validation of the answer key against the target `Template` before image decoding and feature extraction begin:
1. In `omniscan process`, the answer key is parsed and cross-validated against the template in Step 2c, immediately alongside candidate mapping validation.
2. In `omniscan evaluate`, the answer key is validated against the template or embedded template ID before question evaluation starts.
3. Errors report actionable line numbers for CSV duplicates, unknown question identifiers, and illegitimate option labels, exiting immediately with non-zero status.

## Consequences
- Prevents expensive, wasted computer vision operations when scoring configuration is invalid.
- Ensures evaluation execution is atomic: errors prevent partial, corrupted artifact creation.
- Maintains consistent error-reporting precedence with the candidate mapping checks established in Milestone M5.
