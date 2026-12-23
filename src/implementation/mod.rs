mod analysis;
mod model;
mod runtime;
mod syntax;

pub use analysis::check;
pub use model::{CalendarDate, Diagnostic, Edition, FileMode, Program, Span, Value};
pub use runtime::{
    DebugAction, DebugEvent, DebugValue, Debugger, Execution, Host, Interpreter, RuntimeError,
};
pub use syntax::parse;

pub(super) fn normalize(name: &str) -> String {
    name.to_ascii_lowercase()
}
