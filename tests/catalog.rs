use potoo_cambridge_pseudocode_interpreter::{
    BUILTIN_FUNCTIONS, COMPLETION_KEYWORDS, Edition, RESERVED_WORDS, parse,
};

#[test]
fn contextual_words_are_suggested_without_becoming_reserved() {
    for word in ["DIV", "MOD", "READ", "WRITE", "APPEND", "RANDOM", "SET"] {
        assert!(COMPLETION_KEYWORDS.contains(&word));
        assert!(!RESERVED_WORDS.contains(&word));
        let source = format!("DECLARE {word} : INTEGER\n");
        assert!(
            parse(&source, Edition::Cambridge2027To2029).is_ok(),
            "{word}"
        );
    }
}

#[test]
fn catalog_contains_parser_commands_and_runtime_functions() {
    for word in ["DEFINE", "ENDCLASS", "OPENFILE", "RETURN"] {
        assert!(RESERVED_WORDS.contains(&word));
        assert!(COMPLETION_KEYWORDS.contains(&word));
    }
    for function in BUILTIN_FUNCTIONS {
        assert!(COMPLETION_KEYWORDS.contains(function));
    }
    let source = "OUTPUT 7 DIV 2\nOUTPUT 7 MOD 2\nOPENFILE \"data.txt\" FOR READ\n";
    assert!(parse(source, Edition::Cambridge2027To2029).is_ok());
}
