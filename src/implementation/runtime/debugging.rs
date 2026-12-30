use super::*;

/// Action taken after a before-statement event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugAction {
    Continue,
    Step,
    Stop,
}

/// Read-only display data. Pointer targets identify visible variables, fields
/// or indexed elements when the interpreter can validate the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugValue {
    pub display: String,
    pub pointer_target: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DebugEvent {
    pub line: usize,
    pub depth: usize,
    pub values: Vec<(String, DebugValue)>,
    /// Visible scalar leaves with their source-level field and index paths.
    pub expanded_values: Vec<(String, DebugValue)>,
    /// True when the bounded expansion omitted values.
    pub omitted_values: bool,
}

/// Implementations may block in `before_statement` to await a user action.
/// `should_stop` is also polled on loop iterations, including empty loops.
pub trait Debugger {
    fn before_statement(&mut self, event: &DebugEvent) -> DebugAction;
    fn should_stop(&mut self) -> bool {
        false
    }
    fn is_breakpoint(&mut self, _line: usize) -> bool {
        false
    }
}

impl<H: Host> Runtime<'_, H> {
    pub(super) fn debug_poll(&mut self) -> Result<(), RuntimeError> {
        if self.host.should_stop()
            || self
                .debugger
                .as_deref_mut()
                .is_some_and(|debugger| debugger.should_stop())
        {
            return Err(runtime_error("execution stopped"));
        }
        Ok(())
    }

    pub(super) fn debug_before(
        &mut self,
        line: usize,
        variables: &mut HashMap<String, Value>,
    ) -> Result<(), RuntimeError> {
        self.debug_poll()?;
        let Some(debugger) = self.debugger.as_deref_mut() else {
            return Ok(());
        };
        if !self.debug_step && !debugger.is_breakpoint(line) {
            return Ok(());
        }
        let mut names = self
            .program
            .variables
            .keys()
            .chain(self.program.constants.keys())
            .cloned()
            .collect::<Vec<_>>();
        if let Some(local_names) = &self.debug_names {
            names.extend(local_names.iter().cloned());
        }
        names.sort();
        names.dedup();
        let mut targets = Vec::new();
        let mut raw = Vec::new();
        for name in names {
            let local = self
                .debug_names
                .as_ref()
                .is_some_and(|names| names.contains(&name));
            let target = self
                .freeze_target(variables, Target::Variable(name.clone()))
                .unwrap_or_else(|_| Target::Storage(name.clone()));
            let value = if local {
                self.local_constants
                    .last()
                    .and_then(|c| c.get(&name))
                    .cloned()
                    .or_else(|| self.target_value(&target, variables).ok())
            } else {
                variables
                    .get(&name)
                    .cloned()
                    .or_else(|| self.program.constants.get(&name).cloned())
            };
            if let Some(value) = value {
                targets.push((name.clone(), target));
                raw.push((name, value));
            }
        }
        let mut expanded_values = Vec::new();
        let mut omitted_values = false;
        for (name, value) in &raw {
            self.debug_expand(
                name,
                value,
                &targets,
                variables,
                &mut expanded_values,
                &mut omitted_values,
                0,
            );
        }
        let values = raw
            .into_iter()
            .map(|(name, value)| {
                let display = self.debug_value(&value, &targets, variables);
                (name, display)
            })
            .collect();
        let event = DebugEvent {
            line,
            depth: self.recursion_depth,
            values,
            expanded_values,
            omitted_values,
        };
        match self
            .debugger
            .as_deref_mut()
            .unwrap()
            .before_statement(&event)
        {
            DebugAction::Continue => self.debug_step = false,
            DebugAction::Step => self.debug_step = true,
            DebugAction::Stop => {
                return Err(RuntimeError {
                    message: "execution stopped".into(),
                });
            }
        }
        self.debug_poll()
    }

    fn debug_value(
        &mut self,
        value: &Value,
        targets: &[(String, Target)],
        variables: &mut HashMap<String, Value>,
    ) -> DebugValue {
        let pointer_target = if let Value::Pointer {
            address: Some(address),
            target_type,
            ..
        } = value
        {
            self.pointers.get(address).cloned().and_then(|target| {
                let name = self.debug_target_name(&target, targets, variables)?;
                self.target_value(&target, variables)
                    .ok()
                    .filter(|value| value_type_signature(value) == *target_type)
                    .map(|_| name)
            })
        } else {
            None
        };
        DebugValue {
            display: self.debug_display(value),
            pointer_target,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn debug_expand(
        &mut self,
        name: &str,
        value: &Value,
        targets: &[(String, Target)],
        variables: &mut HashMap<String, Value>,
        output: &mut Vec<(String, DebugValue)>,
        omitted: &mut bool,
        depth: usize,
    ) {
        if output.len() >= 128 || depth >= 8 {
            *omitted = true;
            return;
        }
        match value {
            Value::Record { fields, .. } => {
                for (field, value) in fields {
                    self.debug_expand(
                        &format!("{name}.{field}"),
                        value,
                        targets,
                        variables,
                        output,
                        omitted,
                        depth + 1,
                    );
                    if output.len() >= 128 {
                        break;
                    }
                }
            }
            Value::Object { class_name, fields } => {
                for (field, value) in fields {
                    let visible = self
                        .program
                        .classes
                        .get(class_name)
                        .and_then(|class| class.fields.iter().find(|item| item.name == *field))
                        .is_some_and(|item| {
                            item.visibility == Visibility::Public
                                || self.debug_owner.as_deref() == Some(item.owner.as_str())
                        });
                    if visible {
                        self.debug_expand(
                            &format!("{name}.{field}"),
                            value,
                            targets,
                            variables,
                            output,
                            omitted,
                            depth + 1,
                        );
                    }
                    if output.len() >= 128 {
                        break;
                    }
                }
            }
            Value::Array { bounds, values } => {
                if values.len() > 32 {
                    *omitted = true;
                }
                for (offset, value) in values.iter().take(32).enumerate() {
                    if output.len() >= 128 {
                        *omitted = true;
                        break;
                    }
                    let mut remainder = offset;
                    let mut indices = Vec::with_capacity(bounds.len());
                    for &(low, high) in bounds.iter().rev() {
                        let width = (high - low + 1) as usize;
                        if width == 0 {
                            *omitted = true;
                            return;
                        }
                        indices.push((low + (remainder % width) as i64).to_string());
                        remainder /= width;
                    }
                    indices.reverse();
                    self.debug_expand(
                        &format!("{name}[{}]", indices.join(",")),
                        value,
                        targets,
                        variables,
                        output,
                        omitted,
                        depth + 1,
                    );
                }
            }
            Value::Set { values, .. } => {
                if values.len() > 32 {
                    *omitted = true;
                }
                for (index, value) in values.iter().take(32).enumerate() {
                    if output.len() >= 128 {
                        *omitted = true;
                        break;
                    }
                    self.debug_expand(
                        &format!("{name}[{index}]"),
                        value,
                        targets,
                        variables,
                        output,
                        omitted,
                        depth + 1,
                    );
                }
            }
            _ => output.push((name.to_owned(), self.debug_value(value, targets, variables))),
        }
    }

    fn debug_target_name(
        &mut self,
        target: &Target,
        visible: &[(String, Target)],
        variables: &mut HashMap<String, Value>,
    ) -> Option<String> {
        if let Some((name, _)) = visible.iter().find(|(_, root)| root == target) {
            return Some(name.clone());
        }
        let indices = |indices: &[Expr]| -> Option<String> {
            let values = indices
                .iter()
                .map(|index| match index {
                    Expr::Integer(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            Some(format!("[{}]", values.join(", ")))
        };
        match target {
            Target::Index(name, index) | Target::StorageIndex(name, index) => {
                let root = Target::Storage(name.clone());
                Some(format!(
                    "{}{}",
                    self.debug_target_name(&root, visible, variables)?,
                    indices(index)?
                ))
            }
            Target::NestedIndex(base, index) => Some(format!(
                "{}{}",
                self.debug_target_name(base, visible, variables)?,
                indices(index)?
            )),
            Target::Field(base, field) => {
                let name = self.debug_target_name(base, visible, variables)?;
                if let Value::Object { class_name, .. } = self.target_value(base, variables).ok()? {
                    let definition = self
                        .program
                        .classes
                        .get(&class_name)?
                        .fields
                        .iter()
                        .find(|item| item.name == *field)?;
                    if definition.visibility == Visibility::Private
                        && self.debug_owner.as_deref() != Some(definition.owner.as_str())
                    {
                        return None;
                    }
                }
                Some(format!("{name}.{field}"))
            }
            _ => None,
        }
    }

    fn debug_display(&self, value: &Value) -> String {
        fn display<H: Host>(
            runtime: &Runtime<'_, H>,
            value: &Value,
            depth: usize,
            budget: &mut usize,
        ) -> String {
            if depth >= 8 || *budget == 0 {
                return "…".into();
            }
            *budget -= 1;
            let text = match value {
                Value::Object { class_name, fields } => {
                    let visible = fields
                        .iter()
                        .filter(|(name, _)| {
                            runtime
                                .program
                                .classes
                                .get(class_name)
                                .and_then(|class| {
                                    class.fields.iter().find(|field| &field.name == name)
                                })
                                .is_some_and(|field| {
                                    field.visibility == Visibility::Public
                                        || runtime.debug_owner.as_deref()
                                            == Some(field.owner.as_str())
                                })
                        })
                        .take(32)
                        .map(|(name, value)| {
                            format!("{name}: {}", display(runtime, value, depth + 1, budget))
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{class_name} {{{visible}}}")
                }
                Value::Record { fields, .. } => fields
                    .iter()
                    .take(32)
                    .map(|(name, value)| {
                        format!("{name}: {}", display(runtime, value, depth + 1, budget))
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::Array { values, .. } | Value::Set { values, .. } => values
                    .iter()
                    .take(32)
                    .map(|value| display(runtime, value, depth + 1, budget))
                    .collect::<Vec<_>>()
                    .join(", "),
                Value::String(value) => value.chars().take(4096).collect(),
                _ => value.to_string(),
            };
            text.chars().take(4096).collect()
        }
        display(self, value, 0, &mut 128)
    }
}
