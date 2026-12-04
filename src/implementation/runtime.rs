pub trait Host {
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
}
impl<H: Host> Interpreter<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            step_limit: 5_000_000,
            recursion_limit: 512,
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
    pub fn run(&mut self, program: &Program) -> Result<Execution, RuntimeError> {
        let mut runtime = Runtime {
            program,
            host: &mut self.host,
            steps: 0,
            step_limit: self.step_limit,
            recursion_depth: 0,
            recursion_limit: self.recursion_limit,
            references: HashMap::new(),
            local_constants: Vec::new(),
            reference_sequence: 0,
            pointers: HashMap::new(),
            pointer_sequence: 0,
            open_files: HashMap::new(),
            current_class: None,
            current_self: None,
        };
        let mut variables = program.variables.clone();
        let outcome = runtime.execute_block(&mut variables, &program.body);
        let executed_statements = runtime.steps;
        let cleanup = runtime.close_open_files();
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
    references: HashMap<String, Target>,
    local_constants: Vec<HashMap<String, Value>>,
    reference_sequence: u64,
    pointers: HashMap<u64, Target>,
    pointer_sequence: u64,
    open_files: HashMap<String, FileMode>,
    current_class: Option<String>,
    current_self: Option<String>,
}

impl<H: Host> Runtime<'_, H> {
    fn is_constant_name(&self, name: &str) -> bool {
        self.program.constants.contains_key(name)
            || self
                .local_constants
                .last()
                .is_some_and(|constants| constants.contains_key(name))
    }

    fn aliased_target(&self, target: &Target) -> Option<Target> {
        match target {
            Target::Variable(name) => self.references.get(name).cloned(),
            Target::Index(name, indices) => match self.references.get(name) {
                Some(Target::Variable(variable)) => {
                    Some(Target::Index(variable.clone(), indices.clone()))
                }
                Some(base) => Some(Target::NestedIndex(Box::new(base.clone()), indices.clone())),
                _ => None,
            },
            Target::Field(base, field) => self
                .aliased_target(base)
                .map(|base| Target::Field(Box::new(base), field.clone())),
            Target::NestedIndex(base, indices) => self
                .aliased_target(base)
                .map(|base| Target::NestedIndex(Box::new(base), indices.clone())),
            Target::Dereference(_) => None,
        }
    }

    fn pointer_target(
        &mut self,
        variables: &mut HashMap<String, Value>,
        pointer_expression: &Expr,
    ) -> Result<Target, RuntimeError> {
        let pointer = self.evaluate(variables, pointer_expression)?;
        let Value::Pointer {
            target_type,
            address: Some(address),
            ..
        } = pointer
        else {
            return Err(runtime_error("cannot dereference a null pointer"));
        };
        let target = self
            .pointers
            .get(&address)
            .cloned()
            .ok_or_else(|| runtime_error("pointer address is no longer available"))?;
        let value = self.target_value(&target, variables)?;
        if value_type_signature(&value) != target_type {
            return Err(runtime_error(
                "pointer target no longer has its declared type",
            ));
        }
        Ok(target)
    }

    fn file_path(
        &mut self,
        variables: &mut HashMap<String, Value>,
        expression: &Expr,
    ) -> Result<String, RuntimeError> {
        match self.evaluate(variables, expression)? {
            Value::String(path) if !path.is_empty() => Ok(path),
            Value::String(_) => Err(runtime_error("file name cannot be empty")),
            _ => Err(runtime_error("file identifier must evaluate to a STRING")),
        }
    }

    fn open_file(&mut self, path: String, mode: FileMode) -> Result<(), RuntimeError> {
        if self.open_files.contains_key(&path) {
            return Err(runtime_error(format!("file {path} is already open")));
        }
        self.host.open_file(&path, mode).map_err(runtime_error)?;
        self.open_files.insert(path, mode);
        Ok(())
    }

    fn require_field_access(&self, class_name: &str, field_name: &str) -> Result<(), RuntimeError> {
        let field = self
            .program
            .classes
            .get(class_name)
            .and_then(|class| class.fields.iter().find(|field| field.name == field_name))
            .ok_or_else(|| runtime_error(format!("undefined object property `{field_name}`")))?;
        if field.visibility == Visibility::Private
            && self.current_class.as_deref() != Some(field.owner.as_str())
        {
            return Err(runtime_error(format!(
                "private property `{field_name}` is not accessible here"
            )));
        }
        Ok(())
    }

    fn require_file_mode(&self, path: &str, expected: &[FileMode]) -> Result<(), RuntimeError> {
        let Some(mode) = self.open_files.get(path) else {
            return Err(runtime_error(format!("file {path} is not open")));
        };
        if expected.contains(mode) {
            Ok(())
        } else {
            Err(runtime_error(format!(
                "file {path} is open in the wrong mode"
            )))
        }
    }

    fn file_eof(&mut self, path: &str) -> Result<bool, RuntimeError> {
        self.require_file_mode(path, &[FileMode::Read])?;
        self.host.file_eof(path).map_err(runtime_error)
    }

    fn close_open_files(&mut self) -> Result<(), RuntimeError> {
        let paths = self.open_files.keys().cloned().collect::<Vec<_>>();
        let mut first_error = None;
        for path in paths {
            if let Err(error) = self.host.close_file(&path) {
                first_error.get_or_insert_with(|| runtime_error(error));
            }
            self.open_files.remove(&path);
        }
        first_error.map_or(Ok(()), Err)
    }

    fn execute_block(
        &mut self,
        variables: &mut HashMap<String, Value>,
        body: &[Stmt],
    ) -> Result<Flow, RuntimeError> {
        for statement in body {
            self.steps += 1;
            if self.steps > self.step_limit {
                return Err(runtime_error("execution step limit exceeded"));
            }
            match statement {
                Stmt::Declare(name, value) => {
                    let key = normalize(name);
                    if let Some(Target::Variable(storage)) = self.references.get(&key) {
                        variables.insert(storage.clone(), value.clone());
                    } else {
                        variables.insert(key, value.clone());
                    }
                }
                Stmt::Constant(_, _) => {}
                Stmt::Assign(target, expression) => {
                    let value = self.evaluate(variables, expression)?;
                    if let Some(name) = target_root_name(target) {
                        if self.is_constant_name(name) {
                            return Err(runtime_error(format!(
                                "constant `{name}` cannot be changed"
                            )));
                        }
                    }
                    self.assign_target(target, value, variables)?;
                }
                Stmt::Input(target) => {
                    if let Some(name) = target_root_name(target)
                        && self.is_constant_name(name)
                    {
                        return Err(runtime_error(format!(
                            "constant `{name}` cannot be changed"
                        )));
                    }
                    let current = self.target_value(target, variables)?;
                    let value = self.host.input_value(&current).map_err(runtime_error)?;
                    let value = assign_target_type(&current, value)?;
                    self.assign_target(target, value, variables)?;
                }
                Stmt::Output(expressions) => {
                    let mut text = String::new();
                    for expression in expressions {
                        text.push_str(&self.evaluate(variables, expression)?.to_string());
                    }
                    self.host.output(&text).map_err(runtime_error)?;
                }
                Stmt::If(condition, yes, no) => {
                    let branch = if as_bool(self.evaluate(variables, condition)?)? {
                        yes
                    } else {
                        no
                    };
                    match self.execute_block(variables, branch)? {
                        Flow::Next => {}
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                Stmt::Case(selector, arms) => {
                    let selected = self.evaluate(variables, selector)?;
                    let mut default = None;
                    let mut match_body = None;
                    for arm in arms {
                        let Some(lower) = &arm.lower else {
                            default = Some(&arm.body);
                            continue;
                        };
                        let lower = self.evaluate(variables, lower)?;
                        let matches = if let Some(upper) = &arm.upper {
                            let upper = self.evaluate(variables, upper)?;
                            let above = as_bool(binary(selected.clone(), Op::Ge, lower)?)?;
                            let below = as_bool(binary(selected.clone(), Op::Le, upper)?)?;
                            above && below
                        } else {
                            values_equal(&selected, &lower)
                        };
                        if matches {
                            match_body = Some(&arm.body);
                            break;
                        }
                    }
                    if let Some(body) = match_body.or(default) {
                        match self.execute_block(variables, body)? {
                            Flow::Next => {}
                            flow @ Flow::Return(_) => return Ok(flow),
                        }
                    }
                }
                Stmt::For(name, start, end, step, body) => {
                    let key = normalize(name);
                    if !variables.contains_key(&key) {
                        return Err(runtime_error(format!("undeclared FOR counter `{name}`")));
                    }
                    let mut value = as_integer(self.evaluate(variables, start)?)?;
                    let end = as_integer(self.evaluate(variables, end)?)?;
                    let step = as_integer(self.evaluate(variables, step)?)?;
                    if step == 0 {
                        return Err(runtime_error("FOR step cannot be zero"));
                    }
                    while if step > 0 { value <= end } else { value >= end } {
                        self.loop_tick()?;
                        self.assign_target(
                            &Target::Variable(key.clone()),
                            Value::Integer(value),
                            variables,
                        )?;
                        match self.execute_block(variables, body)? {
                            Flow::Next => {}
                            flow @ Flow::Return(_) => return Ok(flow),
                        }
                        let Some(next) = value.checked_add(step) else {
                            break;
                        };
                        value = next;
                    }
                }
                Stmt::While(condition, body) => {
                    while as_bool(self.evaluate(variables, condition)?)? {
                        self.loop_tick()?;
                        match self.execute_block(variables, body)? {
                            Flow::Next => {}
                            flow @ Flow::Return(_) => return Ok(flow),
                        }
                    }
                }
                Stmt::Repeat(body, condition) => loop {
                    self.loop_tick()?;
                    match self.execute_block(variables, body)? {
                        Flow::Next => {}
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                    if as_bool(self.evaluate(variables, condition)?)? {
                        break;
                    }
                },
                Stmt::Call(name, args) => {
                    self.call_routine(variables, name, args, false)?;
                }
                Stmt::MethodCall(expression) => {
                    let Expr::MethodCall(receiver, name, args) = expression else {
                        return Err(runtime_error("method call expected"));
                    };
                    self.call_method_expression(variables, receiver, name, args, false)?;
                }
                Stmt::SuperCall(name, args) => {
                    let current_class = self.current_class.clone().ok_or_else(|| {
                        runtime_error("SUPER is only valid inside a class method")
                    })?;
                    let parent = self
                        .program
                        .classes
                        .get(&current_class)
                        .and_then(|class| class.parent.clone())
                        .ok_or_else(|| runtime_error("SUPER has no parent class"))?;
                    let receiver = self
                        .current_self
                        .clone()
                        .ok_or_else(|| runtime_error("SUPER has no current object"))?;
                    self.call_method_target(
                        variables,
                        Target::Variable(receiver),
                        &parent,
                        name,
                        args,
                        false,
                    )?;
                }
                Stmt::Return(expression) => {
                    let value = expression
                        .as_ref()
                        .map(|e| self.evaluate(variables, e))
                        .transpose()?;
                    return Ok(Flow::Return(value));
                }
                Stmt::OpenFile(path, mode) => {
                    let path = self.file_path(variables, path)?;
                    self.open_file(path, *mode)?;
                }
                Stmt::ReadFile(path, target) => {
                    let path = self.file_path(variables, path)?;
                    self.require_file_mode(&path, &[FileMode::Read])?;
                    if !matches!(self.target_value(target, variables)?, Value::String(_)) {
                        return Err(runtime_error("READFILE destination must be a STRING"));
                    }
                    let line = self
                        .host
                        .read_file_line(&path)
                        .map_err(runtime_error)?
                        .ok_or_else(|| runtime_error("READFILE reached the end of file"))?;
                    self.assign_target(target, Value::String(line), variables)?;
                }
                Stmt::WriteFile(path, data) => {
                    let path = self.file_path(variables, path)?;
                    self.require_file_mode(&path, &[FileMode::Write, FileMode::Append])?;
                    let Value::String(line) = self.evaluate(variables, data)? else {
                        return Err(runtime_error("WRITEFILE data must be a STRING"));
                    };
                    self.host
                        .write_file_line(&path, &line)
                        .map_err(runtime_error)?;
                }
                Stmt::CloseFile(path) => {
                    let path = self.file_path(variables, path)?;
                    if !self.open_files.contains_key(&path) {
                        return Err(runtime_error(format!("file {path} is not open")));
                    }
                    self.host.close_file(&path).map_err(runtime_error)?;
                    self.open_files.remove(&path);
                }
                Stmt::Seek(path, address) => {
                    let path = self.file_path(variables, path)?;
                    self.require_file_mode(&path, &[FileMode::Random])?;
                    let address = as_integer(self.evaluate(variables, address)?)?;
                    if address < 1 {
                        return Err(runtime_error("SEEK address must be at least 1"));
                    }
                    self.host
                        .seek_record(&path, address)
                        .map_err(runtime_error)?;
                }
                Stmt::GetRecord(path, target) => {
                    let path = self.file_path(variables, path)?;
                    self.require_file_mode(&path, &[FileMode::Random])?;
                    if !matches!(self.target_value(target, variables)?, Value::Record { .. }) {
                        return Err(runtime_error("GETRECORD destination must be a record"));
                    }
                    let record = self.host.read_record(&path).map_err(runtime_error)?;
                    self.assign_target(target, record, variables)?;
                }
                Stmt::PutRecord(path, expression) => {
                    let path = self.file_path(variables, path)?;
                    self.require_file_mode(&path, &[FileMode::Random])?;
                    let record = self.evaluate(variables, expression)?;
                    if !matches!(record, Value::Record { .. }) {
                        return Err(runtime_error("PUTRECORD value must be a record"));
                    }
                    self.host
                        .write_record(&path, &record)
                        .map_err(runtime_error)?;
                }
            }
        }
        Ok(Flow::Next)
    }

    fn loop_tick(&mut self) -> Result<(), RuntimeError> {
        self.steps += 1;
        if self.steps > self.step_limit {
            Err(runtime_error("execution step limit exceeded"))
        } else {
            Ok(())
        }
    }

    fn target_value(
        &mut self,
        target: &Target,
        variables: &mut HashMap<String, Value>,
    ) -> Result<Value, RuntimeError> {
        if let Some(aliased) = self.aliased_target(target) {
            return self.target_value(&aliased, variables);
        }
        match target {
            Target::Variable(name) => variables
                .get(name)
                .cloned()
                .ok_or_else(|| runtime_error(format!("undefined variable `{name}`"))),
            Target::Index(name, indices) => {
                let value = variables
                    .get(name)
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("undefined array `{name}`")))?;
                let Value::Array { bounds, values } = value else {
                    return Err(runtime_error(format!("`{name}` is not an array")));
                };
                let offset = array_offset(&bounds, indices, variables, self)?;
                values
                    .get(offset)
                    .cloned()
                    .ok_or_else(|| runtime_error("array index out of bounds"))
            }
            Target::Field(base, field) => {
                let value = self.target_value(base, variables)?;
                let fields = match value {
                    Value::Record { fields, .. } => fields,
                    Value::Object { class_name, fields } => {
                        self.require_field_access(&class_name, field)?;
                        fields
                    }
                    _ => {
                        return Err(runtime_error(
                            "record or object expected before field access",
                        ));
                    }
                };
                fields
                    .into_iter()
                    .find(|(name, _)| name == field)
                    .map(|(_, value)| value)
                    .ok_or_else(|| runtime_error(format!("undefined record field `{field}`")))
            }
            Target::NestedIndex(base, indices) => {
                let value = self.target_value(base, variables)?;
                let Value::Array { bounds, values } = value else {
                    return Err(runtime_error("array value expected before indexing"));
                };
                let offset = array_offset(&bounds, indices, variables, self)?;
                values
                    .get(offset)
                    .cloned()
                    .ok_or_else(|| runtime_error("array index out of bounds"))
            }
            Target::Dereference(pointer_expression) => {
                let target = self.pointer_target(variables, pointer_expression)?;
                self.target_value(&target, variables)
            }
        }
    }

    fn assign_target(
        &mut self,
        target: &Target,
        value: Value,
        variables: &mut HashMap<String, Value>,
    ) -> Result<(), RuntimeError> {
        if let Some(aliased) = self.aliased_target(target) {
            return self.assign_target(&aliased, value, variables);
        }
        match target {
            Target::Variable(name) => {
                let current = variables
                    .get(name)
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("undefined variable `{name}`")))?;
                let coerced = coerce_assignment(&current, value)?;
                variables.insert(name.clone(), coerced);
                Ok(())
            }
            Target::Index(name, indices) => {
                let current = variables
                    .get(name)
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("undefined array `{name}`")))?;
                let Value::Array { bounds, .. } = current else {
                    return Err(runtime_error(format!("`{name}` is not an array")));
                };
                let offset = array_offset(&bounds, indices, variables, self)?;
                let Some(Value::Array { values, .. }) = variables.get_mut(name) else {
                    return Err(runtime_error(format!("`{name}` is not an array")));
                };
                let slot = values
                    .get_mut(offset)
                    .ok_or_else(|| runtime_error("array index out of bounds"))?;
                *slot = coerce_assignment(slot, value)?;
                Ok(())
            }
            Target::Field(base, field) => {
                let mut record = self.target_value(base, variables)?;
                let fields = match &mut record {
                    Value::Record { fields, .. } => fields,
                    Value::Object { class_name, fields } => {
                        self.require_field_access(class_name, field)?;
                        fields
                    }
                    _ => {
                        return Err(runtime_error(
                            "record or object expected before field assignment",
                        ));
                    }
                };
                let Some((_, slot)) = fields.iter_mut().find(|(name, _)| name == field) else {
                    return Err(runtime_error(format!("undefined record field `{field}`")));
                };
                *slot = coerce_assignment(slot, value)?;
                self.assign_target(base, record, variables)
            }
            Target::NestedIndex(base, indices) => {
                let mut array = self.target_value(base, variables)?;
                let Value::Array { bounds, values } = &mut array else {
                    return Err(runtime_error(
                        "array value expected before indexed assignment",
                    ));
                };
                let offset = array_offset(bounds, indices, variables, self)?;
                let slot = values
                    .get_mut(offset)
                    .ok_or_else(|| runtime_error("array index out of bounds"))?;
                *slot = coerce_assignment(slot, value)?;
                self.assign_target(base, array, variables)
            }
            Target::Dereference(pointer_expression) => {
                let target = self.pointer_target(variables, pointer_expression)?;
                self.assign_target(&target, value, variables)
            }
        }
    }

    fn freeze_target(
        &mut self,
        variables: &mut HashMap<String, Value>,
        target: Target,
    ) -> Result<Target, RuntimeError> {
        if let Some(aliased) = self.aliased_target(&target) {
            return self.freeze_target(variables, aliased);
        }
        match target {
            Target::Variable(name) => Ok(Target::Variable(name)),
            Target::Index(name, indices) => {
                let indices = indices
                    .iter()
                    .map(|index| {
                        self.evaluate(variables, index)
                            .and_then(as_integer)
                            .map(Expr::Integer)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Target::Index(name, indices))
            }
            Target::Field(base, field) => Ok(Target::Field(
                Box::new(self.freeze_target(variables, *base)?),
                field,
            )),
            Target::NestedIndex(base, indices) => {
                let base = self.freeze_target(variables, *base)?;
                let indices = indices
                    .iter()
                    .map(|index| {
                        self.evaluate(variables, index)
                            .and_then(as_integer)
                            .map(Expr::Integer)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Target::NestedIndex(Box::new(base), indices))
            }
            Target::Dereference(pointer_expression) => {
                let target = self.pointer_target(variables, &pointer_expression)?;
                self.freeze_target(variables, target)
            }
        }
    }

    fn evaluate(
        &mut self,
        variables: &mut HashMap<String, Value>,
        expression: &Expr,
    ) -> Result<Value, RuntimeError> {
        match expression {
            Expr::Integer(n) => Ok(Value::Integer(*n)),
            Expr::Real(n) => Ok(Value::Real(*n)),
            Expr::Character(c) => Ok(Value::Character(*c)),
            Expr::String(s) => Ok(Value::String(s.clone())),
            Expr::Boolean(b) => Ok(Value::Boolean(*b)),
            Expr::Date(date) => Ok(Value::Date(Some(*date))),
            Expr::Variable(name) => {
                let key = normalize(name);
                if let Some(value) = self
                    .local_constants
                    .last()
                    .and_then(|constants| constants.get(&key))
                {
                    return Ok(value.clone());
                }
                if variables.contains_key(&key) || self.references.contains_key(&key) {
                    self.target_value(&Target::Variable(key), variables)
                } else {
                    self.program
                        .constants
                        .get(&key)
                        .cloned()
                        .ok_or_else(|| runtime_error(format!("undefined identifier `{name}`")))
                }
            }
            Expr::Index(name, indices) => {
                self.target_value(&Target::Index(normalize(name), indices.clone()), variables)
            }
            Expr::Field(_, _) | Expr::NestedIndex(_, _) => {
                let target = expression_target(expression)?;
                self.target_value(&target, variables)
            }
            Expr::Dereference(_) => {
                let target = expression_target(expression)?;
                self.target_value(&target, variables)
            }
            Expr::AddressOf(expression) => {
                let target = self.freeze_target(variables, expression_target(expression)?)?;
                if target_root_name(&target).is_some_and(|name| self.is_constant_name(name)) {
                    return Err(runtime_error("a constant cannot be addressed"));
                }
                let value = self.target_value(&target, variables)?;
                let target_type = value_type_signature(&value);
                let address = if let Some((address, _)) = self
                    .pointers
                    .iter()
                    .find(|(_, existing)| *existing == &target)
                {
                    *address
                } else {
                    self.pointer_sequence = self.pointer_sequence.wrapping_add(1);
                    let address = self.pointer_sequence;
                    self.pointers.insert(address, target);
                    address
                };
                Ok(Value::Pointer {
                    type_name: String::new(),
                    target_type,
                    address: Some(address),
                })
            }
            Expr::Unary(op, value) => {
                let value = self.evaluate(variables, value)?;
                match op {
                    Unary::Negate => negate(value),
                    Unary::Not => Ok(Value::Boolean(!as_bool(value)?)),
                }
            }
            Expr::Binary(left, op, right) => {
                let left = self.evaluate(variables, left)?;
                if matches!(op, Op::And) && !as_bool(left.clone())? {
                    return Ok(Value::Boolean(false));
                }
                if matches!(op, Op::Or) && as_bool(left.clone())? {
                    return Ok(Value::Boolean(true));
                }
                let right = self.evaluate(variables, right)?;
                binary(left, *op, right)
            }
            Expr::Call(name, args) => {
                if let Some(value) = builtin(name, args, variables, self)? {
                    Ok(value)
                } else {
                    self.call_routine(variables, &normalize(name), args, true)?
                        .ok_or_else(|| {
                            runtime_error(format!("function `{name}` returned no value"))
                        })
                }
            }
            Expr::MethodCall(receiver, name, args) => self
                .call_method_expression(variables, receiver, name, args, true)?
                .ok_or_else(|| runtime_error(format!("method `{name}` returned no value"))),
            Expr::New(class_name, args) => self.create_object(variables, class_name, args),
        }
    }

    fn call_method_expression(
        &mut self,
        caller: &mut HashMap<String, Value>,
        receiver: &Expr,
        method_name: &str,
        args: &[Expr],
        expect_function: bool,
    ) -> Result<Option<Value>, RuntimeError> {
        let target = expression_target(receiver)?;
        let target = self.freeze_target(caller, target)?;
        let object = self.target_value(&target, caller)?;
        let Value::Object { class_name, .. } = object else {
            return Err(runtime_error("method receiver must be an object"));
        };
        self.call_method_target(
            caller,
            target,
            &class_name,
            method_name,
            args,
            expect_function,
        )
    }

    fn call_method_target(
        &mut self,
        caller: &mut HashMap<String, Value>,
        target: Target,
        lookup_class: &str,
        method_name: &str,
        args: &[Expr],
        expect_function: bool,
    ) -> Result<Option<Value>, RuntimeError> {
        let method = self.method_from_class(lookup_class, method_name)?;
        if method.visibility == Visibility::Private
            && self.current_class.as_deref() != Some(method.owner.as_str())
        {
            return Err(runtime_error(format!(
                "private method `{method_name}` is not accessible here"
            )));
        }
        let routine = method.routine;
        if routine.return_type.is_some() != expect_function {
            return Err(runtime_error(format!(
                "method `{}` called in the wrong context",
                routine.name
            )));
        }
        if args.len() != routine.parameters.len() {
            return Err(runtime_error(format!(
                "`{}` expects {} argument(s), received {}",
                routine.name,
                routine.parameters.len(),
                args.len()
            )));
        }
        if self.recursion_depth >= self.recursion_limit {
            return Err(runtime_error("routine recursion limit exceeded"));
        }

        let object = self.target_value(&target, caller)?;
        let Value::Object {
            class_name: actual_class,
            ..
        } = object.clone()
        else {
            return Err(runtime_error("method receiver must be an object"));
        };
        let mut evaluated_args = Vec::with_capacity(args.len());
        let mut reference_bindings = Vec::new();
        for (parameter, argument) in routine.parameters.iter().zip(args) {
            let (value, reference_target) = if parameter.by_reference {
                let argument_target = expression_target(argument)?;
                let argument_target = self.freeze_target(caller, argument_target)?;
                let argument_target = self
                    .aliased_target(&argument_target)
                    .unwrap_or(argument_target);
                if target_root_name(&argument_target)
                    .is_some_and(|root| self.is_constant_name(root))
                {
                    return Err(runtime_error("BYREF argument cannot refer to a constant"));
                }
                let value = self.target_value(&argument_target, caller)?;
                (value, Some(argument_target))
            } else {
                (self.evaluate(caller, argument)?, None)
            };
            if !value_matches_type(&value, &parameter.type_name, &self.program.types) {
                return Err(runtime_error(format!(
                    "argument '{}' does not match {}",
                    parameter.name, parameter.type_name
                )));
            }
            if let Some(target) = reference_target {
                reference_bindings.push((normalize(&parameter.name), target));
            }
            evaluated_args.push(value);
        }

        let local_declarations = declared_local_initializers(&routine.body);
        let local_constants = declared_local_constants(&routine.body)
            .into_iter()
            .collect::<HashMap<_, _>>();
        let locals = local_declarations
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        let parameter_names = routine
            .parameters
            .iter()
            .map(|parameter| normalize(&parameter.name))
            .collect::<Vec<_>>();
        let mut frame = caller.clone();
        self.reference_sequence = self.reference_sequence.wrapping_add(1);
        let self_storage = format!("\0cambridge_self_{}", self.reference_sequence);
        frame.insert(self_storage.clone(), object);
        let mut frame_scoped_storage = vec![self_storage.clone()];
        let mut references = self.references.clone();
        for name in parameter_names.iter().chain(locals.iter()) {
            references.remove(name);
        }
        let shadowed = parameter_names
            .iter()
            .chain(locals.iter())
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        let mut visible_owner_classes = std::collections::HashSet::new();
        let mut owner_cursor = Some(method.owner.clone());
        while let Some(owner) = owner_cursor {
            visible_owner_classes.insert(owner.clone());
            owner_cursor = self
                .program
                .classes
                .get(&owner)
                .and_then(|class| class.parent.clone());
        }
        if let Some(class) = self.program.classes.get(&actual_class) {
            for field in &class.fields {
                let visible_to_method = visible_owner_classes.contains(&field.owner)
                    && (field.visibility == Visibility::Public || field.owner == method.owner);
                if visible_to_method && !shadowed.contains(&field.name) {
                    references.insert(
                        field.name.clone(),
                        Target::Field(
                            Box::new(Target::Variable(self_storage.clone())),
                            field.name.clone(),
                        ),
                    );
                }
            }
        }
        for (parameter, value) in routine.parameters.iter().zip(evaluated_args) {
            let name = normalize(&parameter.name);
            let storage = if parameter.by_reference {
                let actual = reference_bindings
                    .iter()
                    .find(|(bound_name, _)| bound_name == &name)
                    .map(|(_, target)| target.clone())
                    .ok_or_else(|| runtime_error("BYREF parameter binding was removed"))?;
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let alias = format!("\0cambridge_reference_{}", self.reference_sequence);
                references.insert(alias.clone(), actual);
                Target::Variable(alias)
            } else {
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
                frame.insert(hidden.clone(), value);
                frame_scoped_storage.push(hidden.clone());
                Target::Variable(hidden)
            };
            references.insert(name, storage);
        }
        for (local, value) in &local_declarations {
            self.reference_sequence = self.reference_sequence.wrapping_add(1);
            let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
            frame.insert(hidden.clone(), value.clone());
            frame_scoped_storage.push(hidden.clone());
            references.insert(local.clone(), Target::Variable(hidden));
        }

        let previous_references = std::mem::replace(&mut self.references, references);
        let previous_class = self.current_class.replace(method.owner.clone());
        let previous_self = self.current_self.replace(self_storage.clone());
        self.local_constants.push(local_constants);
        self.recursion_depth += 1;
        let outcome = self.execute_block(&mut frame, &routine.body);
        self.recursion_depth -= 1;
        self.local_constants.pop();
        self.references = previous_references;
        self.current_class = previous_class;
        self.current_self = previous_self;
        self.pointers.retain(|_, target| {
            !target_root_name(target)
                .is_some_and(|root| frame_scoped_storage.iter().any(|name| name == root))
        });
        let outcome = outcome?;
        for (key, value) in &frame {
            if caller.contains_key(key) {
                caller.insert(key.clone(), value.clone());
            }
        }
        let updated_object = frame
            .get(&self_storage)
            .cloned()
            .ok_or_else(|| runtime_error("method lost its current object"))?;
        self.assign_target(&target, updated_object, caller)?;

        match (routine.return_type, outcome) {
            (Some(type_name), Flow::Return(Some(value)))
                if value_matches_type(&value, &type_name, &self.program.types) =>
            {
                Ok(Some(value))
            }
            (Some(type_name), Flow::Return(Some(_))) => Err(runtime_error(format!(
                "return value does not match {type_name}"
            ))),
            (Some(_), _) => Err(runtime_error(format!(
                "function `{}` did not return a value",
                routine.name
            ))),
            (None, Flow::Return(_)) => Err(runtime_error(format!(
                "procedure `{}` cannot return a value",
                routine.name
            ))),
            (None, Flow::Next) => Ok(None),
        }
    }

    fn method_from_class(
        &self,
        class_name: &str,
        method_name: &str,
    ) -> Result<ClassMethod, RuntimeError> {
        let mut current = Some(normalize(class_name));
        while let Some(name) = current {
            let class = self
                .program
                .classes
                .get(&name)
                .ok_or_else(|| runtime_error(format!("unknown class `{name}`")))?;
            if let Some(method) = class.methods.get(&normalize(method_name)) {
                return Ok(method.clone());
            }
            current = class.parent.clone();
        }
        Err(runtime_error(format!(
            "class `{class_name}` has no method `{method_name}`"
        )))
    }

    fn create_object(
        &mut self,
        variables: &mut HashMap<String, Value>,
        class_name: &str,
        args: &[Expr],
    ) -> Result<Value, RuntimeError> {
        let object = self
            .program
            .types
            .get(&normalize(class_name))
            .cloned()
            .ok_or_else(|| runtime_error(format!("unknown class `{class_name}`")))?;
        if !matches!(object, Value::Object { .. }) {
            return Err(runtime_error(format!("`{class_name}` is not a class")));
        }
        self.reference_sequence = self.reference_sequence.wrapping_add(1);
        let temporary = format!("\0cambridge_new_{}", self.reference_sequence);
        variables.insert(temporary.clone(), object);
        let constructor = self.method_from_class(class_name, "NEW").is_ok();
        let construction = if constructor {
            self.call_method_target(
                variables,
                Target::Variable(temporary.clone()),
                &normalize(class_name),
                "NEW",
                args,
                false,
            )
            .map(|_| ())
        } else if args.is_empty() {
            Ok(())
        } else {
            Err(runtime_error(format!(
                "class `{class_name}` has no constructor accepting arguments"
            )))
        };
        let result = variables
            .remove(&temporary)
            .ok_or_else(|| runtime_error("object construction lost its temporary storage"));
        construction?;
        result
    }

    fn call_routine(
        &mut self,
        caller: &mut HashMap<String, Value>,
        name: &str,
        args: &[Expr],
        expect_function: bool,
    ) -> Result<Option<Value>, RuntimeError> {
        let routine = self
            .program
            .routines
            .get(&normalize(name))
            .cloned()
            .ok_or_else(|| runtime_error(format!("undefined routine `{name}`")))?;
        if routine.return_type.is_some() != expect_function {
            return Err(runtime_error(format!(
                "routine `{}` called in the wrong context",
                routine.name
            )));
        }
        if args.len() != routine.parameters.len() {
            return Err(runtime_error(format!(
                "`{}` expects {} argument(s), received {}",
                routine.name,
                routine.parameters.len(),
                args.len()
            )));
        }
        if self.recursion_depth >= self.recursion_limit {
            return Err(runtime_error("routine recursion limit exceeded"));
        }
        let mut evaluated_args = Vec::with_capacity(args.len());
        let mut reference_bindings = Vec::new();
        for (parameter, argument) in routine.parameters.iter().zip(args) {
            let (value, reference_target) = if parameter.by_reference {
                let target = expression_target(argument)?;
                let target = self.freeze_target(caller, target)?;
                let target = self.aliased_target(&target).unwrap_or(target);
                if target_root_name(&target).is_some_and(|root| self.is_constant_name(root)) {
                    return Err(runtime_error("BYREF argument cannot refer to a constant"));
                }
                let value = self.target_value(&target, caller)?;
                (value, Some(target))
            } else {
                (self.evaluate(caller, argument)?, None)
            };
            if !value_matches_type(&value, &parameter.type_name, &self.program.types) {
                return Err(runtime_error(format!(
                    "argument '{}' does not match {}",
                    parameter.name, parameter.type_name
                )));
            }
            if let Some(target) = reference_target {
                reference_bindings.push((normalize(&parameter.name), target));
            }
            evaluated_args.push(value);
        }
        let local_declarations = declared_local_initializers(&routine.body);
        let local_constants = declared_local_constants(&routine.body)
            .into_iter()
            .collect::<HashMap<_, _>>();
        let locals = local_declarations
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        let mut frame = caller.clone();
        let parameter_names: Vec<String> = routine
            .parameters
            .iter()
            .map(|parameter| normalize(&parameter.name))
            .collect();
        let mut references = self.references.clone();
        for parameter in &parameter_names {
            references.remove(parameter);
        }
        for local in &locals {
            references.remove(local);
        }
        let mut frame_scoped_storage = Vec::new();
        for (parameter, value) in routine.parameters.iter().zip(evaluated_args) {
            let name = normalize(&parameter.name);
            let storage = if parameter.by_reference {
                let actual = reference_bindings
                    .iter()
                    .find(|(bound_name, _)| bound_name == &name)
                    .map(|(_, target)| target.clone())
                    .ok_or_else(|| runtime_error("BYREF parameter binding was removed"))?;
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let alias = format!("\0cambridge_reference_{}", self.reference_sequence);
                references.insert(alias.clone(), actual);
                Target::Variable(alias)
            } else {
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
                frame.insert(hidden.clone(), value);
                frame_scoped_storage.push(hidden.clone());
                Target::Variable(hidden)
            };
            references.insert(name, storage);
        }
        for (local, value) in &local_declarations {
            self.reference_sequence = self.reference_sequence.wrapping_add(1);
            let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
            frame.insert(hidden.clone(), value.clone());
            frame_scoped_storage.push(hidden.clone());
            references.insert(local.clone(), Target::Variable(hidden));
        }
        let previous_references = std::mem::replace(&mut self.references, references);
        self.local_constants.push(local_constants);
        self.recursion_depth += 1;
        let outcome = self.execute_block(&mut frame, &routine.body);
        self.recursion_depth -= 1;
        self.local_constants.pop();
        self.references = previous_references;
        self.pointers.retain(|_, target| {
            !target_root_name(target)
                .is_some_and(|root| frame_scoped_storage.iter().any(|name| name == root))
        });
        let outcome = outcome?;
        for (key, value) in &frame {
            if caller.contains_key(key) {
                caller.insert(key.clone(), value.clone());
            }
        }
        match (routine.return_type, outcome) {
            (Some(ty), Flow::Return(Some(value)))
                if value_matches_type(&value, &ty, &self.program.types) =>
            {
                Ok(Some(value))
            }
            (Some(ty), Flow::Return(Some(_))) => {
                Err(runtime_error(format!("return value does not match {ty}")))
            }
            (Some(_), _) => Err(runtime_error(format!(
                "function `{}` did not return a value",
                routine.name
            ))),
            (None, Flow::Return(_)) => Err(runtime_error(format!(
                "procedure `{}` cannot return a value",
                routine.name
            ))),
            (None, Flow::Next) => Ok(None),
        }
    }
}

fn expression_target(expression: &Expr) -> Result<Target, RuntimeError> {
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
        Target::Variable(name) | Target::Index(name, _) => Some(name),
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

fn declared_local_initializers(body: &[Stmt]) -> Vec<(String, Value)> {
    fn visit(body: &[Stmt], output: &mut Vec<(String, Value)>) {
        for statement in body {
            match statement {
                Stmt::Declare(name, value) => output.push((normalize(name), value.clone())),
                Stmt::If(_, yes, no) => {
                    visit(yes, output);
                    visit(no, output);
                }
                Stmt::Case(_, arms) => {
                    for arm in arms {
                        visit(&arm.body, output);
                    }
                }
                Stmt::For(_, _, _, _, nested)
                | Stmt::While(_, nested)
                | Stmt::Repeat(nested, _) => visit(nested, output),
                _ => {}
            }
        }
    }
    let mut output = Vec::new();
    visit(body, &mut output);
    output
}

fn declared_local_constants(body: &[Stmt]) -> Vec<(String, Value)> {
    fn visit(body: &[Stmt], output: &mut Vec<(String, Value)>) {
        for statement in body {
            match statement {
                Stmt::Constant(name, value) => output.push((normalize(name), value.clone())),
                Stmt::If(_, yes, no) => {
                    visit(yes, output);
                    visit(no, output);
                }
                Stmt::Case(_, arms) => {
                    for arm in arms {
                        visit(&arm.body, output);
                    }
                }
                Stmt::For(_, _, _, _, nested)
                | Stmt::While(_, nested)
                | Stmt::Repeat(nested, _) => visit(nested, output),
                _ => {}
            }
        }
    }
    let mut output = Vec::new();
    visit(body, &mut output);
    output
}

fn builtin<H: Host>(
    name: &str,
    args: &[Expr],
    variables: &mut HashMap<String, Value>,
    runtime: &mut Runtime<'_, H>,
) -> Result<Option<Value>, RuntimeError> {
    let key = normalize(name);
    if !matches!(
        key.as_str(),
        "length" | "right" | "mid" | "lcase" | "ucase" | "int" | "rand" | "eof"
    ) {
        return Ok(None);
    }
    let values = args
        .iter()
        .map(|arg| runtime.evaluate(variables, arg))
        .collect::<Result<Vec<_>, _>>()?;
    let value = match key.as_str() {
        "eof" => {
            if values.len() != 1 {
                return Err(runtime_error("EOF expects one file identifier"));
            }
            let Value::String(path) = &values[0] else {
                return Err(runtime_error("EOF expects a STRING file identifier"));
            };
            Some(Value::Boolean(runtime.file_eof(path)?))
        }
        "length" => {
            if values.len() != 1 {
                return Err(runtime_error("LENGTH expects one argument"));
            }
            let Value::String(text) = &values[0] else {
                return Err(runtime_error("LENGTH expects a STRING"));
            };
            Some(Value::Integer(text.chars().count() as i64))
        }
        "right" => {
            if values.len() != 2 {
                return Err(runtime_error("RIGHT expects two arguments"));
            }
            let Value::String(text) = &values[0] else {
                return Err(runtime_error("RIGHT expects a STRING and an INTEGER"));
            };
            let count = as_integer(values[1].clone())?;
            if count < 0 {
                return Err(runtime_error("RIGHT length is outside the string"));
            }
            let count = usize::try_from(count)
                .map_err(|_| runtime_error("RIGHT length is outside the string"))?;
            let byte_start = if count == 0 {
                text.len()
            } else {
                text.char_indices()
                    .rev()
                    .nth(count - 1)
                    .map(|(byte_index, _)| byte_index)
                    .ok_or_else(|| runtime_error("RIGHT length is outside the string"))?
            };
            Some(Value::String(text[byte_start..].to_owned()))
        }
        "mid" => {
            if values.len() != 3 {
                return Err(runtime_error("MID expects three arguments"));
            }
            let Value::String(text) = &values[0] else {
                return Err(runtime_error("MID expects a STRING"));
            };
            let start = as_integer(values[1].clone())?;
            let count = as_integer(values[2].clone())?;
            if start < 1 || count < 0 {
                return Err(runtime_error("MID range is outside the string"));
            }
            let start = usize::try_from(start - 1)
                .map_err(|_| runtime_error("MID range is outside the string"))?;
            let count = usize::try_from(count)
                .map_err(|_| runtime_error("MID range is outside the string"))?;
            let end = start
                .checked_add(count)
                .ok_or_else(|| runtime_error("MID range is outside the string"))?;
            let byte_start = character_boundary(text, start)
                .ok_or_else(|| runtime_error("MID range is outside the string"))?;
            let byte_end = character_boundary(text, end)
                .ok_or_else(|| runtime_error("MID range is outside the string"))?;
            Some(Value::String(text[byte_start..byte_end].to_owned()))
        }
        "lcase" | "ucase" => {
            if values.len() != 1 {
                return Err(runtime_error(format!(
                    "{} expects one argument",
                    key.to_ascii_uppercase()
                )));
            }
            let Value::Character(character) = values[0] else {
                return Err(runtime_error(format!(
                    "{} expects a CHAR",
                    key.to_ascii_uppercase()
                )));
            };
            let result = if key == "lcase" {
                character.to_lowercase().next().unwrap_or(character)
            } else {
                character.to_uppercase().next().unwrap_or(character)
            };
            Some(Value::Character(result))
        }
        "int" => {
            if values.len() != 1 {
                return Err(runtime_error("INT expects one argument"));
            }
            Some(Value::Integer(as_number(values[0].clone())?.trunc() as i64))
        }
        "rand" => {
            if values.len() != 1 {
                return Err(runtime_error("RAND expects one argument"));
            }
            let upper = as_number(values[0].clone())?;
            if upper <= 0.0 || !upper.is_finite() {
                return Err(runtime_error(
                    "RAND upper limit must be positive and finite",
                ));
            }
            let result = runtime.host.random(upper).map_err(runtime_error)?;
            if !result.is_finite() || result < 0.0 || result >= upper {
                return Err(runtime_error("host RAND value must be in [0, upper)"));
            }
            Some(Value::Real(result))
        }
        _ => unreachable!("recognized built-in name"),
    };
    Ok(value)
}

fn character_boundary(text: &str, index: usize) -> Option<usize> {
    if index == 0 {
        return Some(0);
    }
    let mut count = 0;
    for (byte_index, _) in text.char_indices() {
        if count == index {
            return Some(byte_index);
        }
        count += 1;
    }
    (count == index).then_some(text.len())
}

fn assign_target_type(expected: &Value, value: Value) -> Result<Value, RuntimeError> {
    match (expected, value) {
        (Value::Integer(_), Value::Integer(n)) => Ok(Value::Integer(n)),
        (Value::Real(_), Value::Integer(n)) => Ok(Value::Real(n as f64)),
        (Value::Real(_), Value::Real(n)) => Ok(Value::Real(n)),
        (Value::Character(_), Value::Character(c)) => Ok(Value::Character(c)),
        (Value::String(_), Value::String(s)) => Ok(Value::String(s)),
        (Value::Boolean(_), Value::Boolean(b)) => Ok(Value::Boolean(b)),
        (Value::Date(_), Value::Date(date)) => Ok(Value::Date(date)),
        (
            Value::Pointer {
                type_name: expected_type,
                target_type: expected_target,
                ..
            },
            Value::Pointer {
                target_type,
                address,
                ..
            },
        ) if expected_target == &target_type => Ok(Value::Pointer {
            type_name: expected_type.clone(),
            target_type,
            address,
        }),
        (
            Value::Set {
                type_name: expected_type,
                element_type,
                ..
            },
            Value::Set {
                type_name, values, ..
            },
        ) if expected_type == &type_name => {
            let mut coerced = Vec::new();
            for value in values {
                let value = assign_target_type(element_type, value)?;
                if !coerced.contains(&value) {
                    coerced.push(value);
                }
            }
            Ok(Value::Set {
                type_name,
                element_type: element_type.clone(),
                values: coerced,
            })
        }
        (
            Value::Enumeration {
                type_name: expected_type,
                members: expected_members,
                ..
            },
            Value::Enumeration {
                type_name,
                member,
                ordinal,
                members,
            },
        ) if expected_type == &type_name && expected_members == &members => {
            Ok(Value::Enumeration {
                type_name,
                member,
                ordinal,
                members,
            })
        }
        (
            Value::Record {
                type_name: expected_name,
                fields: expected_fields,
            },
            Value::Record { type_name, fields },
        ) => {
            if expected_name != &type_name || expected_fields.len() != fields.len() {
                return Err(runtime_error("record assignment requires matching types"));
            }
            let mut coerced = Vec::with_capacity(fields.len());
            for ((expected_name, expected), (field_name, value)) in
                expected_fields.iter().zip(fields)
            {
                if expected_name != &field_name {
                    return Err(runtime_error(
                        "record fields do not match their declared order",
                    ));
                }
                coerced.push((field_name, assign_target_type(expected, value)?));
            }
            Ok(Value::Record {
                type_name,
                fields: coerced,
            })
        }
        (
            Value::Object {
                class_name: expected_class,
                fields: expected_fields,
            },
            Value::Object { class_name, fields },
        ) => {
            if expected_class != &class_name || expected_fields.len() != fields.len() {
                return Err(runtime_error("object assignment requires matching classes"));
            }
            let mut coerced = Vec::with_capacity(fields.len());
            for ((expected_name, expected), (field_name, value)) in
                expected_fields.iter().zip(fields)
            {
                if expected_name != &field_name {
                    return Err(runtime_error(
                        "object properties do not match their declaration",
                    ));
                }
                coerced.push((field_name, assign_target_type(expected, value)?));
            }
            Ok(Value::Object {
                class_name,
                fields: coerced,
            })
        }
        (
            Value::Array {
                bounds: expected_bounds,
                values: expected_values,
            },
            Value::Array { bounds, values },
        ) => {
            if expected_bounds != &bounds || expected_values.len() != values.len() {
                return Err(runtime_error("array assignment requires matching bounds"));
            }
            let mut coerced = Vec::with_capacity(values.len());
            for (expected, value) in expected_values.iter().zip(values) {
                coerced.push(assign_target_type(expected, value)?);
            }
            Ok(Value::Array {
                bounds,
                values: coerced,
            })
        }
        _ => Err(runtime_error("assigned value has the wrong data type")),
    }
}

fn value_matches_type(value: &Value, type_name: &str, types: &HashMap<String, Value>) -> bool {
    default_value(type_name, types)
        .is_some_and(|expected| assign_target_type(&expected, value.clone()).is_ok())
}

fn as_number(value: Value) -> Result<f64, RuntimeError> {
    match value {
        Value::Integer(n) => Ok(n as f64),
        Value::Real(n) => Ok(n),
        _ => Err(runtime_error("numeric value expected")),
    }
}
fn as_integer(value: Value) -> Result<i64, RuntimeError> {
    match value {
        Value::Integer(n) => Ok(n),
        _ => Err(runtime_error("INTEGER value expected")),
    }
}
fn as_bool(value: Value) -> Result<bool, RuntimeError> {
    if let Value::Boolean(b) = value {
        Ok(b)
    } else {
        Err(runtime_error("BOOLEAN value expected"))
    }
}
fn negate(value: Value) -> Result<Value, RuntimeError> {
    match value {
        Value::Integer(n) => n
            .checked_neg()
            .map(Value::Integer)
            .ok_or_else(|| runtime_error("integer negation overflow")),
        Value::Real(n) => Ok(Value::Real(-n)),
        _ => Err(runtime_error("numeric value expected")),
    }
}

fn coerce_assignment(expected: &Value, value: Value) -> Result<Value, RuntimeError> {
    assign_target_type(expected, value)
}

fn binary(left: Value, op: Op, right: Value) -> Result<Value, RuntimeError> {
    use Op::*;
    match op {
        Add => match (&left, &right) {
            (value @ Value::Enumeration { .. }, Value::Integer(offset)) => {
                shift_enumeration(value, *offset)
            }
            (Value::Integer(a), Value::Integer(b)) => a
                .checked_add(*b)
                .map(Value::Integer)
                .ok_or_else(|| runtime_error("integer addition overflow")),
            (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                Ok(Value::Real(as_number(left)? + as_number(right)?))
            }
            _ => Err(runtime_error("`+` expects numeric values")),
        },
        Sub => match (&left, &right) {
            (value @ Value::Enumeration { .. }, Value::Integer(offset)) => offset
                .checked_neg()
                .ok_or_else(|| runtime_error("enumerated value offset overflow"))
                .and_then(|offset| shift_enumeration(value, offset)),
            (Value::Integer(a), Value::Integer(b)) => a
                .checked_sub(*b)
                .map(Value::Integer)
                .ok_or_else(|| runtime_error("integer subtraction overflow")),
            (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                Ok(Value::Real(as_number(left)? - as_number(right)?))
            }
            _ => Err(runtime_error("`-` expects numeric values")),
        },
        Mul => match (&left, &right) {
            (Value::Integer(a), Value::Integer(b)) => a
                .checked_mul(*b)
                .map(Value::Integer)
                .ok_or_else(|| runtime_error("integer multiplication overflow")),
            (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                Ok(Value::Real(as_number(left)? * as_number(right)?))
            }
            _ => Err(runtime_error("`*` expects numeric values")),
        },
        Div => {
            let divisor = as_number(right)?;
            if divisor == 0.0 {
                Err(runtime_error("division by zero"))
            } else {
                Ok(Value::Real(as_number(left)? / divisor))
            }
        }
        IntDiv | Mod => {
            let a = as_integer(left)?;
            let b = as_integer(right)?;
            if b == 0 {
                return Err(runtime_error("integer division by zero"));
            }
            if op == IntDiv {
                a.checked_div(b)
                    .map(Value::Integer)
                    .ok_or_else(|| runtime_error("integer division overflow"))
            } else {
                a.checked_rem(b)
                    .map(Value::Integer)
                    .ok_or_else(|| runtime_error("integer remainder overflow"))
            }
        }
        Concat => match (left, right) {
            (Value::String(mut a), Value::String(b)) => {
                a.push_str(&b);
                Ok(Value::String(a))
            }
            _ => Err(runtime_error("`&` concatenates two STRING values")),
        },
        Eq => Ok(Value::Boolean(values_equal(&left, &right))),
        Ne => Ok(Value::Boolean(!values_equal(&left, &right))),
        Lt | Le | Gt | Ge => {
            let ordering = match (&left, &right) {
                (Value::Integer(a), Value::Integer(b)) => Some(a.cmp(b)),
                (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                    as_number(left)?.partial_cmp(&as_number(right)?)
                }
                (Value::Character(a), Value::Character(b)) => Some(a.cmp(b)),
                (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
                (Value::Date(Some(a)), Value::Date(Some(b))) => Some(a.cmp(b)),
                (
                    Value::Enumeration {
                        type_name: left_type,
                        ordinal: left_ordinal,
                        ..
                    },
                    Value::Enumeration {
                        type_name: right_type,
                        ordinal: right_ordinal,
                        ..
                    },
                ) if left_type == right_type => Some(left_ordinal.cmp(right_ordinal)),
                _ => None,
            }
            .ok_or_else(|| runtime_error("comparison requires compatible scalar values"))?;
            Ok(Value::Boolean(match op {
                Lt => ordering.is_lt(),
                Le => !ordering.is_gt(),
                Gt => ordering.is_gt(),
                _ => !ordering.is_lt(),
            }))
        }
        And => Ok(Value::Boolean(as_bool(left)? && as_bool(right)?)),
        Or => Ok(Value::Boolean(as_bool(left)? || as_bool(right)?)),
    }
}

fn shift_enumeration(value: &Value, offset: i64) -> Result<Value, RuntimeError> {
    let Value::Enumeration {
        type_name,
        ordinal,
        members,
        ..
    } = value
    else {
        return Err(runtime_error("enumerated value expected"));
    };
    let target = (*ordinal as i128) + (offset as i128);
    if target < 0 || target >= members.len() as i128 {
        return Err(runtime_error(
            "enumerated value offset is outside its declared range",
        ));
    }
    let ordinal = target as usize;
    Ok(Value::Enumeration {
        type_name: type_name.clone(),
        member: members[ordinal].clone(),
        ordinal,
        members: members.clone(),
    })
}

fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Integer(a), Value::Real(b)) | (Value::Real(b), Value::Integer(a)) => {
            (*a as f64) == *b
        }
        (
            Value::Set {
                type_name: left_type,
                values: left_values,
                ..
            },
            Value::Set {
                type_name: right_type,
                values: right_values,
                ..
            },
        ) => {
            left_type == right_type
                && left_values.len() == right_values.len()
                && left_values.iter().all(|value| right_values.contains(value))
        }
        (
            Value::Pointer {
                target_type: left_type,
                address: left_address,
                ..
            },
            Value::Pointer {
                target_type: right_type,
                address: right_address,
                ..
            },
        ) => left_type == right_type && left_address == right_address,
        _ => left == right,
    }
}

fn runtime_error(message: impl ToString) -> RuntimeError {
    RuntimeError {
        message: message.to_string(),
    }
}
