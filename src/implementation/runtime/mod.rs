pub use debugging::{DebugAction, DebugEvent, DebugValue, Debugger};
use std::collections::HashMap;
use std::fmt;

mod builtins;
mod calls;
mod debugging;
mod expressions;
mod files;
mod operations;
pub(in crate::implementation) mod stack;
mod statements;
mod targets;

use super::analysis::{declared_local_constants, declared_local_initializers};
use super::model::*;
use super::normalize;
use super::syntax::{parse_date_text, value_type_signature};
use builtins::builtin;
pub(super) use operations::assign_target_type;
use operations::{
    as_bool, as_integer, binary, coerce_assignment, negate, value_matches_type, values_equal,
};

pub trait Host {
    /// Poll for cancellation during normal and debug execution.
    /// Blocking host operations must support cancellation independently.
    fn should_stop(&mut self) -> bool {
        false
    }
    fn input(&mut self) -> Result<String, String>;
    /// Returns a value compatible with `expected`. Hosts may override this to
    /// collect arrays, records, sets, objects, or pointers as typed values.
    /// The default implementation parses the scalar value from `input()`.
    fn input_value(&mut self, expected: &Value) -> Result<Value, String> {
        let text = self.input()?;
        parse_input_value(expected, &text)
    }
    fn output(&mut self, text: &str) -> Result<(), String>;
    fn random(&mut self, upper_exclusive: f64) -> Result<f64, String>;
    /// Opens a named file. WRITE must replace existing content; APPEND preserves it.
    fn open_file(&mut self, _path: &str, _mode: FileMode) -> Result<(), String> {
        Err("file service is not configured".into())
    }
    /// Reads one UTF-8 text line, returning None at end of file.
    fn read_file_line(&mut self, _path: &str) -> Result<Option<String>, String> {
        Err("file service is not configured".into())
    }
    /// Writes one text line, including the host's line terminator.
    fn write_file_line(&mut self, _path: &str, _line: &str) -> Result<(), String> {
        Err("file service is not configured".into())
    }
    /// Returns true for an empty file or after the final text line was read.
    fn file_eof(&mut self, _path: &str) -> Result<bool, String> {
        Err("file service is not configured".into())
    }
    fn close_file(&mut self, _path: &str) -> Result<(), String> {
        Err("file service is not configured".into())
    }
    /// Moves to a one-based record address.
    fn seek_record(&mut self, _path: &str, _address: i64) -> Result<(), String> {
        Err("file service is not configured".into())
    }
    /// Reads a record at the current position in a random file.
    fn read_record(&mut self, _path: &str) -> Result<Value, String> {
        Err("file service is not configured".into())
    }
    /// Replaces the record at the current position in a random file.
    fn write_record(&mut self, _path: &str, _value: &Value) -> Result<(), String> {
        Err("file service is not configured".into())
    }
}

fn parse_input_value(expected: &Value, raw: &str) -> Result<Value, String> {
    match expected {
        Value::Integer(_) => raw
            .trim()
            .parse()
            .map(Value::Integer)
            .map_err(|_| "integer input expected".to_owned()),
        Value::Real(_) => raw
            .trim()
            .parse()
            .map(Value::Real)
            .map_err(|_| "real input expected".to_owned()),
        Value::Character(_) => {
            let mut chars = raw.trim_end_matches(['\r', '\n']).chars();
            let Some(character) = chars.next() else {
                return Err("character input expected".to_owned());
            };
            if chars.next().is_some() {
                return Err("character input expected".to_owned());
            }
            Ok(Value::Character(character))
        }
        Value::String(_) => Ok(Value::String(raw.trim_end_matches(['\r', '\n']).to_owned())),
        Value::Boolean(_) => match raw.trim().to_ascii_uppercase().as_str() {
            "TRUE" => Ok(Value::Boolean(true)),
            "FALSE" => Ok(Value::Boolean(false)),
            _ => Err("TRUE or FALSE input expected".to_owned()),
        },
        Value::Date(_) => parse_date_text(raw.trim())
            .map(|date| Value::Date(Some(date)))
            .ok_or_else(|| "valid dd/mm/yyyy input expected".to_owned()),
        Value::Enumeration {
            type_name, members, ..
        } => {
            let input = raw.trim();
            let Some((ordinal, member)) = members
                .iter()
                .enumerate()
                .find(|(_, member)| member.eq_ignore_ascii_case(input))
            else {
                return Err("unknown enumerated input value".to_owned());
            };
            Ok(Value::Enumeration {
                type_name: type_name.clone(),
                member: member.clone(),
                ordinal,
                members: members.clone(),
            })
        }
        Value::Array { .. }
        | Value::Record { .. }
        | Value::Object { .. }
        | Value::Set { .. }
        | Value::Pointer { .. } => Err(
            "typed input for this value requires a host that implements `input_value`".to_owned(),
        ),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Execution {
    pub edition: Option<Edition>,
    pub variables: HashMap<String, Value>,
    pub executed_statements: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    pub message: String,
}
impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RuntimeError {}

pub struct Interpreter<H: Host> {
    host: H,
    step_limit: usize,
    recursion_limit: usize,
    last_error_line: Option<usize>,
}
impl<H: Host> Interpreter<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            step_limit: 5_000_000,
            recursion_limit: 32,
            last_error_line: None,
        }
    }
    pub fn with_step_limit(mut self, limit: usize) -> Self {
        self.step_limit = limit.max(1);
        self
    }
    pub fn with_recursion_limit(mut self, limit: usize) -> Self {
        self.recursion_limit = limit.max(1);
        self
    }
    pub fn host(&self) -> &H {
        &self.host
    }
    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
    /// Original source line of the most recent runtime failure, when available.
    /// Cleared at the beginning of each run.
    pub fn last_error_line(&self) -> Option<usize> {
        self.last_error_line
    }
    pub fn run(&mut self, program: &Program) -> Result<Execution, RuntimeError> {
        self.run_with_variables(program, program.variables.clone(), None)
    }

    /// Runs a program once, moving its initial variables into the execution state.
    pub fn run_owned(&mut self, mut program: Program) -> Result<Execution, RuntimeError> {
        let variables = std::mem::take(&mut program.variables);
        self.run_with_variables(&program, variables, None)
    }

    /// Runs with cooperative debugging. The debugger initially receives the first
    /// statement, then receives steps or requested breakpoints.
    pub fn run_debug(
        &mut self,
        program: &Program,
        debugger: &mut dyn Debugger,
    ) -> Result<Execution, RuntimeError> {
        self.run_with_variables(program, program.variables.clone(), Some(debugger))
    }

    fn run_with_variables<'a>(
        &'a mut self,
        program: &'a Program,
        mut variables: HashMap<String, Value>,
        debugger: Option<&'a mut dyn Debugger>,
    ) -> Result<Execution, RuntimeError> {
        self.last_error_line = None;
        let mut runtime = Runtime {
            program,
            host: &mut self.host,
            steps: 0,
            step_limit: self.step_limit,
            recursion_depth: 0,
            recursion_limit: self.recursion_limit,
            stack_bounds: stack::current_stack_bounds(),
            references: HashMap::new(),
            local_constants: Vec::new(),
            reference_sequence: 0,
            pointers: HashMap::new(),
            pointer_sequence: 0,
            open_files: HashMap::new(),
            current_class: None,
            current_self: None,
            debugger,
            debug_step: true,
            debug_names: None,
            debug_owner: None,
            error_line: None,
        };
        let outcome = runtime.execute_block(&mut variables, &program.body);
        let executed_statements = runtime.steps;
        let cleanup = runtime.close_open_files();
        self.last_error_line = runtime.error_line;
        match outcome {
            Err(error) => Err(error),
            Ok(Flow::Next) => {
                cleanup?;
                Ok(Execution {
                    edition: Some(program.edition),
                    variables,
                    executed_statements,
                })
            }
            Ok(Flow::Return(_)) => Err(runtime_error("RETURN used outside a function")),
        }
    }
}

enum Flow {
    Next,
    Return(Option<Value>),
}

struct Runtime<'a, H: Host> {
    program: &'a Program,
    host: &'a mut H,
    steps: usize,
    step_limit: usize,
    recursion_depth: usize,
    recursion_limit: usize,
    stack_bounds: Option<stack::Bounds>,
    references: HashMap<String, Target>,
    local_constants: Vec<HashMap<String, Value>>,
    reference_sequence: u64,
    pointers: HashMap<u64, Target>,
    pointer_sequence: u64,
    open_files: HashMap<String, FileMode>,
    current_class: Option<String>,
    current_self: Option<String>,
    debugger: Option<&'a mut dyn Debugger>,
    debug_step: bool,
    debug_names: Option<Vec<String>>,
    debug_owner: Option<String>,
    error_line: Option<usize>,
}

pub(super) fn expression_target(expression: &Expr) -> Result<Target, RuntimeError> {
    match expression {
        Expr::Variable(name) => Ok(Target::Variable(normalize(name))),
        Expr::Index(name, indices) => Ok(Target::Index(normalize(name), indices.clone())),
        Expr::Field(base, field) => Ok(Target::Field(
            Box::new(expression_target(base)?),
            normalize(field),
        )),
        Expr::Dereference(pointer_expression) => {
            Ok(Target::Dereference(pointer_expression.clone()))
        }
        Expr::NestedIndex(base, indices) => Ok(Target::NestedIndex(
            Box::new(expression_target(base)?),
            indices.clone(),
        )),
        _ => Err(runtime_error(
            "target must be a variable, record field, or array element",
        )),
    }
}

fn target_root_name(target: &Target) -> Option<&str> {
    match target {
        Target::Variable(name)
        | Target::Index(name, _)
        | Target::Storage(name)
        | Target::StorageIndex(name, _) => Some(name),
        Target::Field(base, _) | Target::NestedIndex(base, _) => target_root_name(base),
        Target::Dereference(_) => None,
    }
}

fn array_offset<H: Host>(
    bounds: &[(i64, i64)],
    indices: &[Expr],
    variables: &mut HashMap<String, Value>,
    runtime: &mut Runtime<'_, H>,
) -> Result<usize, RuntimeError> {
    if bounds.len() != indices.len() {
        return Err(runtime_error(format!(
            "array expects {} index value(s)",
            bounds.len()
        )));
    }
    let mut offset = 0_usize;
    for ((lower, upper), expression) in bounds.iter().zip(indices) {
        let index = as_integer(runtime.evaluate(variables, expression)?)?;
        if index < *lower || index > *upper {
            return Err(runtime_error(format!(
                "array index {index} is outside {lower}..{upper}"
            )));
        }
        let width = (*upper as i128 - *lower as i128 + 1) as usize;
        offset = offset
            .checked_mul(width)
            .and_then(|n| n.checked_add((index - lower) as usize))
            .ok_or_else(|| runtime_error("array index overflow"))?;
    }
    Ok(offset)
}

fn runtime_error(message: impl ToString) -> RuntimeError {
    RuntimeError {
        message: message.to_string(),
    }
}

impl<H: Host> Runtime<'_, H> {
    fn check_recursion_limit(&self) -> Result<(), RuntimeError> {
        if self.recursion_depth >= self.recursion_limit {
            return Err(runtime_error("routine recursion limit exceeded"));
        }
        if !stack::has_space(self.stack_bounds) {
            return Err(runtime_error(
                "routine recursion limit exceeded (thread stack capacity)",
            ));
        }
        Ok(())
    }

    fn check_execution_stack(&self) -> Result<(), RuntimeError> {
        if self.stack_bounds.is_some() && !stack::has_space(self.stack_bounds) {
            return Err(runtime_error(if self.recursion_depth == 0 {
                "execution stack limit exceeded"
            } else {
                "routine recursion limit exceeded (thread stack capacity)"
            }));
        }
        Ok(())
    }
}
