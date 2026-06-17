//! Port of `beancount/core/number.py`. Subset M2 needs.

use rust_decimal::Decimal;
use std::str::FromStr;

pub type Dec = Decimal;

pub const ZERO: Decimal = Decimal::ZERO;
pub const ONE: Decimal = Decimal::ONE;
pub const TEN: Decimal = Decimal::TEN;
pub static HALF: once_cell::sync::Lazy<Decimal> =
    once_cell::sync::Lazy::new(|| Decimal::from_str("0.5").unwrap());

#[derive(Debug, thiserror::Error)]
pub enum NumberParseError {
    #[error("invalid decimal: {0}")]
    Invalid(String),
}

/// Port of upstream `D()`. Strips commas and spaces; empty becomes zero.
pub fn d_parse(s: &str) -> Result<Decimal, NumberParseError> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(Decimal::ZERO);
    }
    let cleaned: String = trimmed.chars().filter(|c| *c != ',' && *c != ' ').collect();
    Decimal::from_str(&cleaned).map_err(|e| NumberParseError::Invalid(format!("{}: {}", s, e)))
}

/// Port of upstream `round_to`: round a number *down* (toward zero) to a
/// particular increment.
pub fn round_to(number: Decimal, increment: Decimal) -> Decimal {
    if increment.is_zero() {
        return number;
    }
    let n = (number / increment).trunc();
    n * increment
}

/// Port of upstream `num_fractional_digits`: `-number.as_tuple().exponent`.
pub fn num_fractional_digits(number: Decimal) -> i32 {
    number.scale() as i32
}

/// Port of `beancount/core/number.py::auto_quantized_exponent`.
///
/// Mirrors the upstream algorithm line-by-line:
/// 1. `dtuple = number.normalize().as_tuple()` — sign/digits/exponent.
/// 2. `norm = Decimal((0, digits, -len(digits)))` — the `0.ddd` form.
/// 3. Loop: while `norm != 0`, break if outside `(threshold, 1-threshold)`;
///    otherwise `scaleb(1)` and drop the (new) leading digit.
/// 4. Return `dtuple.exponent - norm.as_tuple().exponent`.
pub fn auto_quantized_exponent(number: Decimal, threshold: f64) -> i32 {
    // dtuple = number.normalize().as_tuple()
    let normalized = number.normalize();
    let dtuple_digits = decimal_digits(normalized);
    let dtuple_exponent = -(normalized.scale() as i32);

    // norm = Decimal((0, digits, -len(digits)))  ->  the 0.ddd form.
    let mut norm_digits = dtuple_digits.clone();
    let mut norm_exponent = -(norm_digits.len() as i32);

    // Upstream compares the exact Decimal `norm` against float thresholds.
    // Python does this with infinite-precision rational comparison; we
    // approximate by converting the floats to `Decimal` (28-digit), which
    // still resolves the boundary cases (e.g. `0.99 > float(0.99)`) the same
    // way upstream's float imprecision does.
    let low_threshold = Decimal::from_f64_retain(threshold).unwrap();
    let high_threshold = Decimal::from_f64_retain(1.0 - threshold).unwrap();

    loop {
        let norm_value = digits_to_decimal(&norm_digits, norm_exponent);
        if norm_value.is_zero() {
            break;
        }
        if !(low_threshold <= norm_value && norm_value <= high_threshold) {
            break;
        }
        // ntuple = norm.scaleb(1).as_tuple(): exponent += 1, digits unchanged.
        norm_exponent += 1;
        // norm = Decimal(ntuple._replace(digits=ntuple.digits[ntuple.exponent:]))
        // ntuple.exponent is negative; digits[exponent:] keeps the last
        // |exponent| digits, i.e. drops the leading digit each iteration.
        let keep = (-norm_exponent).max(0) as usize;
        if keep < norm_digits.len() {
            let start = norm_digits.len() - keep;
            norm_digits = norm_digits[start..].to_vec();
        }
        // The Decimal constructor strips leading zeros from the digits tuple
        // while keeping the exponent unchanged.
        while norm_digits.len() > 1 && norm_digits[0] == 0 {
            norm_digits.remove(0);
        }
        if norm_digits.is_empty() {
            norm_digits = vec![0];
        }
    }

    // Recompute norm's exponent as Python's as_tuple would report it: it is the
    // running `norm_exponent` value above.
    dtuple_exponent - norm_exponent
}

/// Port of `beancount/core/number.py::auto_quantize`.
pub fn auto_quantize(number: Decimal, threshold: f64) -> Decimal {
    let exponent = auto_quantized_exponent(number, threshold);
    let number_exponent = -(number.scale() as i32);
    if exponent != number_exponent {
        // quant = TEN ** exponent ; qnumber = number.quantize(quant).normalize()
        let scale = (-exponent).max(0) as u32;
        let quantized = number.round_dp_with_strategy(
            scale,
            rust_decimal::RoundingStrategy::MidpointNearestEven,
        );
        quantized.normalize()
    } else {
        number
    }
}

/// Port of `beancount/core/number.py::infer_quantum_from_list`.
pub fn infer_quantum_from_list(numbers: &[Decimal], threshold: f64) -> i32 {
    let qnumbers: Vec<Decimal> = numbers
        .iter()
        .map(|n| auto_quantize(*n, threshold))
        .collect();
    let exponent = qnumbers
        .iter()
        .map(|n| num_fractional_digits(*n))
        .max()
        .unwrap_or(0);
    -exponent
}

/// Significant digits of a Decimal as a digit vector, matching the `digits`
/// field of Python's `Decimal.as_tuple()`. Zero is represented as `[0]`.
fn decimal_digits(d: Decimal) -> Vec<u32> {
    let mantissa = d.mantissa().unsigned_abs();
    if mantissa == 0 {
        return vec![0];
    }
    mantissa
        .to_string()
        .chars()
        .map(|c| c.to_digit(10).unwrap())
        .collect()
}

/// Value of `int(digits) * 10^exponent` as an exact `Decimal`, for the
/// threshold-band check in `auto_quantized_exponent`.
fn digits_to_decimal(digits: &[u32], exponent: i32) -> Decimal {
    let mut int_value: i128 = 0;
    for &dg in digits {
        int_value = int_value * 10 + dg as i128;
    }
    if exponent >= 0 {
        let mut value = Decimal::from_i128_with_scale(int_value, 0);
        for _ in 0..exponent {
            value *= TEN;
        }
        value
    } else {
        Decimal::from_i128_with_scale(int_value, (-exponent) as u32)
    }
}

/// Mirrors upstream's `MISSING` sentinel. Used to mark a not-yet-filled-in
/// number on a Posting (units.number == MISSING) or CostSpec field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Number {
    Missing,
    Real(Decimal),
}

impl Number {
    pub fn real(d: Decimal) -> Self {
        Number::Real(d)
    }
    pub fn is_missing(&self) -> bool {
        matches!(self, Number::Missing)
    }
    pub fn as_decimal(&self) -> Option<Decimal> {
        match self {
            Number::Real(d) => Some(*d),
            Number::Missing => None,
        }
    }
}

/// Port of `beancount/core/number.py::same_sign`. Returns true if both
/// numbers share a sign, where zero is treated as "any sign" (matches both
/// positive and negative).
pub fn same_sign(a: Decimal, b: Decimal) -> bool {
    if a == ZERO || b == ZERO {
        return true;
    }
    (a > ZERO) == (b > ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_zero() {
        assert_eq!(ZERO, Decimal::ZERO);
    }

    #[test]
    fn missing_is_singleton() {
        assert_eq!(Number::Missing, Number::Missing);
    }

    #[test]
    fn real_constructor_preserves_value() {
        let n = Number::real(Decimal::new(100, 0));
        assert!(matches!(n, Number::Real(_)));
    }

    #[test]
    fn same_sign_basics() {
        let pos = Decimal::new(5, 0);
        let neg = Decimal::new(-5, 0);
        let zero = Decimal::ZERO;
        assert!(same_sign(pos, pos));
        assert!(!same_sign(pos, neg));
        assert!(same_sign(zero, pos));
    }

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    #[test]
    fn constants() {
        assert_eq!(ONE, Decimal::ONE);
        assert_eq!(TEN, Decimal::TEN);
        assert_eq!(*HALF, d("0.5"));
    }

    #[test]
    fn d_parse_strips_commas_and_spaces() {
        assert_eq!(d_parse("10,034.45").unwrap(), d("10034.45"));
        assert_eq!(d_parse("-83,434,309.10").unwrap(), d("-83434309.10"));
        assert_eq!(d_parse("- 122.34").unwrap(), d("-122.34"));
        assert_eq!(d_parse("").unwrap(), ZERO);
        assert!(d_parse("not-a-number").is_err());
    }

    #[test]
    fn round_to_truncates_toward_zero() {
        assert_eq!(round_to(d("135.12345"), d("0.01")), d("135.12"));
        assert_eq!(round_to(d("135.12987"), d("0.01")), d("135.12"));
        assert_eq!(round_to(d("-135.12345"), d("0.01")), d("-135.12"));
        assert_eq!(round_to(d("135.12345"), d("10")), d("130"));
        assert_eq!(round_to(d("-135.12987"), d("10")), d("-130"));
    }

    #[test]
    fn auto_quantized_exponent_matches_upstream() {
        // Fixture values captured from upstream `number.auto_quantized_exponent`.
        assert_eq!(auto_quantized_exponent(d("20.899999618530273"), 0.01), -1);
        assert_eq!(auto_quantized_exponent(d("110.90"), 0.01), -1);
        assert_eq!(auto_quantized_exponent(d("11.0600004196167"), 0.01), -2);
        assert_eq!(auto_quantized_exponent(d("0.5"), 0.01), -1);
        assert_eq!(auto_quantized_exponent(d("1.23"), 0.01), -2);
        assert_eq!(auto_quantized_exponent(d("0"), 0.01), 1);
        assert_eq!(auto_quantized_exponent(d("1135.109998"), 0.01), -2);
        assert_eq!(auto_quantized_exponent(d("1135.102399"), 0.01), -4);
        assert_eq!(auto_quantized_exponent(d("-1135.109998"), 0.01), -2);
    }

    #[test]
    fn auto_quantize_matches_upstream() {
        // Fixture values captured from upstream `number.auto_quantize`.
        assert_eq!(auto_quantize(d("20.899999618530273"), 0.01), d("20.9"));
        assert_eq!(auto_quantize(d("110.90"), 0.01), d("110.9"));
        assert_eq!(auto_quantize(d("11.0600004196167"), 0.01), d("11.06"));
        assert_eq!(auto_quantize(d("0.5"), 0.01), d("0.5"));
        assert_eq!(auto_quantize(d("1.23"), 0.01), d("1.23"));
        assert_eq!(auto_quantize(d("0"), 0.01), d("0"));
        assert_eq!(auto_quantize(d("1135.109998"), 0.01), d("1135.11"));
        assert_eq!(auto_quantize(d("1135.102399"), 0.01), d("1135.1024"));
        assert_eq!(auto_quantize(d("1135.102399"), 0.001), d("1135.102399"));
        assert_eq!(auto_quantize(d("-1135.109998"), 0.01), d("-1135.11"));
    }

    #[test]
    fn num_fractional_digits_counts_scale() {
        assert_eq!(num_fractional_digits(d("1.234")), 3);
        assert_eq!(num_fractional_digits(d("100")), 0);
    }

    #[test]
    fn infer_quantum_from_list_takes_max_precision() {
        let nums = [d("1135.109998"), d("1135.102399")];
        // auto_quantize -> 1135.11 (2) and 1135.1024 (4); max=4 -> -4.
        assert_eq!(infer_quantum_from_list(&nums, 0.01), -4);
    }
}
