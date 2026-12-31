use super::*;

impl<H: Host> Runtime<'_, H> {
    pub(super) fn execute_block(
        &mut self,
        variables: &mut HashMap<String, Value>,
        body: &[Stmt],
    ) -> Result<Flow, RuntimeError> {
        self.check_execution_stack()?;
        for statement in body {
            let (line, statement) = match statement {
                Stmt::Located(line, inner) => (*line, inner.as_ref()),
                _ => (0, statement),
            };
            self.steps += 1;
            if self.steps > self.step_limit {
                self.error_line = self.error_line.or((line != 0).then_some(line));
                return Err(runtime_error("execution step limit exceeded"));
            }
            let result = self
                .debug_before(line, variables)
                .and_then(|()| self.execute_statement(variables, statement, line));
            let flow = match result {
                Ok(flow) => flow,
                Err(error) => {
                    self.error_line = self.error_line.or((line != 0).then_some(line));
                    return Err(error);
                }
            };
            if let Flow::Return(_) = flow {
                return Ok(flow);
            }
        }
        Ok(Flow::Next)
    }

    fn execute_statement(
        &mut self,
        variables: &mut HashMap<String, Value>,
        statement: &Stmt,
        line: usize,
    ) -> Result<Flow, RuntimeError> {
        match statement {
            Stmt::Located(_, _) => unreachable!("nested statement location"),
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
                let target = self.freeze_target(variables, target.clone())?;
                let current = self.target_value(&target, variables)?;
                let value = self.host.input_value(&current).map_err(runtime_error)?;
                let value = assign_target_type(&current, value)?;
                self.assign_target(&target, value, variables)?;
            }
            Stmt::Output(expressions) => {
                let mut text = String::new();
                for expression in expressions {
                    text.push_str(&self.evaluate(variables, expression)?.to_string());
                }
                self.host.output(&text).map_err(runtime_error)?;
            }
            Stmt::If(..) | Stmt::Case(..) | Stmt::For(..) | Stmt::While(..) | Stmt::Repeat(..) => {
                match self.execute_control_statement(variables, statement, line)? {
                    Flow::Next => {}
                    flow @ Flow::Return(_) => return Ok(flow),
                }
            }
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
                let current_class = self
                    .current_class
                    .clone()
                    .ok_or_else(|| runtime_error("SUPER is only valid inside a class method"))?;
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
                let target = self.freeze_target(variables, target.clone())?;
                if !matches!(self.target_value(&target, variables)?, Value::String(_)) {
                    return Err(runtime_error("READFILE destination must be a STRING"));
                }
                let line = self
                    .host
                    .read_file_line(&path)
                    .map_err(runtime_error)?
                    .ok_or_else(|| runtime_error("READFILE reached the end of file"))?;
                self.assign_target(&target, Value::String(line), variables)?;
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
                let target = self.freeze_target(variables, target.clone())?;
                if !matches!(self.target_value(&target, variables)?, Value::Record { .. }) {
                    return Err(runtime_error("GETRECORD destination must be a record"));
                }
                let record = self.host.read_record(&path).map_err(runtime_error)?;
                self.assign_target(&target, record, variables)?;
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
        Ok(Flow::Next)
    }

    fn execute_control_statement(
        &mut self,
        variables: &mut HashMap<String, Value>,
        statement: &Stmt,
        line: usize,
    ) -> Result<Flow, RuntimeError> {
        match statement {
            Stmt::If(condition, yes, no) => {
                let branch = if as_bool(&self.evaluate(variables, condition)?)? {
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
                        let above = as_bool(&binary(selected.clone(), Op::Ge, lower)?)?;
                        let below = as_bool(&binary(selected.clone(), Op::Le, upper)?)?;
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
                if self.is_constant_name(&key) {
                    return Err(runtime_error(format!(
                        "constant `{name}` cannot be changed"
                    )));
                }
                let target = self.freeze_target(variables, Target::Variable(key))?;
                if !matches!(self.target_value(&target, variables)?, Value::Integer(_)) {
                    return Err(runtime_error("FOR counter must be an INTEGER"));
                }
                let mut value = as_integer(self.evaluate(variables, start)?)?;
                let end = as_integer(self.evaluate(variables, end)?)?;
                let step = as_integer(self.evaluate(variables, step)?)?;
                if step == 0 {
                    return Err(runtime_error("FOR step cannot be zero"));
                }
                let mut first = true;
                while if step > 0 { value <= end } else { value >= end } {
                    if !first {
                        self.debug_before(line, variables)?;
                    }
                    first = false;
                    self.loop_tick()?;
                    self.assign_target(&target, Value::Integer(value), variables)?;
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
                let mut first = true;
                loop {
                    if !first {
                        self.debug_before(line, variables)?;
                    }
                    first = false;
                    if !as_bool(&self.evaluate(variables, condition)?)? {
                        break;
                    }
                    self.loop_tick()?;
                    match self.execute_block(variables, body)? {
                        Flow::Next => {}
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
            }
            Stmt::Repeat(body, condition) => {
                let mut first = true;
                loop {
                    if !first {
                        self.debug_before(line, variables)?;
                    }
                    first = false;
                    self.loop_tick()?;
                    match self.execute_block(variables, body)? {
                        Flow::Next => {}
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                    if as_bool(&self.evaluate(variables, condition)?)? {
                        break;
                    }
                }
            }
            _ => unreachable!("execute_control_statement received an unrelated statement"),
        }
        Ok(Flow::Next)
    }

    pub(super) fn loop_tick(&mut self) -> Result<(), RuntimeError> {
        self.debug_poll()?;
        self.steps += 1;
        if self.steps > self.step_limit {
            Err(runtime_error("execution step limit exceeded"))
        } else {
            Ok(())
        }
    }
}
