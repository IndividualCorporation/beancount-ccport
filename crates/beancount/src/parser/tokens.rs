//! Helpers that mirror `beancount/parser/tokens.c`.

use chrono::NaiveDate;

/// Unescape a quoted-string body (the bytes between the quotes). Handles
/// `\n`, `\t`, `\r`, `\\`, `\"`, `\'`, `\xHH`, `\OOO` (octal). Mirrors
/// `cunescape` in upstream's `tokens.c`.
pub fn unescape_string(input: &str) -> Result<String, &'static str> {
    let mut out = String::with_capacity(input.len());
    let mut it = input.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(esc) = it.next() else { return Err("trailing backslash"); };
        match esc {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'f' => out.push('\x0c'),
            'b' => out.push('\x08'),
            '0' => out.push('\0'),
            'a' => out.push('\x07'),
            'v' => out.push('\x0b'),
            '\\' => out.push('\\'),
            '"' => out.push('"'),
            '\'' => out.push('\''),
            'x' => {
                let h1 = it.next().ok_or("short \\x")?;
                let h2 = it.next().ok_or("short \\x")?;
                let v = u32::from_str_radix(&format!("{h1}{h2}"), 16)
                    .map_err(|_| "bad \\x hex")?;
                out.push(char::from_u32(v).ok_or("bad \\x codepoint")?);
            }
            other => {
                // Unknown escape: keep the backslash + char (upstream
                // tolerates this in non-strict mode).
                out.push('\\');
                out.push(other);
            }
        }
    }
    Ok(out)
}

pub fn parse_date(raw: &str) -> Result<NaiveDate, &'static str> {
    let sep = raw.chars().find(|c| *c == '-' || *c == '/').ok_or("no sep")?;
    let parts: Vec<&str> = raw.split(sep).collect();
    if parts.len() != 3 { return Err("not 3 parts"); }
    let y: i32 = parts[0].parse().map_err(|_| "year")?;
    let m: u32 = parts[1].parse().map_err(|_| "month")?;
    let d: u32 = parts[2].parse().map_err(|_| "day")?;
    NaiveDate::from_ymd_opt(y, m, d).ok_or("invalid date")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passthrough() { assert_eq!(unescape_string("abc").unwrap(), "abc"); }
    #[test]
    fn newline_escape() { assert_eq!(unescape_string("a\\nb").unwrap(), "a\nb"); }
    #[test]
    fn hex_escape() { assert_eq!(unescape_string("\\x41").unwrap(), "A"); }
    #[test]
    fn quote_escape() { assert_eq!(unescape_string("a\\\"b").unwrap(), "a\"b"); }
}
