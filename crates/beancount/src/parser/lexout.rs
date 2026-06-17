//! Lex-only output mirroring upstream `_parser.Parser.lex`. Yields
//! `(token_name: String, lineno: i32, raw: Vec<u8>, value: LexValue)`
//! tuples. Unlike [`crate::parser::layout::Layout`], we do **not** collapse
//! blank-line EOLs and we surface lexer errors inline as `("error", …)`
//! tuples (also recording them on the builder via `build_lexer_error`).

use super::lexer::{LexError, LexErrorKind, Token};
use logos::Logos;
use rust_decimal::Decimal;

#[derive(Debug, Clone, PartialEq)]
pub enum LexValue {
    None,
    String(String),
    Number(Decimal),
    Date(chrono::NaiveDate),
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexTuple {
    pub name: &'static str,
    pub lineno: i32,
    pub raw: Vec<u8>,
    pub value: LexValue,
}

/// Drive [`Token::lexer`] over `src`; produce upstream-shaped tuples plus
/// any lexer errors. The errors are returned alongside the tuples so the
/// caller can report them on the builder.
pub fn lex_all(src: &str, base_lineno: i32) -> (Vec<LexTuple>, Vec<(i32, String)>) {
    let mut out = Vec::new();
    let mut errors: Vec<(i32, String)> = Vec::new();
    let mut lineno = base_lineno;
    let mut cursor: usize = 0;
    let mut emitted_real_on_line = false;
    let mut indent_pending: Option<&str> = None;

    let mut inner = Token::lexer(src);
    loop {
        let next = inner.next();
        let span = inner.span();
        // Account for newlines in the skipped region between cursor and span.start.
        // These were consumed by skip rules (comments, whitespace, org-mode
        // section headers). For each `\n` in the skipped region, emit an
        // upstream-style EOL tuple — upstream's flex returns EOL for every
        // newline, regardless of content on the line.
        if span.start > cursor {
            let skipped = &src.as_bytes()[cursor..span.start];
            for &b in skipped {
                if b == b'\n' {
                    lineno += 1;
                    out.push(LexTuple {
                        name: "EOL",
                        lineno,
                        raw: b"\n".to_vec(),
                        value: LexValue::None,
                    });
                    emitted_real_on_line = false;
                    indent_pending = None;
                }
            }
        }
        cursor = span.end;
        // Capture leading whitespace before the next token on this line as INDENT.
        if !emitted_real_on_line && span.start > 0 {
            // Find run of [ \t] immediately preceding the next token (within current line).
            let bytes = src.as_bytes();
            let mut i = span.start;
            while i > 0 && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
                i -= 1;
            }
            if i < span.start && (i == 0 || bytes[i - 1] == b'\n') {
                indent_pending = Some(&src[i..span.start]);
            }
        }
        match next {
            None => {
                // Emit trailing EOLs for any newlines after the last token.
                let tail = &src.as_bytes()[cursor..];
                for &b in tail {
                    if b == b'\n' {
                        out.push(LexTuple {
                            name: "EOL",
                            lineno,
                            raw: b"\n".to_vec(),
                            value: LexValue::None,
                        });
                        lineno += 1;
                    }
                }
                break;
            }
            Some(Ok(Token::Newline)) => {
                // If the skipped region between the previous token and this
                // `\n` begins with whitespace (followed by a comment), the
                // line had leading indent that upstream reports as INDENT.
                // Mirrors `^[ \t]+/[^ \t\r\n]` followed by `;.*` skip + EOL.
                let skipped_start = if span.start > 0 && !emitted_real_on_line {
                    // Walk back to find last `\n` or start-of-file.
                    let bytes = src.as_bytes();
                    let mut i = span.start;
                    while i > 0 && bytes[i - 1] != b'\n' {
                        i -= 1;
                    }
                    i
                } else {
                    span.start
                };
                if !emitted_real_on_line && indent_pending.is_none() {
                    let bytes = src.as_bytes();
                    let mut j = skipped_start;
                    while j < span.start && (bytes[j] == b' ' || bytes[j] == b'\t') {
                        j += 1;
                    }
                    if j > skipped_start && j < span.start {
                        // There was leading whitespace and at least one
                        // non-whitespace char (the comment) on this line.
                        out.push(LexTuple {
                            name: "INDENT",
                            lineno,
                            raw: src.as_bytes()[skipped_start..j].to_vec(),
                            value: LexValue::None,
                        });
                    }
                }
                if let Some(ws) = indent_pending.take() {
                    if !emitted_real_on_line {
                        out.push(LexTuple {
                            name: "INDENT",
                            lineno,
                            raw: ws.as_bytes().to_vec(),
                            value: LexValue::None,
                        });
                    }
                }
                lineno += 1;
                out.push(LexTuple {
                    name: "EOL",
                    lineno,
                    raw: b"\n".to_vec(),
                    value: LexValue::None,
                });
                emitted_real_on_line = false;
                indent_pending = None;
            }
            Some(Ok(tok)) => {
                // Upstream's KEY rule uses trailing-context `/:`: a lowercase
                // identifier counts as KEY only if followed *immediately* by
                // `:`. Logos has no trailing context, so we emit `Key(...)`
                // unconditionally — here we demote a Key not followed by
                // COLON to a lexer-level `error` token, mirroring upstream.
                let tok_is_unkeyed = matches!(&tok, Token::Key(_))
                    && src.as_bytes().get(span.end).copied() != Some(b':');
                // Upstream IGNORE state: at start of line, `*`/`:`/`#`/flag
                // followed by additional non-whitespace on the line silently
                // eats the rest of the line (still emits the trailing EOL).
                if !emitted_real_on_line
                    && indent_pending.is_none()
                    && matches!(
                        tok,
                        Token::Asterisk | Token::Colon | Token::Hash | Token::Flag(_)
                    )
                    && line_has_more_content(src, span.end)
                {
                    // Consume tokens until newline.
                    loop {
                        let n = inner.next();
                        let s = inner.span();
                        cursor = s.end;
                        match n {
                            None => break,
                            Some(Ok(Token::Newline)) => {
                                lineno += 1;
                                out.push(LexTuple {
                                    name: "EOL",
                                    lineno,
                                    raw: b"\n".to_vec(),
                                    value: LexValue::None,
                                });
                                emitted_real_on_line = false;
                                indent_pending = None;
                                break;
                            }
                            _ => continue,
                        }
                    }
                    continue;
                }
                // Emit pending indent before the first non-EOL on this line.
                if let Some(ws) = indent_pending.take() {
                    if !emitted_real_on_line {
                        out.push(LexTuple {
                            name: "INDENT",
                            lineno,
                            raw: ws.as_bytes().to_vec(),
                            value: LexValue::None,
                        });
                    }
                }
                emitted_real_on_line = true;
                let raw = src[span.clone()].as_bytes().to_vec();
                if tok_is_unkeyed {
                    // Treat as error, matching upstream's flex INVALID state
                    // for an unrecognized identifier: consume up to whitespace.
                    let mut end = span.end;
                    let bytes = src.as_bytes();
                    while end < bytes.len() {
                        let b = bytes[end];
                        if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                            break;
                        }
                        end += 1;
                    }
                    let extended_raw = src.as_bytes()[span.start..end].to_vec();
                    let raw_str = String::from_utf8_lossy(&extended_raw);
                    errors.push((lineno, format!("Invalid token: '{}'", raw_str)));
                    out.push(LexTuple {
                        name: "error",
                        lineno,
                        raw: extended_raw,
                        value: LexValue::None,
                    });
                    if end > span.end {
                        inner = Token::lexer(src);
                        inner.bump(end);
                        cursor = end;
                    }
                    continue;
                }
                let (name, value) = classify_token(&tok, &raw);
                // Multi-line tokens (notably STRING) carry the lineno where
                // they END (matching upstream flex behavior — yylloc.last_line
                // is set after the token is consumed).
                let internal_newlines = raw.iter().filter(|&&b| b == b'\n').count() as i32;
                lineno += internal_newlines;
                out.push(LexTuple {
                    name,
                    lineno,
                    raw,
                    value,
                });
            }
            Some(Err(LexError { kind })) => {
                let raw_bytes = src[span.clone()].as_bytes().to_vec();
                if raw_bytes.first() == Some(&b'/') && raw_bytes.len() >= 2 {
                    // Slash-prefixed errors split as SLASH + retokenize rest.
                    out.push(LexTuple {
                        name: "SLASH",
                        lineno,
                        raw: b"/".to_vec(),
                        value: LexValue::None,
                    });
                    emitted_real_on_line = true;
                    indent_pending = None;
                    inner = Token::lexer(src);
                    inner.bump(span.start + 1);
                    cursor = span.start + 1;
                    continue;
                }
                // Upstream INVALID state: consume up to whitespace (`[^ \t\n\r]+`)
                // and emit as a single error token. Find the next whitespace
                // byte after span.end and extend the span accordingly.
                let mut end = span.end;
                let bytes = src.as_bytes();
                while end < bytes.len() {
                    let b = bytes[end];
                    if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                        break;
                    }
                    end += 1;
                }
                let raw_bytes = src.as_bytes()[span.start..end].to_vec();
                let msg = match kind {
                    LexErrorKind::BadDate => {
                        let raw_str = String::from_utf8_lossy(&raw_bytes);
                        format_bad_date_error(&raw_str)
                    }
                    LexErrorKind::BadNumber => format!(
                        "Invalid number: {}",
                        String::from_utf8_lossy(&raw_bytes)
                    ),
                    LexErrorKind::BadString => format!(
                        "Invalid string: {}",
                        String::from_utf8_lossy(&raw_bytes)
                    ),
                    LexErrorKind::InvalidToken => format!(
                        "Invalid token: '{}'",
                        String::from_utf8_lossy(&raw_bytes)
                    ),
                };
                errors.push((lineno, msg));
                if let Some(ws) = indent_pending.take() {
                    if !emitted_real_on_line {
                        out.push(LexTuple {
                            name: "INDENT",
                            lineno,
                            raw: ws.as_bytes().to_vec(),
                            value: LexValue::None,
                        });
                    }
                }
                emitted_real_on_line = true;
                out.push(LexTuple {
                    name: "error",
                    lineno,
                    raw: raw_bytes,
                    value: LexValue::None,
                });
                // Advance the inner lexer past the extended-error span.
                if end > span.end {
                    inner = Token::lexer(src);
                    inner.bump(end);
                    cursor = end;
                }
            }
        }
    }
    (out, errors)
}

fn format_bad_date_error(raw: &str) -> String {
    // Parse Y-M-D / Y/M/D and produce upstream-style messages.
    let sep = raw.find(['-', '/']).unwrap_or(0);
    let sep_ch = if raw.contains('-') { '-' } else { '/' };
    let parts: Vec<&str> = raw.split(sep_ch).collect();
    let _ = sep;
    if parts.len() == 3 {
        let m: Option<u32> = parts[1].parse().ok();
        let d: Option<u32> = parts[2].parse().ok();
        if let Some(mv) = m {
            if !(1..=12).contains(&mv) {
                return format!("month must be in 1..12: {}", raw);
            }
        }
        if let Some(dv) = d {
            if !(1..=31).contains(&dv) {
                return format!("day is out of range for month: {}", raw);
            }
        }
    }
    format!("Invalid date: {}", raw)
}

fn line_has_more_content(src: &str, cursor_after_tok: usize) -> bool {
    for &b in &src.as_bytes()[cursor_after_tok..] {
        if b == b'\n' {
            return false;
        }
        if b != b' ' && b != b'\t' && b != b'\r' {
            return true;
        }
    }
    false
}

/// Map a logos `Token` to its upstream token name + semantic value.
fn classify_token(tok: &Token, raw: &[u8]) -> (&'static str, LexValue) {
    match tok {
        Token::Newline => ("EOL", LexValue::None),
        Token::Pipe => ("PIPE", LexValue::None),
        Token::AtAt => ("ATAT", LexValue::None),
        Token::At => ("AT", LexValue::None),
        Token::LCurlCurl => ("LCURLCURL", LexValue::None),
        Token::RCurlCurl => ("RCURLCURL", LexValue::None),
        Token::LCurl => ("LCURL", LexValue::None),
        Token::RCurl => ("RCURL", LexValue::None),
        Token::Comma => ("COMMA", LexValue::None),
        Token::Tilde => ("TILDE", LexValue::None),
        Token::Plus => ("PLUS", LexValue::None),
        Token::Minus => ("MINUS", LexValue::None),
        Token::Slash => ("SLASH", LexValue::None),
        Token::LParen => ("LPAREN", LexValue::None),
        Token::RParen => ("RPAREN", LexValue::None),
        Token::Hash => ("HASH", LexValue::None),
        Token::Asterisk => ("ASTERISK", LexValue::None),
        Token::Colon => ("COLON", LexValue::None),
        Token::Txn => ("TXN", LexValue::None),
        Token::Balance => ("BALANCE", LexValue::None),
        Token::Open => ("OPEN", LexValue::None),
        Token::Close => ("CLOSE", LexValue::None),
        Token::Commodity => ("COMMODITY", LexValue::None),
        Token::Pad => ("PAD", LexValue::None),
        Token::Event => ("EVENT", LexValue::None),
        Token::Query => ("QUERY", LexValue::None),
        Token::Custom => ("CUSTOM", LexValue::None),
        Token::Price => ("PRICE", LexValue::None),
        Token::Note => ("NOTE", LexValue::None),
        Token::Document => ("DOCUMENT", LexValue::None),
        Token::PushTag => ("PUSHTAG", LexValue::None),
        Token::PopTag => ("POPTAG", LexValue::None),
        Token::PushMeta => ("PUSHMETA", LexValue::None),
        Token::PopMeta => ("POPMETA", LexValue::None),
        Token::Option_ => ("OPTION", LexValue::None),
        Token::Plugin => ("PLUGIN", LexValue::None),
        Token::Include => ("INCLUDE", LexValue::None),
        Token::True_ | Token::False_ => ("BOOL", LexValue::None),
        Token::Null => ("NONE", LexValue::None),
        Token::Currency(s) => ("CURRENCY", LexValue::String(s.clone())),
        Token::Flag(_) => ("FLAG", LexValue::None),
        Token::Capital(_) => ("CAPITAL", LexValue::None),
        Token::String(s) => ("STRING", LexValue::String(s.clone())),
        Token::Number(d) => ("NUMBER", LexValue::Number(*d)),
        Token::Date(d) => ("DATE", LexValue::Date(*d)),
        Token::Account(s) => ("ACCOUNT", LexValue::String(s.clone())),
        Token::Tag(s) => ("TAG", LexValue::String(s.clone())),
        Token::Link(s) => ("LINK", LexValue::String(s.clone())),
        Token::Key(s) => {
            // Upstream's `KEY` rule only fires when the next byte is `:`;
            // logos has no trailing context so [`crate::parser::layout`]
            // rewrites keyword→Key when the next byte is `:`. We replicate
            // that condition by checking the raw slice: a `Key` whose raw
            // text doesn't end with a lowercase identifier shape is still
            // emitted, but we keep the value-side string.
            let _ = raw;
            ("KEY", LexValue::String(s.clone()))
        }
    }
}
