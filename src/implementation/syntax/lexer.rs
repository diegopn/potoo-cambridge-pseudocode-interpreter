fn scan_date_literal(
    chars: &[char],
    start: usize,
    line: usize,
    column: usize,
) -> Result<Option<(CalendarDate, usize)>, Diagnostic> {
    if start + 10 > chars.len()
        || chars[start..start + 2].iter().any(|c| !c.is_ascii_digit())
        || chars[start + 2] != '/'
        || chars[start + 3..start + 5]
            .iter()
            .any(|c| !c.is_ascii_digit())
        || chars[start + 5] != '/'
        || chars[start + 6..start + 10]
            .iter()
            .any(|c| !c.is_ascii_digit())
        || chars.get(start + 10).is_some_and(char::is_ascii_digit)
    {
        return Ok(None);
    }
    let number = |range: std::ops::Range<usize>| -> u16 {
        chars[range]
            .iter()
            .collect::<String>()
            .parse()
            .expect("fixed-width date digits are numeric")
    };
    let day = number(start..start + 2) as u8;
    let month = number(start + 3..start + 5) as u8;
    let year = number(start + 6..start + 10);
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

fn parse_date_text(source: &str) -> Option<CalendarDate> {
    let chars = source.chars().collect::<Vec<_>>();
    let (date, end) = scan_date_literal(&chars, 0, 0, 1).ok().flatten()?;
    (end == chars.len()).then_some(date)
}

fn lex(source: &str, line: usize) -> Result<Vec<Token>, Diagnostic> {
    let chars: Vec<char> = source.chars().collect();
    let mut at = 0;
    let mut tokens = Vec::new();
    while at < chars.len() {
        let c = chars[at];
        let column = at + 1;
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        if c == '"' || c == '\'' || c == 'ꞌ' {
            let quote = c;
            at += 1;
            let mut value = String::new();
            let mut closed = false;
            while at < chars.len() {
                if chars[at] == quote {
                    if chars.get(at + 1) == Some(&quote) {
                        value.push(quote);
                        at += 2;
                        continue;
                    }
                    at += 1;
                    closed = true;
                    break;
                }
                if quote == '"' && chars[at] == '\\' {
                    at += 1;
                    let Some(next) = chars.get(at).copied() else {
                        break;
                    };
                    value.push(match next {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        other => other,
                    });
                    at += 1;
                } else {
                    value.push(chars[at]);
                    at += 1;
                }
            }
            if !closed {
                return Err(diag(line, column, "unterminated literal"));
            }
            if quote == '\'' {
                let mut chars = value.chars();
                let Some(character) = chars.next() else {
                    return Err(diag(line, column, "empty character literal"));
                };
                if chars.next().is_some() {
                    return Err(diag(
                        line,
                        column,
                        "character literal must contain one character",
                    ));
                }
                tokens.push(Token {
                    kind: Tk::Character(character),
                    column,
                });
            } else {
                tokens.push(Token {
                    kind: Tk::String(value),
                    column,
                });
            }
            continue;
        }
        if c.is_ascii_digit() {
            if let Some((date, end)) = scan_date_literal(&chars, at, line, column)? {
                tokens.push(Token {
                    kind: Tk::Date(date),
                    column,
                });
                at = end;
                continue;
            }
            let start = at;
            at += 1;
            let mut decimal_points = 0;
            while at < chars.len() && (chars[at].is_ascii_digit() || chars[at] == '.') {
                if chars[at] == '.' {
                    decimal_points += 1;
                }
                at += 1;
            }
            let raw: String = chars[start..at].iter().collect();
            if decimal_points > 1 || raw.starts_with('.') || raw.ends_with('.') {
                return Err(diag(
                    line,
                    column,
                    "real literals need digits on both sides of the decimal point",
                ));
            }
            let kind = if raw.contains('.') {
                Tk::Real(
                    raw.parse()
                        .map_err(|_| diag(line, column, "invalid real literal"))?,
                )
            } else {
                Tk::Integer(
                    raw.parse()
                        .map_err(|_| diag(line, column, "integer literal out of range"))?,
                )
            };
            tokens.push(Token { kind, column });
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let start = at;
            at += 1;
            while at < chars.len() && (chars[at].is_alphanumeric() || chars[at] == '_') {
                at += 1;
            }
            tokens.push(Token {
                kind: Tk::Name(chars[start..at].iter().collect()),
                column,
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
            at += 1;
            let next = chars.get(at).copied();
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
                at += 1;
            }
            tokens.push(Token { kind, column });
            continue;
        }
        return Err(diag(line, column, format!("unsupported character `{c}`")));
    }
    tokens.push(Token {
        kind: Tk::Eof,
        column: source.chars().count() + 1,
    });
    Ok(tokens)
}
