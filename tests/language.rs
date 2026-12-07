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
