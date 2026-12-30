use super::*;

impl Parser<'_> {
    pub(super) fn block_until(&mut self, terminators: &[&str]) -> Result<Vec<Stmt>, Diagnostic> {
        let mut body = Vec::new();
        while self.at < self.lines.len() {
            let (line, source) = self.lines[self.at];
            if terminators.iter().any(|end| is_terminator(&source, end)) {
                break;
            }
            self.at += 1;
            let upper = source.to_ascii_uppercase();
            if upper.starts_with("DECLARE ") {
                let (name, value) =
                    parse_declaration(&source[8..], line, &self.types, self.raw_line(line))?;
                body.push(Stmt::Declare(name, value).located(line));
            } else if upper.starts_with("CONSTANT ") {
                if self.routine_body_depth == 0 {
                    return Err(self.error_at(
                        line,
                        source,
                        "CONSTANT inside a control block must be declared in a routine",
                    ));
                }
                body.push(
                    parse_constant_declaration(&source[9..], line, self.raw_line(line))
                        .map(|(name, value)| Stmt::Constant(name, value).located(line))?,
                );
            } else {
                body.push(self.statement(line, &source)?);
            }
        }
        Ok(body)
    }

    pub(super) fn statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        if self.statement_depth >= 16
            || self
                .stack_bounds
                .is_some_and(|bounds| !stack::has_space(Some(bounds)))
        {
            return Err(self.error_at(line, source, "statement nesting limit exceeded"));
        }
        self.statement_depth += 1;
        let result = self
            .statement_inner(line, source)
            .map(|statement| statement.located(line));
        self.statement_depth -= 1;
        result
    }

    fn statement_inner(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let head = statement_head(source, false);
        if head == Some(StatementHead::If) {
            return self.if_statement(line, source);
        }
        if head == Some(StatementHead::Case) {
            return self.case_statement(line, source);
        }
        if head == Some(StatementHead::For) {
            return self.for_statement(line, source);
        }
        if head == Some(StatementHead::While) {
            return self.while_statement(line, source);
        }
        if head == Some(StatementHead::Repeat) {
            return self.repeat_statement(line);
        }
        if head == Some(StatementHead::OpenFile) {
            let rest = source[9..].trim();
            let Some(for_at) = find_word(rest, "FOR") else {
                return Err(self.error_at(line, source, "OPENFILE requires FOR and a file mode"));
            };
            let path = self.expression(rest[..for_at].trim(), line)?;
            let mode = match rest[for_at + 3..].trim().to_ascii_uppercase().as_str() {
                "READ" => FileMode::Read,
                "WRITE" => FileMode::Write,
                "APPEND" => FileMode::Append,
                "RANDOM" => FileMode::Random,
                mode => {
                    return Err(self.error_at(
                        line,
                        rest[for_at + 3..].trim_start(),
                        format!("unknown file mode {mode}"),
                    ));
                }
            };
            return Ok(Stmt::OpenFile(path, mode));
        }
        if head == Some(StatementHead::ReadFile) {
            let parts = split_commas(&source[9..]);
            if parts.len() != 2 {
                return Err(self.error_at(
                    line,
                    source,
                    "READFILE requires a file and destination variable",
                ));
            }
            return Ok(Stmt::ReadFile(
                self.expression(parts[0].trim(), line)?,
                parse_target(parts[1].trim(), line, self.raw_line(line))?,
            ));
        }
        if head == Some(StatementHead::WriteFile) {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(self.error_at(
                    line,
                    source,
                    "WRITEFILE requires a file and one line of data",
                ));
            }
            return Ok(Stmt::WriteFile(
                self.expression(parts[0].trim(), line)?,
                self.expression(parts[1].trim(), line)?,
            ));
        }
        if head == Some(StatementHead::CloseFile) {
            return Ok(Stmt::CloseFile(self.expression(source[10..].trim(), line)?));
        }
        if head == Some(StatementHead::Seek) {
            let parts = split_commas(&source[5..]);
            if parts.len() != 2 {
                return Err(self.error_at(line, source, "SEEK requires a file and record address"));
            }
            return Ok(Stmt::Seek(
                self.expression(parts[0].trim(), line)?,
                self.expression(parts[1].trim(), line)?,
            ));
        }
        if head == Some(StatementHead::GetRecord) {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(self.error_at(
                    line,
                    source,
                    "GETRECORD requires a file and destination variable",
                ));
            }
            return Ok(Stmt::GetRecord(
                self.expression(parts[0].trim(), line)?,
                parse_target(parts[1].trim(), line, self.raw_line(line))?,
            ));
        }
        if head == Some(StatementHead::PutRecord) {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(self.error_at(
                    line,
                    source,
                    "PUTRECORD requires a file and record value",
                ));
            }
            return Ok(Stmt::PutRecord(
                self.expression(parts[0].trim(), line)?,
                self.expression(parts[1].trim(), line)?,
            ));
        }
        if head == Some(StatementHead::Input) {
            return Ok(Stmt::Input(parse_target(
                source[6..].trim(),
                line,
                self.raw_line(line),
            )?));
        }
        if head == Some(StatementHead::Output) {
            let expressions = split_commas(&source[7..])
                .into_iter()
                .map(|s| self.expression(s.trim(), line))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Stmt::Output(expressions));
        }
        if head == Some(StatementHead::Call) {
            return self.call_statement(line, source);
        }
        if head == Some(StatementHead::Super) {
            return self.super_call_statement(line, source);
        }
        if head == Some(StatementHead::Return) {
            return self.return_statement(line, source);
        }
        if let Some(position) = assignment_arrow(source) {
            let width = if source[position..].starts_with('←') {
                '←'.len_utf8()
            } else {
                2
            };
            let target = parse_target(source[..position].trim(), line, self.raw_line(line))?;
            let value = self.expression(source[position + width..].trim(), line)?;
            return Ok(Stmt::Assign(target, value));
        }
        if source.contains('.')
            && let Some(statement) = self.method_call_statement(line, source)?
        {
            return Ok(statement);
        }
        Err(self.error_at(line, source, format!("unsupported statement `{source}`")))
    }

    fn if_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let then = find_word(&source[3..], "THEN")
            .map(|position| position + 3)
            .ok_or_else(|| self.error_at(line, source, "IF requires THEN"))?;
        if !source[then + 4..].trim().is_empty() {
            return Err(self.error_at(
                line,
                source[then + 4..].trim_start(),
                "unexpected text after THEN",
            ));
        }
        let condition = self.expression(source[3..then].trim(), line)?;
        let yes = self.block_until(&["ELSE", "ENDIF"])?;
        let no = if self.at < self.lines.len() && eq(&self.lines[self.at].1, "ELSE") {
            self.at += 1;
            self.block_until(&["ENDIF"])?
        } else {
            Vec::new()
        };
        if self.at >= self.lines.len() || !eq(&self.lines[self.at].1, "ENDIF") {
            return Err(self.error_at(line, source, "IF is missing ENDIF"));
        }
        self.at += 1;
        Ok(Stmt::If(condition, yes, no))
    }

    fn case_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let selector = self.expression(source[8..].trim(), line)?;
        let mut arms = Vec::new();
        let mut otherwise_seen = false;
        while self.at < self.lines.len() {
            let (arm_line, text) = self.lines[self.at];
            if eq(&text, "ENDCASE") {
                self.at += 1;
                return Ok(Stmt::Case(selector, arms));
            }
            let Some(colon) = case_colon(&text) else {
                return Err(self.error_at(
                    arm_line,
                    text,
                    "CASE branch requires a label followed by `:`",
                ));
            };
            let label = text[..colon].trim();
            if otherwise_seen {
                return Err(self.error_at(
                    arm_line,
                    text,
                    "OTHERWISE must be the final CASE branch",
                ));
            }
            let (lower, upper_bound) = if eq(label, "OTHERWISE") {
                otherwise_seen = true;
                (None, None)
            } else if let Some(range) = find_word(label, "TO") {
                (
                    Some(self.expression(label[..range].trim(), arm_line)?),
                    Some(self.expression(label[range + 2..].trim(), arm_line)?),
                )
            } else {
                (Some(self.expression(label, arm_line)?), None)
            };
            self.at += 1;
            let mut statements = Vec::new();
            let inline = text[colon + 1..].trim();
            if !inline.is_empty() {
                statements.push(self.statement(arm_line, inline)?);
            }
            while self.at < self.lines.len() {
                let (next_line, next) = self.lines[self.at];
                if eq(&next, "ENDCASE") {
                    break;
                }
                if starts_with_ascii_case(&next, "DECLARE ") {
                    self.at += 1;
                    let (name, value) = parse_declaration(
                        &next[8..],
                        next_line,
                        &self.types,
                        self.raw_line(next_line),
                    )?;
                    statements.push(Stmt::Declare(name, value).located(next_line));
                    continue;
                }
                if starts_with_ascii_case(&next, "CONSTANT ") && self.routine_body_depth > 0 {
                    self.at += 1;
                    let (name, value) = parse_constant_declaration(
                        &next[9..],
                        next_line,
                        self.raw_line(next_line),
                    )?;
                    statements.push(Stmt::Constant(name, value).located(next_line));
                    continue;
                }
                if case_colon(&next).is_some() {
                    break;
                }
                self.at += 1;
                statements.push(self.statement(next_line, &next)?);
            }
            arms.push(CaseArm {
                lower,
                upper: upper_bound,
                body: statements,
            });
        }
        Err(self.error_at(line, source, "CASE is missing ENDCASE"))
    }

    fn for_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let body_text = &source[4..];
        let arrow = body_text
            .find(crate::ASSIGNMENT_OPERATOR)
            .or_else(|| body_text.find("<-"));
        let Some(arrow) = arrow else {
            return Err(self.error_at(line, source, "FOR requires an assignment arrow"));
        };
        let name = body_text[..arrow].trim().to_owned();
        let arrow_width = if body_text[arrow..].starts_with('←') {
            '←'.len_utf8()
        } else {
            2
        };
        let rest = body_text[arrow + arrow_width..].trim();
        let to =
            find_word(rest, "TO").ok_or_else(|| self.error_at(line, rest, "FOR requires TO"))?;
        let start = self.expression(rest[..to].trim(), line)?;
        let after_to = rest[to + 2..].trim_start();
        let step_pos = find_word(after_to, "STEP");
        let (end_text, step_text) = if let Some(pos) = step_pos {
            (&after_to[..pos], &after_to[pos + 4..])
        } else {
            (after_to, "1")
        };
        let end = self.expression(end_text.trim(), line)?;
        let step = self.expression(step_text.trim(), line)?;
        let body = self.block_until(&["NEXT"])?;
        if self.at >= self.lines.len()
            || !self.lines[self.at]
                .1
                .to_ascii_uppercase()
                .starts_with("NEXT")
        {
            return Err(self.error_at(line, source, "FOR is missing NEXT"));
        }
        let next_identifier = self.lines[self.at].1[4..].trim();
        if !next_identifier.is_empty() && !eq(next_identifier, &name) {
            return Err(self.error_at(
                self.lines[self.at].0,
                next_identifier,
                "NEXT identifier does not match FOR counter",
            ));
        }
        self.at += 1;
        Ok(Stmt::For(name, start, end, step, body))
    }

    fn while_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let rest = &source[6..];
        let condition_end = find_word(rest, "DO").unwrap_or(rest.len());
        let condition = self.expression(rest[..condition_end].trim(), line)?;
        let body = self.block_until(&["ENDWHILE"])?;
        if self.at >= self.lines.len() {
            return Err(self.error_at(line, source, "WHILE is missing ENDWHILE"));
        }
        self.at += 1;
        Ok(Stmt::While(condition, body))
    }

    fn repeat_statement(&mut self, line: usize) -> Result<Stmt, Diagnostic> {
        let body = self.block_until(&["UNTIL"])?;
        if self.at >= self.lines.len() {
            return Err(self.error_at(
                line,
                self.raw_line(line).trim_start(),
                "REPEAT is missing UNTIL",
            ));
        }
        let condition_line = self.lines[self.at].0;
        let condition_text = self.lines[self.at].1[5..].trim();
        let condition = self.expression(condition_text, condition_line)?;
        self.at += 1;
        Ok(Stmt::Repeat(body, condition))
    }

    fn call_statement(&self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let (name, args) = call_parts(source[5..].trim(), line, self.raw_line(line))?;
        Ok(Stmt::Call(name, args))
    }

    fn super_call_statement(&self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let expression = self.expression(source, line)?;
        if let Expr::MethodCall(receiver, name, args) = expression {
            if matches!(*receiver, Expr::Variable(ref keyword) if eq(keyword, "SUPER")) {
                return Ok(Stmt::SuperCall(name, args));
            }
        }
        Err(self.error_at(line, source, "SUPER requires a parent-class method call"))
    }

    fn return_statement(&self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let rest = source[6..].trim();
        Ok(Stmt::Return(if rest.is_empty() {
            None
        } else {
            Some(self.expression(rest, line)?)
        }))
    }

    fn method_call_statement(&self, line: usize, source: &str) -> Result<Option<Stmt>, Diagnostic> {
        let expression = self.expression(source, line)?;
        Ok(matches!(expression, Expr::MethodCall(_, _, _)).then_some(Stmt::MethodCall(expression)))
    }
}
