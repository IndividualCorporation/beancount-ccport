//! Decimal-number parsing. Mirrors `validate_decimal_number` in tokens.c.

use rust_decimal::Decimal;
use std::str::FromStr;

/// Validate `1,234.56` style group-of-thousand commas and return the
/// comma-stripped string. Errors on malformed grouping (commas in the
/// fractional part, leading comma, wrong group size, etc.).
pub fn normalize(raw: &str) -> Result<String, &'static str> {
    let mut out = String::with_capacity(raw.len());
    let mut digits_since_comma = 0usize;
    let mut seen_comma = false;
    let mut seen_dot = false;
    for (i, c) in raw.chars().enumerate() {
        match c {
            ',' => {
                if i == 0 { return Err("leading comma"); }
                if seen_dot { return Err("comma in fraction"); }
                if seen_comma && digits_since_comma != 3 { return Err("bad group"); }
                if !seen_comma && digits_since_comma > 3 { return Err("first group too long"); }
                seen_comma = true;
                digits_since_comma = 0;
            }
            '.' => {
                if i == 0 { return Err("leading dot"); }
                if seen_dot { return Err("two dots"); }
                if seen_comma && digits_since_comma != 3 { return Err("bad group before dot"); }
                seen_dot = true;
                digits_since_comma = 0;
                out.push('.');
            }
            d if d.is_ascii_digit() => {
                out.push(d);
                digits_since_comma += 1;
            }
            _ => return Err("non-digit"),
        }
    }
    if seen_comma && !seen_dot && digits_since_comma != 3 {
        return Err("trailing group wrong size");
    }
    Ok(out)
}

pub fn parse(raw: &str) -> Result<Decimal, &'static str> {
    let n = normalize(raw)?;
    Decimal::from_str(&n).map_err(|_| "rust_decimal parse failed")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn plain() { assert_eq!(parse("123.45").unwrap().to_string(), "123.45"); }
    #[test] fn commas() { assert_eq!(parse("1,234,567.89").unwrap().to_string(), "1234567.89"); }
    #[test] fn rejects_bad_comma() { assert!(parse("1,23").is_err()); }
    #[test] fn rejects_comma_in_fraction() { assert!(parse("1.23,4").is_err()); }
    #[test] fn no_decimal_point() { assert_eq!(parse("42").unwrap().to_string(), "42"); }
}
