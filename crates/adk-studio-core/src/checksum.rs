//! Deterministic executable and presentation checksums.

use crate::{ProjectLayoutDocument, Sha256Digest, StudioProjectDocument};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Failure to serialize canonical content for hashing.
#[derive(Debug, thiserror::Error)]
pub enum ChecksumError {
    /// A canonical type unexpectedly failed JSON serialization.
    #[error("checksum_serialization_failed: {0}")]
    Serialization(#[from] serde_json::Error),
}

/// Calculate the executable checksum without any canvas/editor state.
pub fn executable_checksum(
    document: &StudioProjectDocument,
) -> Result<Sha256Digest, ChecksumError> {
    checksum(document)
}

/// Calculate the presentation checksum independently from execution semantics.
pub fn layout_checksum(layout: &ProjectLayoutDocument) -> Result<Sha256Digest, ChecksumError> {
    checksum(layout)
}

/// Return normalized JSON bytes used by checksum and golden-fixture checks.
pub fn normalized_json(value: &impl Serialize) -> Result<Vec<u8>, ChecksumError> {
    let value = serde_json::to_value(value)?;
    Ok(serde_json::to_vec(&canonicalize(value))?)
}

fn checksum(value: &impl Serialize) -> Result<Sha256Digest, ChecksumError> {
    let bytes = normalized_json(value)?;
    Ok(Sha256Digest::new(hex::encode(Sha256::digest(bytes)))
        .expect("SHA-256 always renders as 64 lowercase hexadecimal characters"))
}

/// Smallest magnitude `serde_json` prints in exponent form (`1e16`). Every
/// `f64` at or above it is integral, and PostgreSQL `jsonb` re-renders such a
/// value as plain digits that parse back as an integer.
const EXPONENT_FORM_THRESHOLD: f64 = 1e16;

/// `2^64`: the first magnitude a `u64` can no longer hold.
const U64_LIMIT: f64 = 18_446_744_073_709_551_616.0;

/// Normalise the number forms a JSON round trip through PostgreSQL `jsonb`
/// does not preserve, and nothing else.
///
/// `jsonb` stores numbers as `numeric`, which has no negative zero, and prints
/// large magnitudes without an exponent. A document checksummed before storage
/// must checksum identically after it is read back, so:
///
/// - `-0` and `-0.0` become positive zero (`0.0`);
/// - an integral float printed in exponent form (`|v| >= 1e16`) becomes the
///   integer `jsonb` hands back.
///
/// Every other number keeps its existing rendering: `1.0` stays distinct from
/// `1` because `jsonb` preserves that scale, and changing it would move the
/// checksum of every stored revision with a layout coordinate.
fn canonical_number(number: serde_json::Number) -> Value {
    let Some(float) = number.as_f64().filter(|_| number.is_f64()) else {
        return Value::Number(number);
    };
    if float == 0.0 {
        // Matches both signs of zero.
        return Value::from(0.0_f64);
    }
    if float.abs() >= EXPONENT_FORM_THRESHOLD && float.fract() == 0.0 {
        if (0.0..U64_LIMIT).contains(&float) {
            return Value::from(float as u64);
        }
        if (i64::MIN as f64..0.0).contains(&float) {
            return Value::from(float as i64);
        }
    }
    Value::Number(number)
}

fn canonicalize(value: Value) -> Value {
    match value {
        Value::Number(number) => canonical_number(number),
        Value::Object(values) => {
            let mut entries: Vec<_> = values.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, canonicalize(value)))
                    .collect::<Map<_, _>>(),
            )
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonicalize).collect()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rendered(value: Value) -> String {
        String::from_utf8(serde_json::to_vec(&canonicalize(value)).unwrap()).unwrap()
    }

    #[test]
    fn negative_zero_renders_as_positive_zero() {
        assert_eq!(rendered(json!(-0.0_f64)), "0.0");
        assert_eq!(rendered(serde_json::from_str("-0").unwrap()), "0.0");
        assert_eq!(rendered(serde_json::from_str("-0.0").unwrap()), "0.0");
        assert_eq!(rendered(json!(0.0_f64)), "0.0");
        // An integer zero is not a float and keeps its form.
        assert_eq!(rendered(json!(0)), "0");
    }

    #[test]
    fn exponent_form_integral_floats_render_as_jsonb_returns_them() {
        assert_eq!(rendered(json!(1e16_f64)), "10000000000000000");
        assert_eq!(rendered(json!(-1.5e17_f64)), "-150000000000000000");
        assert_eq!(
            rendered(json!(1e16_f64)),
            rendered(json!(10_000_000_000_000_000_u64))
        );
        // Beyond the integer range jsonb's digits parse back as the same float.
        assert_eq!(rendered(json!(1.5e300_f64)), "1.5e+300");
        assert_eq!(rendered(json!(-1e19_f64)), "-1e+19");
        assert_eq!(serde_json::to_string(&json!(1e16_f64)).unwrap(), "1e+16");
    }

    #[test]
    fn every_other_number_keeps_its_rendering() {
        for (value, text) in [
            (json!(1.0_f64), "1.0"),
            (json!(1), "1"),
            (json!(20.5_f64), "20.5"),
            (json!(9_999_999_999_999_998.0_f64), "9999999999999998.0"),
            (json!(1e-7_f64), "1e-7"),
            (json!(-3), "-3"),
            (json!(u64::MAX), "18446744073709551615"),
        ] {
            assert_eq!(rendered(value), text);
        }
    }
}
