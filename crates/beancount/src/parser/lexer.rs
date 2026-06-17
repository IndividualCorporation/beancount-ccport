use logos::Logos;
use rust_decimal::Decimal;

/// Errors surfaced by the lexer to the layout layer.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub kind: LexErrorKind,
}

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum LexErrorKind {
    #[default]
    InvalidToken,
    BadString,
    BadNumber,
    BadDate,
}

fn is_currency_tail(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit()
}

fn currency_callback(lex: &mut logos::Lexer<Token>) -> Option<String> {
    let s = lex.slice();
    let last = *s.as_bytes().last()?;
    if !is_currency_tail(last) {
        return None;
    }
    Some(s.to_string())
}

fn slash_currency_callback(lex: &mut logos::Lexer<Token>) -> Option<String> {
    let s = lex.slice();
    let bytes = s.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let last = *bytes.last()?;
    if !is_currency_tail(last) {
        return None;
    }
    Some(s.to_string())
}

#[derive(Logos, Debug, Clone, PartialEq)]
#[logos(
    error = LexError,
    skip r"[ \t\r]+",
    skip r";[^\n]*"
)]
pub enum Token {
    // -- Newlines & whitespace handled by the layout layer; logos emits Newline.
    #[token("\n")]
    Newline,

    // -- Single-char tokens (grammar.y lines 167-184)
    #[token("|")] Pipe,
    #[token("@@")] AtAt,
    #[token("@")] At,
    #[token("{{")] LCurlCurl,
    #[token("}}")] RCurlCurl,
    #[token("{")] LCurl,
    #[token("}")] RCurl,
    #[token(",")] Comma,
    #[token("~")] Tilde,
    #[token("+")] Plus,
    #[token("-")] Minus,
    #[token("/")] Slash,
    #[token("(")] LParen,
    #[token(")")] RParen,
    #[token("#")] Hash,
    #[token("*")] Asterisk,
    #[token(":")] Colon,

    // -- Keywords (lexer.l rules + boolean/null literals).
    #[token("txn")] Txn,
    #[token("balance")] Balance,
    #[token("open")] Open,
    #[token("close")] Close,
    #[token("commodity")] Commodity,
    #[token("pad")] Pad,
    #[token("event")] Event,
    #[token("query")] Query,
    #[token("custom")] Custom,
    #[token("price")] Price,
    #[token("note")] Note,
    #[token("document")] Document,
    #[token("pushtag")] PushTag,
    #[token("poptag")] PopTag,
    #[token("pushmeta")] PushMeta,
    #[token("popmeta")] PopMeta,
    #[token("option")] Option_,
    #[token("plugin")] Plugin,
    #[token("include")] Include,

    // Literal keywords — must outrank CURRENCY rule.
    #[token("TRUE", priority = 10)] True_,
    #[token("FALSE", priority = 10)] False_,
    #[token("NULL", priority = 10)] Null,

    // -- Currency (lexer.l lines 203-208).
    //
    // Two shapes:
    //   - `[A-Z][A-Z0-9'._\-]+` — must start with uppercase, end with [A-Z0-9].
    //   - `/[A-Z0-9'._\-]+`     — slash-prefixed; body must contain at least
    //     one uppercase letter and end with [A-Z0-9]. (Otherwise the slash is
    //     a SLASH token followed by NUMBER, etc.)
    //
    // Logos doesn't natively support "body contains at least one X" outside
    // of a callback, so we split the slash variant into two regex
    // alternatives — slash-uppercase-start vs slash-digit-start-with-A-Z —
    // and validate the tail in a single callback.
    #[regex(r"[A-Z][A-Z0-9'._\-]+", currency_callback)]
    // Slash-currency: split into two regex alternatives that each express a
    // shape logos' DFA can accept directly.
    //   - `/` + uppercase + body
    //   - `/` + digit-prefix + uppercase + body
    // For inputs like `/3.2` that match neither, logos returns Err on the
    // `/` alone (the regexes don't consume), so the lexer falls back to
    // matching `/` as SLASH and `3.2` as NUMBER on the next iteration.
    #[regex(r"/[A-Z][A-Z0-9'._\-]*", slash_currency_callback)]
    #[regex(r"/[0-9]+[A-Z][A-Z0-9'._\-]*", slash_currency_callback)]
    Currency(String),

    /// One of [!&?%]. `#` is already its own token; the grammar's `optflag`
    /// production accepts both Flag and Hash.
    #[regex(r"[!&?%]", |lex| lex.slice().chars().next().unwrap())]
    Flag(char),

    /// A single capital letter followed by whitespace (no callback that
    /// consumes the lookahead — we'd need logos morphemes for that, so we
    /// rely on the layout layer to enforce the post-condition).
    #[regex(r"[A-Z]", |lex| lex.slice().chars().next().unwrap(), priority = 2)]
    Capital(char),

    /// A quoted string literal. The body has already been unescaped.
    #[regex(r#""([^\\"]|\\.)*""#, |lex| {
        let raw = lex.slice();
        crate::parser::tokens::unescape_string(&raw[1..raw.len()-1])
            .map_err(|_| LexError { kind: LexErrorKind::BadString })
    })]
    String(String),

    #[regex(r"[0-9]+(,[0-9]+)*(\.[0-9]*)?", |lex| {
        crate::parser::number::parse(lex.slice())
            .map_err(|_| LexError { kind: LexErrorKind::BadNumber })
    })]
    Number(Decimal),

    #[regex(r"[0-9]{4,}[\-/][0-9]+[\-/][0-9]+", |lex| {
        crate::parser::tokens::parse_date(lex.slice())
            .map_err(|_| LexError { kind: LexErrorKind::BadDate })
    })]
    Date(chrono::NaiveDate),

    /// `Type[:Sub]+`. Upstream's ACCOUNTTYPE allows UTF-8 in the leading
    /// component. Use unicode-class regex syntax (Logos supports it via the
    /// `regex-syntax` crate in unicode mode). The character class
    /// `[^\x00-\x7f]` matches any non-ASCII unicode code point.
    #[regex(
        r"([A-Z]|[^\x00-\x7f])([A-Za-z0-9\-]|[^\x00-\x7f])*(:([A-Z0-9]|[^\x00-\x7f])([A-Za-z0-9\-]|[^\x00-\x7f])*)+",
        |lex| lex.slice().to_string()
    )]
    Account(String),

    #[regex(r"#[A-Za-z0-9\-_/.]+", |lex| lex.slice()[1..].to_string())]
    Tag(String),

    #[regex(r"\^[A-Za-z0-9\-_/.]+", |lex| lex.slice()[1..].to_string())]
    Link(String),

    /// Lowercase identifier intended as a metadata key. The grammar checks
    /// that the next token is `:` — we don't enforce trailing context here.
    #[regex(r"[a-z][a-zA-Z0-9\-_]+", |lex| lex.slice().to_string(), priority = 2)]
    Key(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex(s: &str) -> Vec<Token> {
        Token::lexer(s).filter_map(|r| r.ok()).collect()
    }

    #[test]
    fn punctuation_tokenizes() {
        assert_eq!(
            lex("@ @@ { } {{ }} | ~ , + - / ( ) # * :"),
            vec![
                Token::At, Token::AtAt, Token::LCurl, Token::RCurl,
                Token::LCurlCurl, Token::RCurlCurl, Token::Pipe, Token::Tilde,
                Token::Comma, Token::Plus, Token::Minus, Token::Slash,
                Token::LParen, Token::RParen, Token::Hash, Token::Asterisk,
                Token::Colon,
            ]
        );
    }

    #[test]
    fn newline_is_emitted() {
        assert_eq!(lex("\n\n"), vec![Token::Newline, Token::Newline]);
    }

    #[test]
    fn comments_and_whitespace_are_skipped() {
        assert_eq!(lex("  ; a comment\n"), vec![Token::Newline]);
    }

    #[test]
    fn keywords_tokenize() {
        assert_eq!(lex("txn"), vec![Token::Txn]);
        assert_eq!(lex("pushtag poptag"), vec![Token::PushTag, Token::PopTag]);
        assert_eq!(lex("TRUE FALSE NULL"), vec![Token::True_, Token::False_, Token::Null]);
    }

    #[test]
    fn currencies_tokenize() {
        let r = lex("USD HOOL NT.TO /NQH21 V12");
        assert_eq!(r, vec![
            Token::Currency("USD".into()),
            Token::Currency("HOOL".into()),
            Token::Currency("NT.TO".into()),
            Token::Currency("/NQH21".into()),
            Token::Currency("V12".into()),
        ]);
    }

    #[test]
    fn single_capital_is_not_currency() {
        // Will be tokenized as CAPITAL in Task 3.4, but for now we just assert
        // that the multi-char Currency rule doesn't match a single letter.
        let r = lex("V");
        // The lone "V" doesn't match the Currency regex (no trailing [A-Z0-9]).
        assert!(r.iter().all(|t| !matches!(t, Token::Currency(_))));
    }

    #[test]
    fn flags_tokenize() {
        assert_eq!(lex("!"), vec![Token::Flag('!')]);
        assert_eq!(lex("%"), vec![Token::Flag('%')]);
    }

    #[test]
    fn single_capital_tokenizes() {
        // 'A' isn't a Currency (no trailing A-Z0-9), so it falls through to Capital.
        assert_eq!(lex("A"), vec![Token::Capital('A')]);
    }

    #[test]
    fn capital_loses_to_currency_when_longer() {
        assert_eq!(lex("AB"), vec![Token::Currency("AB".into())]);
    }

    #[test]
    fn strings_tokenize() {
        assert_eq!(lex(r#""hello""#), vec![Token::String("hello".into())]);
        assert_eq!(lex(r#""a\nb""#), vec![Token::String("a\nb".into())]);
        assert_eq!(lex(r#""""#), vec![Token::String("".into())]);
    }

    #[test]
    fn numbers_tokenize() {
        match &lex("123.45")[0] {
            Token::Number(d) => assert_eq!(d.to_string(), "123.45"),
            t => panic!("got {t:?}"),
        }
    }

    #[test]
    fn dates_tokenize() {
        match &lex("2024-05-12")[0] {
            Token::Date(d) => assert_eq!(d.to_string(), "2024-05-12"),
            t => panic!("got {t:?}"),
        }
        // Slash-separated also accepted.
        match &lex("2024/05/12")[0] {
            Token::Date(d) => assert_eq!(d.to_string(), "2024-05-12"),
            t => panic!("got {t:?}"),
        }
    }

    #[test]
    fn accounts_tokenize() {
        assert_eq!(lex("Assets:Cash"), vec![Token::Account("Assets:Cash".into())]);
        assert_eq!(
            lex("Expenses:Food:Restaurants"),
            vec![Token::Account("Expenses:Food:Restaurants".into())]
        );
    }

    #[test]
    fn tags_and_links_tokenize() {
        assert_eq!(lex("#vacation"), vec![Token::Tag("vacation".into())]);
        assert_eq!(lex("^doc-2024-01"), vec![Token::Link("doc-2024-01".into())]);
    }

    #[test]
    fn keys_tokenize() {
        assert_eq!(lex("name"), vec![Token::Key("name".into())]);
    }

    #[test]
    fn keywords_outrank_keys() {
        // 'option' is both a valid key shape and a keyword. Keyword wins.
        assert_eq!(lex("option"), vec![Token::Option_]);
    }
}
