//! Port of `beancount/core/display_context.py`.

use crate::core::distribution::Distribution;
use once_cell::sync::Lazy;
use rust_decimal::{Decimal, RoundingStrategy};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    MostCommon,
    Maximum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Natural,
    Dot,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurrencyContext {
    Learned {
        has_sign: bool,
        integer_max: i32,
        fractional_dist: Distribution,
    },
    Fixed {
        has_sign: bool,
        integer_max: i32,
        fractional_digits: i32,
    },
}

fn integer_digits(number: &Decimal) -> i32 {
    let digits_count = number.mantissa().unsigned_abs().to_string().len() as i32;
    digits_count - number.scale() as i32
}

impl CurrencyContext {
    pub fn new_learned() -> Self {
        CurrencyContext::Learned {
            has_sign: true,
            integer_max: 1,
            fractional_dist: Distribution::new(),
        }
    }

    pub fn new_fixed(fractional_digits: i32) -> Self {
        CurrencyContext::Fixed {
            has_sign: true,
            integer_max: 1,
            fractional_digits,
        }
    }

    pub fn update(&mut self, number: Decimal) {
        match self {
            CurrencyContext::Learned {
                has_sign,
                integer_max,
                fractional_dist,
            } => {
                if number.is_sign_negative() {
                    *has_sign = true;
                }
                let int_digits = integer_digits(&number);
                *integer_max = (*integer_max).max(int_digits);
                fractional_dist.update(number.scale() as i32);
            }
            CurrencyContext::Fixed {
                has_sign,
                integer_max,
                ..
            } => {
                if number.is_sign_negative() {
                    *has_sign = true;
                }
                let int_digits = integer_digits(&number);
                *integer_max = (*integer_max).max(int_digits);
            }
        }
    }

    pub fn get_fractional(&self, precision: Precision) -> Option<i32> {
        match self {
            CurrencyContext::Learned {
                fractional_dist, ..
            } => {
                if fractional_dist.empty() {
                    return None;
                }
                match precision {
                    Precision::MostCommon => fractional_dist.mode(),
                    Precision::Maximum => fractional_dist.max(),
                }
            }
            CurrencyContext::Fixed {
                fractional_digits, ..
            } => Some(*fractional_digits),
        }
    }

    pub fn has_sign(&self) -> bool {
        match self {
            CurrencyContext::Learned { has_sign, .. }
            | CurrencyContext::Fixed { has_sign, .. } => *has_sign,
        }
    }

    pub fn integer_max(&self) -> i32 {
        match self {
            CurrencyContext::Learned { integer_max, .. }
            | CurrencyContext::Fixed { integer_max, .. } => *integer_max,
        }
    }

    pub fn update_from(&mut self, other: &CurrencyContext) {
        if other.has_sign() {
            match self {
                CurrencyContext::Learned { has_sign, .. }
                | CurrencyContext::Fixed { has_sign, .. } => *has_sign = true,
            }
        }
        let other_im = other.integer_max();
        match self {
            CurrencyContext::Learned {
                integer_max,
                fractional_dist,
                ..
            } => {
                *integer_max = (*integer_max).max(other_im);
                if let CurrencyContext::Learned {
                    fractional_dist: o,
                    ..
                } = other
                {
                    fractional_dist.update_from(o);
                }
            }
            CurrencyContext::Fixed { integer_max, .. } => {
                *integer_max = (*integer_max).max(other_im);
            }
        }
    }
}

pub const DEFAULT_KEY: &str = "__default__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayContext {
    pub ccontexts: HashMap<String, CurrencyContext>,
    pub commas: bool,
}

impl Default for DisplayContext {
    fn default() -> Self {
        let mut ccontexts = HashMap::new();
        ccontexts.insert(DEFAULT_KEY.to_string(), CurrencyContext::new_learned());
        Self {
            ccontexts,
            commas: false,
        }
    }
}

impl DisplayContext {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_commas(&mut self, commas: bool) {
        self.commas = commas;
    }

    pub fn update(&mut self, number: Decimal, currency: &str) {
        let key = if currency.is_empty() {
            DEFAULT_KEY
        } else {
            currency
        };
        self.ccontexts
            .entry(key.to_string())
            .or_insert_with(CurrencyContext::new_learned)
            .update(number);
    }

    pub fn update_from(&mut self, other: &DisplayContext) {
        for (k, v) in &other.ccontexts {
            self.ccontexts
                .entry(k.clone())
                .or_insert_with(CurrencyContext::new_learned)
                .update_from(v);
        }
    }

    pub fn set_fixed_precision(&mut self, currency: &str, fractional_digits: i32) {
        self.ccontexts.insert(
            currency.to_string(),
            CurrencyContext::new_fixed(fractional_digits),
        );
    }

    pub fn quantize(&self, number: Decimal, currency: &str, precision: Precision) -> Decimal {
        let ctx = self
            .ccontexts
            .get(currency)
            .or_else(|| self.ccontexts.get(DEFAULT_KEY));
        let frac = match ctx.and_then(|c| c.get_fractional(precision)) {
            Some(f) => f,
            None => return number,
        };
        // Banker's rounding, matching Python's ROUND_HALF_EVEN default. Then
        // rescale to the target precision so trailing zeros are materialized
        // (round_dp does not extend the scale on its own).
        let frac = frac.max(0) as u32;
        let mut q = number.round_dp_with_strategy(frac, RoundingStrategy::MidpointNearestEven);
        q.rescale(frac);
        q
    }

    pub fn build(
        &self,
        alignment: Align,
        precision: Precision,
        commas: Option<bool>,
        reserved: i32,
    ) -> DisplayFormatter {
        let commas = commas.unwrap_or(self.commas);
        let fmtstrings = match alignment {
            Align::Natural => self.build_natural(precision, commas),
            Align::Right => self.build_right(precision, commas, reserved),
            Align::Dot => self.build_dot(precision, commas, reserved),
        };
        DisplayFormatter {
            precision,
            fmtstrings,
        }
    }

    fn build_natural(&self, precision: Precision, commas: bool) -> HashMap<String, FormatSpec> {
        let mut out = HashMap::new();
        for (currency, ctx) in &self.ccontexts {
            let frac = ctx.get_fractional(precision);
            out.insert(
                currency.clone(),
                FormatSpec {
                    commas,
                    fractional: frac,
                    width: 0,
                    pad_left: false,
                    trailing_pad: 0,
                    sign_space: false,
                },
            );
        }
        out
    }

    fn build_right(
        &self,
        precision: Precision,
        commas: bool,
        reserved: i32,
    ) -> HashMap<String, FormatSpec> {
        let mut max_w = 0;
        for ctx in self.ccontexts.values() {
            let mut w = 0;
            if ctx.has_sign() {
                w += 1;
            }
            w += ctx.integer_max();
            if commas {
                w += ctx.integer_max() / 3;
            }
            if let Some(f) = ctx.get_fractional(precision) {
                if f != 0 {
                    w += 1;
                }
                w += f;
            }
            max_w = max_w.max(w);
        }
        max_w += reserved;
        let mut out = HashMap::new();
        for (currency, ctx) in &self.ccontexts {
            let frac = ctx.get_fractional(precision);
            out.insert(
                currency.clone(),
                FormatSpec {
                    commas,
                    fractional: frac,
                    width: max_w,
                    pad_left: true,
                    trailing_pad: 0,
                    sign_space: false,
                },
            );
        }
        out
    }

    const DEFAULT_UNINITIALIZED_PRECISION: i32 = 8;

    fn build_dot(
        &self,
        precision: Precision,
        commas: bool,
        reserved: i32,
    ) -> HashMap<String, FormatSpec> {
        let mut max_sign = 0;
        let mut max_integer = 0;
        let mut max_period = 0;
        let mut max_fractional = -1;
        for ctx in self.ccontexts.values() {
            if ctx.has_sign() {
                max_sign = 1;
            }
            let mut int = ctx.integer_max();
            if commas {
                int += int / 3;
            }
            max_integer = max_integer.max(int);
            if let Some(f) = ctx.get_fractional(precision) {
                if f > 0 {
                    max_period = 1;
                }
                max_fractional = max_fractional.max(f);
            }
        }
        if max_fractional == -1 {
            max_fractional = Self::DEFAULT_UNINITIALIZED_PRECISION;
        }
        let max_w = max_sign + max_integer + max_period + max_fractional + reserved;
        let sign_space = max_sign == 1;
        let mut out = HashMap::new();
        for (currency, ctx) in &self.ccontexts {
            let frac = ctx.get_fractional(precision).unwrap_or(max_fractional);
            let mut len_padding = max_fractional - frac;
            if max_fractional > 0 && frac == 0 {
                len_padding += 1;
            }
            out.insert(
                currency.clone(),
                FormatSpec {
                    commas,
                    fractional: Some(frac),
                    width: max_w - len_padding,
                    pad_left: true,
                    trailing_pad: len_padding,
                    sign_space,
                },
            );
        }
        out
    }
}

/// A pre-baked formatting recipe for one currency, the Rust analogue of
/// upstream's pre-baked Python format strings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FormatSpec {
    pub commas: bool,
    /// None = no precision specified (render the Decimal verbatim).
    pub fractional: Option<i32>,
    /// 0 = no minimum width.
    pub width: i32,
    /// true = right-aligned (pad on the left).
    pub pad_left: bool,
    /// Extra spaces appended after the (width-padded) number, for dot alignment.
    pub trailing_pad: i32,
    /// Python's `" "` sign flag: reserve a leading space for non-negative
    /// numbers (used by dot alignment).
    pub sign_space: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayFormatter {
    pub precision: Precision,
    pub fmtstrings: HashMap<String, FormatSpec>,
}

impl Default for DisplayFormatter {
    fn default() -> Self {
        DisplayContext::default().build(Align::Natural, Precision::MostCommon, None, 0)
    }
}

impl DisplayFormatter {
    pub fn format(&self, number: Decimal, currency: &str) -> String {
        let spec = self
            .fmtstrings
            .get(currency)
            .or_else(|| self.fmtstrings.get(DEFAULT_KEY))
            .cloned()
            .unwrap_or_default();
        format_decimal(number, &spec)
    }
}

fn format_decimal(number: Decimal, spec: &FormatSpec) -> String {
    // Mirror Python `format(n, '[width][,][.frac]f')`: round to precision,
    // render with fixed fractional digits (or verbatim if unspecified),
    // insert commas, pad to width.
    let mut s = if let Some(f) = spec.fractional {
        let f = f.max(0) as u32;
        let q = number.round_dp_with_strategy(f, RoundingStrategy::MidpointNearestEven);
        format!("{:.*}", f as usize, q)
    } else {
        number.to_string()
    };
    if spec.commas {
        s = insert_commas(&s);
    }
    if spec.sign_space && !s.starts_with('-') {
        s = format!(" {}", s);
    }
    if (spec.width as usize) > s.len() {
        let pad = spec.width as usize - s.len();
        let pad_str: String = " ".repeat(pad);
        s = if spec.pad_left {
            format!("{}{}", pad_str, s)
        } else {
            format!("{}{}", s, pad_str)
        };
    }
    if spec.trailing_pad > 0 {
        s.push_str(&" ".repeat(spec.trailing_pad as usize));
    }
    s
}

fn insert_commas(s: &str) -> String {
    // Find the dot (or end) and insert ',' every 3 integer digits from the right.
    let dot_pos = s.find('.').unwrap_or(s.len());
    let (int_part, frac_part) = s.split_at(dot_pos);
    let neg = int_part.starts_with('-');
    let int_digits = if neg { &int_part[1..] } else { int_part };
    let mut out = String::new();
    let n = int_digits.len();
    for (i, c) in int_digits.chars().enumerate() {
        out.push(c);
        let rem = n - i - 1;
        if rem > 0 && rem % 3 == 0 {
            out.push(',');
        }
    }
    let mut result = String::new();
    if neg {
        result.push('-');
    }
    result.push_str(&out);
    result.push_str(frac_part);
    result
}

pub fn default_context() -> &'static DisplayContext {
    static DEFAULT: Lazy<DisplayContext> = Lazy::new(DisplayContext::default);
    &DEFAULT
}

pub fn default_formatter() -> &'static DisplayFormatter {
    static DEFAULT: Lazy<DisplayFormatter> = Lazy::new(DisplayFormatter::default);
    &DEFAULT
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    /// Helper mirroring upstream `assertFormatNumbers`: build a context from a
    /// list of (number, currency) pairs, then format each through the formatter.
    fn fmt_numbers(
        numbers: &[(&str, &str)],
        alignment: Align,
        precision: Precision,
        commas: Option<bool>,
        reserved: i32,
        noinit: bool,
    ) -> Vec<String> {
        let mut dc = DisplayContext::default();
        if !noinit {
            for (num, cur) in numbers {
                dc.update(d(num), cur);
            }
        }
        let f = dc.build(alignment, precision, commas, reserved);
        numbers
            .iter()
            .map(|(num, cur)| f.format(d(num), cur))
            .collect()
    }

    #[test]
    fn default_quantize_passthrough() {
        let dc = DisplayContext::default();
        let n = d("1.23456");
        assert_eq!(dc.quantize(n, "USD", Precision::MostCommon), n);
    }

    #[test]
    fn quantize_uses_learned_precision() {
        let mut dc = DisplayContext::default();
        dc.update(d("1.23"), "USD");
        dc.update(d("4.56"), "USD");
        let q = dc.quantize(d("1.23456"), "USD", Precision::MostCommon);
        assert_eq!(q, d("1.23"));
    }

    #[test]
    fn fixed_precision_overrides_learning() {
        let mut dc = DisplayContext::default();
        dc.set_fixed_precision("HOOL", 4);
        let q = dc.quantize(d("1.23456789"), "HOOL", Precision::MostCommon);
        assert_eq!(q, d("1.2346"));
    }

    #[test]
    fn build_natural_formats_without_padding() {
        let mut dc = DisplayContext::default();
        dc.update(d("1.23"), "USD");
        let f = dc.build(Align::Natural, Precision::MostCommon, None, 0);
        assert_eq!(f.format(d("1.23"), "USD"), "1.23");
    }

    #[test]
    fn commas_insertion() {
        assert_eq!(insert_commas("1234567"), "1,234,567");
        assert_eq!(insert_commas("-1234567.89"), "-1,234,567.89");
        assert_eq!(insert_commas("123"), "123");
    }

    // --- Ports of display_context_test.py ---

    #[test]
    fn set_fixed_precision() {
        let mut dc = DisplayContext::default();
        dc.set_fixed_precision("USD", 2);
        dc.update(d("123.456"), "USD");
        dc.update(d("-987.654321"), "USD");
        dc.update(d("1000"), "USD");
        dc.update(d("1.2345"), "EUR");
        dc.update(d("764"), "EUR");
        dc.update(d("0.00000125"), "EUR");
        dc.update(d("5000.0"), "CAD");

        let f_common = dc.build(Align::Natural, Precision::MostCommon, None, 0);
        assert_eq!(f_common.format(d("123.456"), "USD"), "123.46");
        assert_eq!(f_common.format(d("-987.654321"), "USD"), "-987.65");
        assert_eq!(f_common.format(d("1000"), "USD"), "1000.00");
        assert_eq!(f_common.format(d("0.001"), "USD"), "0.00");

        let f_max = dc.build(Align::Natural, Precision::Maximum, None, 0);
        assert_eq!(f_max.format(d("123.456"), "USD"), "123.46");
        assert_eq!(f_max.format(d("-987.654321"), "USD"), "-987.65");
        assert_eq!(f_max.format(d("1000"), "USD"), "1000.00");
        assert_eq!(f_max.format(d("0.001"), "USD"), "0.00");

        let f_eur = dc.build(Align::Natural, Precision::MostCommon, None, 0);
        assert_eq!(f_eur.format(d("1.2345"), "EUR"), "1.23450000");
        assert_eq!(f_eur.format(d("0.00000125"), "EUR"), "0.00000125");

        let f_cad = dc.build(Align::Natural, Precision::MostCommon, None, 0);
        assert_eq!(f_cad.format(d("5000.0"), "CAD"), "5000.0");

        assert_eq!(dc.quantize(d("123.456789"), "USD", Precision::MostCommon), d("123.46"));
        assert_eq!(dc.quantize(d("99.999"), "USD", Precision::MostCommon), d("100.00"));
        assert_eq!(dc.quantize(d("0.001"), "USD", Precision::MostCommon), d("0.00"));
        assert_eq!(
            dc.quantize(d("1.2345"), "EUR", Precision::MostCommon),
            d("1.2345000")
        );

        let mut dc2 = DisplayContext::default();
        dc2.update(d("1.23456"), "XYZ");
        assert!(matches!(dc2.ccontexts["XYZ"], CurrencyContext::Learned { .. }));
        dc2.set_fixed_precision("XYZ", 3);
        assert!(matches!(dc2.ccontexts["XYZ"], CurrencyContext::Fixed { .. }));
        let f_xyz = dc2.build(Align::Natural, Precision::MostCommon, None, 0);
        assert_eq!(f_xyz.format(d("1.23456"), "XYZ"), "1.235");
    }

    #[test]
    fn natural_uninitialized() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("764", DEFAULT_KEY),
                ("-7409.01", DEFAULT_KEY),
                ("0.00000125", DEFAULT_KEY),
            ],
            Align::Natural,
            Precision::MostCommon,
            None,
            0,
            true,
        );
        assert_eq!(got, vec!["1.2345", "764", "-7409.01", "0.00000125"]);
    }

    #[test]
    fn natural_no_clear_mode() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("764", DEFAULT_KEY),
                ("-7409.01", DEFAULT_KEY),
                ("0.00000125", DEFAULT_KEY),
            ],
            Align::Natural,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(
            got,
            vec!["1.23450000", "764.00000000", "-7409.01000000", "0.00000125"]
        );
    }

    #[test]
    fn natural_clear_mode() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("1.23", DEFAULT_KEY),
                ("234.26", DEFAULT_KEY),
                ("38.019", DEFAULT_KEY),
            ],
            Align::Natural,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec!["1.23", "1.23", "234.26", "38.02"]);
    }

    #[test]
    fn natural_maximum() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("1.23", DEFAULT_KEY),
                ("234.26", DEFAULT_KEY),
                ("38.019", DEFAULT_KEY),
            ],
            Align::Natural,
            Precision::Maximum,
            None,
            0,
            false,
        );
        assert_eq!(got, vec!["1.2345", "1.2300", "234.2600", "38.0190"]);
    }

    #[test]
    fn natural_commas() {
        let got = fmt_numbers(
            &[
                ("0.2345", DEFAULT_KEY),
                ("1.23", DEFAULT_KEY),
                ("12234.26", DEFAULT_KEY),
            ],
            Align::Natural,
            Precision::MostCommon,
            Some(true),
            0,
            false,
        );
        assert_eq!(got, vec!["0.23", "1.23", "12,234.26"]);
    }

    #[test]
    fn natural_reserved() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("1.23", DEFAULT_KEY),
                ("234.26", DEFAULT_KEY),
                ("38.019", DEFAULT_KEY),
            ],
            Align::Natural,
            Precision::MostCommon,
            None,
            10,
            false,
        );
        assert_eq!(got, vec!["1.23", "1.23", "234.26", "38.02"]);
    }

    #[test]
    fn right_uninitialized() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("764", DEFAULT_KEY),
                ("-7409.01", DEFAULT_KEY),
                ("0.00000125", DEFAULT_KEY),
            ],
            Align::Right,
            Precision::MostCommon,
            None,
            0,
            true,
        );
        assert_eq!(got, vec!["1.2345", "764", "-7409.01", "0.00000125"]);
    }

    #[test]
    fn right_sign() {
        let got = fmt_numbers(
            &[("7409.01", DEFAULT_KEY), ("0.1", DEFAULT_KEY)],
            Align::Right,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec![" 7409.01", "    0.10"]);

        let got = fmt_numbers(
            &[("-7409.01", DEFAULT_KEY), ("0.1", DEFAULT_KEY)],
            Align::Right,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec!["-7409.01", "    0.10"]);
    }

    #[test]
    fn right_integer() {
        let got = fmt_numbers(
            &[
                ("1", DEFAULT_KEY),
                ("20", DEFAULT_KEY),
                ("300", DEFAULT_KEY),
                ("4000", DEFAULT_KEY),
                ("50000", DEFAULT_KEY),
            ],
            Align::Right,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec!["     1", "    20", "   300", "  4000", " 50000"]);

        let got = fmt_numbers(
            &[
                ("1", DEFAULT_KEY),
                ("20", DEFAULT_KEY),
                ("300", DEFAULT_KEY),
                ("4000", DEFAULT_KEY),
                ("50000", DEFAULT_KEY),
                ("0.001", DEFAULT_KEY),
            ],
            Align::Right,
            Precision::Maximum,
            None,
            0,
            false,
        );
        assert_eq!(
            got,
            vec![
                "     1.000",
                "    20.000",
                "   300.000",
                "  4000.000",
                " 50000.000",
                "     0.001",
            ]
        );
    }

    #[test]
    fn right_integer_commas() {
        let got = fmt_numbers(
            &[
                ("1", DEFAULT_KEY),
                ("20", DEFAULT_KEY),
                ("300", DEFAULT_KEY),
                ("4000", DEFAULT_KEY),
                ("50000", DEFAULT_KEY),
            ],
            Align::Right,
            Precision::MostCommon,
            Some(true),
            0,
            false,
        );
        assert_eq!(
            got,
            vec!["      1", "     20", "    300", "  4,000", " 50,000"]
        );
    }

    #[test]
    fn right_fractional() {
        let got = fmt_numbers(
            &[
                ("4000", DEFAULT_KEY),
                ("0.01", DEFAULT_KEY),
                ("0.02", DEFAULT_KEY),
                ("0.0002", DEFAULT_KEY),
            ],
            Align::Right,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec![" 4000.00", "    0.01", "    0.02", "    0.00"]);
    }

    #[test]
    fn right_fractional_commas() {
        let got = fmt_numbers(
            &[
                ("4000", DEFAULT_KEY),
                ("0.01", DEFAULT_KEY),
                ("0.02", DEFAULT_KEY),
                ("0.0002", DEFAULT_KEY),
            ],
            Align::Right,
            Precision::MostCommon,
            Some(true),
            0,
            false,
        );
        assert_eq!(
            got,
            vec![" 4,000.00", "     0.01", "     0.02", "     0.00"]
        );
    }

    #[test]
    fn dot_uninitialized() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("764", DEFAULT_KEY),
                ("-7409.01", DEFAULT_KEY),
                ("0.00000125", DEFAULT_KEY),
            ],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            true,
        );
        assert_eq!(
            got,
            vec![
                " 1.23450000",
                " 764.00000000",
                "-7409.01000000",
                " 0.00000125"
            ]
        );
    }

    #[test]
    fn dot_basic() {
        let got = fmt_numbers(
            &[
                ("1.2345", DEFAULT_KEY),
                ("764", DEFAULT_KEY),
                ("-7409.01", DEFAULT_KEY),
                ("0.00", DEFAULT_KEY),
                ("0.00000125", DEFAULT_KEY),
            ],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(
            got,
            vec!["    1.23", "  764.00", "-7409.01", "    0.00", "    0.00"]
        );
    }

    #[test]
    fn dot_basic_multi() {
        let got = fmt_numbers(
            &[
                ("1.2345", "USD"),
                ("764", "CAD"),
                ("-7409.01", "EUR"),
                ("0.00", "XAU"),
                ("0.00000125", "RBFF"),
            ],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(
            got,
            vec![
                "    1.2345    ",
                "  764         ",
                "-7409.01      ",
                "    0.00      ",
                "    0.00000125",
            ]
        );
    }

    #[test]
    fn dot_sign() {
        let got = fmt_numbers(
            &[("7409.01", "USD"), ("0.1", DEFAULT_KEY)],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec![" 7409.01", "    0.1 "]);

        let got = fmt_numbers(
            &[("-7409.01", "USD"), ("0.1", DEFAULT_KEY)],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec!["-7409.01", "    0.1 "]);
    }

    #[test]
    fn dot_integer() {
        let got = fmt_numbers(
            &[
                ("1", DEFAULT_KEY),
                ("20", DEFAULT_KEY),
                ("300", DEFAULT_KEY),
                ("4000", DEFAULT_KEY),
                ("50000", DEFAULT_KEY),
            ],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec!["     1", "    20", "   300", "  4000", " 50000"]);

        let got = fmt_numbers(
            &[
                ("1", DEFAULT_KEY),
                ("20", DEFAULT_KEY),
                ("300", DEFAULT_KEY),
                ("4000", DEFAULT_KEY),
                ("50000", DEFAULT_KEY),
                ("0.001", DEFAULT_KEY),
                ("0.1", "USD"),
            ],
            Align::Dot,
            Precision::Maximum,
            None,
            0,
            false,
        );
        assert_eq!(
            got,
            vec![
                "     1.000",
                "    20.000",
                "   300.000",
                "  4000.000",
                " 50000.000",
                "     0.001",
                "     0.1  ",
            ]
        );
    }

    #[test]
    fn dot_integer_commas() {
        let got = fmt_numbers(
            &[
                ("1", DEFAULT_KEY),
                ("20", DEFAULT_KEY),
                ("300", DEFAULT_KEY),
                ("4000", DEFAULT_KEY),
                ("50000", DEFAULT_KEY),
            ],
            Align::Dot,
            Precision::MostCommon,
            Some(true),
            0,
            false,
        );
        assert_eq!(
            got,
            vec!["      1", "     20", "    300", "  4,000", " 50,000"]
        );
    }

    #[test]
    fn dot_fractional() {
        let got = fmt_numbers(
            &[
                ("4000", "USD"),
                ("0.01", DEFAULT_KEY),
                ("0.02", DEFAULT_KEY),
                ("0.0002", DEFAULT_KEY),
            ],
            Align::Dot,
            Precision::MostCommon,
            None,
            0,
            false,
        );
        assert_eq!(got, vec![" 4000   ", "    0.01", "    0.02", "    0.00"]);
    }

    #[test]
    fn dot_fractional_commas() {
        let got = fmt_numbers(
            &[
                ("4000", "USD"),
                ("0.01", DEFAULT_KEY),
                ("0.02", DEFAULT_KEY),
                ("0.0002", DEFAULT_KEY),
            ],
            Align::Dot,
            Precision::MostCommon,
            Some(true),
            0,
            false,
        );
        assert_eq!(
            got,
            vec![" 4,000   ", "     0.01", "     0.02", "     0.00"]
        );
    }

    #[test]
    fn quantize_basic() {
        let mut dc = DisplayContext::default();
        dc.update(d("1.23"), "USD");
        assert_eq!(
            dc.quantize(d("3.23253343"), "USD", Precision::MostCommon),
            d("3.23")
        );
        dc.update(d("1.2301"), "USD");
        dc.update(d("1.2302"), "USD");
        assert_eq!(
            dc.quantize(d("3.23253343"), "USD", Precision::MostCommon),
            d("3.2325")
        );
    }

    #[test]
    fn fixed_context_init() {
        let c = CurrencyContext::new_fixed(2);
        assert!(c.has_sign());
        assert_eq!(c.integer_max(), 1);
        assert_eq!(c.get_fractional(Precision::MostCommon), Some(2));
        let c = CurrencyContext::new_fixed(5);
        assert_eq!(c.get_fractional(Precision::MostCommon), Some(5));
    }

    #[test]
    fn fixed_context_update() {
        let mut c = CurrencyContext::new_fixed(2);
        c.update(d("123.45"));
        assert!(c.has_sign());
        assert_eq!(c.integer_max(), 3);
        assert_eq!(c.get_fractional(Precision::MostCommon), Some(2));

        c.update(d("-9876.54"));
        assert!(c.has_sign());
        assert_eq!(c.integer_max(), 4);
        assert_eq!(c.get_fractional(Precision::MostCommon), Some(2));

        c.update(d("1234567.89"));
        assert!(c.has_sign());
        assert_eq!(c.integer_max(), 7);
        assert_eq!(c.get_fractional(Precision::MostCommon), Some(2));
    }

    #[test]
    fn fixed_context_update_from() {
        let mut fc = CurrencyContext::new_fixed(3);
        fc.update(d("100.00"));

        let mut other = CurrencyContext::new_learned();
        other.update(d("-1234.5678"));

        fc.update_from(&other);
        assert!(fc.has_sign());
        assert_eq!(fc.integer_max(), 4);
        assert_eq!(fc.get_fractional(Precision::MostCommon), Some(3));

        let mut another = CurrencyContext::new_learned();
        another.update(d("50.0"));
        fc.update_from(&another);
        assert!(fc.has_sign());
        assert_eq!(fc.integer_max(), 4);
        assert_eq!(fc.get_fractional(Precision::MostCommon), Some(3));
    }

    #[test]
    fn fixed_context_get_fractional() {
        let mut fc = CurrencyContext::new_fixed(4);
        assert_eq!(fc.get_fractional(Precision::MostCommon), Some(4));
        assert_eq!(fc.get_fractional(Precision::Maximum), Some(4));

        fc.update(d("123.456"));
        assert_eq!(fc.get_fractional(Precision::MostCommon), Some(4));
        assert_eq!(fc.get_fractional(Precision::Maximum), Some(4));

        let mut other = CurrencyContext::new_learned();
        other.update(d("1.234567"));
        fc.update_from(&other);
        assert_eq!(fc.get_fractional(Precision::MostCommon), Some(4));
        assert_eq!(fc.get_fractional(Precision::Maximum), Some(4));
    }

    #[test]
    fn dc_update_default_currency_dump_smoke() {
        let mut dc = DisplayContext::default();
        dc.update(d("1.234"), "");
        dc.update(d("1.23"), "USD");
        dc.update(d("7"), "HOOL");
        assert!(dc.ccontexts.contains_key(DEFAULT_KEY));
        assert!(dc.ccontexts.contains_key("USD"));
        assert!(dc.ccontexts.contains_key("HOOL"));
        assert_eq!(dc.ccontexts["USD"].get_fractional(Precision::MostCommon), Some(2));
    }

    #[test]
    fn dc_update_from_merges_per_currency() {
        let mut a = DisplayContext::default();
        a.update(d("1.23"), "USD");
        a.update(d("-9.876"), "USD");
        a.update(d("100"), "EUR");

        let mut b = DisplayContext::default();
        b.update(d("0.5"), "USD");
        b.update(d("3.14159"), "CHF");

        a.update_from(&b);
        assert!(a.ccontexts.contains_key("USD"));
        assert!(a.ccontexts.contains_key("EUR"));
        assert!(a.ccontexts.contains_key("CHF"));
        // USD has_sign propagated from a's negative sample
        assert!(a.ccontexts["USD"].has_sign());
        // CHF imported from b with 5 fractional digits
        assert_eq!(
            a.ccontexts["CHF"].get_fractional(Precision::Maximum),
            Some(5)
        );
    }
}
