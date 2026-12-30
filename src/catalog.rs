/// Canonical assignment operator for source presentation. The parser also
/// accepts the ASCII spelling `<-`.
pub const ASSIGNMENT_OPERATOR: &str = "←";

// Only the first group is excluded from identifiers. Contextual words remain
// valid names outside their grammar positions.
macro_rules! language_catalog {
    (
        reserved [$($reserved:literal),* $(,)?],
        contextual [$($contextual:literal),* $(,)?],
        builtins [$($builtin:literal),* $(,)?] $(,)?
    ) => {
        /// Words the parser excludes from identifiers.
        pub const RESERVED_WORDS: &[&str] = &[$($reserved),*];
        /// Built-in functions implemented by the runtime.
        pub const BUILTIN_FUNCTIONS: &[&str] = &[$($builtin),*];
        /// Words useful in completion and highlighting, including contextual words.
        pub const COMPLETION_KEYWORDS: &[&str] = &[$($reserved,)* $($contextual,)* $($builtin,)*];
    };
}

language_catalog! {
    reserved [
        "AND",
        "ARRAY",
        "BYREF",
        "BYVAL",
        "CALL",
        "CASE",
        "CLASS",
        "CONSTANT",
        "DECLARE",
        "DEFINE",
        "ELSE",
        "ENDCASE",
        "ENDCLASS",
        "ENDFUNCTION",
        "ENDIF",
        "ENDPROCEDURE",
        "ENDTYPE",
        "ENDWHILE",
        "FOR",
        "FUNCTION",
        "IF",
        "NEXT",
        "NOT",
        "OR",
        "OTHERWISE",
        "PROCEDURE",
        "REPEAT",
        "RETURN",
        "RETURNS",
        "STEP",
        "THEN",
        "TO",
        "TYPE",
        "UNTIL",
        "WHILE",
        "DO",
        "INPUT",
        "OUTPUT",
        "OPENFILE",
        "CLOSEFILE",
        "READFILE",
        "WRITEFILE",
        "SEEK",
        "GETRECORD",
        "PUTRECORD",
        "TRUE",
        "FALSE",
        "INTEGER",
        "REAL",
        "CHAR",
        "STRING",
        "BOOLEAN",
        "DATE",
        "OF",
        "NEW",
        "SUPER",
        "PRIVATE",
        "PUBLIC",
    ],
    contextual [
        "DIV",
        "MOD",
        "READ",
        "WRITE",
        "APPEND",
        "RANDOM",
        "SET",
    ],
    builtins [
        "LENGTH",
        "RIGHT",
        "MID",
        "LCASE",
        "UCASE",
        "INT",
        "RAND",
        "EOF",
    ],
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogs_have_unique_names() {
        for names in [BUILTIN_FUNCTIONS, RESERVED_WORDS, COMPLETION_KEYWORDS] {
            let unique: std::collections::HashSet<_> =
                names.iter().map(|name| name.to_ascii_uppercase()).collect();
            assert_eq!(unique.len(), names.len());
        }
    }
}
