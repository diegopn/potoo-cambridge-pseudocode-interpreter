use super::*;

impl<H: Host> Runtime<'_, H> {
    pub(super) fn is_constant_name(&self, name: &str) -> bool {
        self.program.constants.contains_key(name)
            || self
                .local_constants
                .last()
                .is_some_and(|constants| constants.contains_key(name))
    }

    pub(super) fn aliased_target(&self, target: &Target) -> Option<Target> {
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
            Target::Storage(_) | Target::StorageIndex(_, _) | Target::Dereference(_) => None,
        }
    }

    pub(super) fn pointer_target(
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

    pub(super) fn require_field_access(
        &self,
        class_name: &str,
        field_name: &str,
    ) -> Result<(), RuntimeError> {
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

    pub(super) fn target_value(
        &mut self,
        target: &Target,
        variables: &mut HashMap<String, Value>,
    ) -> Result<Value, RuntimeError> {
        if let Some(aliased) = self.aliased_target(target) {
            return self.target_value(&aliased, variables);
        }
        match target {
            Target::Variable(name) | Target::Storage(name) => variables
                .get(name)
                .cloned()
                .ok_or_else(|| runtime_error(format!("undefined variable `{name}`"))),
            Target::Index(name, indices) | Target::StorageIndex(name, indices) => {
                self.indexed_value(name, indices, variables)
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

    fn named_array_offset(
        &mut self,
        name: &str,
        indices: &[Expr],
        variables: &mut HashMap<String, Value>,
    ) -> Result<usize, RuntimeError> {
        let bounds = match variables.get(name) {
            Some(Value::Array { bounds, .. }) => bounds,
            Some(_) => return Err(runtime_error(format!("`{name}` is not an array"))),
            None => return Err(runtime_error(format!("undefined array `{name}`"))),
        };
        // Index expressions can change variables, so take a bounds snapshot first.
        match bounds.as_slice() {
            [bound] => {
                let bound = *bound;
                return array_offset(std::slice::from_ref(&bound), indices, variables, self);
            }
            [first, second] => {
                let bounds = [*first, *second];
                return array_offset(&bounds, indices, variables, self);
            }
            _ => {}
        }
        let bounds = bounds.clone();
        array_offset(&bounds, indices, variables, self)
    }

    pub(super) fn indexed_value(
        &mut self,
        name: &str,
        indices: &[Expr],
        variables: &mut HashMap<String, Value>,
    ) -> Result<Value, RuntimeError> {
        let offset = self.named_array_offset(name, indices, variables)?;
        let Some(Value::Array { values, .. }) = variables.get(name) else {
            return Err(runtime_error(format!("`{name}` is not an array")));
        };
        values
            .get(offset)
            .cloned()
            .ok_or_else(|| runtime_error("array index out of bounds"))
    }

    pub(super) fn assign_target(
        &mut self,
        target: &Target,
        value: Value,
        variables: &mut HashMap<String, Value>,
    ) -> Result<(), RuntimeError> {
        if let Some(aliased) = self.aliased_target(target) {
            return self.assign_target(&aliased, value, variables);
        }
        match target {
            Target::Variable(name) | Target::Storage(name) => {
                let current = variables
                    .get_mut(name)
                    .ok_or_else(|| runtime_error(format!("undefined variable `{name}`")))?;
                *current = coerce_assignment(current, value)?;
                Ok(())
            }
            Target::Index(name, indices) | Target::StorageIndex(name, indices) => {
                let offset = self.named_array_offset(name, indices, variables)?;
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

    pub(super) fn freeze_target(
        &mut self,
        variables: &mut HashMap<String, Value>,
        target: Target,
    ) -> Result<Target, RuntimeError> {
        if let Some(aliased) = self.aliased_target(&target) {
            return self.freeze_target(variables, aliased);
        }
        match target {
            Target::Variable(name) | Target::Storage(name) => Ok(Target::Storage(name)),
            Target::Index(name, indices) | Target::StorageIndex(name, indices) => {
                let indices = indices
                    .iter()
                    .map(|index| {
                        self.evaluate(variables, index)
                            .and_then(as_integer)
                            .map(Expr::Integer)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Target::StorageIndex(name, indices))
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
}
