use super::lexer::{LexError, Token};
use logos::{Logos, Span};

/// Token wrapper emitted by the layout layer. Adds `Indent`, `Eol`, `Eof`.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutToken {
    Indent,
    Eol,
    Eof,
    Lex(Token),
}

#[derive(Debug)]
pub struct LayoutError {
    pub span: Span,
    pub lineno: i32,
    pub kind: LexError,
}

pub struct Layout<'a> {
    inner: logos::Lexer<'a, Token>,
    saw_leading_ws_on_this_line: bool,
    saw_real_token_on_this_line: bool,
    emitted_eof: bool,
    pending: std::collections::VecDeque<(i32, LayoutToken, i32)>,
    /// Recorded lexer errors that should be reported via `build_lexer_error`
    /// at the end of the parse. Each entry is `(lineno, message)`. Used by
    /// the Key-not-followed-by-`:` rewriting: we drop the bad token from the
    /// token stream (the grammar would fail anyway and trigger error
    /// recovery via `<e:!>`) and report it as a lexer error rather than a
    /// grammar one.
    pub recorded_errors: Vec<(i32, String)>,
    src: &'a str,
    /// Current 1-based line number; advanced on each `\n` seen by the lexer
    /// (including ones consumed as part of skip rules — see [`Layout::advance_lineno_for_skipped`]).
    lineno: i32,
    /// Starting line offset; upstream lets callers pass `lineno=N` to label
    /// the first line as N. Defaults to 1.
    base_lineno: i32,
    /// Byte offset at which we last computed the next lex token's start; we
    /// use this to count skipped `\n`s consumed by logos' skip rules.
    cursor: usize,
}

impl<'a> Layout<'a> {
    pub fn new(src: &'a str) -> Self {
        Self::with_lineno(src, 1)
    }

    pub fn with_lineno(src: &'a str, base_lineno: i32) -> Self {
        Self {
            inner: Token::lexer(src),
            saw_leading_ws_on_this_line: starts_with_ws(src),
            saw_real_token_on_this_line: false,
            emitted_eof: false,
            pending: std::collections::VecDeque::new(),
            recorded_errors: Vec::new(),
            src,
            lineno: base_lineno,
            base_lineno,
            cursor: 0,
        }
    }

    /// Account for newlines consumed by logos `skip` rules between the
    /// previous cursor position and the start of `next_span`.
    fn advance_lineno_for_skipped(&mut self, next_span_start: usize) {
        let start = self.cursor;
        let end = next_span_start;
        if end > start {
            let slice = &self.src.as_bytes()[start..end];
            let n = slice.iter().filter(|&&b| b == b'\n').count();
            self.lineno += n as i32;
        }
    }

    pub fn base_lineno(&self) -> i32 {
        self.base_lineno
    }
}

fn starts_with_ws(s: &str) -> bool {
    matches!(s.bytes().next(), Some(b' ') | Some(b'\t'))
}

/// Returns true for the first-on-line tokens that trigger upstream's IGNORE
/// state when followed by additional non-whitespace characters on the same
/// line. Mirrors lexer.l's `^[\*\:\#]/.` and `^{FLAGS}/.` rules.
fn is_ignore_line_start(t: &Token) -> bool {
    matches!(t, Token::Asterisk | Token::Colon | Token::Hash | Token::Flag(_))
}

/// After consuming a token of size N starting at `tok_start` (so cursor is
/// at `tok_start + N`), check if the rest of the current line (up to the
/// next `\n` or EOF) contains any non-whitespace byte.
/// Returns true if the line ending at `newline_pos` had non-whitespace
/// content (e.g. a `;`-comment that the lexer skipped) between its start and
/// the newline. Used to decide whether to emit a synthetic `INDENT` before
/// the trailing `Eol` for lines like `  ; comment` (upstream's flex emits
/// INDENT in that case via the `^[ \t]+/[^ \t\r\n]` rule).
fn line_had_skipped_content(src: &str, newline_pos: usize) -> bool {
    let bytes = src.as_bytes();
    // Find start of current line.
    let mut i = newline_pos;
    while i > 0 && bytes[i - 1] != b'\n' {
        i -= 1;
    }
    // Skip leading whitespace.
    while i < newline_pos && (bytes[i] == b' ' || bytes[i] == b'\t' || bytes[i] == b'\r') {
        i += 1;
    }
    // Any byte that's not whitespace counts as content (`;` itself, or the
    // body of the comment).
    i < newline_pos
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

fn keyword_as_key(t: &Token) -> Option<String> {
    match t {
        Token::Txn => Some("txn".into()),
        Token::Balance => Some("balance".into()),
        Token::Open => Some("open".into()),
        Token::Close => Some("close".into()),
        Token::Commodity => Some("commodity".into()),
        Token::Pad => Some("pad".into()),
        Token::Event => Some("event".into()),
        Token::Query => Some("query".into()),
        Token::Custom => Some("custom".into()),
        Token::Price => Some("price".into()),
        Token::Note => Some("note".into()),
        Token::Document => Some("document".into()),
        Token::PushTag => Some("pushtag".into()),
        Token::PopTag => Some("poptag".into()),
        Token::PushMeta => Some("pushmeta".into()),
        Token::PopMeta => Some("popmeta".into()),
        Token::Option_ => Some("option".into()),
        Token::Plugin => Some("plugin".into()),
        Token::Include => Some("include".into()),
        _ => None,
    }
}

impl<'a> Iterator for Layout<'a> {
    type Item = Result<(i32, LayoutToken, i32), LayoutError>;
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(p) = self.pending.pop_front() {
            return Some(Ok(p));
        }
        loop {
            let next = self.inner.next();
            let span = self.inner.span();
            // Count newlines skipped by logos between cursor and this span's start.
            self.advance_lineno_for_skipped(span.start);
            self.cursor = span.end;
            match next {
                None => {
                    if self.emitted_eof {
                        return None;
                    }
                    // Synthesize a trailing EOL if the last line had real
                    // content but no newline — upstream's flex injects an
                    // implicit `\n` at EOF via the `<<EOF>>` rule.
                    if self.saw_real_token_on_this_line {
                        self.saw_real_token_on_this_line = false;
                        let ln = self.lineno;
                        return Some(Ok((ln, LayoutToken::Eol, ln)));
                    }
                    self.emitted_eof = true;
                    let ln = self.lineno;
                    return Some(Ok((ln, LayoutToken::Eof, ln)));
                }
                Some(Ok(Token::Newline)) => {
                    // Upstream's flex `\n` rule emits EOL for *every* newline,
                    // including blank lines and indent-only lines. Mirror that:
                    // surface an Eol on each newline. The grammar handles
                    // top-level repetition via `Declarations EOL`, and a stray
                    // EOL inside a transaction's posting block forces a
                    // synthesized error that matches upstream's behavior for
                    // `blank_line_not_allowed`, `comment_in_postings_invalid`,
                    // `indent_error_1`, etc. (M6 Group 9 Cluster 1).
                    let start_lineno = self.lineno;
                    // If this line had leading whitespace AND some skipped
                    // non-whitespace content (e.g. a `;`-comment) between the
                    // leading ws and the newline, upstream's flex INDENT rule
                    // (`^[ \t]+/[^ \t\r\n]`) would have emitted INDENT before
                    // skipping the comment. Mirror that: surface an INDENT
                    // before the EOL so the grammar can absorb it via
                    // `PostingOrKvList INDENT Eol`.
                    if self.saw_leading_ws_on_this_line
                        && !self.saw_real_token_on_this_line
                        && line_had_skipped_content(self.src, span.start)
                    {
                        self.pending
                            .push_back((start_lineno, LayoutToken::Eol, start_lineno));
                        self.saw_real_token_on_this_line = false;
                        self.lineno += 1;
                        self.saw_leading_ws_on_this_line = self
                            .src
                            .as_bytes()
                            .get(span.end)
                            .is_some_and(|b| *b == b' ' || *b == b'\t');
                        return Some(Ok((start_lineno, LayoutToken::Indent, start_lineno)));
                    }
                    let r = (start_lineno, LayoutToken::Eol, start_lineno);
                    self.saw_real_token_on_this_line = false;
                    self.lineno += 1;
                    self.saw_leading_ws_on_this_line = self
                        .src
                        .as_bytes()
                        .get(span.end)
                        .is_some_and(|b| *b == b' ' || *b == b'\t');
                    return Some(Ok(r));
                }
                Some(Ok(tok)) => {
                    // Upstream's flex KEY rule uses trailing-context `/:` so a
                    // lowercase keyword like `price` followed by `:` lexes as
                    // KEY, not the keyword. Logos has no trailing context, so
                    // we rewrite here when the immediate next byte (after the
                    // current token) is `:`.
                    let tok = if let Some(name) = keyword_as_key(&tok) {
                        if self.src.as_bytes().get(span.end).copied() == Some(b':') {
                            Token::Key(name)
                        } else {
                            tok
                        }
                    } else {
                        tok
                    };
                    // Upstream's flex `KEY` rule uses trailing-context `/:` so
                    // a bare lowercase identifier (no following `:`) doesn't
                    // match KEY and falls into the INVALID state, emitting a
                    // lexer error and consuming up to the next whitespace.
                    // Mirror that: record a lexer error (surfaced via
                    // `Layout::take_recorded_errors`) and emit nothing for
                    // the offending bytes — the grammar will then either
                    // succeed past the gap or trigger its own `<e:!>` recovery
                    // without raising a parser-level User error (which
                    // lalrpop's `!` cannot resume past).
                    if matches!(&tok, Token::Key(_))
                        && self.src.as_bytes().get(span.end).copied() != Some(b':')
                    {
                        let ln = self.lineno;
                        // Extend the span to consume up to whitespace, mirroring
                        // flex's `<INVALID>[^ \t\n\r]+` rule.
                        let bytes = self.src.as_bytes();
                        let mut end = span.end;
                        while end < bytes.len() {
                            let b = bytes[end];
                            if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                                break;
                            }
                            end += 1;
                        }
                        if end > span.end {
                            self.inner = crate::parser::lexer::Token::lexer(self.src);
                            self.inner.bump(end);
                            self.cursor = end;
                        }
                        let raw = &self.src[span.start..end];
                        self.recorded_errors.push((
                            ln,
                            format!("Invalid token: '{}'", raw),
                        ));
                        // The bad token contributes nothing to the parser. If
                        // we're at the start of an indented line, still emit
                        // the INDENT so the grammar can recover at the
                        // posting boundary.
                        if !self.saw_real_token_on_this_line
                            && self.saw_leading_ws_on_this_line
                        {
                            self.saw_real_token_on_this_line = true;
                            return Some(Ok((ln, LayoutToken::Indent, ln)));
                        }
                        // Otherwise skip past the bad token and keep going.
                        continue;
                    }
                    let start_lineno = self.lineno;
                    // Upstream's IGNORE state: a line beginning with `*`, `:`,
                    // `#`, or a flag char that's followed by additional
                    // characters on the same line is ignored. Detect that
                    // condition here by peeking at the rest of the line: if
                    // there's any non-whitespace before the next `\n`, drain
                    // the line and continue.
                    if !self.saw_real_token_on_this_line
                        && !self.saw_leading_ws_on_this_line
                        && is_ignore_line_start(&tok)
                        && line_has_more_content(self.src, span.end)
                    {
                        // Advance the inner lexer past this line. We do this
                        // by consuming bytes until we hit `\n` (which is
                        // emitted by the lexer as a Newline token); the
                        // simplest approach is to skip remaining tokens until
                        // we see a Newline.
                        loop {
                            let next = self.inner.next();
                            match next {
                                None => {
                                    // EOF reached; emit EOF on next iteration.
                                    break;
                                }
                                Some(Ok(Token::Newline)) => {
                                    let nspan = self.inner.span();
                                    self.lineno += 1;
                                    self.cursor = nspan.end;
                                    self.saw_leading_ws_on_this_line = self
                                        .src
                                        .as_bytes()
                                        .get(nspan.end)
                                        .is_some_and(|b| *b == b' ' || *b == b'\t');
                                    break;
                                }
                                _ => {
                                    // Continue consuming.
                                    self.cursor = self.inner.span().end;
                                }
                            }
                        }
                        continue;
                    }
                    if !self.saw_real_token_on_this_line && self.saw_leading_ws_on_this_line {
                        self.pending
                            .push_back((start_lineno, LayoutToken::Lex(tok), start_lineno));
                        self.saw_real_token_on_this_line = true;
                        return Some(Ok((start_lineno, LayoutToken::Indent, start_lineno)));
                    }
                    self.saw_real_token_on_this_line = true;
                    return Some(Ok((start_lineno, LayoutToken::Lex(tok), start_lineno)));
                }
                Some(Err(e)) => {
                    // See `lexout::lex_all` for the rationale: a `/N` Err
                    // followed by more chars is upstream's SLASH + ...
                    // pattern. Re-feed the rest of the slice to logos.
                    let raw = &self.src.as_bytes()[span.start..span.end];
                    if raw.first() == Some(&b'/') && raw.len() >= 2 {
                        let s_end = span.start + 1;
                        let ln = self.lineno;
                        if !self.saw_real_token_on_this_line && self.saw_leading_ws_on_this_line {
                            self.pending.push_back((
                                ln,
                                LayoutToken::Lex(crate::parser::lexer::Token::Slash),
                                ln,
                            ));
                            self.saw_real_token_on_this_line = true;
                            self.inner = crate::parser::lexer::Token::lexer(self.src);
                            self.inner.bump(s_end);
                            self.cursor = s_end;
                            return Some(Ok((ln, LayoutToken::Indent, ln)));
                        } else {
                            self.saw_real_token_on_this_line = true;
                            self.inner = crate::parser::lexer::Token::lexer(self.src);
                            self.inner.bump(s_end);
                            self.cursor = s_end;
                            return Some(Ok((
                                ln,
                                LayoutToken::Lex(crate::parser::lexer::Token::Slash),
                                ln,
                            )));
                        }
                    }
                    return Some(Err(LayoutError {
                        span,
                        lineno: self.lineno,
                        kind: e,
                    }));
                }
            }
        }
    }
}

impl<'a> Layout<'a> {
    /// Expose the underlying source slice — used by the lex-iter glue.
    pub fn src(&self) -> &'a str {
        self.src
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::lexer::Token as L;

    fn lay(input: &str) -> Vec<LayoutToken> {
        Layout::new(input)
            .filter_map(|r| r.ok().map(|(_, t, _)| t))
            .collect()
    }

    fn lay_with_lineno(input: &str) -> Vec<(i32, LayoutToken)> {
        Layout::new(input)
            .filter_map(|r| r.ok().map(|(s, t, _)| (s, t)))
            .collect()
    }

    #[test]
    fn three_line_transaction() {
        let s = "2024-01-01 *\n  Assets:Cash    10.00 USD\n  Income:Salary\n";
        let toks = lay(s);
        assert!(matches!(toks[0], LayoutToken::Lex(L::Date(_))));
        assert_eq!(toks[1], LayoutToken::Lex(L::Asterisk));
        assert_eq!(toks[2], LayoutToken::Eol);
        assert_eq!(toks[3], LayoutToken::Indent);
        assert_eq!(*toks.last().unwrap(), LayoutToken::Eof);
    }

    #[test]
    fn blank_lines_emit_eol() {
        // Upstream's flex emits EOL on every `\n`; the layout mirrors that.
        // The grammar's `Declarations EOL` rule absorbs the extras at the top
        // level.
        assert_eq!(
            lay("\n\n\n"),
            vec![
                LayoutToken::Eol,
                LayoutToken::Eol,
                LayoutToken::Eol,
                LayoutToken::Eof,
            ]
        );
    }

    #[test]
    fn comment_only_lines_emit_eol() {
        // No leading ws → just EOL.
        assert_eq!(
            lay("; just a comment\n"),
            vec![LayoutToken::Eol, LayoutToken::Eof]
        );
    }

    #[test]
    fn indented_comment_only_lines_emit_indent_eol() {
        // Upstream's flex emits INDENT (because the `^[ \t]+/[^ \t\r\n]` rule
        // fires on the `;`) and then EOL. Mirror that — grammar's
        // `PostingOrKvList INDENT Eol` silent-swallow rule absorbs the pair.
        assert_eq!(
            lay("  ; just a comment\n"),
            vec![LayoutToken::Indent, LayoutToken::Eol, LayoutToken::Eof]
        );
    }

    #[test]
    fn no_trailing_newline_still_emits_eof() {
        let toks = lay("2024-01-01");
        assert!(matches!(toks[0], LayoutToken::Lex(L::Date(_))));
        assert_eq!(*toks.last().unwrap(), LayoutToken::Eof);
    }

    #[test]
    fn unindented_directive_no_indent() {
        let toks = lay("2024-01-01 open Assets:Cash USD\n");
        assert!(!toks.iter().any(|t| matches!(t, LayoutToken::Indent)));
    }

    #[test]
    fn lineno_tracks_lines() {
        // "abc\nABC\nDEF" — three lines.
        let s = "2024-01-01\n2024-01-02\n2024-01-03";
        let v = lay_with_lineno(s);
        // First Date on line 1, EOL on line 1, second Date on line 2, EOL on line 2, third Date on line 3, EOF on 3.
        let dates_and_eols: Vec<_> = v
            .iter()
            .filter(|(_, t)| matches!(t, LayoutToken::Lex(L::Date(_)) | LayoutToken::Eol))
            .collect();
        assert_eq!(dates_and_eols[0].0, 1);
        assert_eq!(dates_and_eols[1].0, 1);
        assert_eq!(dates_and_eols[2].0, 2);
        assert_eq!(dates_and_eols[3].0, 2);
        assert_eq!(dates_and_eols[4].0, 3);
    }

    #[test]
    fn lineno_skips_blank_lines() {
        let s = "\n\n2024-01-01\n";
        let v = lay_with_lineno(s);
        // The date is on line 3.
        let date_pos = v
            .iter()
            .find(|(_, t)| matches!(t, LayoutToken::Lex(L::Date(_))))
            .unwrap();
        assert_eq!(date_pos.0, 3);
    }
}
