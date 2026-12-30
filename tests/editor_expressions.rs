use potoo_cambridge_pseudocode_interpreter::editor_expression;

#[test]
fn expressions_and_targets_use_native_syntax() {
    let source = "  OUTPUT \"THEN, café\", f(1, 2) // comment\n  IF name = \"THEN\" THEN\n  INPUT marks[index + 1]\n  marks[index] ← 2 + 3\n  RETURN result";
    for (line, text, target) in [
        (1, Some("\"THEN, café\", f(1, 2)"), None),
        (2, Some("name = \"THEN\""), None),
        (3, None, Some("marks[index + 1]")),
        (4, Some("2 + 3"), Some("marks[index]")),
        (5, Some("result"), None),
    ] {
        let expression = editor_expression(source, line, 3).unwrap();
        assert_eq!(
            (expression.text.as_deref(), expression.target.as_deref()),
            (text, target)
        );
    }
}

#[test]
fn loop_headers_and_invalid_positions() {
    assert_eq!(
        editor_expression("WHILE x < 3 DO", 1, 1)
            .unwrap()
            .text
            .as_deref(),
        Some("x < 3")
    );
    assert_eq!(
        editor_expression("FOR i ← 1 TO 5 STEP 2", 1, 1)
            .unwrap()
            .text
            .as_deref(),
        Some("i ← 1 TO 5 STEP 2")
    );
    assert_eq!(
        editor_expression("CASE OF x", 1, 1)
            .unwrap()
            .text
            .as_deref(),
        Some("x")
    );
    assert!(editor_expression("OUTPUT \"unfinished", 1, 1).is_none());
    assert!(editor_expression("value <-", 1, 1).is_none());
    assert!(editor_expression("value <- 1", 1, 2).is_none());
    assert!(editor_expression("value <- 1", 0, 1).is_none());
}

#[test]
fn integer_ranges_use_bytes_and_skip_strings_reals_and_dates() {
    let expression = editor_expression(
        "IF \"café 7\" = 01/02/2020 OR x < 1.5 OR x < (-12) THEN",
        1,
        1,
    )
    .unwrap();
    let text = expression.text.unwrap();
    assert_eq!(&text[expression.integer_range.unwrap()], "12");
    assert!(
        editor_expression("IF x = 01/02/2020 THEN", 1, 1)
            .unwrap()
            .integer_range
            .is_none()
    );
}
