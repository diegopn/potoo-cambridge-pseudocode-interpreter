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
                let (name, value) = parse_declaration(&source[8..], line, &self.types)?;
                body.push(Stmt::Declare(name, value).located(line));
            } else if upper.starts_with("CONSTANT ") {
                if self.routine_body_depth == 0 {
                    return Err(diag(
                        line,
                        1,
                        "CONSTANT inside a control block must be declared in a routine",
                    ));
                }
                body.push(
                    parse_constant_declaration(&source[9..], line)
                        .map(|(name, value)| Stmt::Constant(name, value).located(line))?,
                );
            } else {
                body.push(self.statement(line, &source)?);
            }
        }
        Ok(body)
    }

    pub(super) fn statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        self.statement_inner(line, source)
            .map(|statement| statement.located(line))
    }

    fn statement_inner(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        if starts_with_ascii_case(source, "IF ") {
            return self.if_statement(line, source);
        }
        if starts_with_ascii_case(source, "CASE OF ") {
            return self.case_statement(line, source);
        }
        if starts_with_ascii_case(source, "FOR ") {
            return self.for_statement(line, source);
        }
        if starts_with_ascii_case(source, "WHILE ") {
            return self.while_statement(line, source);
        }
        if eq(source, "REPEAT") {
            return self.repeat_statement(line);
        }
        if starts_with_ascii_case(source, "OPENFILE ") {
            let rest = source[9..].trim();
            let Some(for_at) = find_word(rest, "FOR") else {
                return Err(diag(line, 1, "OPENFILE requires FOR and a file mode"));
            };
            let path = ExprParser::parse(rest[..for_at].trim(), line)?;
            let mode = match rest[for_at + 3..].trim().to_ascii_uppercase().as_str() {
                "READ" => FileMode::Read,
                "WRITE" => FileMode::Write,
                "APPEND" => FileMode::Append,
                "RANDOM" => FileMode::Random,
                mode => return Err(diag(line, for_at + 4, format!("unknown file mode {mode}"))),
            };
            return Ok(Stmt::OpenFile(path, mode));
        }
        if starts_with_ascii_case(source, "READFILE ") {
            let parts = split_commas(&source[9..]);
            if parts.len() != 2 {
                return Err(diag(
                    line,
                    1,
                    "READFILE requires a file and destination variable",
                ));
            }
            return Ok(Stmt::ReadFile(
                ExprParser::parse(parts[0].trim(), line)?,
                parse_target(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "WRITEFILE ") {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(diag(
                    line,
                    1,
                    "WRITEFILE requires a file and one line of data",
                ));
            }
            return Ok(Stmt::WriteFile(
                ExprParser::parse(parts[0].trim(), line)?,
                ExprParser::parse(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "CLOSEFILE ") {
            return Ok(Stmt::CloseFile(ExprParser::parse(
                source[10..].trim(),
                line,
            )?));
        }
        if starts_with_ascii_case(source, "SEEK ") {
            let parts = split_commas(&source[5..]);
            if parts.len() != 2 {
                return Err(diag(line, 1, "SEEK requires a file and record address"));
            }
            return Ok(Stmt::Seek(
                ExprParser::parse(parts[0].trim(), line)?,
                ExprParser::parse(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "GETRECORD ") {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(diag(
                    line,
                    1,
                    "GETRECORD requires a file and destination variable",
                ));
            }
            return Ok(Stmt::GetRecord(
                ExprParser::parse(parts[0].trim(), line)?,
                parse_target(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "PUTRECORD ") {
            let parts = split_commas(&source[10..]);
            if parts.len() != 2 {
                return Err(diag(line, 1, "PUTRECORD requires a file and record value"));
            }
            return Ok(Stmt::PutRecord(
                ExprParser::parse(parts[0].trim(), line)?,
                ExprParser::parse(parts[1].trim(), line)?,
            ));
        }
        if starts_with_ascii_case(source, "INPUT ") {
            return Ok(Stmt::Input(parse_target(source[6..].trim(), line)?));
        }
        if starts_with_ascii_case(source, "OUTPUT ") {
            let expressions = split_commas(&source[7..])
                .into_iter()
                .map(|s| ExprParser::parse(s.trim(), line))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Stmt::Output(expressions));
        }
        if starts_with_ascii_case(source, "CALL ") {
            return self.call_statement(line, source);
        }
        if starts_with_ascii_case(source, "SUPER.") {
            return self.super_call_statement(line, source);
        }
        if source.eq_ignore_ascii_case("RETURN") || starts_with_ascii_case(source, "RETURN ") {
            return self.return_statement(line, source);
        }
        if let Some(position) = assignment_arrow(source) {
            let width = if source[position..].starts_with('←') {
                '←'.len_utf8()
            } else {
                2
            };
            let target = parse_target(source[..position].trim(), line)?;
            let value = ExprParser::parse(source[position + width..].trim(), line)?;
            return Ok(Stmt::Assign(target, value));
        }
        if let Some(statement) = self.method_call_statement(line, source) {
            return Ok(statement);
        }
        Err(diag(line, 1, format!("unsupported statement `{source}`")))
    }

    fn if_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let then =
            find_ascii_case(source, " THEN").ok_or_else(|| diag(line, 1, "IF requires THEN"))?;
        let condition = ExprParser::parse(source[3..then].trim(), line)?;
        let yes = self.block_until(&["ELSE", "ENDIF"])?;
        let no = if self.at < self.lines.len() && eq(&self.lines[self.at].1, "ELSE") {
            self.at += 1;
            self.block_until(&["ENDIF"])?
        } else {
            Vec::new()
        };
        if self.at >= self.lines.len() || !eq(&self.lines[self.at].1, "ENDIF") {
            return Err(diag(line, 1, "IF is missing ENDIF"));
        }
        self.at += 1;
        Ok(Stmt::If(condition, yes, no))
    }

    fn case_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let selector = ExprParser::parse(source[8..].trim(), line)?;
        let mut arms = Vec::new();
        let mut otherwise_seen = false;
        while self.at < self.lines.len() {
            let (arm_line, text) = self.lines[self.at];
            if eq(&text, "ENDCASE") {
                self.at += 1;
                return Ok(Stmt::Case(selector, arms));
            }
            let Some(colon) = case_colon(&text) else {
                return Err(diag(
                    arm_line,
                    1,
                    "CASE branch requires a label followed by `:`",
                ));
            };
            let label = text[..colon].trim();
            if otherwise_seen {
                return Err(diag(arm_line, 1, "OTHERWISE must be the final CASE branch"));
            }
            let (lower, upper_bound) = if eq(label, "OTHERWISE") {
                otherwise_seen = true;
                (None, None)
            } else if let Some(range) = find_word(label, "TO") {
                (
                    Some(ExprParser::parse(label[..range].trim(), arm_line)?),
                    Some(ExprParser::parse(label[range + 2..].trim(), arm_line)?),
                )
            } else {
                (Some(ExprParser::parse(label, arm_line)?), None)
            };
            self.at += 1;
            let mut statements = Vec::new();
            let inline = text[colon + 1..].trim();
            if !inline.is_empty() {
                statements.push(self.statement(arm_line, inline)?);
            }
            while self.at < self.lines.len() {
                let (next_line, next) = self.lines[self.at];
                if eq(&next, "ENDCASE") || case_colon(&next).is_some() {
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
        Err(diag(line, 1, "CASE is missing ENDCASE"))
    }

    fn for_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let body_text = &source[4..];
        let arrow = body_text.find('←').or_else(|| body_text.find("<-"));
        let Some(arrow) = arrow else {
            return Err(diag(line, 1, "FOR requires an assignment arrow"));
        };
        let name = body_text[..arrow].trim().to_owned();
        let arrow_width = if body_text[arrow..].starts_with('←') {
            '←'.len_utf8()
        } else {
            2
        };
        let rest = body_text[arrow + arrow_width..].trim();
        let upper_rest = rest.to_ascii_uppercase();
        let to = upper_rest
            .find(" TO ")
            .ok_or_else(|| diag(line, arrow + 1, "FOR requires TO"))?;
        let start = ExprParser::parse(rest[..to].trim(), line)?;
        let after_to = &rest[to + 4..];
        let step_pos = after_to.to_ascii_uppercase().find(" STEP ");
        let (end_text, step_text) = if let Some(pos) = step_pos {
            (&after_to[..pos], &after_to[pos + 6..])
        } else {
            (after_to, "1")
        };
        let end = ExprParser::parse(end_text.trim(), line)?;
        let step = ExprParser::parse(step_text.trim(), line)?;
        let body = self.block_until(&["NEXT"])?;
        if self.at >= self.lines.len()
            || !self.lines[self.at]
                .1
                .to_ascii_uppercase()
                .starts_with("NEXT")
        {
            return Err(diag(line, 1, "FOR is missing NEXT"));
        }
        let next_identifier = self.lines[self.at].1[4..].trim();
        if !next_identifier.is_empty() && !eq(next_identifier, &name) {
            return Err(diag(
                self.lines[self.at].0,
                5,
                "NEXT identifier does not match FOR counter",
            ));
        }
        self.at += 1;
        Ok(Stmt::For(name, start, end, step, body))
    }

    fn while_statement(&mut self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let condition_end = find_ascii_case(source, " DO").unwrap_or(source.len());
        let condition = ExprParser::parse(source[6..condition_end].trim(), line)?;
        let body = self.block_until(&["ENDWHILE"])?;
        if self.at >= self.lines.len() {
            return Err(diag(line, 1, "WHILE is missing ENDWHILE"));
        }
        self.at += 1;
        Ok(Stmt::While(condition, body))
    }

    fn repeat_statement(&mut self, line: usize) -> Result<Stmt, Diagnostic> {
        let body = self.block_until(&["UNTIL"])?;
        if self.at >= self.lines.len() {
            return Err(diag(line, 1, "REPEAT is missing UNTIL"));
        }
        let condition_line = self.lines[self.at].0;
        let condition_text = self.lines[self.at].1[5..].trim();
        let condition = ExprParser::parse(condition_text, condition_line)?;
        self.at += 1;
        Ok(Stmt::Repeat(body, condition))
    }

    fn call_statement(&self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let (name, args) = call_parts(source[5..].trim(), line)?;
        Ok(Stmt::Call(name, args))
    }

    fn super_call_statement(&self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let expression = ExprParser::parse(source, line)?;
        if let Expr::MethodCall(receiver, name, args) = expression {
            if matches!(*receiver, Expr::Variable(ref keyword) if eq(keyword, "SUPER")) {
                return Ok(Stmt::SuperCall(name, args));
            }
        }
        Err(diag(line, 1, "SUPER requires a parent-class method call"))
    }

    fn return_statement(&self, line: usize, source: &str) -> Result<Stmt, Diagnostic> {
        let rest = source[6..].trim();
        Ok(Stmt::Return(if rest.is_empty() {
            None
        } else {
            Some(ExprParser::parse(rest, line)?)
        }))
    }

    fn method_call_statement(&self, line: usize, source: &str) -> Option<Stmt> {
        let expression = ExprParser::parse(source, line).ok()?;
        matches!(expression, Expr::MethodCall(_, _, _)).then_some(Stmt::MethodCall(expression))
    }
}
