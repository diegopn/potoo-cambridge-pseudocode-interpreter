mod analysis;
mod editor_regions;
mod editor_tokens;
mod model;
mod runtime;
mod syntax;

pub use analysis::check;
pub use editor_regions::{SourceRegion, SourceRegionKind, editor_regions};
pub use editor_tokens::{EditorToken, EditorTokenKind, editor_tokens};
pub use model::{CalendarDate, Diagnostic, Edition, FileMode, Program, Span, Value};
pub use runtime::{
    DebugAction, DebugEvent, DebugValue, Debugger, Execution, Host, Interpreter, RuntimeError,
};
pub use syntax::{
    ConstantCondition, EditorCall, EditorConstruct, EditorExpression, EditorLine, EditorSymbol,
    constant_conditions, editor_expression, editor_identifiers, editor_output_line_break,
    inspect_call, inspect_line, parse,
};

pub(super) fn normalize(name: &str) -> String {
    name.to_ascii_lowercase()
}
