use super::super::*;

impl Parser<'_> {
    pub(in crate::implementation::syntax::parser) fn define(
        &mut self,
        source: &str,
        line: usize,
    ) -> Result<(), Diagnostic> {
        let Some((name_and_values, type_name)) = source.split_once(':') else {
            return Err(self.error_at(line, source, "expected `DEFINE Name (values) : SetType`"));
        };
        let open = name_and_values.find('(').ok_or_else(|| {
            self.error_at(
                line,
                name_and_values.trim(),
                "DEFINE requires a parenthesized value list",
            )
        })?;
        let close = name_and_values
            .rfind(')')
            .filter(|close| *close > open)
            .ok_or_else(|| {
                self.error_at(
                    line,
                    &name_and_values[open..],
                    "expected `)` after set values",
                )
            })?;
        if !name_and_values[close + 1..].trim().is_empty() {
            return Err(self.error_at(
                line,
                name_and_values[close + 1..].trim_start(),
                "unexpected text after set values",
            ));
        }
        let name = name_and_values[..open].trim();
        if !valid_identifier(name) {
            return Err(self.error_at(line, name, "invalid set name"));
        }
        let key = normalize(name);
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(self.error_at(line, name, format!("`{name}` is already declared")));
        }
        let type_source = type_name.trim();
        let type_name = normalize(type_source);
        let Some(Value::Set {
            type_name: set_type,
            element_type,
            ..
        }) = self.types.get(&type_name).cloned()
        else {
            return Err(self.error_at(
                line,
                type_source,
                format!("`{type_name}` is not a set type"),
            ));
        };
        let mut values = Vec::new();
        for item in split_commas(&name_and_values[open + 1..close]) {
            let item = item.trim();
            let expression = self.expression(item, line)?;
            let value =
                match expression {
                    Expr::Integer(n) => Value::Integer(n),
                    Expr::Real(n) => Value::Real(n),
                    Expr::Unary(Unary::Negate, value) => match *value {
                        Expr::Integer(n) => Value::Integer(n.checked_neg().ok_or_else(|| {
                            self.error_at(line, item, "integer negation overflow")
                        })?),
                        Expr::Real(n) => Value::Real(-n),
                        _ => {
                            return Err(self.error_at(
                                line,
                                item,
                                "set values must be literals or defined values",
                            ));
                        }
                    },
                    Expr::Character(c) => Value::Character(c),
                    Expr::String(s) => Value::String(s),
                    Expr::Boolean(b) => Value::Boolean(b),
                    Expr::Variable(member) => self
                        .constants
                        .get(&normalize(&member))
                        .cloned()
                        .ok_or_else(|| {
                            self.error_at(line, item, format!("unknown set member `{member}`"))
                        })?,
                    _ => {
                        return Err(self.error_at(
                            line,
                            item,
                            "set values must be literals or defined values",
                        ));
                    }
                };
            let value = assign_target_type(&element_type, value).map_err(|error| {
                self.error_at(
                    line,
                    item,
                    format!("set value has the wrong type: {}", error.message),
                )
            })?;
            if !values.contains(&value) {
                values.push(value);
            }
        }
        if values.is_empty() {
            return Err(self.error_at(
                line,
                &name_and_values[open..],
                "set definition must include at least one value",
            ));
        }
        self.constants.insert(
            key,
            Value::Set {
                type_name: set_type,
                element_type,
                values,
            },
        );
        self.at += 1;
        Ok(())
    }

    pub(in crate::implementation::syntax::parser) fn constant(
        &mut self,
        source: &str,
        line: usize,
    ) -> Result<(), Diagnostic> {
        let (key, value) = parse_constant_declaration(source, line, self.raw_line(line))?;
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(self.error_at(
                line,
                source.split('=').next().unwrap_or(source).trim(),
                format!("`{key}` is already declared"),
            ));
        }
        self.constants.insert(key, value);
        Ok(())
    }

    pub(in crate::implementation::syntax::parser) fn routine_header(
        &mut self,
        line: usize,
        header: &str,
    ) -> Result<(String, Vec<RoutineParameter>, Option<String>), Diagnostic> {
        let upper = header.to_ascii_uppercase();
        let is_function = upper.starts_with("FUNCTION ");
        let start = if is_function { 9 } else { 10 };
        let open = header.find('(').ok_or_else(|| {
            self.error_at(
                line,
                header[start..].trim_start(),
                "routine parameters must use parentheses",
            )
        })?;
        let close = header[open + 1..]
            .find(')')
            .map(|n| n + open + 1)
            .ok_or_else(|| self.error_at(line, &header[open..], "expected `)`"))?;
        let name = header[start..open].trim().to_owned();
        if !valid_identifier(&name) {
            return Err(self.error_at(line, header[start..open].trim(), "invalid routine name"));
        }
        let mut parameters = Vec::new();
        let mut by_reference = false;
        for parameter in split_commas(&header[open + 1..close]) {
            if parameter.trim().is_empty() {
                continue;
            }
            let mut declaration = parameter.trim();
            let upper_declaration = declaration.to_ascii_uppercase();
            if upper_declaration.starts_with("BYREF ") {
                by_reference = true;
                declaration = declaration[6..].trim_start();
            } else if upper_declaration.starts_with("BYVAL ") {
                by_reference = false;
                declaration = declaration[6..].trim_start();
            }
            let Some((param, ty)) = declaration.split_once(':') else {
                return Err(self.error_at(line, declaration, "expected `parameter : type`"));
            };
            let param = param.trim();
            if !valid_identifier(param) {
                return Err(self.error_at(line, param, "invalid parameter name"));
            }
            parameters.push(RoutineParameter {
                name: param.to_owned(),
                type_name: ty.trim().to_owned(),
                by_reference,
            });
        }
        if is_function && parameters.iter().any(|parameter| parameter.by_reference) {
            let parameter = split_commas(&header[open + 1..close])
                .into_iter()
                .find(|parameter| {
                    parameter
                        .trim_start()
                        .to_ascii_uppercase()
                        .starts_with("BYREF ")
                })
                .unwrap_or(&header[open + 1..close]);
            return Err(self.error_at(
                line,
                parameter.trim(),
                "Cambridge pseudocode functions cannot have BYREF parameters",
            ));
        }
        let return_type = if is_function {
            let rest = header[close + 1..].trim();
            let upper_rest = rest.to_ascii_uppercase();
            let position = upper_rest
                .find("RETURNS")
                .ok_or_else(|| self.error_at(line, rest, "function header requires RETURNS"))?;
            Some(rest[position + 7..].trim().to_owned())
        } else {
            None
        };
        Ok((name, parameters, return_type))
    }

    pub(in crate::implementation::syntax::parser) fn routine(
        &mut self,
        line: usize,
        header: &str,
    ) -> Result<Routine, Diagnostic> {
        let (name, parameters, return_type) = self.routine_header(line, header)?;
        let is_function = return_type.is_some();
        let end = if is_function {
            "ENDFUNCTION"
        } else {
            "ENDPROCEDURE"
        };
        self.at += 1;
        self.routine_body_depth += 1;
        let body = self.block_until(&[end])?;
        self.routine_body_depth -= 1;
        if self.at >= self.lines.len() || !eq(&self.lines[self.at].1, end) {
            return Err(self.error_at(line, header, format!("routine is missing {end}")));
        }
        self.at += 1;
        Ok(Routine {
            name,
            parameters,
            return_type,
            body,
            line,
        })
    }
}
