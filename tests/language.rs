use potoo_cambridge_pseudocode_interpreter::{Edition, Host, Interpreter, Value, check, parse};

struct QuietHost;

impl Host for QuietHost {
    fn input(&mut self) -> Result<String, String> {
        Err("unexpected input".into())
    }

    fn output(&mut self, _text: &str) -> Result<(), String> {
        Ok(())
    }

    fn random(&mut self, _upper_exclusive: f64) -> Result<f64, String> {
        Ok(0.0)
    }
}

#[test]
fn public_api_parses_for_loop_in_both_documented_editions() {
    let source = "DECLARE total : INTEGER\nDECLARE counter : INTEGER\ntotal <- 0\nFOR counter <- 1 TO 3\n  total <- total + counter\nNEXT counter\nOUTPUT total";
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).expect("reference FOR program should parse");
        check(&program).expect("reference FOR program should pass checking");
    }
}

#[test]
fn case_insensitive_identifiers_and_byref_assignment_preserve_caller_values() {
    let source = "DECLARE Total : INTEGER\nPROCEDURE Increment(BYREF amount : INTEGER)\n  amount <- amount + 1\nENDPROCEDURE\nTotal <- 1\nCALL Increment(Total)\n";
    let program = parse(source, Edition::Cambridge2026).expect("source should parse");
    check(&program).expect("source should pass semantic checks");
    let execution = Interpreter::new(QuietHost)
        .run(&program)
        .expect("source should run");

    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(2)));
}

#[test]
fn for_loop_then_byref_call_keeps_final_caller_value() {
    let source = "DECLARE total : INTEGER\nDECLARE counter : INTEGER\nPROCEDURE Increment(BYREF amount : INTEGER)\n  amount <- amount + 1\nENDPROCEDURE\ntotal <- 0\nFOR counter <- 1 TO 3\n  total <- total + counter\nNEXT counter\nCALL Increment(total)\nOUTPUT total";
    let program = parse(source, Edition::Cambridge2026).expect("source should parse");
    check(&program).expect("source should pass semantic checks");
    let execution = Interpreter::new(QuietHost)
        .run(&program)
        .expect("source should run");

    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(7)));
}

#[test]
fn method_byref_keeps_resolved_receiver_when_later_argument_replaces_it() {
    let source = "CLASS Counter\n  DECLARE value : INTEGER\n  PROCEDURE Change(BYREF amount : INTEGER, BYVAL delta : INTEGER)\n    amount <- amount + delta\n    value <- value + delta\n  ENDPROCEDURE\nENDCLASS\nDECLARE total : INTEGER\nDECLARE counter : Counter\ntotal <- 6\ncounter <- NEW Counter()\ncounter.value <- 10\nFUNCTION ReplaceCounter() RETURNS INTEGER\n  counter <- NEW Counter()\n  RETURN 2\nENDFUNCTION\ncounter.Change(total, ReplaceCounter())\nOUTPUT total, counter.value";
    let program = parse(source, Edition::Cambridge2026).expect("source should parse");
    check(&program).expect("source should pass semantic checks");
    let execution = Interpreter::new(QuietHost)
        .run(&program)
        .expect("source should run");

    assert_eq!(execution.variables.get("total"), Some(&Value::Integer(8)));
    assert_eq!(
        execution
            .variables
            .get("counter")
            .and_then(|value| match value {
                Value::Object { fields, .. } => fields
                    .iter()
                    .find(|(name, _)| name == "value")
                    .map(|(_, value)| value),
                _ => None,
            }),
        Some(&Value::Integer(12))
    );
}

#[test]
fn free_routine_cannot_read_a_callers_private_field() {
    let source = "CLASS Box\n PRIVATE secret : INTEGER\n PROCEDURE SetSecret()\n  secret <- 9\n ENDPROCEDURE\n PROCEDURE Run()\n  CALL Leak()\n ENDPROCEDURE\nENDCLASS\nDECLARE item : Box\nPROCEDURE Leak()\n OUTPUT item.secret\nENDPROCEDURE\nitem <- NEW Box()\nitem.SetSecret()\nitem.Run()";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    let error = Interpreter::new(QuietHost).run(&program).unwrap_err();
    assert!(error.message.contains("private property"));
}

#[test]
fn recursion_reports_an_error_before_exhausting_small_thread_stacks() {
    const CHILD: &str = "CAMBRIDGE_RECURSION_TEST_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recursion_reports_an_error_before_exhausting_small_thread_stacks",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(
            status.success(),
            "recursive execution terminated the process"
        );
        return;
    }

    struct Continue;
    impl potoo_cambridge_pseudocode_interpreter::Debugger for Continue {
        fn before_statement(
            &mut self,
            _event: &potoo_cambridge_pseudocode_interpreter::DebugEvent,
        ) -> potoo_cambridge_pseudocode_interpreter::DebugAction {
            potoo_cambridge_pseudocode_interpreter::DebugAction::Continue
        }
    }

    let sources = [
        "FUNCTION F(n : INTEGER) RETURNS INTEGER\n IF n = 0 THEN\n  RETURN 0\n ENDIF\n RETURN F(n - 1)\nENDFUNCTION\nOUTPUT F(2048)",
        "PROCEDURE P(n : INTEGER)\n IF n > 0 THEN\n  CALL P(n - 1)\n ENDIF\nENDPROCEDURE\nCALL P(2048)",
        "CLASS Box\n FUNCTION F(n : INTEGER) RETURNS INTEGER\n  IF n = 0 THEN\n   RETURN 0\n  ENDIF\n  RETURN item.F(n - 1)\n ENDFUNCTION\nENDCLASS\nDECLARE item : Box\nitem <- NEW Box()\nOUTPUT item.F(2048)",
    ];
    for source in sources {
        let program = parse(source, Edition::Cambridge2026).unwrap();
        for stack in [
            64 * 1024,
            128 * 1024,
            256 * 1024,
            512 * 1024,
            2 * 1024 * 1024,
        ] {
            for limit in [None, Some(10_000)] {
                for debug in [false, true] {
                    let program = program.clone();
                    std::thread::Builder::new()
                        .stack_size(stack)
                        .spawn(move || {
                            let mut interpreter = Interpreter::new(QuietHost);
                            if let Some(limit) = limit {
                                interpreter = interpreter.with_recursion_limit(limit);
                            }
                            let error = if debug {
                                interpreter.run_debug(&program, &mut Continue)
                            } else {
                                interpreter.run(&program)
                            }
                            .unwrap_err();
                            assert!(
                                error.message.contains("recursion limit")
                                    || error.message.contains("stack limit"),
                                "{error}"
                            );
                            if limit.is_some() && stack == 512 * 1024 {
                                assert!(error.message.contains("stack capacity"), "{error}");
                            }
                        })
                        .unwrap()
                        .join()
                        .unwrap();
                }
            }
        }
    }
}

#[test]
fn configured_recursion_limit_still_controls_shallow_calls() {
    let source = "FUNCTION F(n : INTEGER) RETURNS INTEGER\n IF n = 0 THEN\n  RETURN 0\n ENDIF\n RETURN F(n - 1)\nENDFUNCTION\nOUTPUT F(4)";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    assert!(
        Interpreter::new(QuietHost)
            .with_recursion_limit(5)
            .run(&program)
            .is_ok()
    );
    assert!(
        Interpreter::new(QuietHost)
            .with_recursion_limit(4)
            .run(&program)
            .unwrap_err()
            .message
            .contains("recursion limit")
    );
}

#[test]
fn larger_configured_limit_works_when_stack_space_is_available() {
    let source = "FUNCTION F(n : INTEGER) RETURNS INTEGER\n IF n = 0 THEN\n  RETURN 0\n ENDIF\n RETURN F(n - 1)\nENDFUNCTION\nOUTPUT F(48)";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            Interpreter::new(QuietHost)
                .with_recursion_limit(49)
                .run(&program)
                .unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

struct FileHost;

impl Host for FileHost {
    fn input(&mut self) -> Result<String, String> {
        Err("unexpected input".into())
    }
    fn output(&mut self, _text: &str) -> Result<(), String> {
        Ok(())
    }
    fn random(&mut self, _upper_exclusive: f64) -> Result<f64, String> {
        Ok(0.0)
    }
    fn open_file(
        &mut self,
        _path: &str,
        _mode: potoo_cambridge_pseudocode_interpreter::FileMode,
    ) -> Result<(), String> {
        Ok(())
    }
    fn close_file(&mut self, _path: &str) -> Result<(), String> {
        Ok(())
    }
    fn read_file_line(&mut self, _path: &str) -> Result<Option<String>, String> {
        Ok(Some("line".into()))
    }
    fn read_record(&mut self, _path: &str) -> Result<Value, String> {
        Ok(Value::Record {
            type_name: "pair".into(),
            fields: vec![("number".into(), Value::Integer(7))],
        })
    }
}

#[test]
fn file_reads_resolve_indexed_destinations_once() {
    let source = "TYPE Pair\n DECLARE number : INTEGER\nENDTYPE\nDECLARE strings : ARRAY[1:2] OF STRING\nDECLARE pairs : ARRAY[1:2] OF Pair\nDECLARE i : INTEGER\nFUNCTION F() RETURNS INTEGER\n i <- i + 1\n RETURN i\nENDFUNCTION\nOPENFILE \"text\" FOR READ\nREADFILE \"text\", strings[F()]\nCLOSEFILE \"text\"\nOPENFILE \"records\" FOR RANDOM\nGETRECORD \"records\", pairs[F()]\nCLOSEFILE \"records\"";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    let execution = Interpreter::new(FileHost).run(&program).unwrap();
    assert_eq!(execution.variables.get("i"), Some(&Value::Integer(2)));
    let Some(Value::Array {
        values: strings, ..
    }) = execution.variables.get("strings")
    else {
        panic!("missing string array");
    };
    assert_eq!(strings[0], Value::String("line".into()));
    assert_eq!(strings[1], Value::String(String::new()));
    let Some(Value::Array { values: pairs, .. }) = execution.variables.get("pairs") else {
        panic!("missing record array");
    };
    assert!(matches!(&pairs[1], Value::Record { fields, .. } if fields[0].1 == Value::Integer(7)));
}

#[test]
fn syntax_diagnostics_use_original_unicode_columns() {
    let cases = [
        "    DECLARE §_bad : INTEGER",
        "\tDECLARE value : §UNKNOWN",
        "  CONSTANT value = §1 + 2",
        "  IF TRUE THEN §OUTPUT 1",
        "  WHILE §DO\n  ENDWHILE",
        "  WHILE \"á DO\" = \"á DO\" AND §@ DO\n  ENDWHILE",
        "  OUTPUT \"á🙂\", 1 + §@",
        "  CALL F(1, §@)",
        "  item.Method(1, §@)",
        "  CASE OF 1\n  1: OUTPUT \"á🙂\", 2 + §@\n  ENDCASE",
        "  CASE OF 1\n  1: §UNKNOWN\n  ENDCASE",
        "  PROCEDURE P(a : INTEGER, §_bad : INTEGER)\n  ENDPROCEDURE",
        "  FUNCTION F(a : INTEGER, §BYREF b : INTEGER) RETURNS INTEGER\n  ENDFUNCTION",
        "  TYPE Color = (Red, §_Blue)",
        "  CLASS A\n    PRIVATE value : §UNKNOWN\n  ENDCLASS",
        "  FOR i <- 1 TO 2\n    NEXT §j",
        "  CALL F() §extra",
        "  OUTPUT 1 +§",
    ];
    for marked in cases {
        let (before, after) = marked.split_once('§').unwrap();
        let source = format!("{before}{after}");
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap().chars().count() + 1;
        for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
            let Err(diagnostics) = parse(&source, edition) else {
                panic!("source unexpectedly parsed: {source}");
            };
            assert_eq!(
                (diagnostics[0].span.line, diagnostics[0].span.column),
                (line, column),
                "{source}: {}",
                diagnostics[0]
            );
        }
    }
}

#[test]
fn free_routines_cannot_access_caller_locals_or_parameters() {
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        for outer in [
            "FUNCTION Outer() RETURNS INTEGER\n DECLARE secret : INTEGER\n secret <- 42\n RETURN Inner()\nENDFUNCTION\nOUTPUT Outer()",
            "FUNCTION Outer(secret : INTEGER) RETURNS INTEGER\n RETURN Inner()\nENDFUNCTION\nOUTPUT Outer(42)",
        ] {
            let source =
                format!("FUNCTION Inner() RETURNS INTEGER\n RETURN secret\nENDFUNCTION\n{outer}");
            let program = parse(&source, edition).unwrap();
            check(&program).unwrap();
            let error = Interpreter::new(QuietHost).run(&program).unwrap_err();
            assert!(
                error.message.contains("undefined identifier `secret`"),
                "{error}"
            );
        }
    }
}

#[test]
fn routines_use_globals_when_caller_locals_shadow_them() {
    let source = "DECLARE amount : INTEGER\nDECLARE result : INTEGER\nPROCEDURE Update()\n amount <- amount + 1\nENDPROCEDURE\nPROCEDURE Outer()\n DECLARE amount : INTEGER\n amount <- 40\n CALL Update()\n amount <- amount + 2\n result <- amount\nENDPROCEDURE\namount <- 5\nCALL Outer()";
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let execution = Interpreter::new(QuietHost).run(&program).unwrap();
        assert_eq!(execution.variables.get("amount"), Some(&Value::Integer(6)));
        assert_eq!(execution.variables.get("result"), Some(&Value::Integer(42)));
    }
}

#[test]
fn byref_can_forward_a_caller_local_without_exposing_its_name() {
    let source = "PROCEDURE Increment(BYREF n : INTEGER)\n n <- n + 1\nENDPROCEDURE\nPROCEDURE Forward(BYREF n : INTEGER)\n CALL Increment(n)\nENDPROCEDURE\nDECLARE result : INTEGER\nPROCEDURE Outer()\n DECLARE value : INTEGER\n value <- 41\n CALL Forward(value)\n result <- value\nENDPROCEDURE\nCALL Outer()";
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let execution = Interpreter::new(QuietHost).run(&program).unwrap();
        assert_eq!(execution.variables.get("result"), Some(&Value::Integer(42)));
    }
}

#[test]
fn free_routine_cannot_inherit_caller_method_fields() {
    let source = "CLASS Box\n DECLARE secret : INTEGER\n FUNCTION Run() RETURNS INTEGER\n  secret <- 42\n  RETURN Inner()\n ENDFUNCTION\nENDCLASS\nFUNCTION Inner() RETURNS INTEGER\n RETURN secret\nENDFUNCTION\nDECLARE boxValue : Box\nboxValue <- NEW Box()\nOUTPUT boxValue.Run()";
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let error = Interpreter::new(QuietHost).run(&program).unwrap_err();
        assert!(
            error.message.contains("undefined identifier `secret`"),
            "{error}"
        );
    }
}

#[test]
fn methods_cannot_inherit_another_methods_fields() {
    let source = r#"
CLASS First
 DECLARE secret : INTEGER
 FUNCTION Invoke() RETURNS INTEGER
  secret <- 42
  RETURN other.Read()
 ENDFUNCTION
ENDCLASS
CLASS Second
 FUNCTION Read() RETURNS INTEGER
  RETURN secret
 ENDFUNCTION
ENDCLASS
DECLARE firstValue : First
DECLARE other : Second
firstValue <- NEW First()
other <- NEW Second()
OUTPUT firstValue.Invoke()
"#;
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let error = Interpreter::new(QuietHost).run(&program).unwrap_err();
        assert!(
            error.message.contains("undefined identifier `secret`"),
            "{error}"
        );
    }
}

#[test]
fn byref_with_the_same_name_as_its_argument_preserves_storage() {
    let source = r#"
DECLARE n : INTEGER
DECLARE items : ARRAY[1:2] OF INTEGER
PROCEDURE Increment(BYREF n : INTEGER)
 n <- n + 1
ENDPROCEDURE
PROCEDURE ChangeLocal()
 DECLARE n : INTEGER
 n <- 20
 CALL Increment(n)
 items[2] <- n
ENDPROCEDURE
n <- 40
items[1] <- 10
CALL Increment(n)
CALL ChangeLocal()
"#;
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let execution = Interpreter::new(QuietHost).run(&program).unwrap();
        assert_eq!(execution.variables.get("n"), Some(&Value::Integer(41)));
        let Some(Value::Array { values, .. }) = execution.variables.get("items") else {
            panic!("items should be an array");
        };
        assert_eq!(values, &[Value::Integer(10), Value::Integer(21)]);
    }
}

#[test]
fn byref_array_element_can_share_its_parameter_name() {
    let source = r#"
DECLARE n : ARRAY[1:2] OF INTEGER
PROCEDURE Increment(BYREF n : INTEGER)
 n <- n + 1
ENDPROCEDURE
n[1] <- 41
CALL Increment(n[1])
"#;
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let execution = Interpreter::new(QuietHost).run(&program).unwrap();
        let Some(Value::Array { values, .. }) = execution.variables.get("n") else {
            panic!("n should be an array");
        };
        assert_eq!(values, &[Value::Integer(42), Value::Integer(0)]);
    }
}

#[test]
fn pointer_keeps_its_target_when_a_local_shadows_the_global() {
    let source = r#"
TYPE IntPointer = ^INTEGER
DECLARE n : INTEGER
DECLARE pointer : IntPointer
DECLARE result : INTEGER
PROCEDURE Update()
 DECLARE n : INTEGER
 n <- 10
 pointer^ <- pointer^ + 1
 result <- n
ENDPROCEDURE
n <- 41
pointer <- ^n
CALL Update()
"#;
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).unwrap();
        check(&program).unwrap();
        let execution = Interpreter::new(QuietHost).run(&program).unwrap();
        assert_eq!(execution.variables.get("n"), Some(&Value::Integer(42)));
        assert_eq!(execution.variables.get("result"), Some(&Value::Integer(10)));
    }
}

#[test]
fn two_dimensional_indices_evaluate_left_to_right() {
    let source = "DECLARE cells : ARRAY[1:2,1:2] OF INTEGER\nDECLARE counter : INTEGER\nFUNCTION Advance() RETURNS INTEGER\n counter <- counter + 1\n RETURN counter\nENDFUNCTION\ncounter <- 0\ncells[Advance(),Advance()] <- 7\n";
    let program = parse(source, Edition::Cambridge2026).unwrap();
    check(&program).unwrap();
    let execution = Interpreter::new(QuietHost).run(&program).unwrap();
    assert_eq!(execution.variables.get("counter"), Some(&Value::Integer(2)));
    let Some(Value::Array { values, .. }) = execution.variables.get("cells") else {
        panic!("missing array");
    };
    assert_eq!(values[1], Value::Integer(7));
}

#[test]
fn checks_duplicate_names_across_parameters_and_local_declarations() {
    let source = "PROCEDURE P(value : INTEGER)\n DECLARE VALUE : INTEGER\nENDPROCEDURE";
    let program = parse(source, Edition::Cambridge2026).expect("source should parse");
    let errors = check(&program).expect_err("duplicate name should be rejected");
    assert!(errors[0].message.contains("declared more than once"));
}
