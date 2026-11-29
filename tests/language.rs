use potoo_cambridge_pseudocode_interpreter::{Edition, check, parse};

#[test]
fn public_api_parses_for_loop_in_both_documented_editions() {
    let source = "DECLARE total : INTEGER\nDECLARE counter : INTEGER\ntotal <- 0\nFOR counter <- 1 TO 3\n  total <- total + counter\nNEXT counter\nOUTPUT total";
    for edition in [Edition::Cambridge2026, Edition::Cambridge2027To2029] {
        let program = parse(source, edition).expect("reference FOR program should parse");
        check(&program).expect("reference FOR program should pass checking");
    }
}
