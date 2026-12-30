use potoo_cambridge_pseudocode_interpreter::constant_conditions;

#[test]
fn reports_only_direct_boolean_decisions_at_literal_columns() {
    let source = "  IF (TRUE) THEN\nIF false THEN // comment\nIF TRUE AND FALSE THEN\nOUTPUT \"IF TRUE THEN\"\nIF unknown THEN";
    let facts = constant_conditions(source);
    assert_eq!(facts.len(), 2);
    assert_eq!(
        (facts[0].value, facts[0].line, facts[0].column),
        (true, 1, 7)
    );
    assert_eq!(
        (facts[1].value, facts[1].line, facts[1].column),
        (false, 2, 4)
    );
}
