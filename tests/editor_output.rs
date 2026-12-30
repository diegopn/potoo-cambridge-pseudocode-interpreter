use potoo_cambridge_pseudocode_interpreter::editor_output_line_break;

#[test]
fn output_commands_end_a_line() {
    for name in ["OUTPUT", "output", "Output"] {
        assert_eq!(editor_output_line_break(name), Some(true));
    }
    for name in ["INPUT", "IF", "OUTPUT text", ""] {
        assert_eq!(editor_output_line_break(name), None);
    }
}
