//! Interpreter for the shared core of the Cambridge 9618 pseudocode guides.

mod implementation;

pub use implementation::*;

mod catalog;
pub use catalog::{ASSIGNMENT_OPERATOR, BUILTIN_FUNCTIONS, COMPLETION_KEYWORDS, RESERVED_WORDS};
