use super::super::*;

impl Parser<'_> {
    pub(in crate::implementation::syntax::parser) fn declare(
        &mut self,
        source: &str,
        line: usize,
    ) -> Result<(), Diagnostic> {
        let (name, value) = parse_declaration(source, line, &self.types, self.raw_line(line))?;
        let key = name.clone();
        if self.variables.contains_key(&key) || self.constants.contains_key(&key) {
            return Err(self.error_at(
                line,
                source.split(':').next().unwrap_or(source).trim(),
                format!("`{name}` is already declared"),
            ));
        }
        self.variables.insert(key, value);
        Ok(())
    }

    pub(in crate::implementation::syntax::parser) fn type_definition(
        &mut self,
        line: usize,
        header: &str,
    ) -> Result<(), Diagnostic> {
        let definition = header[5..].trim();
        let (type_name, assigned_type) = match definition.split_once('=') {
            Some((name, values)) => (name.trim(), Some(values.trim())),
            None => (definition, None),
        };
        if !valid_identifier(type_name) {
            return Err(self.error_at(line, type_name, "invalid type name"));
        }
        let key = normalize(type_name);
        if self.types.contains_key(&key) {
            return Err(self.error_at(
                line,
                type_name,
                format!("type `{type_name}` is already defined"),
            ));
        }
        if let Some(assigned_type) = assigned_type {
            let upper_assigned_type = assigned_type.to_ascii_uppercase();
            if let Some(pointed_type_name) = assigned_type.strip_prefix('^') {
                let pointed_type_name = pointed_type_name.trim();
                let pointed_type =
                    default_value(pointed_type_name, &self.types).ok_or_else(|| {
                        self.error_at(
                            line,
                            pointed_type_name,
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
                        self.error_at(
                            line,
                            element_type_name,
                            format!("unsupported set element type `{element_type_name}`"),
                        )
                    })?;
                self.insert_compound_type(
                    line,
                    header,
                    key,
                    Value::Set {
                        type_name: normalize(type_name),
                        element_type: Box::new(element_type),
                        values: Vec::new(),
                    },
                )?;
                self.at += 1;
                return Ok(());
            }
            let values = assigned_type
                .strip_prefix('(')
                .and_then(|values| values.strip_suffix(')'))
                .ok_or_else(|| {
                    self.error_at(
                        line,
                        assigned_type,
                        "enumerated TYPE requires `(value1, value2, ...)`",
                    )
                })?;
            let mut members = Vec::new();
            for value in split_commas(values) {
                let member = value.trim();
                if !valid_identifier(member) {
                    return Err(self.error_at(
                        line,
                        member,
                        format!("invalid enumerated value `{member}`"),
                    ));
                }
                let member_key = normalize(member);
                if members
                    .iter()
                    .any(|(existing, _): &(String, String)| existing == &member_key)
                {
                    return Err(self.error_at(
                        line,
                        member,
                        format!("enumerated value `{member}` is repeated"),
                    ));
                }
                if self.variables.contains_key(&member_key)
                    || self.constants.contains_key(&member_key)
                {
                    return Err(self.error_at(
                        line,
                        member,
                        format!("enumerated value `{member}` is already declared"),
                    ));
                }
                members.push((member_key, member.to_owned()));
            }
            let Some((_, first)) = members.first() else {
                return Err(self.error_at(
                    line,
                    assigned_type,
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
                    return Err(self.error_at(
                        line,
                        header,
                        "record type must declare at least one field",
                    ));
                }
                self.insert_compound_type(
                    line,
                    header,
                    key,
                    Value::Record {
                        type_name: normalize(type_name),
                        fields,
                    },
                )?;
                return Ok(());
            }
            let upper = source.to_ascii_uppercase();
            if !upper.starts_with("DECLARE ") {
                return Err(self.error_at(
                    field_line,
                    source,
                    "record fields must use `DECLARE name : type`",
                ));
            }
            let (field_name, value) = parse_declaration(
                &source[8..],
                field_line,
                &self.types,
                self.raw_line(field_line),
            )?;
            if fields.iter().any(|(name, _)| name == &field_name) {
                return Err(self.error_at(
                    field_line,
                    source[8..].split(':').next().unwrap_or(source).trim(),
                    format!("record field `{field_name}` is already declared"),
                ));
            }
            fields.push((field_name, value));
            self.at += 1;
        }
        Err(self.error_at(line, header, "record type is missing ENDTYPE"))
    }
}
