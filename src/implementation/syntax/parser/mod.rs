mod conditions;
mod declarations;
mod editor;
mod editor_expression;
pub use conditions::{ConstantCondition, constant_conditions};
pub use editor::{
    EditorCall, EditorConstruct, EditorLine, EditorSymbol, editor_identifiers, inspect_call,
    inspect_line,
};
pub use editor_expression::{EditorExpression, editor_expression};
mod statements;

use std::collections::HashMap;

use super::super::model::*;
use super::super::normalize;
use super::super::runtime::{assign_target_type, expression_target, stack};
use super::expressions::ExprParser;
use super::{diag, eq};
pub(super) struct Parser<'source> {
    raw_lines: Vec<&'source str>,
    pub(super) lines: Vec<(usize, &'source str)>,
    pub(super) at: usize,
    pub(super) routine_body_depth: usize,
    pub(super) statement_depth: usize,
    stack_bounds: Option<stack::Bounds>,
    pub(super) variables: HashMap<String, Value>,
    pub(super) constants: HashMap<String, Value>,
    pub(super) types: HashMap<String, Value>,
    pub(super) routines: HashMap<String, Routine>,
    pub(super) classes: HashMap<String, ClassDef>,
}

fn trim_source_line(source: &str) -> &str {
    let bytes = source.as_bytes();
    let has_ascii_whitespace_at_edge = bytes.first().is_some_and(|byte| byte.is_ascii_whitespace())
        || bytes.last().is_some_and(|byte| byte.is_ascii_whitespace());

    if has_ascii_whitespace_at_edge {
        source.trim_ascii().trim()
    } else {
        source.trim()
    }
}

#[cfg(test)]
mod whitespace_tests {
    use super::trim_source_line;

    #[test]
    fn line_trimming_matches_unicode_whitespace_semantics() {
        for source in [
            " \tDECLARE value : INTEGER \r\n",
            "\u{2003}DECLARE value : INTEGER\u{00a0}",
            " \u{2003}DECLARE value : INTEGER\u{00a0}\t",
            "\u{2003} \t",
        ] {
            assert_eq!(trim_source_line(source), source.trim());
        }
    }
}

pub fn parse(source: &str, edition: Edition) -> Result<Program, Vec<Diagnostic>> {
    let lines = source
        .lines()
        .enumerate()
        .filter_map(|(i, raw)| {
            let line = trim_source_line(strip_comment(raw));
            (!line.is_empty()).then(|| (i + 1, line))
        })
        .collect::<Vec<_>>();
    let mut parser = Parser {
        raw_lines: source.lines().collect(),
        lines,
        at: 0,
        routine_body_depth: 0,
        statement_depth: 0,
        stack_bounds: stack::current_stack_bounds(),
        variables: HashMap::new(),
        constants: HashMap::new(),
        types: HashMap::new(),
        routines: HashMap::new(),
        classes: HashMap::new(),
    };
    let mut body = Vec::new();
    while parser.at < parser.lines.len() {
        let (line, text) = parser.lines[parser.at];
        let head = editor::definition_head(text, false);
        if head == Some(editor::DefinitionHead::Declare) {
            parser.at += 1;
            parser.declare(&text[8..], line).map_err(|e| vec![e])?;
        } else if head == Some(editor::DefinitionHead::Type) {
            parser.type_definition(line, &text).map_err(|e| vec![e])?;
        } else if head == Some(editor::DefinitionHead::Class) {
            parser.class_definition(line, &text).map_err(|e| vec![e])?;
        } else if head == Some(editor::DefinitionHead::Define) {
            parser.define(&text[7..], line).map_err(|e| vec![e])?;
        } else if head == Some(editor::DefinitionHead::Constant) {
            parser.at += 1;
            parser.constant(&text[9..], line).map_err(|e| vec![e])?;
        } else if matches!(
            head,
            Some(editor::DefinitionHead::Procedure | editor::DefinitionHead::Function)
        ) {
            let routine = parser.routine(line, &text).map_err(|e| vec![e])?;
            let key = normalize(&routine.name);
            if parser.routines.insert(key.clone(), routine).is_some() {
                return Err(vec![parser.error_at(
                    line,
                    text,
                    format!("routine `{key}` is defined more than once"),
                )]);
            }
        } else {
            parser.at += 1;
            body.push(parser.statement(line, &text).map_err(|e| vec![e])?);
        }
    }
    Ok(Program {
        edition,
        variables: parser.variables,
        constants: parser.constants,
        types: parser.types,
        routines: parser.routines,
        classes: parser.classes,
        body,
    })
}

fn source_column(source: &str, raw_line: &str) -> usize {
    let start = source.as_ptr() as usize;
    let raw_start = raw_line.as_ptr() as usize;
    match start.checked_sub(raw_start) {
        Some(offset)
            if offset <= raw_line.len()
                && raw_line.is_char_boundary(offset)
                && source.len() <= raw_line.len() - offset =>
        {
            1 + raw_line[..offset].chars().count()
        }
        _ => 1,
    }
}

fn diag_at(line: usize, raw_line: &str, source: &str, message: impl Into<String>) -> Diagnostic {
    diag(line, source_column(source, raw_line), message)
}

fn parse_expression(source: &str, line: usize, raw_line: &str) -> Result<Expr, Diagnostic> {
    ExprParser::parse(source, line).map_err(|mut error| {
        error.span.column += source_column(source, raw_line) - 1;
        error
    })
}

impl Parser<'_> {
    fn insert_compound_type(
        &mut self,
        line: usize,
        source: &str,
        name: String,
        value: Value,
    ) -> Result<(), Diagnostic> {
        if !value_fits_nesting(&value, super::expressions::MAX_NESTING) {
            return Err(self.error_at(line, source, "type nesting limit exceeded"));
        }
        self.types.insert(name, value);
        Ok(())
    }

    fn raw_line(&self, line: usize) -> &str {
        self.raw_lines
            .get(line.saturating_sub(1))
            .copied()
            .unwrap_or("")
    }

    fn error_at(&self, line: usize, source: &str, message: impl Into<String>) -> Diagnostic {
        diag_at(line, self.raw_line(line), source, message)
    }

    fn expression(&self, source: &str, line: usize) -> Result<Expr, Diagnostic> {
        parse_expression(source, line, self.raw_line(line))
    }
}

fn strip_comment(source: &str) -> &str {
    let mut end = source.len();
    visit_line_regions(source, &|| false, |range, literal, _| {
        if !literal {
            end = range.start;
        }
    });
    &source[..end]
}

/// Visits the quotes and line comments understood by the source lexer.
pub(in crate::implementation) fn visit_line_regions(
    source: &str,
    cancelled: &dyn Fn() -> bool,
    mut visit: impl FnMut(std::ops::Range<usize>, bool, bool),
) -> bool {
    let mut at = 0;
    let mut next_check = 0;
    while at < source.len() {
        if at >= next_check {
            if cancelled() {
                return false;
            }
            next_check = at.saturating_add(4096);
        }
        let character = source[at..].chars().next().expect("character boundary");
        if source[at..].starts_with("//") {
            visit(at..source.len(), false, false);
            break;
        }
        if matches!(character, '"' | '\'' | 'ꞌ') {
            let start = at;
            let Some((end, closed)) = super::lexer::scan_quoted(source, at, cancelled, |_| {})
            else {
                return false;
            };
            at = end;
            visit(start..at, true, closed);
        } else {
            at += character.len_utf8();
        }
    }
    !cancelled()
}

fn starts_with_ascii_case(source: &str, prefix: &str) -> bool {
    source
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn is_terminator(source: &str, keyword: &str) -> bool {
    if eq(source, keyword) {
        return true;
    }
    if !matches!(keyword, "NEXT" | "UNTIL") {
        return false;
    }
    source
        .to_ascii_uppercase()
        .strip_prefix(keyword)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|character| character.is_whitespace())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatementHead {
    If,
    Case,
    For,
    While,
    Repeat,
    OpenFile,
    ReadFile,
    WriteFile,
    CloseFile,
    Seek,
    GetRecord,
    PutRecord,
    Input,
    Output,
    Call,
    Super,
    Return,
}

fn statement_head(source: &str, partial: bool) -> Option<StatementHead> {
    use StatementHead::*;
    const HEADS: &[(&str, StatementHead)] = &[
        ("IF ", If),
        ("CASE OF ", Case),
        ("FOR ", For),
        ("WHILE ", While),
        ("REPEAT", Repeat),
        ("OPENFILE ", OpenFile),
        ("READFILE ", ReadFile),
        ("WRITEFILE ", WriteFile),
        ("CLOSEFILE ", CloseFile),
        ("SEEK ", Seek),
        ("GETRECORD ", GetRecord),
        ("PUTRECORD ", PutRecord),
        ("INPUT ", Input),
        ("OUTPUT ", Output),
        ("CALL ", Call),
        ("SUPER.", Super),
        ("RETURN ", Return),
    ];
    HEADS.iter().find_map(|&(prefix, head)| {
        let word = prefix
            .split(|c: char| !c.is_ascii_alphabetic())
            .next()
            .unwrap_or_default();
        let matches = if head == Repeat {
            eq(source, word)
        } else if head == Return && eq(source, word) {
            true
        } else if partial {
            source
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .is_some_and(|first| eq(first, word))
        } else {
            starts_with_ascii_case(source, prefix)
        };
        matches.then_some(head)
    })
}

fn class_member(source: &str) -> (Visibility, &str) {
    if starts_with_ascii_case(source, "PRIVATE ") {
        (Visibility::Private, source[8..].trim())
    } else if starts_with_ascii_case(source, "PUBLIC ") {
        (Visibility::Public, source[7..].trim())
    } else {
        (Visibility::Public, source)
    }
}

fn declaration_parts(source: &str) -> Option<(&str, &str)> {
    let (name, type_text) = source.split_once(':')?;
    let name = name.trim();
    valid_identifier(name).then_some((name, type_text.trim()))
}

fn parse_declaration(
    source: &str,
    line: usize,
    types: &HashMap<String, Value>,
    raw_line: &str,
) -> Result<(String, Value), Diagnostic> {
    let Some((name, _)) = source.split_once(':') else {
        return Err(diag_at(
            line,
            raw_line,
            source.trim(),
            "expected `name : type`",
        ));
    };
    let name = name.trim();
    let Some((_, type_text)) = declaration_parts(source) else {
        return Err(diag_at(line, raw_line, name, "invalid identifier"));
    };
    if type_nesting_exceeded(type_text) {
        return Err(diag_at(
            line,
            raw_line,
            type_text,
            "type nesting limit exceeded",
        ));
    }
    let value = default_value(type_text, types).ok_or_else(|| {
        diag_at(
            line,
            raw_line,
            type_text,
            format!("unsupported data type `{}`", type_text),
        )
    })?;
    Ok((normalize(name), value))
}

fn parse_constant_declaration(
    source: &str,
    line: usize,
    raw_line: &str,
) -> Result<(String, Value), Diagnostic> {
    let Some((name, literal)) = source.split_once('=') else {
        return Err(diag_at(
            line,
            raw_line,
            source.trim(),
            "expected `CONSTANT name = literal`",
        ));
    };
    let name = name.trim();
    if !valid_identifier(name) {
        return Err(diag_at(line, raw_line, name, "invalid constant identifier"));
    }
    let literal = literal.trim();
    let literal_error = || {
        diag_at(
            line,
            raw_line,
            literal,
            "constants must use a literal value",
        )
    };
    let expression = parse_expression(literal, line, raw_line)?;
    let value = match expression {
        Expr::Integer(n) => Value::Integer(n),
        Expr::Real(n) => Value::Real(n),
        Expr::Unary(Unary::Negate, value) => match *value {
            Expr::Integer(n) => Value::Integer(
                n.checked_neg()
                    .ok_or_else(|| diag_at(line, raw_line, literal, "integer negation overflow"))?,
            ),
            Expr::Real(n) => Value::Real(-n),
            _ => return Err(literal_error()),
        },
        Expr::Character(c) => Value::Character(c),
        Expr::String(s) => Value::String(s),
        Expr::Boolean(b) => Value::Boolean(b),
        Expr::Date(date) => Value::Date(Some(date)),
        _ => return Err(literal_error()),
    };
    Ok((normalize(name), value))
}

fn type_nesting_exceeded(mut ty: &str) -> bool {
    for _ in 1..super::expressions::MAX_NESTING {
        ty = ty.trim_start();
        if !ty
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ARRAY["))
        {
            return false;
        }
        let Some((_, rest)) = ty.split_once(']') else {
            return false;
        };
        let rest = rest.trim_start();
        if !rest
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("OF "))
        {
            return false;
        }
        ty = &rest[3..];
    }
    ty.trim_start()
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ARRAY["))
}

fn value_fits_nesting(value: &Value, remaining: usize) -> bool {
    if remaining == 0 {
        return false;
    }
    match value {
        Value::Array { values, .. } => values
            .first()
            .is_none_or(|value| value_fits_nesting(value, remaining - 1)),
        Value::Record { fields, .. } | Value::Object { fields, .. } => fields
            .iter()
            .all(|(_, value)| value_fits_nesting(value, remaining - 1)),
        Value::Set { element_type, .. } => value_fits_nesting(element_type, remaining - 1),
        _ => true,
    }
}

pub(in crate::implementation) fn default_value(
    type_text: &str,
    types: &HashMap<String, Value>,
) -> Option<Value> {
    if type_nesting_exceeded(type_text) {
        return None;
    }
    default_value_inner(type_text, types, super::expressions::MAX_NESTING)
}

fn default_value_inner(
    type_text: &str,
    types: &HashMap<String, Value>,
    remaining: usize,
) -> Option<Value> {
    if remaining == 0 {
        return None;
    }
    let ty = type_text.trim();
    let upper = ty.to_ascii_uppercase();
    match upper.as_str() {
        "INTEGER" => return Some(Value::Integer(0)),
        "REAL" => return Some(Value::Real(0.0)),
        "CHAR" => return Some(Value::Character('\0')),
        "STRING" => return Some(Value::String(String::new())),
        "BOOLEAN" => return Some(Value::Boolean(false)),
        "DATE" => return Some(Value::Date(None)),
        _ => {}
    }
    if let Some(value) = types.get(&normalize(ty)) {
        return value_fits_nesting(value, remaining).then(|| value.clone());
    }
    if !upper.starts_with("ARRAY[") {
        return None;
    }
    let close = ty.find(']')?;
    let mut bounds = Vec::new();
    for dimension in split_commas(&ty[6..close]) {
        let (lower, upper) = dimension.split_once(':')?;
        let lower: i64 = lower.trim().parse().ok()?;
        let upper: i64 = upper.trim().parse().ok()?;
        if upper < lower {
            return None;
        }
        bounds.push((lower, upper));
    }
    if bounds.is_empty() {
        return None;
    }
    let rest = ty[close + 1..].trim();
    let upper_rest = rest.to_ascii_uppercase();
    let of = upper_rest.strip_prefix("OF ")?;
    let element = default_value_inner(of.trim(), types, remaining - 1)?;
    let mut count = 1_usize;
    for (low, high) in &bounds {
        let width = *high as i128 - *low as i128 + 1;
        if !(1..=1_000_000).contains(&width) {
            return None;
        }
        count = count.checked_mul(width as usize)?;
        if count > 1_000_000 {
            return None;
        }
    }
    Some(Value::Array {
        bounds,
        values: vec![element; count],
    })
}

pub(in crate::implementation) fn value_type_signature(value: &Value) -> String {
    match value {
        Value::Integer(_) => "INTEGER".into(),
        Value::Real(_) => "REAL".into(),
        Value::Character(_) => "CHAR".into(),
        Value::String(_) => "STRING".into(),
        Value::Boolean(_) => "BOOLEAN".into(),
        Value::Date(_) => "DATE".into(),
        Value::Enumeration { type_name, .. } => format!("ENUM:{type_name}"),
        Value::Array { bounds, values } => {
            let element = values.first().map(value_type_signature).unwrap_or_default();
            format!("ARRAY:{bounds:?}:{element}")
        }
        Value::Record { type_name, .. } => format!("RECORD:{type_name}"),
        Value::Object { class_name, .. } => format!("OBJECT:{class_name}"),
        Value::Set { type_name, .. } => format!("SET:{type_name}"),
        Value::Pointer { target_type, .. } => format!("POINTER:{target_type}"),
    }
}

fn valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let starts_with_letter = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    let valid_characters = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    let reserved = crate::RESERVED_WORDS
        .iter()
        .any(|word| name.eq_ignore_ascii_case(word));
    starts_with_letter && valid_characters && !reserved
}

fn split_commas(source: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let (mut start, mut cursor, mut depth) = (0, 0, 0_i32);
    while cursor < source.len() {
        let character = source[cursor..].chars().next().expect("character boundary");
        if matches!(character, '"' | '\'' | 'ꞌ') {
            let (end, _) = super::lexer::scan_quoted(source, cursor, &|| false, |_| {})
                .expect("uncancelled literal scan");
            cursor = end;
            continue;
        }
        match character {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                result.push(&source[start..cursor]);
                start = cursor + 1;
            }
            _ => {}
        }
        cursor += character.len_utf8();
    }
    result.push(&source[start..]);
    result
}

fn case_colon(source: &str) -> Option<usize> {
    let (mut depth, mut quote) = (0_i32, None);
    for (index, character) in source.char_indices() {
        if character == '"' || character == '\'' || character == 'ꞌ' {
            quote = if quote == Some(character) {
                None
            } else if quote.is_none() {
                Some(character)
            } else {
                quote
            };
        } else if quote.is_none() {
            match character {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                ':' if depth == 0 => return Some(index),
                _ => {}
            }
        }
    }
    None
}

fn find_word(source: &str, word: &str) -> Option<usize> {
    let (mut quote, mut depth) = (None, 0_i32);
    let mut chars = source.char_indices().peekable();
    while let Some((byte, character)) = chars.next() {
        if matches!(character, '"' | '\'' | 'ꞌ') {
            if quote == Some(character) && chars.peek().is_some_and(|(_, next)| *next == character)
            {
                chars.next();
            } else if quote == Some(character) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(character);
            }
        } else if quote.is_none() {
            match character {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ if depth == 0 => {
                    let before = source[..byte].chars().next_back();
                    let end = byte + word.len();
                    if before.is_none_or(char::is_whitespace)
                        && source
                            .get(byte..end)
                            .is_some_and(|part| part.eq_ignore_ascii_case(word))
                        && source
                            .get(end..)
                            .is_some_and(|tail| tail.chars().next().is_none_or(char::is_whitespace))
                    {
                        return Some(byte);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn assignment_arrow(source: &str) -> Option<usize> {
    let (mut depth, mut quote) = (0_i32, None);
    let mut chars = source.char_indices().peekable();
    while let Some((byte, c)) = chars.next() {
        if c == '"' || c == '\'' {
            quote = if quote == Some(c) {
                None
            } else if quote.is_none() {
                Some(c)
            } else {
                quote
            };
        } else if quote.is_none() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ if depth == 0 && source[byte..].starts_with(crate::ASSIGNMENT_OPERATOR) => {
                    return Some(byte);
                }
                '<' if depth == 0 && chars.peek().is_some_and(|(_, next)| *next == '-') => {
                    return Some(byte);
                }
                _ => {}
            }
        }
    }
    None
}

fn parse_target(source: &str, line: usize, raw_line: &str) -> Result<Target, Diagnostic> {
    let expression = parse_expression(source.trim(), line, raw_line)?;
    expression_target(&expression)
        .map_err(|_| diag_at(line, raw_line, source.trim(), "invalid assignment target"))
}

fn call_parts(
    source: &str,
    line: usize,
    raw_line: &str,
) -> Result<(String, Vec<Expr>), Diagnostic> {
    let open = source
        .find('(')
        .ok_or_else(|| diag_at(line, raw_line, source, "CALL requires parentheses"))?;
    let close = source
        .rfind(')')
        .ok_or_else(|| diag_at(line, raw_line, &source[open..], "expected `)`"))?;
    if !source[close + 1..].trim().is_empty() {
        return Err(diag_at(
            line,
            raw_line,
            source[close + 1..].trim_start(),
            "unexpected text after call",
        ));
    }
    let name = source[..open].trim();
    if !valid_identifier(name) {
        return Err(diag_at(line, raw_line, name, "invalid routine name"));
    }
    let args = split_commas(&source[open + 1..close])
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| parse_expression(s.trim(), line, raw_line))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((normalize(name), args))
}

/// Returns whether the named output command ends a line.
pub fn editor_output_line_break(name: &str) -> Option<bool> {
    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    (statement_head(name, true) == Some(StatementHead::Output)).then_some(true)
}
