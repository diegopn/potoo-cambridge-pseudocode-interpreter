use potoo_cambridge_pseudocode_interpreter::{
    EditorConstruct as C, editor_identifiers, inspect_line,
};

#[test]
fn declarations_and_parameter_modes_use_the_native_header_parser() {
    let field = inspect_line("PRIVATE DECLARE value : INTEGER // note").unwrap();
    assert_eq!(field.construct, C::Declaration);
    assert_eq!(field.variables[0].name, "value");
    assert_eq!(field.variables[0].type_name, "INTEGER");
    let routine =
        inspect_line("PROCEDURE Change(BYREF Amount : INTEGER, BYVAL Label : STRING)").unwrap();
    assert_eq!(routine.construct, C::Procedure);
    assert_eq!(routine.name.as_deref(), Some("Change"));
    assert!(routine.parameters[0].by_reference);
    assert!(!routine.parameters[1].by_reference);
    assert_eq!(routine.parameters[1].type_name, "STRING");
    let function = inspect_line("FUNCTION F(x : INTEGER) RETURNS REAL").unwrap();
    assert_eq!(function.return_type.as_deref(), Some("REAL"));
}

#[test]
fn incomplete_lines_keep_recognized_symbols_and_constructs() {
    let source = "DECLARE Alpha : INTEGER\nOUTPUT \"unfinished\nPROCEDURE Change(BYREF Amount : INTEGER,\nIF x\nBeta <-\nDECLARE Gamma :\n";
    assert_eq!(
        editor_identifiers(source),
        ["Alpha", "Change", "Beta", "Gamma"]
    );
    assert_eq!(inspect_line("IF x").unwrap().construct, C::Decision);
    let routine = inspect_line("PROCEDURE Change(BYREF Amount : INTEGER,").unwrap();
    assert_eq!(routine.parameters[0].name, "Amount");
    assert!(routine.parameters[0].by_reference);
    assert_eq!(
        inspect_line("DECLARE Gamma :").unwrap().variables[0].type_name,
        ""
    );
}

#[test]
fn comments_and_literals_do_not_create_assignment_symbols() {
    assert!(inspect_line("// DECLARE falseName : INTEGER").is_none());
    assert!(inspect_line("\"a <- b\"").is_none());
    assert_eq!(
        inspect_line("value <- \"// x\"")
            .unwrap()
            .identifier
            .as_deref(),
        Some("value")
    );
    for (line, kind) in [
        ("OUTPUT 1", C::Output),
        ("INPUT x", C::Input),
        ("WHILE TRUE DO", C::Loop),
        ("CASE OF x", C::Decision),
        ("OPENFILE \"x\" FOR READ", C::Other),
        ("RETURN 1", C::Return),
    ] {
        assert_eq!(inspect_line(line).unwrap().construct, kind, "{line}");
    }
}

#[test]
fn line_analysis_includes_native_call_information() {
    let line = inspect_line("CALL Sum(1, f(2, 3))").unwrap();
    let call = line.call.unwrap();
    assert_eq!(call.member, "Sum");
    assert_eq!(call.arguments, ["1", "f(2, 3)"]);
    assert_eq!(inspect_line("OUTPUT 1").unwrap().call, None);
    let input = inspect_line("INPUT marks[index]").unwrap().call.unwrap();
    assert_eq!(input.arguments, ["marks[index]"]);
}
