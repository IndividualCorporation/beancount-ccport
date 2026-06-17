//! Glue between `layout::Layout` and the lalrpop-generated grammar.

pub use crate::parser::builder::BuilderTrait;

use crate::parser::layout::{LayoutError, LayoutToken};
use crate::parser::lexer::Token as L;

/// Format a lalrpop ParseError into an upstream-compatible message.
/// Bison emits `syntax error, unexpected <TOKEN>` — we mirror that wording
/// so tests asserting `assertRegex(message, r"unexpected RPAREN")` pass.
pub fn grammar_error_message(
    e: &lalrpop_util::ParseError<i32, LayoutToken, LayoutError>,
) -> String {
    use lalrpop_util::ParseError;
    fn token_name(t: &LayoutToken) -> &'static str {
        match t {
            LayoutToken::Eol => "EOL",
            LayoutToken::Eof => "$end",
            LayoutToken::Indent => "INDENT",
            LayoutToken::Lex(l) => match l {
                L::Newline => "EOL",
                L::Pipe => "PIPE",
                L::AtAt => "ATAT",
                L::At => "AT",
                L::LCurlCurl => "LCURLCURL",
                L::RCurlCurl => "RCURLCURL",
                L::LCurl => "LCURL",
                L::RCurl => "RCURL",
                L::Comma => "COMMA",
                L::Tilde => "TILDE",
                L::Plus => "PLUS",
                L::Minus => "MINUS",
                L::Slash => "SLASH",
                L::LParen => "LPAREN",
                L::RParen => "RPAREN",
                L::Hash => "HASH",
                L::Asterisk => "ASTERISK",
                L::Colon => "COLON",
                L::Flag(_) => "FLAG",
                L::Capital(_) => "CAPITAL",
                L::Txn => "TXN",
                L::Balance => "BALANCE",
                L::Open => "OPEN",
                L::Close => "CLOSE",
                L::Commodity => "COMMODITY",
                L::Pad => "PAD",
                L::Event => "EVENT",
                L::Query => "QUERY",
                L::Custom => "CUSTOM",
                L::Price => "PRICE",
                L::Note => "NOTE",
                L::Document => "DOCUMENT",
                L::PushTag => "PUSHTAG",
                L::PopTag => "POPTAG",
                L::PushMeta => "PUSHMETA",
                L::PopMeta => "POPMETA",
                L::Option_ => "OPTION",
                L::Plugin => "PLUGIN",
                L::Include => "INCLUDE",
                L::True_ | L::False_ => "BOOL",
                L::Null => "NONE",
                L::Currency(_) => "CURRENCY",
                L::String(_) => "STRING",
                L::Number(_) => "NUMBER",
                L::Date(_) => "DATE",
                L::Account(_) => "ACCOUNT",
                L::Tag(_) => "TAG",
                L::Link(_) => "LINK",
                L::Key(_) => "KEY",
            },
        }
    }
    match e {
        ParseError::InvalidToken { .. } => "syntax error".to_string(),
        ParseError::UnrecognizedEof { .. } => "syntax error, unexpected end of file".to_string(),
        ParseError::UnrecognizedToken { token: (_, tok, _), .. } => {
            format!("syntax error, unexpected {}", token_name(tok))
        }
        ParseError::ExtraToken { token: (_, tok, _) } => {
            format!("syntax error, extra token {}", token_name(tok))
        }
        ParseError::User { .. } => "syntax error".to_string(),
    }
}

#[allow(clippy::all)]
#[allow(dead_code)]
#[allow(unused_imports)]
pub mod grammar {
    include!(concat!(env!("OUT_DIR"), "/src/parser/grammar.rs"));
}

use std::io::{self, Read};

use crate::parser::builder::mock::MockBuilder;
use crate::parser::layout::Layout;

#[derive(Debug)]
pub enum ParseError {
    Io(io::Error),
    Grammar(String),
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::Io(e) => write!(f, "{}", e),
            ParseError::Grammar(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ParseError {}

pub struct ParseStats {
    pub n_tokens: usize,
    pub n_lex_errors: usize,
}

pub fn parse_string(source: &str, filename: &str) -> Result<ParseStats, ParseError> {
    let mut layout = Layout::new(source);
    let mut n_lex_errors = 0usize;
    let toks: Vec<_> = (&mut layout)
        .filter_map(|r| match r {
            Ok(t) => Some(t),
            Err(_) => {
                n_lex_errors += 1;
                None
            }
        })
        .collect();
    n_lex_errors += layout.recorded_errors.len();
    let n_tokens = toks.len();
    let mut b = MockBuilder::default();
    let parser = grammar::FileParser::new();
    match parser.parse(&mut b, filename, toks.into_iter().map(Ok)) {
        Ok(_) => Ok(ParseStats { n_tokens, n_lex_errors }),
        Err(e) => Err(ParseError::Grammar(grammar_error_message(&e))),
    }
}

pub fn parse_reader<R: Read>(mut reader: R, filename: &str) -> Result<ParseStats, ParseError> {
    let mut buf = String::new();
    reader.read_to_string(&mut buf).map_err(ParseError::Io)?;
    parse_string(&buf, filename)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::builder::mock::{MockBuilder, V};
    use crate::parser::layout::Layout;
    use crate::parser::lexer::Token as L;
    use crate::parser::layout::LayoutToken;
    use rust_decimal::Decimal;

    fn lay(input: &str) -> Vec<Result<(i32, LayoutToken, i32), crate::parser::layout::LayoutError>> {
        Layout::new(input).collect()
    }

    fn run_file(input: &str) -> (V, MockBuilder) {
        let mut b = MockBuilder::default();
        let toks = lay(input);
        let parser = grammar::FileParser::new();
        let r = parser
            .parse(&mut b, "<test>", toks)
            .expect("parse ok");
        (r, b)
    }

    #[test]
    fn empty_file_parses() {
        let (v, _) = run_file("");
        assert_eq!(v, V::None);
    }

    #[test]
    fn empty_file_stores_result() {
        let (_, b) = run_file("");
        assert_eq!(*b.trace.borrow(), vec!["store_result".to_string()]);
    }

    fn parse_number_expr(input: &str) -> V {
        let mut b = MockBuilder::default();
        let toks: Vec<_> = Layout::new(input)
            .filter(|r| !matches!(r, Ok((_, LayoutToken::Eof, _)) | Ok((_, LayoutToken::Eol, _))))
            .collect();
        let parser = grammar::NumberExprTopParser::new();
        parser
            .parse(&mut b, "<test>", toks)
            .expect("parse number_expr ok")
    }

    #[test]
    fn number_expr_literal() {
        assert_eq!(parse_number_expr("42"), V::Num(Decimal::from(42)));
    }

    #[test]
    fn number_expr_arithmetic_precedence() {
        // 1 + 2 * 3 = 7
        assert_eq!(parse_number_expr("1 + 2 * 3"), V::Num(Decimal::from(7)));
    }

    #[test]
    fn number_expr_unary_minus() {
        assert_eq!(parse_number_expr("-5"), V::Num(Decimal::from(-5)));
    }

    #[test]
    fn number_expr_parens_override() {
        // (1 + 2) * 3 = 9
        assert_eq!(parse_number_expr("(1 + 2) * 3"), V::Num(Decimal::from(9)));
    }

    #[test]
    fn number_expr_left_assoc_subtraction() {
        // 10 - 4 - 3 = 3 (left-assoc), not 9.
        assert_eq!(parse_number_expr("10 - 4 - 3"), V::Num(Decimal::from(3)));
    }

    #[test]
    fn number_expr_division() {
        // 20 / 4 / 5 = 1
        assert_eq!(parse_number_expr("20 / 4 / 5"), V::Num(Decimal::from(1)));
    }

    fn parse_amount(input: &str) -> V {
        let mut b = MockBuilder::default();
        let toks: Vec<_> = Layout::new(input)
            .filter(|r| !matches!(r, Ok((_, LayoutToken::Eof, _)) | Ok((_, LayoutToken::Eol, _))))
            .collect();
        let parser = grammar::AmountParser::new();
        parser
            .parse(&mut b, "<test>", toks)
            .expect("parse amount ok")
    }

    #[test]
    fn amount_number_currency() {
        assert_eq!(
            parse_amount("100 USD"),
            V::Tagged(
                "amount".into(),
                vec![V::Num(Decimal::from(100)), V::Str("USD".into())]
            )
        );
    }

    #[test]
    fn amount_arithmetic_in_number() {
        assert_eq!(
            parse_amount("2 * 3 USD"),
            V::Tagged(
                "amount".into(),
                vec![V::Num(Decimal::from(6)), V::Str("USD".into())]
            )
        );
    }

    fn parse_amount_tolerance(input: &str) -> (V, V) {
        let mut b = MockBuilder::default();
        let toks: Vec<_> = Layout::new(input)
            .filter(|r| !matches!(r, Ok((_, LayoutToken::Eof, _)) | Ok((_, LayoutToken::Eol, _))))
            .collect();
        let parser = grammar::AmountToleranceParser::new();
        parser
            .parse(&mut b, "<test>", toks)
            .expect("parse amount_tolerance ok")
    }

    #[test]
    fn amount_tolerance_without_tilde() {
        let (a, t) = parse_amount_tolerance("100 USD");
        assert_eq!(
            a,
            V::Tagged(
                "amount".into(),
                vec![V::Num(Decimal::from(100)), V::Str("USD".into())]
            )
        );
        assert_eq!(t, V::None);
    }

    #[test]
    fn amount_tolerance_with_tilde() {
        let (a, t) = parse_amount_tolerance("100 ~ 5 USD");
        assert_eq!(
            a,
            V::Tagged(
                "amount".into(),
                vec![V::Num(Decimal::from(100)), V::Str("USD".into())]
            )
        );
        assert_eq!(t, V::Num(Decimal::from(5)));
    }

    fn parse_incomplete_amount(input: &str) -> V {
        let mut b = MockBuilder::default();
        let toks: Vec<_> = Layout::new(input)
            .filter(|r| !matches!(r, Ok((_, LayoutToken::Eof, _)) | Ok((_, LayoutToken::Eol, _))))
            .collect();
        let parser = grammar::IncompleteAmountParser::new();
        parser
            .parse(&mut b, "<test>", toks)
            .expect("parse incomplete_amount ok")
    }

    #[test]
    fn incomplete_amount_missing_currency() {
        assert_eq!(
            parse_incomplete_amount("100"),
            V::Tagged(
                "amount".into(),
                vec![V::Num(Decimal::from(100)), V::Missing]
            )
        );
    }

    #[test]
    fn incomplete_amount_missing_number() {
        assert_eq!(
            parse_incomplete_amount("USD"),
            V::Tagged(
                "amount".into(),
                vec![V::Missing, V::Str("USD".into())]
            )
        );
    }

    fn parse_account(input: &str) -> V {
        let mut b = MockBuilder::default();
        let toks: Vec<_> = Layout::new(input)
            .filter(|r| !matches!(r, Ok((_, LayoutToken::Eof, _)) | Ok((_, LayoutToken::Eol, _))))
            .collect();
        let parser = grammar::AccountParser::new();
        parser
            .parse(&mut b, "<test>", toks)
            .expect("parse account ok")
    }

    #[test]
    fn account_assets_cash() {
        assert_eq!(
            parse_account("Assets:Cash"),
            V::Tagged("account".into(), vec![V::Str("Assets:Cash".into())])
        );
    }

    fn parse_cost_spec(input: &str) -> V {
        let mut b = MockBuilder::default();
        let toks: Vec<_> = Layout::new(input)
            .filter(|r| !matches!(r, Ok((_, LayoutToken::Eof, _)) | Ok((_, LayoutToken::Eol, _))))
            .collect();
        let parser = grammar::CostSpecParser::new();
        parser
            .parse(&mut b, "<test>", toks)
            .expect("parse cost_spec ok")
    }

    #[test]
    fn cost_spec_empty_braces_per_unit() {
        // {} ⇒ cost_spec(handle_list(none, none), false).
        let v = parse_cost_spec("{}");
        match v {
            V::Tagged(name, args) => {
                assert_eq!(name, "cost_spec");
                assert_eq!(args.len(), 2);
                assert_eq!(args[1], V::Bool(false));
            }
            other => panic!("expected cost_spec, got {other:?}"),
        }
    }

    #[test]
    fn cost_spec_double_braces_total() {
        // {{}} ⇒ cost_spec(..., true).
        let v = parse_cost_spec("{{}}");
        match v {
            V::Tagged(name, args) => {
                assert_eq!(name, "cost_spec");
                assert_eq!(args[1], V::Bool(true));
            }
            other => panic!("expected cost_spec, got {other:?}"),
        }
    }

    #[test]
    fn cost_spec_with_number_currency() {
        // {10 USD} — one cost_comp.
        let v = parse_cost_spec("{10 USD}");
        match v {
            V::Tagged(name, args) => {
                assert_eq!(name, "cost_spec");
                assert_eq!(args[1], V::Bool(false));
                // args[0] is the list from handle_list — should contain one item.
                match &args[0] {
                    V::List(items) => assert_eq!(items.len(), 1),
                    other => panic!("expected list, got {other:?}"),
                }
            }
            other => panic!("expected cost_spec, got {other:?}"),
        }
    }

    #[test]
    fn cost_spec_with_asterisk_merge_marker() {
        // {*} — single * cost_comp triggers cost_merge.
        let v = parse_cost_spec("{*}");
        match v {
            V::Tagged(name, args) => {
                assert_eq!(name, "cost_spec");
                match &args[0] {
                    V::List(items) => {
                        assert_eq!(items.len(), 1);
                        match &items[0] {
                            V::Tagged(inner, _) => assert_eq!(inner, "cost_merge"),
                            other => panic!("expected cost_merge, got {other:?}"),
                        }
                    }
                    other => panic!("expected list, got {other:?}"),
                }
            }
            other => panic!("expected cost_spec, got {other:?}"),
        }
    }

    // Suppress unused-symbol warnings emitted by lalrpop for productions
    // that aren't yet driven via test entry points.
    #[test]
    fn unused_terminals_referenced() {
        let _ = L::Newline;
    }
}
