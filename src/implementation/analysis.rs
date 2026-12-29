use super::model::*;
use super::normalize;
use super::syntax::diag;

pub fn check(program: &Program) -> Result<(), Vec<Diagnostic>> {
    let mut routines = program.routines.values().collect::<Vec<_>>();
    routines.extend(
        program
            .classes
            .values()
            .flat_map(|class| class.methods.values().map(|method| &method.routine)),
    );
    for routine in routines {
        for (type_name, description) in routine
            .parameters
            .iter()
            .map(|parameter| (&parameter.type_name, "parameter"))
            .chain(
                routine
                    .return_type
                    .iter()
                    .map(|type_name| (type_name, "return")),
            )
        {
            if super::syntax::default_value(type_name, &program.types).is_none() {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!(
                        "unknown {description} type `{type_name}` in routine `{}`",
                        routine.name
                    ),
                )]);
            }
        }
        let mut declared = Vec::new();
        for parameter in &routine.parameters {
            let name = normalize(&parameter.name);
            if declared.contains(&name) {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!("identifier `{}` is declared more than once", parameter.name),
                )]);
            }
            declared.push(name);
        }
        for (name, _) in declared_local_initializers(&routine.body) {
            if declared.contains(&name) {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!(
                        "identifier `{name}` is declared more than once in routine `{}`",
                        routine.name
                    ),
                )]);
            }
            declared.push(name);
        }
        for (name, _) in declared_local_constants(&routine.body) {
            if declared.contains(&name) {
                return Err(vec![diag(
                    routine.line,
                    1,
                    format!(
                        "identifier `{name}` is declared more than once in routine `{}`",
                        routine.name
                    ),
                )]);
            }
            declared.push(name);
        }
        if routine.return_type.is_some() && !contains_return(&routine.body) {
            return Err(vec![diag(
                routine.line,
                1,
                format!("function `{}` has no RETURN statement", routine.name),
            )]);
        }
    }
    Ok(())
}

fn contains_return(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt.inner() {
        Stmt::Return(_) => true,
        Stmt::If(_, a, b) => contains_return(a) || contains_return(b),
        Stmt::Case(_, arms) => arms.iter().any(|arm| contains_return(&arm.body)),
        Stmt::For(_, _, _, _, b) | Stmt::While(_, b) | Stmt::Repeat(b, _) => contains_return(b),
        _ => false,
    })
}

pub(super) fn declared_local_initializers(body: &[Stmt]) -> Vec<(String, Value)> {
    fn visit(body: &[Stmt], output: &mut Vec<(String, Value)>) {
        for statement in body {
            match statement.inner() {
                Stmt::Declare(name, value) => output.push((normalize(name), value.clone())),
                Stmt::If(_, yes, no) => {
                    visit(yes, output);
                    visit(no, output);
                }
                Stmt::Case(_, arms) => {
                    for arm in arms {
                        visit(&arm.body, output);
                    }
                }
                Stmt::For(_, _, _, _, nested)
                | Stmt::While(_, nested)
                | Stmt::Repeat(nested, _) => visit(nested, output),
                _ => {}
            }
        }
    }
    let mut output = Vec::new();
    visit(body, &mut output);
    output
}

pub(super) fn declared_local_constants(body: &[Stmt]) -> Vec<(String, Value)> {
    fn visit(body: &[Stmt], output: &mut Vec<(String, Value)>) {
        for statement in body {
            match statement.inner() {
                Stmt::Constant(name, value) => output.push((normalize(name), value.clone())),
                Stmt::If(_, yes, no) => {
                    visit(yes, output);
                    visit(no, output);
                }
                Stmt::Case(_, arms) => {
                    for arm in arms {
                        visit(&arm.body, output);
                    }
                }
                Stmt::For(_, _, _, _, nested)
                | Stmt::While(_, nested)
                | Stmt::Repeat(nested, _) => visit(nested, output),
                _ => {}
            }
        }
    }
    let mut output = Vec::new();
    visit(body, &mut output);
    output
}
