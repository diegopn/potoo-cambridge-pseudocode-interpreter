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
            let target = if local {
                self.aliased_target(&Target::Variable(name.clone()))
                    .unwrap_or_else(|| Target::Variable(name.clone()))
            } else {
                Target::Variable(name.clone())
            };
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
        let values = raw
            .into_iter()
            .map(|(name, value)| {
                let pointer_target = if let Value::Pointer {
                    address: Some(address),
                    target_type,
                    ..
                } = &value
                {
                    self.pointers.get(address).cloned().and_then(|target| {
                        let name = self.debug_target_name(&target, &targets, variables)?;
                        self.target_value(&target, variables)
                            .ok()
                            .filter(|value| value_type_signature(value) == *target_type)
                            .map(|_| name)
                    })
                } else {
                    None
                };
                let display = self.debug_display(&value);
                (
                    name,
                    DebugValue {
                        display,
                        pointer_target,
                    },
                )
            })
            .collect();
        let event = DebugEvent {
            line,
            depth: self.recursion_depth,
            values,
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
            Target::Index(name, index) => {
                let root = Target::Variable(name.clone());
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
        match value {
            Value::Object { class_name, fields } => {
                let visible = fields
                    .iter()
                    .filter(|(name, _)| {
                        self.program
                            .classes
                            .get(class_name)
                            .and_then(|class| class.fields.iter().find(|field| &field.name == name))
                            .is_some_and(|field| {
                                field.visibility == Visibility::Public
                                    || self.debug_owner.as_deref() == Some(field.owner.as_str())
                            })
                    })
                    .map(|(name, value)| format!("{name}: {}", self.debug_display(value)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{class_name} {{{visible}}}")
            }
            Value::Record { fields, .. } => fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", self.debug_display(value)))
                .collect::<Vec<_>>()
                .join(", "),
            Value::Array { values, .. } | Value::Set { values, .. } => values
                .iter()
                .map(|value| self.debug_display(value))
                .collect::<Vec<_>>()
                .join(", "),
            _ => value.to_string(),
        }
    }
}
