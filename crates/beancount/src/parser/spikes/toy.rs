//! Spike (Task 2.3): prove `logos` and `lalrpop` cooperate on a minimal
//! `Sum + Term` grammar. If the integration shape works here, the real
//! grammar in Group 6 has no surprise wiring problems.

use logos::Logos;

#[derive(Logos, Debug, Clone, PartialEq)]
#[logos(skip r"[ \t]+")]
pub enum Token {
    #[regex(r"[0-9]+", |lex| lex.slice().parse::<i64>().ok())]
    Num(i64),
    #[token("+")]
    Plus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LexError;

impl From<()> for LexError {
    fn from(_: ()) -> Self {
        LexError
    }
}

/// Parses `input` through logos → lalrpop and returns the evaluated sum.
pub fn parse(input: &str) -> Result<i64, String> {
    let toks: Vec<(usize, Token, usize)> = Token::lexer(input)
        .spanned()
        .map(|(tok, span)| match tok {
            Ok(t) => Ok((span.start, t, span.end)),
            Err(()) => Err(format!("lex error at {span:?}")),
        })
        .collect::<Result<_, _>>()?;
    crate::parser::toy_grammar::SumParser::new()
        .parse(toks.into_iter())
        .map_err(|e| format!("{e:?}"))
}
