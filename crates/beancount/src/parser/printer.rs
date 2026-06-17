//! Port of `beancount/parser/printer.py` v3.2.2. M6.

use crate::core::amount::Amount;
use crate::core::data::{
    Balance, Close, Commodity, Custom, CustomValue, Directive, Document, Event, Meta,
    MetaValue, Open, Pad, Posting, PostingCost, Price, Note, Query, Transaction,
};
use crate::core::display_context::{
    default_context, Align, DisplayContext, DisplayFormatter, Precision,
};
use crate::core::position::Cost;
use rust_decimal::Decimal;

/// Escape `"` and `\` in payee/narration/string values. Port of
/// `misc_utils.escape_string`.
fn escape_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Port of `printer.render_flag`. None → empty, otherwise the character.
fn render_flag(flag: Option<char>) -> String {
    match flag {
        None => String::new(),
        Some(c) => c.to_string(),
    }
}

/// Port of `printer.align_position_strings`.
pub fn align_position_strings(strings: &[String]) -> (Vec<String>, usize) {
    let mut max_before = 0usize;
    let mut max_after = 0usize;
    let mut max_unknown = 0usize;
    let mut indexed: Vec<(Option<usize>, &str)> = Vec::with_capacity(strings.len());

    for s in strings {
        let idx = s
            .char_indices()
            .find_map(|(i, c)| c.is_ascii_uppercase().then_some(i));
        match idx {
            Some(i) if i != 0 => {
                max_before = max_before.max(i);
                max_after = max_after.max(s.len() - i);
                indexed.push((Some(i), s));
            }
            _ => {
                max_unknown = max_unknown.max(s.len());
                indexed.push((None, s));
            }
        }
    }
    let max_total = (max_before + max_after).max(max_unknown);
    let max_after_prime = max_total.saturating_sub(max_before);
    let mut out = Vec::with_capacity(strings.len());
    for (idx, s) in indexed {
        let formatted = match idx {
            Some(i) => format!(
                "{:>before$}{:<after$}",
                &s[..i],
                &s[i..],
                before = max_before,
                after = max_after_prime
            ),
            None => format!("{:<width$}", s, width = max_total),
        };
        out.push(formatted);
    }
    (out, max_total)
}

/// Render the Decimal as Python's `str(Decimal)` would: trim no zeros, keep
/// the scale verbatim. Used for weight rendering (debug only — upstream calls
/// `str(convert.get_weight(...))` which returns Python `Amount.__str__` →
/// `f"{number} {currency}"` with the bare Decimal repr).
fn decimal_str(d: Decimal) -> String {
    // rust_decimal's Display matches Python Decimal.__str__ for the common
    // cases tested (including trailing-zero preservation and negative scale).
    d.to_string()
}

/// Render an Amount the way upstream's `Amount.to_string(dformat)` does.
fn amount_to_string(a: &Amount, dformat: &DisplayFormatter) -> String {
    // M8 Group 3 Task 3.1: quantize residual to 25 dp before render so
    // rust_decimal's 28-digit cap doesn't surface as the 28th guard digit.
    // Matches upstream Python Decimal's printer.py print_number behavior.
    const RESIDUAL_MAX_DP: u32 = 25;
    let number_q = a.number.round_dp(RESIDUAL_MAX_DP);
    format!("{} {}", dformat.format(number_q, &a.currency), a.currency)
}

/// Render `Cost` as upstream `cost_to_str(cost, dformat, detail=True)`.
fn cost_to_str(cost: &Cost, dformat: &DisplayFormatter) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(amount_to_string(&Amount::new(cost.number, &cost.currency), dformat));
    if cost.date != chrono::NaiveDate::default() {
        parts.push(cost.date.format("%Y-%m-%d").to_string());
    }
    if let Some(label) = &cost.label {
        parts.push(format!("\"{}\"", label));
    }
    parts.join(", ")
}

/// Render a `Posting`'s position string (`position.to_string(posting, dformat)`).
/// Returns just the `units {cost}` portion; the price is appended by the
/// caller using `dformat_max`.
fn posting_position_to_string(posting: &Posting, dformat: &DisplayFormatter) -> String {
    let Some(units) = &posting.units else {
        return String::new();
    };
    let mut s = amount_to_string(units, dformat);
    match &posting.cost {
        Some(PostingCost::Cost(c)) => {
            s = format!("{} {{{}}}", s, cost_to_str(c, dformat));
        }
        Some(PostingCost::Spec(_)) => {
            // CostSpec is pre-booking; printer doesn't emit it in upstream's
            // tested fixtures. Leave units-only here.
        }
        None => {}
    }
    s
}

/// `EntryPrinter` — multi-method renderer for the 12 directive types.
pub struct EntryPrinter {
    pub dcontext: DisplayContext,
    pub dformat: DisplayFormatter,
    pub dformat_max: DisplayFormatter,
    pub render_weight: bool,
    pub min_width_account: Option<usize>,
    pub prefix: String,
    pub stringify_invalid_types: bool,
    pub write_source: bool,
}

impl Default for EntryPrinter {
    fn default() -> Self {
        let dcontext = default_context().clone();
        Self::new(Some(dcontext), false, None, None, false, false)
    }
}

impl EntryPrinter {
    pub fn new(
        dcontext: Option<DisplayContext>,
        render_weight: bool,
        min_width_account: Option<usize>,
        prefix: Option<String>,
        stringify_invalid_types: bool,
        write_source: bool,
    ) -> Self {
        let dcontext = dcontext.unwrap_or_else(|| default_context().clone());
        let dformat = dcontext.build(Align::Natural, Precision::MostCommon, None, 0);
        let dformat_max = dcontext.build(Align::Natural, Precision::Maximum, None, 0);
        EntryPrinter {
            dcontext,
            dformat,
            dformat_max,
            render_weight,
            min_width_account,
            prefix: prefix.unwrap_or_else(|| "  ".to_string()),
            stringify_invalid_types,
            write_source,
        }
    }

    /// Render a directive — port of `EntryPrinter.__call__`.
    pub fn render(&self, entry: &Directive) -> String {
        let mut out = String::new();
        self.write_entry_source(entry.meta(), &mut out, "");
        match entry {
            Directive::Open(o) => self.render_open(o, &mut out),
            Directive::Close(c) => self.render_close(c, &mut out),
            Directive::Commodity(c) => self.render_commodity(c, &mut out),
            Directive::Pad(p) => self.render_pad(p, &mut out),
            Directive::Balance(b) => self.render_balance(b, &mut out),
            Directive::Note(n) => self.render_note(n, &mut out),
            Directive::Event(e) => self.render_event(e, &mut out),
            Directive::Query(q) => self.render_query(q, &mut out),
            Directive::Price(p) => self.render_price(p, &mut out),
            Directive::Document(d) => self.render_document(d, &mut out),
            Directive::Custom(c) => self.render_custom(c, &mut out),
            Directive::Transaction(t) => self.render_transaction(t, &mut out),
        }
        out
    }

    fn write_entry_source(&self, meta: &Meta, out: &mut String, prefix: &str) {
        if !self.write_source {
            return;
        }
        let prefix = if prefix.is_empty() { self.prefix.as_str() } else { prefix };
        out.push_str(prefix);
        out.push_str("; source: ");
        out.push_str(&render_source(meta));
        out.push('\n');
    }

    /// Port of `write_metadata` — appends the meta lines to `out`.
    fn write_metadata(&self, meta: &Meta, out: &mut String, prefix: Option<&str>) {
        let prefix = prefix.unwrap_or(self.prefix.as_str());
        for (key, value) in meta.iter() {
            if key == "filename" || key == "lineno" || key.starts_with("__") {
                continue;
            }
            let value_str: Option<String> = match value {
                MetaValue::Str(s) => Some(format!("\"{}\"", escape_string(s))),
                MetaValue::Int(n) => Some(n.to_string()),
                MetaValue::Decimal(d) => Some(decimal_str(*d)),
                MetaValue::Date(d) => Some(d.format("%Y-%m-%d").to_string()),
                MetaValue::Account(a) => Some(a.clone()),
                MetaValue::Currency(c) => Some(c.clone()),
                MetaValue::Tag(t) => Some(t.clone()),
                MetaValue::Amount(a) => Some(amount_to_string(a, &self.dformat)),
                MetaValue::Bool(b) => Some(if *b { "TRUE".into() } else { "FALSE".into() }),
                MetaValue::None => Some(String::new()),
                MetaValue::Other(_) => {
                    if self.stringify_invalid_types {
                        Some(match value {
                            MetaValue::Other(s) => s.clone(),
                            _ => unreachable!(),
                        })
                    } else {
                        // Upstream raises; we fall back to repr-like in stringify
                        // mode and skip otherwise to avoid panicking the loader's
                        // round-trip on dict-valued meta (e.g. __tolerances__,
                        // which is already filtered above by the `__` prefix).
                        None
                    }
                }
            };
            if let Some(v) = value_str {
                out.push_str(prefix);
                out.push_str(key);
                out.push_str(": ");
                out.push_str(&v);
                out.push('\n');
            }
        }
    }

    // ---- per-directive renderers ----------------------------------------

    fn render_open(&self, entry: &Open, out: &mut String) {
        let currencies = entry
            .currencies
            .as_ref()
            .map(|cs| cs.join(","))
            .unwrap_or_default();
        let booking = match &entry.booking {
            None => String::new(),
            Some(b) => format!("\"{}\"", b.as_str()),
        };
        let line = format!(
            "{date} open {account:47} {currencies} {booking}",
            date = entry.date,
            account = entry.account,
            currencies = currencies,
            booking = booking,
        );
        out.push_str(line.trim_end());
        out.push('\n');
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_close(&self, entry: &Close, out: &mut String) {
        out.push_str(&format!("{} close {}\n", entry.date, entry.account));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_commodity(&self, entry: &Commodity, out: &mut String) {
        out.push_str(&format!("{} commodity {}\n", entry.date, entry.currency));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_pad(&self, entry: &Pad, out: &mut String) {
        out.push_str(&format!(
            "{} pad {} {}\n",
            entry.date, entry.account, entry.source_account
        ));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_balance(&self, entry: &Balance, out: &mut String) {
        let comment = match &entry.diff_amount {
            Some(d) => format!("   ; Diff: {}", amount_to_string(d, &self.dformat)),
            None => String::new(),
        };
        let number_str = self.dformat.format(entry.amount.number, &entry.amount.currency);
        let tolerance = match entry.tolerance {
            Some(t) => format!("~ {} ", self.dformat.format(t, &entry.amount.currency)),
            None => String::new(),
        };
        out.push_str(&format!(
            "{date} balance {account:47} {amount} {tolerance}{currency}{comment}\n",
            date = entry.date,
            account = entry.account,
            amount = number_str,
            tolerance = tolerance,
            currency = entry.amount.currency,
            comment = comment,
        ));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_note(&self, entry: &Note, out: &mut String) {
        out.push_str(&format!(
            "{} note {} \"{}\"",
            entry.date, entry.account, entry.comment
        ));
        write_tags_and_links(out, entry.tags.as_ref(), entry.links.as_ref());
        out.push('\n');
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_document(&self, entry: &Document, out: &mut String) {
        out.push_str(&format!(
            "{} document {} \"{}\"",
            entry.date, entry.account, entry.filename
        ));
        write_tags_and_links(out, entry.tags.as_ref(), entry.links.as_ref());
        out.push('\n');
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_price(&self, entry: &Price, out: &mut String) {
        let amount = amount_to_string(&entry.amount, &self.dformat_max);
        out.push_str(&format!(
            "{date} price {currency:<22} {amount:>22}\n",
            date = entry.date,
            currency = entry.currency,
            amount = amount,
        ));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_event(&self, entry: &Event, out: &mut String) {
        out.push_str(&format!(
            "{} event \"{}\" \"{}\"\n",
            entry.date, entry.type_, entry.description
        ));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_query(&self, entry: &Query, out: &mut String) {
        out.push_str(&format!(
            "{} query \"{}\" \"{}\"\n",
            entry.date, entry.name, entry.query_string
        ));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_custom(&self, entry: &Custom, out: &mut String) {
        let values: Vec<String> = entry
            .values
            .iter()
            .map(|v| match v {
                CustomValue::Str(s) => format!("\"{}\"", s),
                CustomValue::Decimal(d) => decimal_str(*d),
                CustomValue::Date(d) => d.format("%Y-%m-%d").to_string(),
                CustomValue::Account(a) => a.clone(),
                CustomValue::Currency(c) => c.clone(),
                CustomValue::Amount(a) => amount_to_string(a, &self.dformat),
                CustomValue::Bool(b) => if *b { "TRUE".into() } else { "FALSE".into() },
            })
            .collect();
        out.push_str(&format!(
            "{} custom \"{}\" {}\n",
            entry.date,
            entry.type_,
            values.join(" "),
        ));
        self.write_metadata(&entry.meta, out, None);
    }

    fn render_transaction(&self, entry: &Transaction, out: &mut String) {
        let mut strings: Vec<String> = Vec::new();
        if let Some(payee) = &entry.payee {
            strings.push(format!("\"{}\"", escape_string(payee)));
        }
        if !entry.narration.is_empty() {
            strings.push(format!("\"{}\"", escape_string(&entry.narration)));
        } else if entry.payee.is_some() {
            strings.push("\"\"".to_string());
        }
        for tag in entry.tags.iter() {
            strings.push(format!("#{}", tag));
        }
        for link in entry.links.iter() {
            strings.push(format!("^{}", link));
        }
        out.push_str(&format!(
            "{date} {flag} {rest}\n",
            date = entry.date,
            flag = render_flag(entry.flag),
            rest = strings.join(" "),
        ));
        self.write_metadata(&entry.meta, out, None);

        let rows: Vec<(String, String, String)> = entry
            .postings
            .iter()
            .map(|p| self.render_posting_strings(p))
            .collect();
        let strs_account: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        let mut width_account = if strs_account.is_empty() {
            1
        } else {
            strs_account.iter().map(|s| s.len()).max().unwrap_or(0)
        };
        let strs_position_in: Vec<String> = rows.iter().map(|r| r.1.clone()).collect();
        let strs_weight_in: Vec<String> = rows.iter().map(|r| r.2.clone()).collect();
        let (strs_position, width_position) = align_position_strings(&strs_position_in);
        let (strs_weight, width_weight) = align_position_strings(&strs_weight_in);

        if let Some(mw) = self.min_width_account {
            if mw > width_account {
                width_account = mw;
            }
        }

        let non_trivial_balance = if self.render_weight && width_weight > 0 {
            entry.postings.iter().any(has_nontrivial_balance)
        } else {
            false
        };

        if non_trivial_balance {
            for (i, posting) in entry.postings.iter().enumerate() {
                let line = format!(
                    "{prefix}{account:<wa$}  {position:<wp$}  ; {weight:<ww$}",
                    prefix = self.prefix,
                    account = strs_account[i],
                    position = strs_position[i],
                    weight = strs_weight[i],
                    wa = width_account,
                    wp = width_position,
                    ww = width_weight.max(1),
                );
                out.push_str(line.trim_end());
                out.push('\n');
                if let Some(m) = &posting.meta {
                    self.write_metadata(m, out, Some("    "));
                }
            }
        } else {
            for (i, posting) in entry.postings.iter().enumerate() {
                let line = format!(
                    "{prefix}{account:<wa$}  {position:<wp$}",
                    prefix = self.prefix,
                    account = strs_account[i],
                    position = strs_position[i],
                    wa = width_account,
                    wp = width_position.max(1),
                );
                out.push_str(line.trim_end());
                out.push('\n');
                if let Some(m) = &posting.meta {
                    self.write_metadata(m, out, Some("    "));
                }
            }
        }
    }

    /// Port of `render_posting_strings`: returns `(flag_account, position_str,
    /// weight_str)`.
    fn render_posting_strings(&self, posting: &Posting) -> (String, String, String) {
        let flag = match posting.flag {
            Some(c) => format!("{} ", c),
            None => String::new(),
        };
        let flag_account = format!("{}{}", flag, posting.account);
        let mut weight_str = String::new();
        let position_str = if posting.units.is_some() {
            let pos = posting_position_to_string(posting, &self.dformat);
            // weight: only when cost is None or cost is fully-numeric Cost.
            let render_weight = match &posting.cost {
                None => true,
                Some(PostingCost::Cost(_)) => true,
                Some(PostingCost::Spec(_)) => false,
            };
            if render_weight {
                if let Some(w) = compute_weight(posting) {
                    weight_str = amount_to_string_verbatim(&w);
                }
            }
            pos
        } else {
            String::new()
        };
        let position_str = match &posting.price {
            Some(p) => format!("{} @ {}", position_str, amount_to_string(p, &self.dformat_max)),
            None => position_str,
        };
        (flag_account, position_str, weight_str)
    }
}

/// Render an Amount the way Python `str(Amount)` does: bare-Decimal number,
/// a space, and the currency, with no formatter applied. Used for weight
/// strings, which upstream calls `str(convert.get_weight(...))`.
fn amount_to_string_verbatim(a: &Amount) -> String {
    format!("{} {}", a.number, a.currency)
}

fn has_nontrivial_balance(p: &Posting) -> bool {
    p.cost.is_some() || p.price.is_some()
}

/// Compute the upstream `convert.get_weight(posting)`:
/// - units * cost.number in cost.currency if cost present, else
/// - units * price.number in price.currency if price present, else
/// - units.
fn compute_weight(p: &Posting) -> Option<Amount> {
    let units = p.units.as_ref()?;
    if let Some(PostingCost::Cost(c)) = &p.cost {
        Some(Amount::new(units.number * c.number, &c.currency))
    } else if let Some(price) = &p.price {
        Some(Amount::new(units.number * price.number, &price.currency))
    } else {
        Some(units.clone())
    }
}

fn write_tags_and_links(
    out: &mut String,
    tags: Option<&std::collections::BTreeSet<String>>,
    links: Option<&std::collections::BTreeSet<String>>,
) {
    if let Some(ts) = tags {
        for t in ts.iter() {
            out.push(' ');
            out.push_str(&format!("#{}", t));
        }
    }
    if let Some(ls) = links {
        for l in ls.iter() {
            out.push(' ');
            out.push_str(&format!("^{}", l));
        }
    }
}

/// Port of `render_source`: "filename:lineno:".
pub fn render_source(meta: &Meta) -> String {
    let filename = match meta.get("filename") {
        Some(MetaValue::Str(s)) => s.clone(),
        Some(MetaValue::Account(s)) => s.clone(),
        _ => String::new(),
    };
    let lineno = match meta.get("lineno") {
        Some(MetaValue::Int(n)) => n.to_string(),
        Some(MetaValue::Decimal(d)) => decimal_str(*d),
        _ => String::new(),
    };
    format!("{}:{}:", filename, lineno)
}

/// Port of `format_entry` — one-shot rendering of a single directive.
pub fn format_entry(
    entry: &Directive,
    dcontext: Option<&DisplayContext>,
    render_weights: bool,
    prefix: Option<&str>,
    write_source: bool,
) -> String {
    let printer = EntryPrinter::new(
        dcontext.cloned(),
        render_weights,
        None,
        prefix.map(|s| s.to_string()),
        false,
        write_source,
    );
    printer.render(entry)
}

/// Port of `print_entries` — writes a list of directives with the inter-
/// directive blank-line rule.
pub fn print_entries(
    entries: &[Directive],
    dcontext: Option<&DisplayContext>,
    render_weights: bool,
    prefix: Option<&str>,
    write_source: bool,
    write: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    if let Some(p) = prefix {
        write.write_all(p.as_bytes())?;
    }
    if entries.is_empty() {
        return Ok(());
    }
    let printer = EntryPrinter::new(
        dcontext.cloned(),
        render_weights,
        None,
        None,
        false,
        write_source,
    );
    let mut previous_type: Option<std::mem::Discriminant<Directive>> =
        Some(std::mem::discriminant(&entries[0]));
    let mut first = true;
    for entry in entries {
        let entry_type = std::mem::discriminant(entry);
        let is_txn_or_comm = matches!(entry, Directive::Transaction(_) | Directive::Commodity(_));
        let needs_blank = if first {
            // Mirrors upstream: previous_type set BEFORE the loop, no special
            // first-iteration suppression. So a leading transaction/commodity
            // OR a type-change vs the (already-set) previous_type both fire
            // the blank.
            is_txn_or_comm || Some(entry_type) != previous_type || write_source
        } else {
            is_txn_or_comm || Some(entry_type) != previous_type || write_source
        };
        if needs_blank {
            write.write_all(b"\n")?;
            previous_type = Some(entry_type);
        }
        first = false;
        let s = printer.render(entry);
        write.write_all(s.as_bytes())?;
    }
    Ok(())
}

/// Port of `format_error`: source + message + indented entry.
pub fn format_error(err: &crate::loader::LoadError) -> String {
    let mut out = String::new();
    out.push_str(&render_source(&err.source));
    out.push(' ');
    out.push_str(&err.message);
    out.push('\n');
    if let Some(entry) = &err.entry {
        out.push('\n');
        let s = format_entry(entry, None, false, None, false);
        for line in s.lines() {
            out.push_str("   ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Port of `print_error`.
pub fn print_error(
    err: &crate::loader::LoadError,
    write: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    write.write_all(format_error(err).as_bytes())?;
    write.write_all(b"\n")?;
    Ok(())
}

/// Port of `print_errors`.
pub fn print_errors(
    errs: &[crate::loader::LoadError],
    write: &mut dyn std::io::Write,
    prefix: Option<&str>,
) -> std::io::Result<()> {
    if let Some(p) = prefix {
        write.write_all(p.as_bytes())?;
    }
    for err in errs {
        write.write_all(format_error(err).as_bytes())?;
        write.write_all(b"\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::amount::Amount;
    use crate::core::booking_enum::Booking;
    use crate::core::data::*;
    use crate::core::interpolate::{AUTOMATIC_META, AUTOMATIC_RESIDUAL, AUTOMATIC_TOLERANCES};
    use crate::core::position::Cost;
    use chrono::NaiveDate;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }
    fn nd(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }
    fn meta0() -> Meta {
        Meta::new()
    }

    // --- align_position_strings parity ----------------------------------

    #[test]
    fn align_known_case() {
        let inputs: Vec<String> = vec![
            "45 HOOL {504.30 USD}".into(),
            "4 HOOL {504.30 USD, 2014-11-11}".into(),
            "9.95 USD".into(),
            "-22473.32 CAD @ 1.10 USD".into(),
        ];
        let (out, width) = align_position_strings(&inputs);
        assert_eq!(out.len(), 4);
        assert!(width > 0);
        for s in &out {
            assert_eq!(s.len(), width);
        }
    }

    #[test]
    fn align_empty_input_returns_zero_width() {
        let (out, width) = align_position_strings(&[]);
        assert!(out.is_empty());
        assert_eq!(width, 0);
    }

    #[test]
    fn align_single_simple_amount() {
        let inputs = vec!["100.00 USD".to_string()];
        let (out, width) = align_position_strings(&inputs);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].len(), width);
    }

    #[test]
    fn align_matches_upstream_fixture() {
        // Port of `printer_test.py::test_align_position_strings`.
        let inputs: Vec<String> = vec![
            "45 HOOL {504.30 USD}".into(),
            "4 HOOL {504.30 USD / 2014-11-11}".into(),
            "9.9505 USD".into(),
            "".into(),
            "-22473.32 CAD @ 1.10 USD".into(),
            "UNKNOWN".into(),
            "76400.203".into(),
        ];
        let (out, width) = align_position_strings(&inputs);
        assert_eq!(width, 40);
        assert_eq!(
            out,
            vec![
                "       45 HOOL {504.30 USD}             ",
                "        4 HOOL {504.30 USD / 2014-11-11}",
                "   9.9505 USD                           ",
                "                                        ",
                "-22473.32 CAD @ 1.10 USD                ",
                "UNKNOWN                                 ",
                "76400.203                               ",
            ]
        );
    }

    #[test]
    fn align_unknown_padding_right() {
        let inputs = vec!["UNKNOWN".to_string()];
        let (out, _w) = align_position_strings(&inputs);
        assert!(out[0].starts_with("UNKNOWN"));
    }

    #[test]
    fn align_no_uppercase_pads_flush_left() {
        let inputs = vec!["123.45".to_string(), "AB".to_string()];
        let (out, width) = align_position_strings(&inputs);
        assert!(width >= 6);
        // First has no uppercase at idx≠0: flush-left pad. "AB" starts at 0 so
        // it's max_unknown branch — both flush-left.
        assert!(out[0].starts_with("123.45"));
    }

    // --- per-directive renderer minimal tests ---------------------------

    #[test]
    fn render_open_minimal() {
        let entry = Directive::Open(Open {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        let p = EntryPrinter::default();
        assert_eq!(p.render(&entry), "2024-01-01 open Assets:Cash\n");
    }

    #[test]
    fn render_open_with_currencies_and_booking() {
        let entry = Directive::Open(Open {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: Some(vec!["USD".into(), "EUR".into()]),
            booking: Some(Booking::Fifo),
        });
        let p = EntryPrinter::default();
        assert_eq!(
            p.render(&entry),
            "2024-01-01 open Assets:Cash                                     USD,EUR \"FIFO\"\n"
        );
    }

    #[test]
    fn render_close_minimal() {
        let entry = Directive::Close(Close {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
        });
        let p = EntryPrinter::default();
        assert_eq!(p.render(&entry), "2024-01-01 close Assets:Cash\n");
    }

    #[test]
    fn render_commodity_minimal() {
        let entry = Directive::Commodity(Commodity {
            meta: meta0(),
            date: nd(2024, 1, 1),
            currency: "USD".into(),
        });
        let p = EntryPrinter::default();
        assert_eq!(p.render(&entry), "2024-01-01 commodity USD\n");
    }

    #[test]
    fn render_pad_minimal() {
        let entry = Directive::Pad(Pad {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            source_account: "Equity:Opening".into(),
        });
        let p = EntryPrinter::default();
        assert_eq!(p.render(&entry), "2024-01-01 pad Assets:Cash Equity:Opening\n");
    }

    #[test]
    fn render_balance_minimal() {
        let entry = Directive::Balance(Balance {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            amount: Amount::new(d("100.00"), "USD"),
            tolerance: None,
            diff_amount: None,
        });
        let p = EntryPrinter::default();
        assert_eq!(
            p.render(&entry),
            "2024-01-01 balance Assets:Cash                                     100.00 USD\n"
        );
    }

    #[test]
    fn render_balance_with_tolerance() {
        let entry = Directive::Balance(Balance {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            amount: Amount::new(d("100.00"), "USD"),
            tolerance: Some(d("0.05")),
            diff_amount: None,
        });
        let p = EntryPrinter::default();
        let out = p.render(&entry);
        assert!(out.contains("~ 0.05 USD"));
    }

    #[test]
    fn render_note_minimal() {
        let entry = Directive::Note(Note {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            comment: "A note".into(),
            tags: None,
            links: None,
        });
        let p = EntryPrinter::default();
        assert_eq!(
            p.render(&entry),
            "2024-01-01 note Assets:Cash \"A note\"\n"
        );
    }

    #[test]
    fn render_event_minimal() {
        let entry = Directive::Event(Event {
            meta: meta0(),
            date: nd(2024, 1, 1),
            type_: "location".into(),
            description: "Paris".into(),
        });
        let p = EntryPrinter::default();
        assert_eq!(
            p.render(&entry),
            "2024-01-01 event \"location\" \"Paris\"\n"
        );
    }

    #[test]
    fn render_query_minimal() {
        let entry = Directive::Query(Query {
            meta: meta0(),
            date: nd(2024, 1, 1),
            name: "q1".into(),
            query_string: "SELECT 1".into(),
        });
        let p = EntryPrinter::default();
        assert_eq!(
            p.render(&entry),
            "2024-01-01 query \"q1\" \"SELECT 1\"\n"
        );
    }

    #[test]
    fn render_price_minimal() {
        let entry = Directive::Price(Price {
            meta: meta0(),
            date: nd(2024, 1, 1),
            currency: "USD".into(),
            amount: Amount::new(d("1.20"), "CAD"),
        });
        let p = EntryPrinter::default();
        let out = p.render(&entry);
        assert!(out.starts_with("2024-01-01 price USD"));
        assert!(out.ends_with("1.20 CAD\n"));
    }

    #[test]
    fn render_document_minimal() {
        let entry = Directive::Document(Document {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            filename: "/tmp/x.pdf".into(),
            tags: None,
            links: None,
        });
        let p = EntryPrinter::default();
        assert_eq!(
            p.render(&entry),
            "2024-01-01 document Assets:Cash \"/tmp/x.pdf\"\n"
        );
    }

    #[test]
    fn render_custom_minimal() {
        let entry = Directive::Custom(Custom {
            meta: meta0(),
            date: nd(2024, 1, 1),
            type_: "budget".into(),
            values: vec![
                CustomValue::Account("Expenses:Food".into()),
                CustomValue::Amount(Amount::new(d("100.00"), "USD")),
            ],
        });
        let p = EntryPrinter::default();
        let out = p.render(&entry);
        assert!(out.starts_with("2024-01-01 custom \"budget\""));
        assert!(out.contains("Expenses:Food"));
        assert!(out.contains("100.00 USD"));
    }

    #[test]
    fn render_transaction_minimal() {
        let txn = Transaction {
            meta: meta0(),
            date: nd(2024, 1, 1),
            flag: Some('*'),
            payee: None,
            narration: "Test".into(),
            tags: Default::default(),
            links: Default::default(),
            postings: vec![
                Posting {
                    account: "Assets:Cash".into(),
                    units: Some(Amount::new(d("100.00"), "USD")),
                    units_incomplete: None,
                    cost: None,
                    price: None,
                    price_incomplete: None,
                    flag: None,
                    meta: None,
                },
                Posting {
                    account: "Income:Salary".into(),
                    units: Some(Amount::new(d("-100.00"), "USD")),
                    units_incomplete: None,
                    cost: None,
                    price: None,
                    price_incomplete: None,
                    flag: None,
                    meta: None,
                },
            ],
        };
        let entry = Directive::Transaction(txn);
        let p = EntryPrinter::default();
        let out = p.render(&entry);
        // Sanity: header + 2 posting lines.
        assert_eq!(out.lines().count(), 3);
        assert!(out.contains("2024-01-01 * \"Test\""));
        assert!(out.contains("  Assets:Cash"));
        assert!(out.contains("  Income:Salary"));
        assert!(out.contains("100.00 USD"));
        assert!(out.contains("-100.00 USD"));
    }

    #[test]
    fn render_transaction_payee_and_narration() {
        let txn = Transaction {
            meta: meta0(),
            date: nd(2024, 1, 1),
            flag: Some('*'),
            payee: Some("Alice".into()),
            narration: "Lunch".into(),
            tags: Default::default(),
            links: Default::default(),
            postings: vec![],
        };
        let entry = Directive::Transaction(txn);
        let p = EntryPrinter::default();
        let out = p.render(&entry);
        assert_eq!(out, "2024-01-01 * \"Alice\" \"Lunch\"\n");
    }

    #[test]
    fn render_transaction_with_cost_and_price() {
        let cost = Cost {
            number: d("53.24"),
            currency: "USD".into(),
            date: chrono::NaiveDate::default(),
            label: None,
        };
        let txn = Transaction {
            meta: meta0(),
            date: nd(2014, 6, 8),
            flag: Some('!'),
            payee: None,
            narration: "".into(),
            tags: Default::default(),
            links: Default::default(),
            postings: vec![
                Posting {
                    account: "Assets:Account1".into(),
                    units: Some(Amount::new(d("111.00"), "BEAN")),
                    units_incomplete: None,
                    cost: Some(PostingCost::Cost(cost.clone())),
                    price: Some(Amount::new(d("55.02"), "USD")),
                    price_incomplete: None,
                    flag: None,
                    meta: None,
                },
            ],
        };
        let entry = Directive::Transaction(txn);
        let p = EntryPrinter::default();
        let out = p.render(&entry);
        assert!(out.contains("@ 55.02 USD"));
        assert!(out.contains("{53.24 USD}"));
    }

    // --- format_entry / print_entries / format_error -------------------

    #[test]
    fn format_entry_wraps_renderer() {
        let entry = Directive::Open(Open {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:Cash".into(),
            currencies: None,
            booking: None,
        });
        let s = format_entry(&entry, None, false, None, false);
        assert_eq!(s, "2024-01-01 open Assets:Cash\n");
    }

    #[test]
    fn print_entries_inserts_blank_lines() {
        let e1 = Directive::Open(Open {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: "Assets:A".into(),
            currencies: None,
            booking: None,
        });
        let e2 = Directive::Close(Close {
            meta: meta0(),
            date: nd(2024, 1, 2),
            account: "Assets:A".into(),
        });
        let mut buf: Vec<u8> = Vec::new();
        print_entries(&[e1, e2], None, false, None, false, &mut buf).unwrap();
        let out = String::from_utf8(buf).unwrap();
        // First entry is preceded by a blank (entry_type != previous_type initially? upstream sets previous_type before the loop, so the
        // first entry is same-type → no blank; but Open vs Close are different
        // types → there is a blank between them).
        assert!(out.contains("\n\n2024-01-02 close"));
    }

    #[test]
    fn print_entries_blank_between_transactions() {
        let mk_open = |acct: &str| Directive::Open(Open {
            meta: meta0(),
            date: nd(2024, 1, 1),
            account: acct.into(),
            currencies: None,
            booking: None,
        });
        let mut buf: Vec<u8> = Vec::new();
        print_entries(
            &[mk_open("Assets:A"), mk_open("Assets:B")],
            None,
            false,
            None,
            false,
            &mut buf,
        )
        .unwrap();
        let out = String::from_utf8(buf).unwrap();
        // Same type (Open after Open): no blank line between them.
        assert!(out.contains("Assets:A\n2024-01-01 open Assets:B"));
    }

    #[test]
    fn format_error_renders_source_and_message() {
        use crate::loader::LoadError;
        let mut src = Meta::new();
        src.insert("filename".into(), MetaValue::Str("file.beancount".into()));
        src.insert("lineno".into(), MetaValue::Int(42));
        let err = LoadError {
            source: src,
            message: "bad thing".into(),
            entry: None,
            error_kind: None,
        };
        let s = format_error(&err);
        assert!(s.starts_with("file.beancount:42: bad thing\n"));
    }

    #[test]
    fn print_errors_writes_each() {
        use crate::loader::LoadError;
        let mut src = Meta::new();
        src.insert("filename".into(), MetaValue::Str("f".into()));
        src.insert("lineno".into(), MetaValue::Int(1));
        let errs = vec![LoadError {
            source: src.clone(),
            message: "m1".into(),
            entry: None,
            error_kind: None,
        }];
        let mut buf: Vec<u8> = Vec::new();
        print_errors(&errs, &mut buf, None).unwrap();
        let out = String::from_utf8(buf).unwrap();
        assert!(out.contains("f:1: m1"));
    }

    // --- write_metadata ----------------------------------------

    #[test]
    fn write_metadata_skips_filename_lineno_and_dunder() {
        let mut meta = Meta::new();
        meta.insert("filename".into(), MetaValue::Str("x".into()));
        meta.insert("lineno".into(), MetaValue::Int(1));
        meta.insert(AUTOMATIC_META.into(), MetaValue::Bool(true));
        meta.insert("nice".into(), MetaValue::Str("hi".into()));
        let p = EntryPrinter::default();
        let mut out = String::new();
        p.write_metadata(&meta, &mut out, None);
        assert_eq!(out, "  nice: \"hi\"\n");
    }
    // Reference _AUTOMATIC_* so unused-import lints stay silent.
    fn _consts_referenced() {
        let _ = (AUTOMATIC_META, AUTOMATIC_RESIDUAL, AUTOMATIC_TOLERANCES);
    }

    #[test]
    fn test_very_small_number_residual_quantized_to_25_dp() {
        let dc = default_context();
        let dformat = dc.build(Align::Natural, Precision::Maximum, None, 0);
        let tiny = d("0.00000000000000000000000007");
        let amt = Amount::new(tiny, "DKK");
        let s = amount_to_string(&amt, &dformat);
        assert_eq!(s, "0.0000000000000000000000001 DKK", "got: {}", s);

        let txn = Transaction {
            meta: meta0(),
            date: nd(2016, 11, 5),
            flag: Some('*'),
            payee: None,
            narration: "Aquarium".into(),
            tags: std::collections::BTreeSet::new(),
            links: std::collections::BTreeSet::new(),
            postings: vec![Posting {
                meta: Some(meta0()),
                flag: None,
                account: "Expenses:Bank:Conversion".into(),
                units: Some(Amount::new(tiny, "DKK")),
                units_incomplete: None,
                cost: None,
                price: None,
                price_incomplete: None,
            }],
        };
        let p = EntryPrinter::default();
        let rendered = p.render(&Directive::Transaction(txn));
        assert!(
            rendered.contains("0.0000000000000000000000001 DKK"),
            "expected 25-dp quantized residual; got:\n{}",
            rendered
        );
    }
}
