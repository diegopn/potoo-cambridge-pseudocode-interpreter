use super::{
    model::{Tk, Token},
    syntax,
};
use crate::COMPLETION_KEYWORDS;
use std::ops::Range;

/// A token highlighted by the editor, in Unicode character offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorToken {
    pub range: Range<usize>,
    pub kind: EditorTokenKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorTokenKind {
    Keyword,
    Identifier,
    Number,
}

/// Returns keywords and numbers from the native lexer. An invalid token does
/// not hide later lines. Cancellation returns `None`.
pub fn editor_tokens(source: &str, cancelled: &dyn Fn() -> bool) -> Option<Vec<EditorToken>> {
    let mut result = Vec::new();
    let mut base = 0;
    for raw in source.split_inclusive('\n') {
        if cancelled() {
            return None;
        }
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let mut code_end = line.len();
        if !syntax::visit_line_regions(line, cancelled, |range, literal, _| {
            if !literal {
                code_end = range.start;
            }
        }) {
            return None;
        }
        let line = &line[..code_end];
        let mut byte_base = 0;
        let mut char_base = base;
        while byte_base < line.len() {
            if cancelled() {
                return None;
            }
            let rest = &line[byte_base..];
            let (chunk, tokens, skip) = match syntax::lex_for_editor(rest, 1, cancelled) {
                Ok(tokens) => (rest, tokens, 0),
                Err(error) => {
                    if cancelled() {
                        return None;
                    }
                    let start = rest
                        .char_indices()
                        .nth(error.span.column.checked_sub(1)?)?
                        .0;
                    let chunk = &rest[..start];
                    let tokens = syntax::lex_for_editor(chunk, 1, cancelled).ok()?;
                    let character = rest[start..].chars().next()?;
                    // A malformed literal consumes the remainder of its line.
                    let skip = if matches!(character, '"' | '\'' | 'ꞌ') {
                        rest.len() - start
                    } else {
                        character.len_utf8()
                    };
                    (chunk, tokens, skip)
                }
            };
            append_tokens(chunk, &tokens, char_base, cancelled, &mut result)?;
            let consumed = chunk.len().checked_add(skip)?;
            if consumed == 0 {
                break;
            }
            char_base += rest[..consumed].chars().count();
            byte_base += consumed;
        }
        base += raw.chars().count();
    }
    (!cancelled()).then_some(result)
}

fn append_tokens(
    source: &str,
    tokens: &[Token],
    base: usize,
    cancelled: &dyn Fn() -> bool,
    result: &mut Vec<EditorToken>,
) -> Option<()> {
    let mut characters = source.char_indices();
    let (mut character, mut byte) = (0, 0);
    for token in tokens {
        if cancelled() {
            return None;
        }
        let start = token.column.checked_sub(1)?;
        while character < start {
            let (offset, current) = characters.next()?;
            byte = offset + current.len_utf8();
            character += 1;
            if character % 4096 == 0 && cancelled() {
                return None;
            }
        }
        let (kind, length) = match &token.kind {
            Tk::Name(word) => (
                if COMPLETION_KEYWORDS
                    .iter()
                    .any(|keyword| word.eq_ignore_ascii_case(keyword))
                {
                    EditorTokenKind::Keyword
                } else {
                    EditorTokenKind::Identifier
                },
                word.chars().count(),
            ),
            Tk::Integer(_) | Tk::Real(_) => (
                EditorTokenKind::Number,
                source[byte..]
                    .bytes()
                    .take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
                    .count(),
            ),
            _ => continue,
        };
        result.push(EditorToken {
            range: base + start..base + start + length,
            kind,
        });
    }
    Some(())
}
