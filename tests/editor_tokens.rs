use potoo_cambridge_pseudocode_interpreter::{EditorTokenKind as Kind, editor_tokens};

fn tokens(source: &str) -> Vec<(String, Kind)> {
    let chars = source.chars().collect::<Vec<_>>();
    editor_tokens(source, &|| false)
        .unwrap()
        .into_iter()
        .map(|token| (chars[token.range].iter().collect(), token.kind))
        .collect()
}

#[test]
fn uses_native_lexing_and_unicode_offsets() {
    assert_eq!(
        tokens("éclair IF x < 12.5 THEN // 99\nOUTPUT \"IF 4\"\n@ RETURN 7"),
        vec![
            ("éclair".into(), Kind::Identifier),
            ("IF".into(), Kind::Keyword),
            ("x".into(), Kind::Identifier),
            ("12.5".into(), Kind::Number),
            ("THEN".into(), Kind::Keyword),
            ("OUTPUT".into(), Kind::Keyword),
            ("RETURN".into(), Kind::Keyword),
            ("7".into(), Kind::Number),
        ]
    );
    assert!(
        tokens("IF x = 01/02/2020 THEN")
            .iter()
            .all(|(_, kind)| *kind != Kind::Number)
    );
}

#[test]
fn cancellation_interrupts_even_long_tokens() {
    let calls = std::cell::Cell::new(0);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() > 5
    };
    assert!(editor_tokens(&"a".repeat(100_000), &cancelled).is_none());
}

#[test]
fn skips_long_unicode_strings_and_keeps_character_literals_validated() {
    let source = format!("OUTPUT \"{}\" IF x < 2", "é🧮".repeat(250_000));
    assert_eq!(
        tokens(&source),
        vec![
            ("OUTPUT".into(), Kind::Keyword),
            ("IF".into(), Kind::Keyword),
            ("x".into(), Kind::Identifier),
            ("2".into(), Kind::Number),
        ]
    );
    assert_eq!(
        tokens("OUTPUT 'é' IF 2").last(),
        Some(&("2".into(), Kind::Number))
    );
}
