use super::super::model::{CalendarDate, Diagnostic, Tk, Token};
use super::diag;

fn scan_date_literal(
    source: &str,
    start: usize,
    line: usize,
    column: usize,
) -> Result<Option<(CalendarDate, usize)>, Diagnostic> {
    let bytes = source.as_bytes();
    if start + 10 > bytes.len()
        || !bytes[start..start + 2].iter().all(u8::is_ascii_digit)
        || bytes[start + 2] != b'/'
        || !bytes[start + 3..start + 5].iter().all(u8::is_ascii_digit)
        || bytes[start + 5] != b'/'
        || !bytes[start + 6..start + 10].iter().all(u8::is_ascii_digit)
        || bytes.get(start + 10).is_some_and(u8::is_ascii_digit)
    {
        return Ok(None);
    }
    let day = source[start..start + 2]
        .parse::<u8>()
        .expect("fixed-width date digits are numeric");
    let month = source[start + 3..start + 5]
        .parse::<u8>()
        .expect("fixed-width date digits are numeric");
    let year = source[start + 6..start + 10]
        .parse::<u16>()
        .expect("fixed-width date digits are numeric");
    CalendarDate::new(day, month, year)
        .map(|date| Some((date, start + 10)))
        .ok_or_else(|| {
            diag(
                line,
                column,
                "invalid calendar date; expected a valid dd/mm/yyyy value",
            )
        })
}

pub(in crate::implementation) fn parse_date_text(source: &str) -> Option<CalendarDate> {
    let (date, end) = scan_date_literal(source, 0, 0, 1).ok().flatten()?;
    (end == source.len()).then_some(date)
}

/// Scans a quoted token using the lexer’s escape and doubled-delimiter rules.
/// The returned offset is a byte offset. An unfinished token ends at EOF.
pub(super) fn scan_quoted(
    source: &str,
    start: usize,
    cancelled: &dyn Fn() -> bool,
    mut emit: impl FnMut(char),
) -> Option<(usize, bool)> {
    let quote = source.get(start..)?.chars().next()?;
    let mut at = start + quote.len_utf8();
    let mut next_check = at;
    while at < source.len() {
        if at >= next_check {
            if cancelled() {
                return None;
            }
            next_check = at.saturating_add(4096);
        }
        let character = source[at..].chars().next()?;
        at += character.len_utf8();
        if character == quote {
            if source[at..].starts_with(quote) {
                at += quote.len_utf8();
                emit(quote);
            } else {
                return Some((at, true));
            }
        } else if quote == '"' && character == '\\' {
            let Some(escaped) = source[at..].chars().next() else {
                break;
            };
            at += escaped.len_utf8();
            emit(match escaped {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
        } else {
            emit(character);
        }
    }
    Some((at, false))
}

pub(super) fn lex(source: &str, line: usize) -> Result<Vec<Token>, Diagnostic> {
    lex_with_options(source, line, &|| false, true)
}

pub(in crate::implementation) fn lex_for_editor(
    source: &str,
    line: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Token>, Diagnostic> {
    lex_with_options(source, line, cancelled, false)
}

fn lex_with_options(
    source: &str,
    line: usize,
    cancelled: &dyn Fn() -> bool,
    capture_strings: bool,
) -> Result<Vec<Token>, Diagnostic> {
    let mut at = 0;
    let mut column = 1;
    let mut tokens = Vec::new();
    while at < source.len() {
        if cancelled() {
            return Err(diag(line, column, "analysis cancelled"));
        }
        let c = source[at..]
            .chars()
            .next()
            .expect("byte offset must point to a character boundary");
        let token_column = column;
        if c.is_whitespace() {
            at += c.len_utf8();
            column += 1;
            continue;
        }
        if c == '"' || c == '\'' || c == 'ꞌ' {
            let quote = c;
            let (end, closed) = scan_quoted(source, at, cancelled, |_| {})
                .ok_or_else(|| diag(line, token_column, "analysis cancelled"))?;
            if !closed {
                return Err(diag(line, token_column, "unterminated literal"));
            }
            let content = &source[at + quote.len_utf8()..end - quote.len_utf8()];
            let value = if !capture_strings && quote == '"' {
                String::new()
            } else if content.contains(quote) || (quote == '"' && content.contains('\\')) {
                let mut value = String::with_capacity(content.len());
                scan_quoted(source, at, cancelled, |character| value.push(character))
                    .ok_or_else(|| diag(line, token_column, "analysis cancelled"))?;
                value
            } else {
                content.to_owned()
            };
            column += source[at..end].chars().count();
            at = end;
            if quote == '\'' || quote == 'ꞌ' {
                let mut chars = value.chars();
                let Some(character) = chars.next() else {
                    return Err(diag(line, token_column, "empty character literal"));
                };
                if chars.next().is_some() {
                    return Err(diag(
                        line,
                        token_column,
                        "character literal must contain one character",
                    ));
                }
                tokens.push(Token {
                    kind: Tk::Character(character),
                    column: token_column,
                });
            } else {
                tokens.push(Token {
                    kind: Tk::String(value),
                    column: token_column,
                });
            }
            continue;
        }
        if c.is_ascii_digit() {
            if let Some((date, end)) = scan_date_literal(source, at, line, token_column)? {
                tokens.push(Token {
                    kind: Tk::Date(date),
                    column: token_column,
                });
                column += end - at;
                at = end;
                continue;
            }
            let start = at;
            let mut decimal_points = 0;
            while at < source.len() {
                if (at - start) % 4096 == 0 && cancelled() {
                    return Err(diag(line, token_column, "analysis cancelled"));
                }
                let byte = source.as_bytes()[at];
                if !byte.is_ascii_digit() && byte != b'.' {
                    break;
                }
                if byte == b'.' {
                    decimal_points += 1;
                }
                at += 1;
                column += 1;
            }
            let raw = &source[start..at];
            if decimal_points > 1 || raw.starts_with('.') || raw.ends_with('.') {
                return Err(diag(
                    line,
                    token_column,
                    "real literals need digits on both sides of the decimal point",
                ));
            }
            let kind = if raw.contains('.') {
                Tk::Real(
                    raw.parse()
                        .map_err(|_| diag(line, token_column, "invalid real literal"))?,
                )
            } else {
                Tk::Integer(
                    raw.parse()
                        .map_err(|_| diag(line, token_column, "integer literal out of range"))?,
                )
            };
            tokens.push(Token {
                kind,
                column: token_column,
            });
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let start = at;
            while at < source.len() {
                if (at - start) % 4096 == 0 && cancelled() {
                    return Err(diag(line, token_column, "analysis cancelled"));
                }
                let character = source[at..]
                    .chars()
                    .next()
                    .expect("byte offset must point to a character boundary");
                if !character.is_alphanumeric() && character != '_' {
                    break;
                }
                at += character.len_utf8();
                column += 1;
            }
            tokens.push(Token {
                kind: Tk::Name(source[start..at].to_owned()),
                column: token_column,
            });
            continue;
        }
        let kind = match c {
            '(' => Some(Tk::LParen),
            ')' => Some(Tk::RParen),
            '[' => Some(Tk::LBracket),
            ']' => Some(Tk::RBracket),
            '.' => Some(Tk::Dot),
            ',' => Some(Tk::Comma),
            ':' => Some(Tk::Colon),
            '+' => Some(Tk::Plus),
            '-' => Some(Tk::Minus),
            '*' => Some(Tk::Star),
            '^' => Some(Tk::Caret),
            '/' => Some(Tk::Slash),
            '&' => Some(Tk::Ampersand),
            '=' => Some(Tk::Eq),
            '<' => Some(Tk::Lt),
            '>' => Some(Tk::Gt),
            '←' => Some(Tk::Arrow),
            _ => None,
        };
        if let Some(mut kind) = kind {
            at += c.len_utf8();
            column += 1;
            let next = source.get(at..).and_then(|tail| tail.chars().next());
            let pair = match (c, next) {
                ('<', Some('=')) => Some(Tk::Le),
                ('>', Some('=')) => Some(Tk::Ge),
                ('<', Some('>')) => Some(Tk::Ne),
                ('=', Some('=')) => Some(Tk::Eq),
                ('<', Some('-')) => Some(Tk::Arrow),
                _ => None,
            };
            if let Some(paired) = pair {
                kind = paired;
                at += next
                    .expect("paired operator has a following character")
                    .len_utf8();
                column += 1;
            }
            tokens.push(Token {
                kind,
                column: token_column,
            });
            continue;
        }
        return Err(diag(
            line,
            token_column,
            format!("unsupported character `{c}`"),
        ));
    }
    tokens.push(Token {
        kind: Tk::Eof,
        column,
    });
    Ok(tokens)
}
