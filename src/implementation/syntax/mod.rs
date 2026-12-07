mod expressions;
mod lexer;
mod parser;

pub(super) use lexer::parse_date_text;
pub use parser::parse;
pub(super) use parser::{default_value, value_type_signature};

use super::model::Diagnostic;

pub(super) fn diag(line: usize, column: usize, message: impl Into<String>) -> Diagnostic {
    Diagnostic {
        span: super::model::Span { line, column },
        message: message.into(),
    }
}

pub(super) fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}
