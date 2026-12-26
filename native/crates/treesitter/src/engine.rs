//! Parser pool for native grammars.
use std::fmt;
use std::sync::{Mutex, PoisonError};
use tree_sitter::{Language, LanguageError, Parser, QueryError};

static IDLE_PARSERS: Mutex<Vec<Parser>> = Mutex::new(Vec::new());
/// More than the parses that run at once, which a background thread each runs.
const MAX_IDLE_PARSERS: usize = 4;

#[derive(Debug)]
pub enum Error {
    Language(LanguageError),
    Query(QueryError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Language(error) => write!(f, "{error}"),
            Error::Query(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}


impl From<LanguageError> for Error {
    fn from(error: LanguageError) -> Self {
        Error::Language(error)
    }
}

impl From<QueryError> for Error {
    fn from(error: QueryError) -> Self {
        Error::Query(error)
    }
}

pub(crate) fn take_parser(language: &Language) -> Result<Parser, Error> {
    let mut parser = IDLE_PARSERS.lock().unwrap_or_else(PoisonError::into_inner).pop().unwrap_or_else(Parser::new);
    parser.set_language(language)?;
    Ok(parser)
}

/// A parser done with its parse, its state cleared for the next one.
pub(crate) fn release_parser(mut parser: Parser) {
    parser.reset();
    let mut idle = IDLE_PARSERS.lock().unwrap_or_else(PoisonError::into_inner);
    if idle.len() < MAX_IDLE_PARSERS {
        idle.push(parser);
    }
}
