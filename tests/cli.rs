use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

struct SourceFile(PathBuf);

impl SourceFile {
    fn new(extension: &str, source: &str) -> Self {
        let id = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!(
            "potoo-potoo-cambridge-{}-{id}.{extension}",
            std::process::id()
        ));
        fs::write(&path, source).expect("temporary source should be writable");
        Self(path)
    }
}

impl Drop for SourceFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn run_source(source: &str, prefix_args: &[&str], input: Option<&[u8]>) -> Output {
    let source = SourceFile::new("pseudo", source);
    let mut child = Command::new(env!("CARGO_BIN_EXE_potoo-cambridge"))
        .args(prefix_args)
        .arg(&source.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("CLI should start");
    if let Some(input) = input {
        child
            .stdin
            .as_mut()
            .expect("stdin should be piped")
            .write_all(input)
            .expect("test input should be writable");
    }
    drop(child.stdin.take());
    child.wait_with_output().expect("CLI should finish")
}

fn assert_output(output: &Output, expected: &[u8]) {
    assert!(
        output.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, expected);
}

#[test]
fn cli_runs_documented_example_and_matches_exact_stdout() {
    let output = run_source(
        "OUTPUT \"Hello, Cambridge!\"\n",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"Hello, Cambridge!\n");
}

#[test]
fn cli_reads_standard_input_and_matches_exact_stdout() {
    let output = run_source(
        "DECLARE value : INTEGER\nINPUT value\nOUTPUT value\n",
        &["--edition", "2026"],
        Some(b"42\n"),
    );
    assert_output(&output, b"42\n");
}

#[test]
fn cli_executes_reference_feature_and_matches_exact_stdout() {
    let output = run_source(
        "DECLARE total : INTEGER\nDECLARE counter : INTEGER\ntotal <- 0\nFOR counter <- 1 TO 3\n  total <- total + counter\nNEXT counter\nOUTPUT total\n",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"6\n");
}

#[test]
fn cli_preserves_unicode_right_and_mid_string_slices() {
    let output = run_source(
        "OUTPUT RIGHT(\"açã🙂\", 2)\nOUTPUT MID(\"açã🙂\", 2, 2)\nOUTPUT RIGHT(\"açã🙂\", 0)\nOUTPUT MID(\"açã🙂\", 5, 0)\n",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, "ã🙂\nçã\n\n\n".as_bytes());
}

#[test]
fn cli_preserves_unicode_columns_doubled_quotes_escapes_and_date_literals() {
    let output = run_source(
        "OUTPUT \"á🙂\" §\nOUTPUT \"he said \"\"ok\"\"\"\nOUTPUT \"line\\nfeed\"\nOUTPUT '🙂'\nOUTPUT 29/02/2024\n",
        &["--edition", "2026"],
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("1:13:"));

    let output = run_source(
        "OUTPUT \"he said \"\"ok\"\"\"\nOUTPUT \"line\\nfeed\\tend\"\nOUTPUT '🙂'\nOUTPUT 29/02/2024\n",
        &["--edition", "2026"],
        None,
    );
    assert_output(
        &output,
        "he said \"ok\"\nline\nfeed\tend\n🙂\n29/02/2024\n".as_bytes(),
    );
}

#[test]
fn cli_keeps_commas_in_strings_and_function_arguments() {
    let output = run_source(
        "OUTPUT \"one,two\"\nOUTPUT RIGHT(\"a,b\", 1)\n",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"one,two\nb\n");
}

#[test]
fn cli_rejects_malformed_source_with_useful_diagnostic() {
    let output = run_source("OUTPUT\n", &["--edition", "2026"], None);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("1:"),
        "missing source line and column: {stderr}"
    );
    assert!(
        stderr.to_lowercase().contains("unsupported"),
        "missing useful diagnostic: {stderr}"
    );
}

#[test]
fn indexed_input_resolves_the_destination_once() {
    let output = run_source(
        "DECLARE a : ARRAY[1:2] OF INTEGER\nDECLARE i : INTEGER\nFUNCTION F() RETURNS INTEGER\n i <- i + 1\n RETURN i\nENDFUNCTION\nINPUT a[F()]\nOUTPUT a[1], \",\" , a[2], \",\" , i",
        &["--edition", "2026"],
        Some(b"42\n"),
    );
    assert_output(&output, b"42,0,1\n");
}

#[test]
fn for_counter_supports_local_and_byref_variables() {
    let output = run_source(
        "PROCEDURE P(BYREF i : INTEGER)\n FOR i <- 1 TO 3\n  OUTPUT i\n NEXT i\nENDPROCEDURE\nDECLARE x : INTEGER\nCALL P(x)\nOUTPUT x\nPROCEDURE Q()\n DECLARE j : INTEGER\n FOR j <- 4 TO 5\n  OUTPUT j\n NEXT j\nENDPROCEDURE\nCALL Q()",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"1\n2\n3\n3\n4\n5\n");
}

#[test]
fn for_rejects_real_counter() {
    let output = run_source(
        "DECLARE x : REAL\nFOR x <- 1 TO 2\n OUTPUT x\nNEXT x",
        &["--edition", "2026"],
        None,
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("FOR counter must be an INTEGER"));
}

#[test]
fn if_rejects_trailing_text_and_ignores_keywords_in_literals() {
    let output = run_source(
        "IF TRUE THEN OUTPUT \"yes\"\nENDIF",
        &["--edition", "2026"],
        None,
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unexpected text after THEN"));
    let output = run_source(
        "IF \" THEN\" = \" THEN\" THEN\n OUTPUT \"yes\"\nENDIF",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"yes\n");
}

#[test]
fn for_ignores_keywords_in_literals_and_nested_expressions() {
    let output = run_source(
        "DECLARE i : INTEGER\nFOR i <- LENGTH(\"a TO b STEP c\") TO 15 STEP 3\n OUTPUT i\nNEXT i",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"13\n");
}

#[test]
fn guide_character_delimiters_and_negative_literals_work() {
    let output = run_source(
        "CONSTANT K = -3\nCONSTANT R = -1.5\nDECLARE c : CHAR\nc <- ꞌAꞌ\nCASE OF c\n ꞌAꞌ:\n  DECLARE x : INTEGER\n  x <- K\n  OUTPUT c, \",\", x, \",\", R\n OTHERWISE:\n  OUTPUT \"wrong\"\nENDCASE",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"A,-3,-1.5\n");
}

#[test]
fn return_values_are_coerced_to_the_declared_type() {
    let output = run_source(
        "FUNCTION F() RETURNS REAL\n RETURN 3\nENDFUNCTION\nOUTPUT F() DIV 2",
        &["--edition", "2026"],
        None,
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("INTEGER"));
}

#[test]
fn numeric_builtins_and_comparisons_preserve_integer_precision() {
    let output = run_source(
        "OUTPUT INT(9007199254740993)\nOUTPUT 9007199254740993 = 9007199254740992.0\nOUTPUT 9007199254740993 > 9007199254740992.0\nOUTPUT -9007199254740993 < (-9007199254740992.0)",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"9007199254740993\nFALSE\nTRUE\nTRUE\n");
    for source in ["OUTPUT RAND(0.5)", "OUTPUT 1 = \"1\"", "OUTPUT 1 <> \"1\""] {
        assert!(
            !run_source(source, &["--edition", "2026"], None)
                .status
                .success()
        );
    }
}

#[test]
fn eof_is_distinct_from_an_empty_input_line() {
    let source = "DECLARE s : STRING\nINPUT s\nOUTPUT \"[\", s, \"]\"";
    let output = run_source(source, &["--edition", "2026"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("end of standard input"));
    assert_output(
        &run_source(source, &["--edition", "2026"], Some(b"\n")),
        b"[]\n",
    );
}

#[test]
fn invalid_identifiers_and_unknown_routine_types_are_rejected() {
    for source in [
        "DECLARE _x : INTEGER",
        "DECLARE IF : INTEGER",
        "FUNCTION F(x : NOSUCH) RETURNS INTEGER\n RETURN 1\nENDFUNCTION",
        "FUNCTION F() RETURNS NOSUCH\n RETURN 1\nENDFUNCTION",
    ] {
        assert!(
            !run_source(source, &["--edition", "2026"], None)
                .status
                .success(),
            "{source}"
        );
    }
}

#[test]
fn define_accepts_guide_characters_and_negative_numeric_literals() {
    let output = run_source(
        "TYPE Letters = SET OF CHAR\nDEFINE vowels (ꞌAꞌ, 'E') : Letters\nDECLARE letters : Letters\nletters <- vowels\nOUTPUT ꞌAꞌ, 'E'",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"AE\n");
    let output = run_source(
        "TYPE Numbers = SET OF INTEGER\nDEFINE negatives (-3, -4) : Numbers\nDECLARE values : Numbers\nvalues <- negatives\nOUTPUT 1",
        &["--edition", "2026"],
        None,
    );
    assert_output(&output, b"1\n");
}

#[test]
fn cli_reports_original_columns_for_inline_case_statements() {
    let output = run_source(
        "  CASE OF 1\n  1: OUTPUT \"á🙂\", 2 + @\n  ENDCASE",
        &["--edition", "2026"],
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).starts_with("2:23:"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
