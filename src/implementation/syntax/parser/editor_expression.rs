use super::*;

/// Source-spelled expression and target for a teaching view of a statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorExpression {
    pub text: Option<String>,
    pub target: Option<String>,
    /// Byte range of the first integer literal in `text`.
    pub integer_range: Option<std::ops::Range<usize>>,
}

/// Inspects a statement at a one-based character position. Expressions and
/// targets are checked by the execution parser without evaluating them.
pub fn editor_expression(source: &str, line: usize, column: usize) -> Option<EditorExpression> {
    let raw = source.lines().nth(line.checked_sub(1)?)?;
    let (offset, _) = raw.char_indices().nth(column.checked_sub(1)?)?;
    if offset != 0
        && !raw[..offset]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
    {
        return None;
    }
    let source = trim_source_line(strip_comment(&raw[offset..]));
    if source.is_empty() {
        return None;
    }
    let text = |value: &str| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    };
    let expression = |value: &str| {
        parse_expression(value.trim(), line, raw).ok()?;
        text(value)
    };
    let result = |text: Option<String>, target| {
        let integer_range = text.as_deref().and_then(first_integer);
        Some(EditorExpression {
            text,
            target,
            integer_range,
        })
    };
    match statement_head(source, true) {
        Some(StatementHead::Output) => {
            let value = after_head(source)?;
            for part in split_commas(value) {
                parse_expression(part.trim(), line, raw).ok()?;
            }
            result(text(value), None)
        }
        Some(StatementHead::Input) => {
            let value = after_head(source)?;
            parse_target(value, line, raw).ok()?;
            result(None, text(value))
        }
        Some(StatementHead::Return) => {
            let value = after_head(source).unwrap_or_default();
            if value.is_empty() {
                return result(None, None);
            }
            result(expression(value), None).filter(|item| item.text.is_some())
        }
        Some(StatementHead::If) => {
            let rest = after_head(source)?;
            let end = find_word(rest, "THEN").unwrap_or(rest.len());
            result(expression(&rest[..end]), None).filter(|item| item.text.is_some())
        }
        Some(StatementHead::Case) => {
            if !starts_with_ascii_case(source, "CASE OF ") {
                return None;
            }
            result(expression(&source[8..]), None).filter(|item| item.text.is_some())
        }
        Some(StatementHead::While) => {
            let rest = after_head(source)?;
            let end = find_word(rest, "DO").unwrap_or(rest.len());
            result(expression(&rest[..end]), None).filter(|item| item.text.is_some())
        }
        Some(StatementHead::For) => {
            let rest = after_head(source)?;
            let arrow = assignment_arrow(rest)?;
            let width = if rest[arrow..].starts_with(crate::ASSIGNMENT_OPERATOR) {
                crate::ASSIGNMENT_OPERATOR.len()
            } else {
                2
            };
            parse_target(rest[..arrow].trim(), line, raw).ok()?;
            let range = rest[arrow + width..].trim();
            let to = find_word(range, "TO")?;
            parse_expression(range[..to].trim(), line, raw).ok()?;
            let range = range[to + 2..].trim();
            let step = find_word(range, "STEP");
            let end = step.unwrap_or(range.len());
            parse_expression(range[..end].trim(), line, raw).ok()?;
            if let Some(step) = step {
                parse_expression(range[step + 4..].trim(), line, raw).ok()?;
            }
            result(text(rest), None)
        }
        Some(StatementHead::Repeat) => None,
        Some(_) => None,
        None => {
            if starts_with_ascii_case(source, "UNTIL ") {
                return result(expression(source[6..].trim()), None)
                    .filter(|item| item.text.is_some());
            }
            let arrow = assignment_arrow(source)?;
            let width = if source[arrow..].starts_with(crate::ASSIGNMENT_OPERATOR) {
                crate::ASSIGNMENT_OPERATOR.len()
            } else {
                2
            };
            let target = source[..arrow].trim();
            parse_target(target, line, raw).ok()?;
            let value = expression(&source[arrow + width..])?;
            result(Some(value), text(target))
        }
    }
}

fn after_head(source: &str) -> Option<&str> {
    source
        .split_once(char::is_whitespace)
        .map(|(_, value)| value.trim())
}

fn first_integer(source: &str) -> Option<std::ops::Range<usize>> {
    let tokens = super::super::lexer::lex(source, 1).ok()?;
    let token = tokens
        .iter()
        .find(|token| matches!(token.kind, Tk::Integer(_)))?;
    let start = source.char_indices().nth(token.column.checked_sub(1)?)?.0;
    let length = source[start..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    (length != 0).then_some(start..start + length)
}
