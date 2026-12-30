use potoo_cambridge_pseudocode_interpreter::{EditorConstruct, inspect_call, inspect_line};

#[test]
fn calls_preserve_nested_and_quoted_arguments() {
    let call =
        inspect_call(r#"CALL Sum(a, f(1, 2), values[1, 2], "a, \"b\"") // ignored"#).unwrap();
    assert_eq!(call.member, "Sum");
    assert_eq!(
        call.arguments,
        ["a", "f(1, 2)", "values[1, 2]", r#""a, \"b\"""#]
    );
    assert_eq!(call.receiver, None);
    let call = inspect_call("student.Display(x, 2)").unwrap();
    assert_eq!(call.receiver.as_deref(), Some("student"));
    assert_eq!(call.member, "Display");
    assert_eq!(call.arguments, ["x", "2"]);
    assert_eq!(
        inspect_line("student.Display(x)").unwrap().construct,
        EditorConstruct::MethodCall
    );
}

#[test]
fn input_and_incomplete_calls_remain_available() {
    assert_eq!(
        inspect_call("INPUT marks[index]").unwrap().arguments,
        ["marks[index]"]
    );
    assert_eq!(
        inspect_call("CALL Show(ação, nested(1, 2),")
            .unwrap()
            .arguments,
        ["ação", "nested(1, 2)"]
    );
    assert!(inspect_call("DECLARE x : INTEGER").is_none());
}
