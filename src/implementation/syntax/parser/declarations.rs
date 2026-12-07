use super::*;

impl Parser<'_> {
    pub(super) fn declare(&mut self, source: &str, line: usize) -> Result<(), Diagnostic> {
        let (name, value) = parse_declaration(source, line, &self.types)?;
        let key = name.clone();
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(diag(line, 9, format!("`{name}` is already declared")));
        }
        self.variables.insert(key, value);
        Ok(())
    }

    pub(super) fn type_definition(&mut self, line: usize, header: &str) -> Result<(), Diagnostic> {
        let definition = header[5..].trim();
        let (type_name, assigned_type) = match definition.split_once('=') {
            Some((name, values)) => (name.trim(), Some(values.trim())),
            None => (definition, None),
        };
        if !valid_identifier(type_name) {
            return Err(diag(line, 6, "invalid type name"));
        }
        let key = normalize(type_name);
        if self.types.contains_key(&key) {
            return Err(diag(
                line,
                6,
                format!("type `{type_name}` is already defined"),
            ));
        }
        if let Some(assigned_type) = assigned_type {
            let upper_assigned_type = assigned_type.to_ascii_uppercase();
            if let Some(pointed_type_name) = assigned_type.strip_prefix('^') {
                let pointed_type_name = pointed_type_name.trim();
                let pointed_type =
                    default_value(pointed_type_name, &self.types).ok_or_else(|| {
                        diag(
                            line,
                            6,
                            format!("unsupported pointer target type `{pointed_type_name}`"),
                        )
                    })?;
                self.types.insert(
                    key,
                    Value::Pointer {
                        type_name: normalize(type_name),
                        target_type: value_type_signature(&pointed_type),
                        address: None,
                    },
                );
                self.at += 1;
                return Ok(());
            }
            if upper_assigned_type.starts_with("SET OF ") {
                let element_type_name = assigned_type[7..].trim();
                let element_type =
                    default_value(element_type_name, &self.types).ok_or_else(|| {
                        diag(
                            line,
                            6,
                            format!("unsupported set element type `{element_type_name}`"),
                        )
                    })?;
                self.types.insert(
                    key,
                    Value::Set {
                        type_name: normalize(type_name),
                        element_type: Box::new(element_type),
                        values: Vec::new(),
                    },
                );
                self.at += 1;
                return Ok(());
            }
            let values = assigned_type
                .strip_prefix('(')
                .and_then(|values| values.strip_suffix(')'))
                .ok_or_else(|| diag(line, 6, "enumerated TYPE requires `(value1, value2, ...)`"))?;
            let mut members = Vec::new();
            for value in split_commas(values) {
                let member = value.trim();
                if !valid_identifier(member) {
                    return Err(diag(
                        line,
                        6,
                        format!("invalid enumerated value `{member}`"),
                    ));
                }
                let member_key = normalize(member);
                if members
                    .iter()
                    .any(|(existing, _): &(String, String)| existing == &member_key)
                {
                    return Err(diag(
                        line,
                        6,
                        format!("enumerated value `{member}` is repeated"),
                    ));
                }
                if self.variables.contains_key(&member_key)
                    || self.constants.contains_key(&member_key)
                {
                    return Err(diag(
                        line,
                        6,
                        format!("enumerated value `{member}` is already declared"),
                    ));
                }
                members.push((member_key, member.to_owned()));
            }
            let Some((_, first)) = members.first() else {
                return Err(diag(
                    line,
                    6,
                    "enumerated TYPE must include at least one value",
                ));
            };
            let type_name = normalize(type_name);
            let enum_members = members
                .iter()
                .map(|(_, member)| member.clone())
                .collect::<Vec<_>>();
            self.types.insert(
                key,
                Value::Enumeration {
                    type_name: type_name.clone(),
                    member: first.clone(),
                    ordinal: 0,
                    members: enum_members.clone(),
                },
            );
            for (ordinal, (member_key, member)) in members.into_iter().enumerate() {
                self.constants.insert(
                    member_key,
                    Value::Enumeration {
                        type_name: type_name.clone(),
                        member,
                        ordinal,
                        members: enum_members.clone(),
                    },
                );
            }
            self.at += 1;
            return Ok(());
        }

        self.at += 1;
        let mut fields = Vec::new();
        while self.at < self.lines.len() {
            let (field_line, source) = self.lines[self.at];
            if eq(&source, "ENDTYPE") {
                self.at += 1;
                if fields.is_empty() {
                    return Err(diag(line, 1, "record type must declare at least one field"));
                }
                self.types.insert(
                    key,
                    Value::Record {
                        type_name: normalize(type_name),
                        fields,
                    },
                );
                return Ok(());
            }
            let upper = source.to_ascii_uppercase();
            if !upper.starts_with("DECLARE ") {
                return Err(diag(
                    field_line,
                    1,
                    "record fields must use `DECLARE name : type`",
                ));
            }
            let (field_name, value) = parse_declaration(&source[8..], field_line, &self.types)?;
            if fields.iter().any(|(name, _)| name == &field_name) {
                return Err(diag(
                    field_line,
                    9,
                    format!("record field `{field_name}` is already declared"),
                ));
            }
            fields.push((field_name, value));
            self.at += 1;
        }
        Err(diag(line, 1, "record type is missing ENDTYPE"))
    }

    pub(super) fn class_definition(&mut self, line: usize, header: &str) -> Result<(), Diagnostic> {
        let declaration = header[6..].trim();
        let upper = declaration.to_ascii_uppercase();
        let inherits_at = upper.find(" INHERITS ");
        let (name, parent) = if let Some(position) = inherits_at {
            (
                declaration[..position].trim(),
                Some(normalize(declaration[position + 10..].trim())),
            )
        } else {
            (declaration, None)
        };
        if !valid_identifier(name) {
            return Err(diag(line, 7, "invalid class name"));
        }
        let class_name = normalize(name);
        if self.classes.contains_key(&class_name) || self.types.contains_key(&class_name) {
            return Err(diag(line, 7, format!("type `{name}` is already defined")));
        }
        let mut fields = if let Some(parent_name) = &parent {
            self.classes
                .get(parent_name)
                .map(|class| class.fields.clone())
                .ok_or_else(|| diag(line, 7, format!("unknown parent class `{parent_name}`")))?
        } else {
            Vec::new()
        };
        let mut methods = HashMap::new();
        self.at += 1;
        while self.at < self.lines.len() {
            let (member_line, source) = self.lines[self.at];
            if eq(&source, "ENDCLASS") {
                self.at += 1;
                let object = Value::Object {
                    class_name: class_name.clone(),
                    fields: fields
                        .iter()
                        .map(|field| (field.name.clone(), field.value.clone()))
                        .collect(),
                };
                self.types.insert(class_name.clone(), object);
                self.classes.insert(
                    class_name.clone(),
                    ClassDef {
                        parent,
                        fields,
                        methods,
                    },
                );
                return Ok(());
            }

            let (visibility, member) = if source.to_ascii_uppercase().starts_with("PRIVATE ") {
                (Visibility::Private, source[8..].trim())
            } else if source.to_ascii_uppercase().starts_with("PUBLIC ") {
                (Visibility::Public, source[7..].trim())
            } else {
                (Visibility::Public, source.as_ref())
            };
            let upper_member = member.to_ascii_uppercase();
            if upper_member.starts_with("PROCEDURE ") || upper_member.starts_with("FUNCTION ") {
                let routine = self.routine(member_line, member)?;
                let key = normalize(&routine.name);
                if methods.contains_key(&key) {
                    return Err(diag(
                        member_line,
                        1,
                        format!("method `{}` is already defined in `{name}`", routine.name),
                    ));
                }
                methods.insert(
                    key,
                    ClassMethod {
                        routine,
                        owner: class_name.clone(),
                        visibility,
                    },
                );
                continue;
            }

            self.at += 1;
            let field_source = member.strip_prefix("DECLARE ").unwrap_or(member).trim();
            let (field_name, value) = parse_declaration(field_source, member_line, &self.types)?;
            if fields.iter().any(|field| field.name == field_name) {
                return Err(diag(
                    member_line,
                    1,
                    format!("field `{field_name}` is already declared in `{name}` or its parent"),
                ));
            }
            fields.push(ClassField {
                name: field_name,
                owner: class_name.clone(),
                visibility,
                value,
            });
        }
        Err(diag(line, 1, "class is missing ENDCLASS"))
    }

    pub(super) fn define(&mut self, source: &str, line: usize) -> Result<(), Diagnostic> {
        let Some((name_and_values, type_name)) = source.split_once(':') else {
            return Err(diag(line, 8, "expected `DEFINE Name (values) : SetType`"));
        };
        let open = name_and_values
            .find('(')
            .ok_or_else(|| diag(line, 8, "DEFINE requires a parenthesized value list"))?;
        let close = name_and_values
            .rfind(')')
            .filter(|close| *close > open)
            .ok_or_else(|| diag(line, open + 9, "expected `)` after set values"))?;
        if !name_and_values[close + 1..].trim().is_empty() {
            return Err(diag(line, close + 9, "unexpected text after set values"));
        }
        let name = name_and_values[..open].trim();
        if !valid_identifier(name) {
            return Err(diag(line, 8, "invalid set name"));
        }
        let key = normalize(name);
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(diag(line, 8, format!("`{name}` is already declared")));
        }
        let type_name = normalize(type_name.trim());
        let Some(Value::Set {
            type_name: set_type,
            element_type,
            ..
        }) = self.types.get(&type_name).cloned()
        else {
            return Err(diag(line, 8, format!("`{type_name}` is not a set type")));
        };
        let mut values = Vec::new();
        for item in split_commas(&name_and_values[open + 1..close]) {
            let expression = ExprParser::parse(item.trim(), line)?;
            let value = match expression {
                Expr::Integer(n) => Value::Integer(n),
                Expr::Real(n) => Value::Real(n),
                Expr::Character(c) => Value::Character(c),
                Expr::String(s) => Value::String(s),
                Expr::Boolean(b) => Value::Boolean(b),
                Expr::Variable(member) => self
                    .constants
                    .get(&normalize(&member))
                    .cloned()
                    .ok_or_else(|| diag(line, 8, format!("unknown set member `{member}`")))?,
                _ => {
                    return Err(diag(
                        line,
                        8,
                        "set values must be literals or defined values",
                    ));
                }
            };
            let value = assign_target_type(&element_type, value).map_err(|error| {
                diag(
                    line,
                    8,
                    format!("set value has the wrong type: {}", error.message),
                )
            })?;
            if !values.contains(&value) {
                values.push(value);
            }
        }
        if values.is_empty() {
            return Err(diag(
                line,
                8,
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

    pub(super) fn constant(&mut self, source: &str, line: usize) -> Result<(), Diagnostic> {
        let (key, value) = parse_constant_declaration(source, line)?;
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(diag(line, 10, format!("`{key}` is already declared")));
        }
        self.constants.insert(key, value);
        Ok(())
    }

    pub(super) fn routine(&mut self, line: usize, header: &str) -> Result<Routine, Diagnostic> {
        let upper = header.to_ascii_uppercase();
        let is_function = upper.starts_with("FUNCTION ");
        let start = if is_function { 9 } else { 10 };
        let open = header
            .find('(')
            .ok_or_else(|| diag(line, start, "routine parameters must use parentheses"))?;
        let close = header[open + 1..]
            .find(')')
            .map(|n| n + open + 1)
            .ok_or_else(|| diag(line, open + 1, "expected `)`"))?;
        let name = header[start..open].trim().to_owned();
        if !valid_identifier(&name) {
            return Err(diag(line, start, "invalid routine name"));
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
                return Err(diag(line, open + 1, "expected `parameter : type`"));
            };
            let param = param.trim().to_owned();
            if !valid_identifier(&param) {
                return Err(diag(line, open + 1, "invalid parameter name"));
            }
            parameters.push(RoutineParameter {
                name: param,
                type_name: ty.trim().to_owned(),
                by_reference,
            });
        }
        if is_function && parameters.iter().any(|parameter| parameter.by_reference) {
            return Err(diag(
                line,
                open + 1,
                "Cambridge pseudocode functions cannot have BYREF parameters",
            ));
        }
        let return_type = if is_function {
            let rest = header[close + 1..].trim();
            let upper_rest = rest.to_ascii_uppercase();
            let position = upper_rest
                .find("RETURNS")
                .ok_or_else(|| diag(line, close + 2, "function header requires RETURNS"))?;
            Some(rest[position + 7..].trim().to_owned())
        } else {
            None
        };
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
            return Err(diag(line, 1, format!("routine is missing {end}")));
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
