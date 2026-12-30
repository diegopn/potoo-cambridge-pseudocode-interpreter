use std::process::Command;

use potoo_cambridge_pseudocode_interpreter::{Edition, check, parse};

fn source_for(case: &str) -> String {
    match case {
        "parentheses" => format!("OUTPUT {}1{}", "(".repeat(2000), ")".repeat(2000)),
        "unary" => format!("OUTPUT {}TRUE", "NOT ".repeat(2000)),
        "calls" => format!("OUTPUT {}1{}", "LENGTH(".repeat(2000), ")".repeat(2000)),
        "indices" => format!("OUTPUT {}1{}", "a[".repeat(2000), "]".repeat(2000)),
        "fields" => format!("OUTPUT a{}", ".field".repeat(2000)),
        "binary" => format!("OUTPUT {}1", "1 + ".repeat(2000)),
        "combined" => format!(
            "{}OUTPUT {}TRUE\n{}",
            "IF TRUE THEN\n".repeat(15),
            "NOT ".repeat(2000),
            "ENDIF\n".repeat(15)
        ),
        "combined-type" => format!(
            "{}DECLARE value : {}INTEGER\n{}",
            "IF TRUE THEN\n".repeat(15),
            "ARRAY[1:1] OF ".repeat(31),
            "ENDIF\n".repeat(15),
        ),
        "valid-combined" => format!(
            "{}OUTPUT {}TRUE\n{}",
            "IF TRUE THEN\n".repeat(15),
            "NOT ".repeat(30),
            "ENDIF\n".repeat(15)
        ),
        "blocks" => format!(
            "{}OUTPUT 1\n{}",
            "IF TRUE THEN\n".repeat(2000),
            "ENDIF\n".repeat(2000)
        ),
        "records" => format!(
            "TYPE R0\n DECLARE x : INTEGER\nENDTYPE\n{}",
            (1..2000)
                .map(|i| format!("TYPE R{i}\n DECLARE x : R{}\nENDTYPE\n", i - 1))
                .collect::<String>()
        ),
        "types" => format!("DECLARE value : {}INTEGER", "ARRAY[1:1] OF ".repeat(2000)),
        _ => panic!("unknown case"),
    }
}

#[test]
fn parser_depth_child() {
    let Ok(case) = std::env::var("POTOO_CAMBRIDGE_DEPTH_CASE") else {
        return;
    };
    std::thread::Builder::new()
        .stack_size(
            if std::env::var_os("POTOO_CAMBRIDGE_SMALL_STACK").is_some() {
                256 * 1024
            } else {
                512 * 1024
            },
        )
        .spawn(move || {
            let source = source_for(&case);
            if case == "valid-combined" || case == "combined-type" {
                match parse(&source, Edition::Cambridge2026) {
                    Ok(program) => check(&program).unwrap(),
                    Err(errors) => {
                        assert!(errors[0].message.contains("nesting limit"), "{errors:?}")
                    }
                }
                return;
            }
            let errors =
                parse(&source, Edition::Cambridge2026).expect_err("deep source should be rejected");
            assert!(errors[0].message.contains("nesting limit"), "{errors:?}");
            match case.as_str() {
                "blocks" => assert!((1..=17).contains(&errors[0].span.line)),
                "records" => assert!(errors[0].span.line > 1),
                "combined" => assert!((1..=16).contains(&errors[0].span.line)),
                _ => assert_eq!(errors[0].span.line, 1),
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn deeply_nested_sources_report_diagnostics_without_aborting() {
    for case in [
        "parentheses",
        "unary",
        "calls",
        "indices",
        "fields",
        "binary",
        "blocks",
        "types",
        "records",
        "combined",
        "valid-combined",
        "combined-type",
    ] {
        for small_stack in [false, true] {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "parser_depth_child", "--nocapture"])
                .env("POTOO_CAMBRIDGE_DEPTH_CASE", case);
            if small_stack {
                command.env("POTOO_CAMBRIDGE_SMALL_STACK", "1");
            } else {
                command.env_remove("POTOO_CAMBRIDGE_SMALL_STACK");
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{case}, small stack {small_stack}: {} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn ordinary_nested_expressions_and_blocks_still_parse() {
    let source = "DECLARE value : INTEGER\nIF TRUE THEN\n  WHILE FALSE DO\n    OUTPUT (1 + (2 * 3))\n  ENDWHILE\nENDIF\n";
    assert!(parse(source, Edition::Cambridge2026).is_ok());
}

#[test]
fn nesting_just_below_the_limit_can_be_checked() {
    let source = format!(
        "{}OUTPUT {}1{}\n{}",
        "IF TRUE THEN\n".repeat(15),
        "(".repeat(30),
        ")".repeat(30),
        "ENDIF\n".repeat(15),
    );
    let program = parse(&source, Edition::Cambridge2026).unwrap();
    check(&program).unwrap();
}
