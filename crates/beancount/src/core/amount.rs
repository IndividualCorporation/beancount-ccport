//! Port of `beancount/core/amount.py`.

use once_cell::sync::Lazy;
use regex::Regex;
use rust_decimal::Decimal;
use std::ops::{Add, Neg, Sub};

/// A regular expression matching the name of a currency. Kept in sync with the
/// upstream `CURRENCY_RE` (anchored here for use as a `from_str` validator).
pub static CURRENCY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^([A-Z][A-Z0-9'\._\-]*[A-Z0-9]?|/[A-Z0-9'\._\-]*[A-Z](?:[A-Z0-9'\._\-]*[A-Z0-9])?)$",
    )
    .unwrap()
});

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Amount {
    pub number: Decimal,
    pub currency: String,
}

/// A posting amount that may have a MISSING `number` and/or `currency`. The
/// parser emits these for incomplete postings (e.g. `Assets:Cash  -200.00`
/// with no currency); they are completed by `booking`. The pure-Rust `Amount`
/// cannot represent MISSING, so the loader's parse→book round-trip carries
/// incomplete units in this type and re-emits the MISSING sentinel at the
/// Python boundary. Post-booking, every posting has a complete `Amount`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IncompleteAmount {
    pub number: Option<crate::core::number::Number>,
    pub currency: crate::core::position::CurrencyOpt,
}

impl Amount {
    pub fn new(number: Decimal, currency: impl Into<String>) -> Self {
        Self {
            number,
            currency: currency.into(),
        }
    }
    pub fn abs(&self) -> Amount {
        Amount::new(self.number.abs(), &self.currency)
    }
    pub fn mul_decimal(&self, scalar: Decimal) -> Amount {
        Amount::new(self.number * scalar, &self.currency)
    }

    pub fn div(&self, scalar: Decimal) -> Amount {
        Amount::new(self.number / scalar, &self.currency)
    }

    /// Render the amount using the given formatter for the number portion.
    pub fn to_string_with(
        &self,
        dformat: &crate::core::display_context::DisplayFormatter,
    ) -> String {
        format!("{} {}", dformat.format(self.number, &self.currency), self.currency)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AmountParseError {
    #[error("invalid amount: {0}")]
    Invalid(String),
}

impl std::str::FromStr for Amount {
    type Err = AmountParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let parts: Vec<&str> = s.trim().rsplitn(2, ' ').collect();
        if parts.len() != 2 {
            return Err(AmountParseError::Invalid(s.into()));
        }
        let currency = parts[0];
        let number_str = parts[1];
        if !CURRENCY_RE.is_match(currency) {
            return Err(AmountParseError::Invalid(format!(
                "bad currency: {}",
                currency
            )));
        }
        let number = crate::core::number::d_parse(number_str)
            .map_err(|e| AmountParseError::Invalid(format!("bad number: {}", e)))?;
        Ok(Amount {
            number,
            currency: currency.to_string(),
        })
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        use crate::core::display_context::default_formatter;
        write!(f, "{}", self.to_string_with(default_formatter()))
    }
}

impl Neg for Amount {
    type Output = Amount;
    fn neg(self) -> Amount {
        Amount::new(-self.number, self.currency)
    }
}

impl Add for Amount {
    type Output = Amount;
    fn add(self, rhs: Amount) -> Amount {
        assert_eq!(
            self.currency, rhs.currency,
            "Amount add: currency mismatch {} vs {}",
            self.currency, rhs.currency
        );
        Amount::new(self.number + rhs.number, self.currency)
    }
}

impl Sub for Amount {
    type Output = Amount;
    fn sub(self, rhs: Amount) -> Amount {
        assert_eq!(self.currency, rhs.currency, "Amount sub: currency mismatch");
        Amount::new(self.number - rhs.number, self.currency)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn new_constructs() {
        let a = Amount::new(d("100"), "USD");
        assert_eq!(a.number, d("100"));
        assert_eq!(a.currency, "USD");
    }

    #[test]
    fn neg_flips_sign() {
        let a = Amount::new(d("100"), "USD");
        let neg = -a.clone();
        assert_eq!(neg.number, d("-100"));
        assert_eq!(neg.currency, "USD");
    }

    #[test]
    fn add_same_currency() {
        let a = Amount::new(d("10"), "USD");
        let b = Amount::new(d("20"), "USD");
        let c = a + b;
        assert_eq!(c.number, d("30"));
    }

    #[test]
    #[should_panic(expected = "currency")]
    fn add_panics_on_mismatched_currency() {
        let a = Amount::new(d("10"), "USD");
        let b = Amount::new(d("20"), "CAD");
        let _ = a + b;
    }

    #[test]
    fn abs_works() {
        let a = Amount::new(d("-5"), "USD");
        assert_eq!(a.abs().number, d("5"));
    }

    #[test]
    fn mul_scalar() {
        let a = Amount::new(d("10"), "USD");
        let b = a.mul_decimal(d("3"));
        assert_eq!(b.number, d("30"));
    }

    #[test]
    fn div_scalar() {
        let a = Amount::new(d("30"), "USD");
        let b = a.div(d("3"));
        assert_eq!(b.number, d("10"));
        assert_eq!(b.currency, "USD");
    }

    #[test]
    fn from_str_happy() {
        let a: Amount = "100.00 USD".parse().unwrap();
        assert_eq!(a.number, d("100.00"));
        assert_eq!(a.currency, "USD");
        let a: Amount = "-1,234.5 CAD".parse().unwrap();
        assert_eq!(a.number, d("-1234.5"));
        assert_eq!(a.currency, "CAD");
    }

    #[test]
    fn from_str_errors() {
        assert!("100.00".parse::<Amount>().is_err()); // no currency
        assert!("100.00 usd".parse::<Amount>().is_err()); // bad currency
        assert!("notanumber USD".parse::<Amount>().is_err()); // bad number
    }

    #[test]
    fn display_and_to_string_with() {
        let a = Amount::new(d("100.00"), "USD");
        assert_eq!(a.to_string(), "100.00 USD");
        let fmt = crate::core::display_context::DisplayFormatter::default();
        assert_eq!(a.to_string_with(&fmt), "100.00 USD");
    }
}
