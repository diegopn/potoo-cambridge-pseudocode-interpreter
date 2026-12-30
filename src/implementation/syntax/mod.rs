mod expressions;
mod lexer;
mod parser;

pub(in crate::implementation) use lexer::lex_with_cancel;
pub(super) use lexer::parse_date_text;
pub(in crate::implementation) use parser::visit_line_regions;
pub use parser::{
    ConstantCondition, EditorCall, EditorConstruct, EditorExpression, EditorLine, EditorSymbol,
    constant_conditions, editor_expression, editor_identifiers, editor_output_line_break,
    inspect_call, inspect_line, parse,
};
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
