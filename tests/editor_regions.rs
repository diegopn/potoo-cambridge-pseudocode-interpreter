use potoo_cambridge_pseudocode_interpreter::{SourceRegionKind, editor_regions};

#[test]
fn regions_preserve_unicode_and_unfinished_delimiters() {
    let source = "ação \"x \\\" y\" // nota\n'it''s' ꞌaꞌ \"aberto\ncontinua";
    let regions = editor_regions(source, &|| false).unwrap();
    let characters = source.chars().collect::<Vec<_>>();
    let actual = regions
        .iter()
        .map(|region| {
            (
                region.kind,
                characters[region.range.clone()].iter().collect::<String>(),
                region.closed,
            )
        })
        .collect::<Vec<_>>();
    let expected = vec![
        (SourceRegionKind::Literal, "\"x \\\" y\"".to_owned(), true),
        (SourceRegionKind::Comment, "// nota".to_owned(), false),
        (SourceRegionKind::Literal, "'it''s'".to_owned(), true),
        (SourceRegionKind::Literal, "ꞌaꞌ".to_owned(), true),
        (SourceRegionKind::Literal, "\"aberto".to_owned(), false),
    ];
    assert_eq!(actual, expected);
}

#[test]
fn regions_can_be_cancelled_during_a_long_line() {
    use std::cell::Cell;
    let count = Cell::new(0);
    let source = "x".repeat(20_000);
    assert!(
        editor_regions(&source, &|| {
            count.set(count.get() + 1);
            count.get() >= 2
        })
        .is_none()
    );
    assert!(editor_regions("", &|| true).is_none());
}
