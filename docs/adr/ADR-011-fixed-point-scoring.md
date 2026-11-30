# ADR-011: Fixed-Point Decimal Arithmetic for Evaluation Scoring

- **Status:** Accepted

## Context
Assessment evaluation frequently involves fractional marking rules (e.g. $+4.000$ correct, $-1.000$ penalty, $-0.250$ penalty, or $+1.333$ partial credit). In IEEE 754 floating-point arithmetic (`f64`), standard decimal values cannot always be represented exactly (e.g. $0.1 + 0.2 = 0.30000000000000004$). Over large examination cohorts with scores aggregated across dozens or hundreds of questions, floating-point summation drift causes subtle discrepancies in total scores, breaks exact score equality assertions in automated tests, and creates potential rank-ordering errors.

Furthermore, relying on floating-point string conversion (such as `f64::from_str`) during answer-key ingestion (JSON or CSV) introduces subtle precision inaccuracies before arithmetic even begins. Additionally, serializing scores as raw JSON numbers creates format ambiguities and potential floating-point deserialization drift in downstream consumers.

Introducing heavy external crates such as `num-rational` or `rust_decimal` would introduce unnecessary dependencies and potential serialization friction.

## Decision
Implement a lightweight, project-owned fixed-point value type `Score` in `crate::evaluation::answer_key`.
1. **Private Internal Representation:** `Score` encapsulates a private signed 64-bit integer (`i64`) representing millimarks ($\text{millimarks} = \text{round}(\text{decimal} \times 1000)$). The internal field remains strictly private.
2. **Construction Invariants & Supported Range:**
   - Supported range is strictly bounded to $[-100\_000\_000\_000, +100\_000\_000\_000]$ millimarks ($-100$ million to $+100$ million points).
   - Public construction is checked: `Score::try_from_millimarks(i64) -> Result<Score, ScoreError>` rejects out-of-range values.
3. **Pure-Integer Ingestion:** Decimal strings from CSV and JSON are parsed into millimarks using pure integer arithmetic without ever invoking `f64` conversions. Strings are parsed into whole and fractional components, scaled by 1,000.
4. **Precision & Rejection Rules:** Configuration inputs (JSON/CSV) support up to three decimal places ($10^{-3} = 1\text{ millimark}$). Any configuration value specifying more than three decimal digits is strictly rejected at parse time with `ScoreParseError::ExcessPrecision` to prevent silent rounding ambiguity.
5. **Canonical JSON Decimal-String Representation:**
   - In JSON schemas (answer keys and evaluation reports), `Score` values are canonically represented as exact decimal strings with three fractional digits: `"4.000"`, `"-1.000"`, `"0.250"`, `"1.333"`.
   - Deserialization operates strictly through the pure-integer ASCII decimal parser.
   - Raw floating-point numbers in JSON are prohibited.
6. **Checked Arithmetic & Rounding:**
   - Additions and subtractions enforce range preservation and checked arithmetic (`checked_add`, `checked_sub`). Arithmetic overflow returns `EvaluationError::ScoreOverflow`.
   - Division in partial credit formulas uses deterministic integer arithmetic with nearest-millimark rounding, ties away from zero.
   - Percentage is an auxiliary display float derived directly from exact millimark integer division.

## Consequences
- Guarantees bit-for-bit deterministic score calculations and summations across all platforms.
- Eliminates floating-point accumulation drift across large question counts.
- Eliminates floating-point imprecision during configuration parsing and JSON exchange.
- Canonical decimal string serialization guarantees identical representation across all JSON parsers and languages.
- Safe formatting of negative values prevents edge cases such as `"-0.000"` or negative signs inside fractional parts.
