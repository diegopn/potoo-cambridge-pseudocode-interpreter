mod declarations;
mod statements;

use std::collections::HashMap;

use super::super::model::*;
use super::super::normalize;
use super::super::runtime::{assign_target_type, expression_target};
use super::expressions::ExprParser;
use super::{diag, eq};
pub(super) struct Parser<'source> {
    pub(super) lines: Vec<(usize, &'source str)>,
    pub(super) at: usize,
    pub(super) routine_body_depth: usize,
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
        lines,
        at: 0,
        routine_body_depth: 0,
        variables: HashMap::new(),
        constants: HashMap::new(),
        types: HashMap::new(),
        routines: HashMap::new(),
        classes: HashMap::new(),
    };
    let mut body = Vec::new();
    while parser.at < parser.lines.len() {
        let (line, text) = parser.lines[parser.at];
        if starts_with_ascii_case(&text, "DECLARE ") {
            parser.at += 1;
            parser.declare(&text[8..], line).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "TYPE ") {
            parser.type_definition(line, &text).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "CLASS ") {
            parser.class_definition(line, &text).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "DEFINE ") {
            parser.define(&text[7..], line).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "CONSTANT ") {
            parser.at += 1;
            parser.constant(&text[9..], line).map_err(|e| vec![e])?;
        } else if starts_with_ascii_case(&text, "PROCEDURE ")
            || starts_with_ascii_case(&text, "FUNCTION ")
        {
            let routine = parser.routine(line, &text).map_err(|e| vec![e])?;
            let key = normalize(&routine.name);
            if parser.routines.insert(key.clone(), routine).is_some() {
                return Err(vec![diag(
                    line,
                    1,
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

fn strip_comment(source: &str) -> &str {
    let bytes = source.as_bytes();
    let mut quote = None;
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            if quote == Some(bytes[i]) && bytes.get(i + 1) == Some(&bytes[i]) {
                i += 2;
                continue;
            }
            quote = if quote == Some(bytes[i]) {
                None
            } else if quote.is_none() {
                Some(bytes[i])
            } else {
                quote
            };
        } else if quote.is_none() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            return &source[..i];
        }
        i += 1;
    }
    source
}

fn starts_with_ascii_case(source: &str, prefix: &str) -> bool {
    source
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn find_ascii_case(source: &str, needle: &str) -> Option<usize> {
    source.char_indices().find_map(|(byte, _)| {
        source
            .get(byte..)?
            .get(..needle.len())
            .filter(|candidate| candidate.eq_ignore_ascii_case(needle))
            .map(|_| byte)
    })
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

fn parse_declaration(
    source: &str,
    line: usize,
    types: &HashMap<String, Value>,
) -> Result<(String, Value), Diagnostic> {
    let Some((name, type_text)) = source.split_once(':') else {
        return Err(diag(line, 9, "expected `name : type`"));
    };
    let name = name.trim();
    if !valid_identifier(name) {
        return Err(diag(line, 9, "invalid identifier"));
    }
    let value = default_value(type_text.trim(), types).ok_or_else(|| {
        diag(
            line,
            9,
            format!("unsupported data type `{}`", type_text.trim()),
        )
    })?;
    Ok((normalize(name), value))
}

fn parse_constant_declaration(source: &str, line: usize) -> Result<(String, Value), Diagnostic> {
    let Some((name, literal)) = source.split_once('=') else {
        return Err(diag(line, 10, "expected `CONSTANT name = literal`"));
    };
    let name = name.trim();
    if !valid_identifier(name) {
        return Err(diag(line, 10, "invalid constant identifier"));
    }
    let expression = ExprParser::parse(literal.trim(), line)?;
    let value = match expression {
        Expr::Integer(n) => Value::Integer(n),
        Expr::Real(n) => Value::Real(n),
        Expr::Character(c) => Value::Character(c),
        Expr::String(s) => Value::String(s),
        Expr::Boolean(b) => Value::Boolean(b),
        Expr::Date(date) => Value::Date(Some(date)),
        _ => return Err(diag(line, 10, "constants must use a literal value")),
    };
    Ok((normalize(name), value))
}

pub(in crate::implementation) fn default_value(
    type_text: &str,
    types: &HashMap<String, Value>,
) -> Option<Value> {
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
        return Some(value.clone());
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
    let element = default_value(of.trim(), types)?;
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
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn split_commas(source: &str) -> Vec<&str> {
    if !source.contains(',') {
        return vec![source];
    }
    let mut result = Vec::new();
    let (mut start, mut depth, mut quote) = (0, 0_i32, None);
    let mut chars = source.char_indices().peekable();
    while let Some((byte, c)) = chars.next() {
        if c == '"' || c == '\'' {
            if quote == Some(c) && chars.peek().is_some_and(|(_, next)| *next == c) {
                chars.next();
                continue;
            }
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
                ',' if depth == 0 => {
                    result.push(&source[start..byte]);
                    start = byte + 1;
                }
                _ => {}
            }
        }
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
    let mut quote = None;
    let mut chars = source.char_indices().peekable();
    while let Some((byte, character)) = chars.next() {
        if matches!(character, '"' | '\'' | 'ꞌ') {
            if quote == Some(character) && chars.peek().is_some_and(|(_, next)| *next == character)
            {
                chars.next();
                continue;
            }
            quote = if quote == Some(character) {
                None
            } else if quote.is_none() {
                Some(character)
            } else {
                quote
            };
        } else if quote.is_none() && starts_with_word(source, byte, word) {
            return Some(byte + 1);
        }
    }
    None
}

fn starts_with_word(source: &str, byte: usize, word: &str) -> bool {
    let Some(rest) = source.get(byte..) else {
        return false;
    };
    if !rest.starts_with(' ') {
        return false;
    }
    let word_end = 1 + word.len();
    rest.get(1..word_end)
        .is_some_and(|candidate| candidate.eq_ignore_ascii_case(word))
        && rest.as_bytes().get(word_end) == Some(&b' ')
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
                '←' if depth == 0 => return Some(byte),
                '<' if depth == 0 && chars.peek().is_some_and(|(_, next)| *next == '-') => {
                    return Some(byte);
                }
                _ => {}
            }
        }
    }
    None
}

fn parse_target(source: &str, line: usize) -> Result<Target, Diagnostic> {
    let expression = ExprParser::parse(source.trim(), line)?;
    expression_target(&expression).map_err(|_| diag(line, 1, "invalid assignment target"))
}

fn call_parts(source: &str, line: usize) -> Result<(String, Vec<Expr>), Diagnostic> {
    let open = source
        .find('(')
        .ok_or_else(|| diag(line, 1, "CALL requires parentheses"))?;
    let close = source
        .rfind(')')
        .ok_or_else(|| diag(line, open + 1, "expected `)`"))?;
    if !source[close + 1..].trim().is_empty() {
        return Err(diag(line, close + 2, "unexpected text after call"));
    }
    let name = source[..open].trim();
    if !valid_identifier(name) {
        return Err(diag(line, 1, "invalid routine name"));
    }
    let args = split_commas(&source[open + 1..close])
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| ExprParser::parse(s.trim(), line))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((normalize(name), args))
}
