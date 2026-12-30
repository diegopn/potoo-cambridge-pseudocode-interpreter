use super::*;

/// A decision whose condition is a boolean literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstantCondition {
    pub value: bool,
    pub line: usize,
    pub column: usize,
}

/// Finds direct boolean conditions using the same expression parser as execution.
/// Incomplete blocks do not hide a complete IF header.
pub fn constant_conditions(source: &str) -> Vec<ConstantCondition> {
    let mut result = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let text = trim_source_line(strip_comment(raw));
        if statement_head(text, false) != Some(StatementHead::If) {
            continue;
        }
        let Some(then) = find_word(&text[3..], "THEN").map(|offset| offset + 3) else {
            continue;
        };
        if !text[then + 4..].trim().is_empty() {
            continue;
        }
        let expression = text[3..then].trim();
        let Ok(Expr::Boolean(value)) = parse_expression(expression, index + 1, raw) else {
            continue;
        };
        let Ok(tokens) = super::super::lexer::lex(expression, index + 1) else {
            continue;
        };
        let Some(token) = tokens.iter().find(
            |token| matches!(&token.kind, Tk::Name(name) if eq(name, "TRUE") || eq(name, "FALSE")),
        ) else {
            continue;
        };
        result.push(ConstantCondition {
            value,
            line: index + 1,
            column: source_column(expression, raw) + token.column - 1,
        });
    }
    result
}
