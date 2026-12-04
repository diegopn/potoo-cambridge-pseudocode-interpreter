//! Interpreter for the shared core of the Cambridge 9618 pseudocode guides.

mod implementation {
    use std::collections::HashMap;
    use std::fmt;

    include!("implementation/model.rs");
    include!("implementation/syntax/lexer.rs");
    include!("implementation/syntax/parser.rs");
    include!("implementation/runtime.rs");
}

pub use implementation::*;
