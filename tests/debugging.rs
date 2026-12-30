use potoo_cambridge_pseudocode_interpreter::{
    DebugAction, DebugEvent, Debugger, Edition, Host, Interpreter, check, parse,
};

#[derive(Default)]
struct Capture(Vec<String>);

impl Host for Capture {
    fn input(&mut self) -> Result<String, String> {
        Err("unexpected input".into())
    }
    fn output(&mut self, text: &str) -> Result<(), String> {
        self.0.push(text.into());
        Ok(())
    }
    fn random(&mut self, _: f64) -> Result<f64, String> {
        Ok(0.0)
    }
}

#[derive(Default)]
struct Steps {
    events: Vec<DebugEvent>,
    stop_after: Option<usize>,
    polls: usize,
    stop_poll: Option<usize>,
    breakpoint: Option<usize>,
}

impl Debugger for Steps {
    fn before_statement(&mut self, event: &DebugEvent) -> DebugAction {
        self.events.push(event.clone());
        if self.stop_after == Some(self.events.len()) {
            DebugAction::Stop
        } else if self.breakpoint.is_some() {
            DebugAction::Continue
        } else {
            DebugAction::Step
        }
    }
    fn should_stop(&mut self) -> bool {
        self.polls += 1;
        self.stop_poll.is_some_and(|limit| self.polls >= limit)
    }
    fn is_breakpoint(&mut self, line: usize) -> bool {
        self.breakpoint == Some(line)
    }
}

fn program(source: &str) -> potoo_cambridge_pseudocode_interpreter::Program {
    let program = parse(source, Edition::Cambridge2026).unwrap();
    check(&program).unwrap();
    program
}

#[test]
fn recursive_functions_procedures_and_records_match_normal_execution() {
    let source = "TYPE Pair\n DECLARE first : INTEGER\nENDTYPE\nDECLARE p : Pair\nFUNCTION Fact(BYVAL n : INTEGER) RETURNS INTEGER\n DECLARE result : INTEGER\n IF n <= 1 THEN\n  RETURN 1\n ENDIF\n RETURN n * Fact(n - 1)\nENDFUNCTION\nPROCEDURE SetFirst(BYREF item : INTEGER)\n item <- Fact(4)\nENDPROCEDURE\nCALL SetFirst(p.first)\nOUTPUT p.first";
    let program = program(source);
    let mut normal = Interpreter::new(Capture::default());
    let expected = normal.run(&program).unwrap();
    let mut debug = Interpreter::new(Capture::default());
    let mut steps = Steps::default();
    let actual = debug.run_debug(&program, &mut steps).unwrap();
    assert_eq!(actual.variables, expected.variables);
    assert_eq!(actual.executed_statements, expected.executed_statements);
    assert_eq!(debug.host().0, normal.host().0);
    assert_eq!(debug.host().0, ["24"]);
    assert!(
        steps
            .events
            .iter()
            .any(|event| event.line == 7 && event.depth >= 4)
    );
    assert!(
        steps
            .events
            .iter()
            .any(|event| event.values.iter().any(|(name, _)| name == "n"))
    );
    assert!(
        !steps
            .events
            .last()
            .unwrap()
            .values
            .iter()
            .any(|(name, _)| name == "n")
    );
}

#[test]
fn continue_honors_breakpoints_and_stop_precedes_statement() {
    let program = program("DECLARE n : INTEGER\nn <- 1\nn <- 2\nOUTPUT n");
    let mut debug = Interpreter::new(Capture::default());
    let mut steps = Steps {
        breakpoint: Some(4),
        stop_after: Some(2),
        ..Steps::default()
    };
    let error = debug.run_debug(&program, &mut steps).unwrap_err();
    assert_eq!(error.message, "execution stopped");
    assert_eq!(
        steps
            .events
            .iter()
            .map(|event| event.line)
            .collect::<Vec<_>>(),
        [2, 4]
    );
    assert_eq!(debug.last_error_line(), Some(4));
    assert!(debug.host().0.is_empty());
}

#[test]
fn runtime_error_literals_remain_compatible_and_location_resets_on_success() {
    let error = potoo_cambridge_pseudocode_interpreter::RuntimeError {
        message: "example".into(),
    };
    assert_eq!(error.to_string(), "example");
    let mut interpreter = Interpreter::new(Capture::default());
    let failure = program("DECLARE n : INTEGER\nOUTPUT 1 DIV 0");
    assert!(interpreter.run(&failure).is_err());
    assert_eq!(interpreter.last_error_line(), Some(2));
    interpreter.run(&program("OUTPUT 1")).unwrap();
    assert_eq!(interpreter.last_error_line(), None);
}

#[test]
fn cooperative_stop_works_without_host_io() {
    let program = program("WHILE TRUE\nENDWHILE");
    let mut debug = Interpreter::new(Capture::default()).with_step_limit(1000);
    let mut steps = Steps {
        breakpoint: Some(999),
        stop_poll: Some(8),
        ..Steps::default()
    };
    let error = debug.run_debug(&program, &mut steps).unwrap_err();
    assert_eq!(error.message, "execution stopped");
    assert_eq!(debug.last_error_line(), Some(1));
    assert!(debug.host().0.is_empty());
    assert!(
        Interpreter::new(Capture::default())
            .with_step_limit(5)
            .run(&program)
            .unwrap_err()
            .message
            .contains("step limit")
    );
}

#[test]
fn private_fields_are_visible_only_inside_their_owner() {
    let program = program(
        "CLASS Box\n DECLARE publicValue : INTEGER\n PRIVATE DECLARE secret : INTEGER\n PROCEDURE SetSecret()\n  secret <- 9\n ENDPROCEDURE\nENDCLASS\nDECLARE item : Box\nitem <- NEW Box()\nitem.SetSecret()\nOUTPUT item.publicValue",
    );
    let mut steps = Steps::default();
    Interpreter::new(Capture::default())
        .run_debug(&program, &mut steps)
        .unwrap();
    for event in &steps.events {
        let item = event
            .values
            .iter()
            .find(|(name, _)| name == "item")
            .unwrap();
        if event.depth == 0 {
            assert!(!item.1.display.contains("secret"), "{event:?}");
            assert!(
                !event.values.iter().any(|(name, _)| name == "secret"),
                "{event:?}"
            );
        }
    }
    assert!(
        steps
            .events
            .iter()
            .any(|event| event.depth == 1 && event.values.iter().any(|(name, _)| name == "secret"))
    );
}

#[test]
fn pointer_targets_are_validated_and_errors_keep_original_lines() {
    let program = program(
        "TYPE Ptr = ^INTEGER\nDECLARE p : Ptr\nDECLARE n : INTEGER\nn <- 12\np <- ^n\nOUTPUT p^",
    );
    let mut steps = Steps::default();
    let mut interpreter = Interpreter::new(Capture::default());
    interpreter.run_debug(&program, &mut steps).unwrap();
    assert!(steps.events.iter().any(|event| {
        event
            .values
            .iter()
            .any(|(name, value)| name == "p" && value.pointer_target.as_deref() == Some("n"))
    }));
    assert_eq!(interpreter.host().0, ["12"]);

    let null = self::program("TYPE Ptr = ^INTEGER\nDECLARE p : Ptr\nOUTPUT p^");
    let mut interpreter = Interpreter::new(Capture::default());
    let error = interpreter.run(&null).unwrap_err();
    assert_eq!(interpreter.last_error_line(), Some(3));
    assert!(error.message.contains("null pointer"));

    let expired = self::program(
        "TYPE Ptr = ^INTEGER\nDECLARE p : Ptr\nPROCEDURE Make()\n DECLARE local : INTEGER\n p <- ^local\nENDPROCEDURE\nCALL Make()\nOUTPUT p^",
    );
    let mut steps = Steps::default();
    let error = interpreter.run_debug(&expired, &mut steps).unwrap_err();
    assert_eq!(interpreter.last_error_line(), Some(8));
    assert!(error.message.contains("no longer available"), "{error:?}");
    assert!(
        steps
            .events
            .last()
            .unwrap()
            .values
            .iter()
            .any(|(name, value)| name == "p" && value.pointer_target.is_none())
    );
}

#[test]
fn nested_free_routine_does_not_inherit_private_display_access() {
    let program = program(
        "CLASS Box\n PRIVATE DECLARE secret : INTEGER\n PROCEDURE Run()\n  secret <- 5\n  CALL Inspect()\n ENDPROCEDURE\nENDCLASS\nDECLARE item : Box\nPROCEDURE Inspect()\n OUTPUT 1\nENDPROCEDURE\nitem <- NEW Box()\nitem.Run()",
    );
    let mut steps = Steps::default();
    Interpreter::new(Capture::default())
        .run_debug(&program, &mut steps)
        .unwrap();
    let nested = steps.events.iter().find(|event| event.line == 10).unwrap();
    assert_eq!(nested.depth, 2);
    assert!(!nested.values.iter().any(|(name, _)| name == "secret"));
    assert!(
        !nested
            .values
            .iter()
            .find(|(name, _)| name == "item")
            .unwrap()
            .1
            .display
            .contains("secret")
    );
}

#[test]
fn stepping_revisits_loop_headers() {
    let program =
        program("DECLARE n : INTEGER\nn <- 0\nWHILE n < 2\n n <- n + 1\nENDWHILE\nOUTPUT n");
    let mut steps = Steps::default();
    Interpreter::new(Capture::default())
        .run_debug(&program, &mut steps)
        .unwrap();
    assert_eq!(
        steps
            .events
            .iter()
            .map(|event| event.line)
            .collect::<Vec<_>>(),
        [2, 3, 4, 3, 4, 3, 6]
    );
}

#[test]
fn host_cancellation_stops_normal_execution_and_resumed_debugging() {
    struct StopHost {
        stopped: bool,
        output: Vec<String>,
    }
    impl Host for StopHost {
        fn input(&mut self) -> Result<String, String> {
            unreachable!()
        }
        fn output(&mut self, text: &str) -> Result<(), String> {
            self.output.push(text.into());
            Ok(())
        }
        fn random(&mut self, _: f64) -> Result<f64, String> {
            Ok(0.0)
        }
        fn should_stop(&mut self) -> bool {
            self.stopped
        }
    }
    let program = program("OUTPUT 1");
    let mut interpreter = Interpreter::new(StopHost {
        stopped: true,
        output: vec![],
    });
    assert!(interpreter.run(&program).is_err());
    assert!(interpreter.host().output.is_empty());

    struct Resume;
    impl Debugger for Resume {
        fn before_statement(&mut self, _: &DebugEvent) -> DebugAction {
            DebugAction::Step
        }
        fn should_stop(&mut self) -> bool {
            false
        }
    }
    struct PauseHost {
        polls: usize,
    }
    impl Host for PauseHost {
        fn input(&mut self) -> Result<String, String> {
            unreachable!()
        }
        fn output(&mut self, _: &str) -> Result<(), String> {
            panic!("pending output executed")
        }
        fn random(&mut self, _: f64) -> Result<f64, String> {
            Ok(0.0)
        }
        fn should_stop(&mut self) -> bool {
            self.polls += 1;
            self.polls >= 2
        }
    }
    let mut interpreter = Interpreter::new(PauseHost { polls: 0 });
    assert!(interpreter.run_debug(&program, &mut Resume).is_err());
}

#[test]
fn debug_pointer_targets_include_fields_and_frozen_indices() {
    let program = program(
        "TYPE Ptr = ^INTEGER\nTYPE Pair\n DECLARE first : INTEGER\nENDTYPE\nDECLARE p : Ptr\nDECLARE item : Pair\nDECLARE cells : ARRAY[1:3] OF INTEGER\nDECLARE i : INTEGER\ni <- 2\np <- ^cells[i]\ni <- 3\np <- ^item.first\nOUTPUT 1",
    );
    let mut steps = Steps::default();
    let mut interpreter = Interpreter::new(Capture::default());
    interpreter.run_debug(&program, &mut steps).unwrap();
    let targets: Vec<_> = steps
        .events
        .iter()
        .flat_map(|event| &event.values)
        .filter(|(name, _)| name == "p")
        .filter_map(|(_, value)| value.pointer_target.as_deref())
        .collect();
    assert!(targets.contains(&"cells[2]"), "{targets:?}");
    assert!(targets.contains(&"item.first"), "{targets:?}");
}

#[test]
fn nested_routines_show_globals_without_caller_locals() {
    let source = r#"
DECLARE value : INTEGER
PROCEDURE ReadGlobal()
 OUTPUT value
ENDPROCEDURE
PROCEDURE Outer()
 DECLARE value : INTEGER
 DECLARE secret : INTEGER
 value <- 40
 CALL ReadGlobal()
ENDPROCEDURE
value <- 5
CALL Outer()
"#;
    let line = source
        .lines()
        .position(|line| line.trim() == "OUTPUT value")
        .unwrap()
        + 1;
    let program = program(source);
    let mut interpreter = Interpreter::new(Capture::default());
    let mut steps = Steps::default();
    interpreter.run_debug(&program, &mut steps).unwrap();
    let event = steps
        .events
        .iter()
        .find(|event| event.line == line)
        .unwrap();
    assert!(
        event
            .values
            .iter()
            .any(|(name, value)| name == "value" && value.display == "5")
    );
    assert!(!event.values.iter().any(|(name, _)| name == "secret"));
    assert_eq!(interpreter.host().0, ["5"]);
}

#[test]
fn expanded_debug_values_keep_visible_paths_and_bound_large_arrays() {
    let source = "CLASS Item\n DECLARE score : INTEGER\n PRIVATE DECLARE secret : INTEGER\nENDCLASS\nDECLARE item : Item\nDECLARE rows : ARRAY[1:40] OF INTEGER\nitem <- NEW Item()\nitem.score <- 7\nOUTPUT item.score";
    let program = program(source);
    let mut steps = Steps::default();
    Interpreter::new(Capture::default())
        .run_debug(&program, &mut steps)
        .unwrap();
    let event = steps.events.last().unwrap();
    assert!(
        event
            .expanded_values
            .iter()
            .any(|(name, value)| name == "item.score" && value.display == "7")
    );
    assert!(
        !event
            .expanded_values
            .iter()
            .any(|(name, _)| name.contains("secret"))
    );
    assert!(
        event
            .expanded_values
            .iter()
            .any(|(name, _)| name == "rows[32]")
    );
    assert!(
        !event
            .expanded_values
            .iter()
            .any(|(name, _)| name == "rows[33]")
    );
    assert!(event.omitted_values);
}
