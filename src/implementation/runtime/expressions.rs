use std::borrow::Cow;

use super::*;

impl<H: Host> Runtime<'_, H> {
    pub(super) fn evaluate(
        &mut self,
        variables: &mut HashMap<String, Value>,
        expression: &Expr,
    ) -> Result<Value, RuntimeError> {
        self.check_execution_stack()?;
        match expression {
            Expr::Integer(n) => Ok(Value::Integer(*n)),
            Expr::Real(n) => Ok(Value::Real(*n)),
            Expr::Character(c) => Ok(Value::Character(*c)),
            Expr::String(s) => Ok(Value::String(s.clone())),
            Expr::Boolean(b) => Ok(Value::Boolean(*b)),
            Expr::Date(date) => Ok(Value::Date(Some(*date))),
            Expr::Variable(name) => {
                let key = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    Cow::Owned(normalize(name))
                } else {
                    Cow::Borrowed(name.as_str())
                };
                if let Some(value) = self
                    .local_constants
                    .last()
                    .and_then(|constants| constants.get(key.as_ref()))
                {
                    return Ok(value.clone());
                }
                if self.references.is_empty() {
                    if let Some(value) = variables.get(key.as_ref()) {
                        return Ok(value.clone());
                    }
                } else {
                    if let Some(target) = self.references.get(key.as_ref()).cloned() {
                        return self.target_value(&target, variables);
                    }
                    if let Some(value) = variables.get(key.as_ref()) {
                        return Ok(value.clone());
                    }
                }
                self.program
                    .constants
                    .get(key.as_ref())
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("undefined identifier `{name}`")))
            }
            Expr::Index(name, indices) => {
                let name = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    std::borrow::Cow::Owned(normalize(name))
                } else {
                    std::borrow::Cow::Borrowed(name.as_str())
                };
                if self.references.contains_key(name.as_ref()) {
                    self.target_value(
                        &Target::Index(name.into_owned(), indices.clone()),
                        variables,
                    )
                } else {
                    self.indexed_value(&name, indices, variables)
                }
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
                    Unary::Not => Ok(Value::Boolean(!as_bool(&value)?)),
                }
            }
            Expr::Binary(left, op, right) => {
                let left = self.evaluate(variables, left)?;
                if matches!(op, Op::And) && !as_bool(&left)? {
                    return Ok(Value::Boolean(false));
                }
                if matches!(op, Op::Or) && as_bool(&left)? {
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
}
