use super::super::*;

impl Parser<'_> {
    pub(in crate::implementation::syntax::parser) fn class_definition(
        &mut self,
        line: usize,
        header: &str,
    ) -> Result<(), Diagnostic> {
        let declaration = header[6..].trim();
        let upper = declaration.to_ascii_uppercase();
        let inherits_at = upper.find(" INHERITS ");
        let (name, parent_source) = if let Some(position) = inherits_at {
            (
                declaration[..position].trim(),
                Some(declaration[position + 10..].trim()),
            )
        } else {
            (declaration, None)
        };
        let parent = parent_source.map(normalize);
        if !valid_identifier(name) {
            return Err(self.error_at(line, name, "invalid class name"));
        }
        let class_name = normalize(name);
        if self.classes.contains_key(&class_name) || self.types.contains_key(&class_name) {
            return Err(self.error_at(line, name, format!("type `{name}` is already defined")));
        }
        let mut fields =
            if let Some((parent_name, parent_source)) = parent.as_ref().zip(parent_source) {
                self.classes
                    .get(parent_name)
                    .map(|class| class.fields.clone())
                    .ok_or_else(|| {
                        self.error_at(
                            line,
                            parent_source,
                            format!("unknown parent class `{parent_name}`"),
                        )
                    })?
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
                    return Err(self.error_at(
                        member_line,
                        member,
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
            let (field_name, value) = parse_declaration(
                field_source,
                member_line,
                &self.types,
                self.raw_line(member_line),
            )?;
            if fields.iter().any(|field| field.name == field_name) {
                return Err(self.error_at(
                    member_line,
                    field_source
                        .split(':')
                        .next()
                        .unwrap_or(field_source)
                        .trim(),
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
        Err(self.error_at(line, header, "class is missing ENDCLASS"))
    }
}
