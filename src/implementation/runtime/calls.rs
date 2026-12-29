use super::*;

struct ResolvedMethodTarget {
    target: Target,
    method: ClassMethod,
    actual_class: String,
    object: Value,
}

struct AppliedMethodArguments {
    evaluated_args: Vec<Value>,
    reference_bindings: Vec<(String, Target)>,
}

impl<H: Host> Runtime<'_, H> {
    pub(super) fn call_method_expression(
        &mut self,
        caller: &mut HashMap<String, Value>,
        receiver: &Expr,
        method_name: &str,
        args: &[Expr],
        expect_function: bool,
    ) -> Result<Option<Value>, RuntimeError> {
        let target = expression_target(receiver)?;
        let target = self.freeze_target(caller, target)?;
        let object = self.target_value(&target, caller)?;
        let Value::Object { class_name, .. } = object else {
            return Err(runtime_error("method receiver must be an object"));
        };
        self.call_method_target(
            caller,
            target,
            &class_name,
            method_name,
            args,
            expect_function,
        )
    }

    pub(super) fn call_method_target(
        &mut self,
        caller: &mut HashMap<String, Value>,
        target: Target,
        lookup_class: &str,
        method_name: &str,
        args: &[Expr],
        expect_function: bool,
    ) -> Result<Option<Value>, RuntimeError> {
        let ResolvedMethodTarget {
            target,
            method,
            actual_class,
            object,
        } = self.resolve_method_target(
            caller,
            target,
            lookup_class,
            method_name,
            args.len(),
            expect_function,
        )?;
        let routine = method.routine;
        let AppliedMethodArguments {
            evaluated_args,
            reference_bindings,
        } = self.apply_method_arguments(caller, &routine, args)?;

        let local_declarations = declared_local_initializers(&routine.body);
        let local_constants = declared_local_constants(&routine.body)
            .into_iter()
            .collect::<HashMap<_, _>>();
        let locals = local_declarations
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        let parameter_names = routine
            .parameters
            .iter()
            .map(|parameter| normalize(&parameter.name))
            .collect::<Vec<_>>();
        let mut frame = caller.clone();
        self.reference_sequence = self.reference_sequence.wrapping_add(1);
        let self_storage = format!("\0cambridge_self_{}", self.reference_sequence);
        frame.insert(self_storage.clone(), object);
        let mut frame_scoped_storage = vec![self_storage.clone()];
        let mut references = HashMap::new();
        let shadowed = parameter_names
            .iter()
            .chain(locals.iter())
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        let mut visible_owner_classes = std::collections::HashSet::new();
        let mut owner_cursor = Some(method.owner.clone());
        while let Some(owner) = owner_cursor {
            visible_owner_classes.insert(owner.clone());
            owner_cursor = self
                .program
                .classes
                .get(&owner)
                .and_then(|class| class.parent.clone());
        }
        if let Some(class) = self.program.classes.get(&actual_class) {
            for field in &class.fields {
                let visible_to_method = visible_owner_classes.contains(&field.owner)
                    && (field.visibility == Visibility::Public || field.owner == method.owner);
                if visible_to_method && !shadowed.contains(&field.name) {
                    references.insert(
                        field.name.clone(),
                        Target::Field(
                            Box::new(Target::Variable(self_storage.clone())),
                            field.name.clone(),
                        ),
                    );
                }
            }
        }
        for (parameter, value) in routine.parameters.iter().zip(evaluated_args) {
            let name = normalize(&parameter.name);
            let storage = if parameter.by_reference {
                let actual = reference_bindings
                    .iter()
                    .find(|(bound_name, _)| bound_name == &name)
                    .map(|(_, target)| target.clone())
                    .ok_or_else(|| runtime_error("BYREF parameter binding was removed"))?;
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let alias = format!("\0cambridge_reference_{}", self.reference_sequence);
                references.insert(alias.clone(), actual);
                Target::Variable(alias)
            } else {
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
                frame.insert(hidden.clone(), value);
                frame_scoped_storage.push(hidden.clone());
                Target::Variable(hidden)
            };
            references.insert(name, storage);
        }
        for (local, value) in &local_declarations {
            self.reference_sequence = self.reference_sequence.wrapping_add(1);
            let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
            frame.insert(hidden.clone(), value.clone());
            frame_scoped_storage.push(hidden.clone());
            references.insert(local.clone(), Target::Variable(hidden));
        }

        let previous_debug_names = if self.debugger.is_some() {
            let mut names = parameter_names.clone();
            names.extend(locals.iter().cloned());
            names.extend(local_constants.keys().cloned());
            if let Some(class) = self.program.classes.get(&actual_class) {
                names.extend(
                    class
                        .fields
                        .iter()
                        .filter(|field| {
                            visible_owner_classes.contains(&field.owner)
                                && (field.visibility == Visibility::Public
                                    || field.owner == method.owner)
                                && !shadowed.contains(&field.name)
                        })
                        .map(|field| field.name.clone()),
                );
            }
            self.debug_names.replace(names)
        } else {
            None
        };
        let previous_debug_owner = if self.debugger.is_some() {
            self.debug_owner.replace(method.owner.clone())
        } else {
            None
        };
        let previous_references = std::mem::replace(&mut self.references, references);
        let previous_class = self.current_class.replace(method.owner.clone());
        let previous_self = self.current_self.replace(self_storage.clone());
        self.local_constants.push(local_constants);
        self.recursion_depth += 1;
        let outcome = self.execute_block(&mut frame, &routine.body);
        self.recursion_depth -= 1;
        if self.debugger.is_some() {
            self.debug_names = previous_debug_names;
            self.debug_owner = previous_debug_owner;
        }
        self.local_constants.pop();
        self.references = previous_references;
        self.current_class = previous_class;
        self.current_self = previous_self;
        self.pointers.retain(|_, target| {
            !target_root_name(target)
                .is_some_and(|root| frame_scoped_storage.iter().any(|name| name == root))
        });
        let outcome = outcome?;
        for (key, value) in &frame {
            if caller.contains_key(key) {
                caller.insert(key.clone(), value.clone());
            }
        }
        let updated_object = frame
            .get(&self_storage)
            .cloned()
            .ok_or_else(|| runtime_error("method lost its current object"))?;
        self.assign_target(&target, updated_object, caller)?;

        match (routine.return_type, outcome) {
            (Some(type_name), Flow::Return(Some(value)))
                if value_matches_type(&value, &type_name, &self.program.types) =>
            {
                let expected = super::super::syntax::default_value(&type_name, &self.program.types)
                    .ok_or_else(|| runtime_error(format!("unknown return type {type_name}")))?;
                Ok(Some(assign_target_type(&expected, value)?))
            }
            (Some(type_name), Flow::Return(Some(_))) => Err(runtime_error(format!(
                "return value does not match {type_name}"
            ))),
            (Some(_), _) => Err(runtime_error(format!(
                "function `{}` did not return a value",
                routine.name
            ))),
            (None, Flow::Return(_)) => Err(runtime_error(format!(
                "procedure `{}` cannot return a value",
                routine.name
            ))),
            (None, Flow::Next) => Ok(None),
        }
    }

    fn resolve_method_target(
        &mut self,
        caller: &mut HashMap<String, Value>,
        target: Target,
        lookup_class: &str,
        method_name: &str,
        argument_count: usize,
        expect_function: bool,
    ) -> Result<ResolvedMethodTarget, RuntimeError> {
        let method = self.method_from_class(lookup_class, method_name)?;
        if method.visibility == Visibility::Private
            && self.current_class.as_deref() != Some(method.owner.as_str())
        {
            return Err(runtime_error(format!(
                "private method `{method_name}` is not accessible here"
            )));
        }
        let routine = &method.routine;
        if routine.return_type.is_some() != expect_function {
            return Err(runtime_error(format!(
                "method `{}` called in the wrong context",
                routine.name
            )));
        }
        if argument_count != routine.parameters.len() {
            return Err(runtime_error(format!(
                "`{}` expects {} argument(s), received {}",
                routine.name,
                routine.parameters.len(),
                argument_count
            )));
        }
        self.check_recursion_limit()?;

        let object = self.target_value(&target, caller)?;
        let Value::Object {
            class_name: actual_class,
            ..
        } = object.clone()
        else {
            return Err(runtime_error("method receiver must be an object"));
        };
        Ok(ResolvedMethodTarget {
            target,
            method,
            actual_class,
            object,
        })
    }

    fn apply_method_arguments(
        &mut self,
        caller: &mut HashMap<String, Value>,
        routine: &Routine,
        args: &[Expr],
    ) -> Result<AppliedMethodArguments, RuntimeError> {
        let mut evaluated_args = Vec::with_capacity(args.len());
        let mut reference_bindings = Vec::new();
        for (parameter, argument) in routine.parameters.iter().zip(args) {
            let (value, reference_target) = if parameter.by_reference {
                let argument_target = expression_target(argument)?;
                let argument_target = self.freeze_target(caller, argument_target)?;
                let argument_target = self
                    .aliased_target(&argument_target)
                    .unwrap_or(argument_target);
                if target_root_name(&argument_target)
                    .is_some_and(|root| self.is_constant_name(root))
                {
                    return Err(runtime_error("BYREF argument cannot refer to a constant"));
                }
                let value = self.target_value(&argument_target, caller)?;
                (value, Some(argument_target))
            } else {
                (self.evaluate(caller, argument)?, None)
            };
            if !value_matches_type(&value, &parameter.type_name, &self.program.types) {
                return Err(runtime_error(format!(
                    "argument '{}' does not match {}",
                    parameter.name, parameter.type_name
                )));
            }
            if let Some(target) = reference_target {
                reference_bindings.push((normalize(&parameter.name), target));
            }
            evaluated_args.push(value);
        }
        Ok(AppliedMethodArguments {
            evaluated_args,
            reference_bindings,
        })
    }

    pub(super) fn method_from_class(
        &self,
        class_name: &str,
        method_name: &str,
    ) -> Result<ClassMethod, RuntimeError> {
        let mut current = Some(normalize(class_name));
        while let Some(name) = current {
            let class = self
                .program
                .classes
                .get(&name)
                .ok_or_else(|| runtime_error(format!("unknown class `{name}`")))?;
            if let Some(method) = class.methods.get(&normalize(method_name)) {
                return Ok(method.clone());
            }
            current = class.parent.clone();
        }
        Err(runtime_error(format!(
            "class `{class_name}` has no method `{method_name}`"
        )))
    }

    pub(super) fn create_object(
        &mut self,
        variables: &mut HashMap<String, Value>,
        class_name: &str,
        args: &[Expr],
    ) -> Result<Value, RuntimeError> {
        let object = self
            .program
            .types
            .get(&normalize(class_name))
            .cloned()
            .ok_or_else(|| runtime_error(format!("unknown class `{class_name}`")))?;
        if !matches!(object, Value::Object { .. }) {
            return Err(runtime_error(format!("`{class_name}` is not a class")));
        }
        self.reference_sequence = self.reference_sequence.wrapping_add(1);
        let temporary = format!("\0cambridge_new_{}", self.reference_sequence);
        variables.insert(temporary.clone(), object);
        let constructor = self.method_from_class(class_name, "NEW").is_ok();
        let construction = if constructor {
            self.call_method_target(
                variables,
                Target::Variable(temporary.clone()),
                &normalize(class_name),
                "NEW",
                args,
                false,
            )
            .map(|_| ())
        } else if args.is_empty() {
            Ok(())
        } else {
            Err(runtime_error(format!(
                "class `{class_name}` has no constructor accepting arguments"
            )))
        };
        let result = variables
            .remove(&temporary)
            .ok_or_else(|| runtime_error("object construction lost its temporary storage"));
        construction?;
        result
    }

    pub(super) fn call_routine(
        &mut self,
        caller: &mut HashMap<String, Value>,
        name: &str,
        args: &[Expr],
        expect_function: bool,
    ) -> Result<Option<Value>, RuntimeError> {
        let routine = self
            .program
            .routines
            .get(&normalize(name))
            .cloned()
            .ok_or_else(|| runtime_error(format!("undefined routine `{name}`")))?;
        if routine.return_type.is_some() != expect_function {
            return Err(runtime_error(format!(
                "routine `{}` called in the wrong context",
                routine.name
            )));
        }
        if args.len() != routine.parameters.len() {
            return Err(runtime_error(format!(
                "`{}` expects {} argument(s), received {}",
                routine.name,
                routine.parameters.len(),
                args.len()
            )));
        }
        self.check_recursion_limit()?;
        let mut evaluated_args = Vec::with_capacity(args.len());
        let mut reference_bindings = Vec::new();
        for (parameter, argument) in routine.parameters.iter().zip(args) {
            let (value, reference_target) = if parameter.by_reference {
                let target = expression_target(argument)?;
                let target = self.freeze_target(caller, target)?;
                let target = self.aliased_target(&target).unwrap_or(target);
                if target_root_name(&target).is_some_and(|root| self.is_constant_name(root)) {
                    return Err(runtime_error("BYREF argument cannot refer to a constant"));
                }
                let value = self.target_value(&target, caller)?;
                (value, Some(target))
            } else {
                (self.evaluate(caller, argument)?, None)
            };
            if !value_matches_type(&value, &parameter.type_name, &self.program.types) {
                return Err(runtime_error(format!(
                    "argument '{}' does not match {}",
                    parameter.name, parameter.type_name
                )));
            }
            if let Some(target) = reference_target {
                reference_bindings.push((normalize(&parameter.name), target));
            }
            evaluated_args.push(value);
        }
        let local_declarations = declared_local_initializers(&routine.body);
        let local_constants = declared_local_constants(&routine.body)
            .into_iter()
            .collect::<HashMap<_, _>>();
        let locals = local_declarations
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        let mut frame = caller.clone();
        let parameter_names: Vec<String> = routine
            .parameters
            .iter()
            .map(|parameter| normalize(&parameter.name))
            .collect();
        let mut references = HashMap::new();
        let mut frame_scoped_storage = Vec::new();
        for (parameter, value) in routine.parameters.iter().zip(evaluated_args) {
            let name = normalize(&parameter.name);
            let storage = if parameter.by_reference {
                let actual = reference_bindings
                    .iter()
                    .find(|(bound_name, _)| bound_name == &name)
                    .map(|(_, target)| target.clone())
                    .ok_or_else(|| runtime_error("BYREF parameter binding was removed"))?;
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let alias = format!("\0cambridge_reference_{}", self.reference_sequence);
                references.insert(alias.clone(), actual);
                Target::Variable(alias)
            } else {
                self.reference_sequence = self.reference_sequence.wrapping_add(1);
                let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
                frame.insert(hidden.clone(), value);
                frame_scoped_storage.push(hidden.clone());
                Target::Variable(hidden)
            };
            references.insert(name, storage);
        }
        for (local, value) in &local_declarations {
            self.reference_sequence = self.reference_sequence.wrapping_add(1);
            let hidden = format!("\0cambridge_local_{}", self.reference_sequence);
            frame.insert(hidden.clone(), value.clone());
            frame_scoped_storage.push(hidden.clone());
            references.insert(local.clone(), Target::Variable(hidden));
        }
        let previous_debug_names = if self.debugger.is_some() {
            let mut names = parameter_names.clone();
            names.extend(locals.iter().cloned());
            names.extend(local_constants.keys().cloned());
            self.debug_names.replace(names)
        } else {
            None
        };
        let previous_debug_owner = if self.debugger.is_some() {
            self.debug_owner.take()
        } else {
            None
        };
        let previous_references = std::mem::replace(&mut self.references, references);
        self.local_constants.push(local_constants);
        let previous_class = self.current_class.take();
        let previous_self = self.current_self.take();
        self.recursion_depth += 1;
        let outcome = self.execute_block(&mut frame, &routine.body);
        self.recursion_depth -= 1;
        self.current_class = previous_class;
        self.current_self = previous_self;
        if self.debugger.is_some() {
            self.debug_names = previous_debug_names;
            self.debug_owner = previous_debug_owner;
        }
        self.local_constants.pop();
        self.references = previous_references;
        self.pointers.retain(|_, target| {
            !target_root_name(target)
                .is_some_and(|root| frame_scoped_storage.iter().any(|name| name == root))
        });
        let outcome = outcome?;
        for (key, value) in &frame {
            if caller.contains_key(key) {
                caller.insert(key.clone(), value.clone());
            }
        }
        match (routine.return_type, outcome) {
            (Some(ty), Flow::Return(Some(value)))
                if value_matches_type(&value, &ty, &self.program.types) =>
            {
                let expected = super::super::syntax::default_value(&ty, &self.program.types)
                    .ok_or_else(|| runtime_error(format!("unknown return type {ty}")))?;
                Ok(Some(assign_target_type(&expected, value)?))
            }
            (Some(ty), Flow::Return(Some(_))) => {
                Err(runtime_error(format!("return value does not match {ty}")))
            }
            (Some(_), _) => Err(runtime_error(format!(
                "function `{}` did not return a value",
                routine.name
            ))),
            (None, Flow::Return(_)) => Err(runtime_error(format!(
                "procedure `{}` cannot return a value",
                routine.name
            ))),
            (None, Flow::Next) => Ok(None),
        }
    }
}
