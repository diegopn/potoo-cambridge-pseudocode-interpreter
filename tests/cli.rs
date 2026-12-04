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
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("1:6:"));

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
