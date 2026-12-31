use std::collections::HashMap;

use super::super::model::*;
use super::super::syntax::default_value;
use super::{RuntimeError, runtime_error};

pub(in crate::implementation) fn assign_target_type(
    expected: &Value,
    value: Value,
) -> Result<Value, RuntimeError> {
    match (expected, value) {
        (Value::Integer(_), Value::Integer(n)) => Ok(Value::Integer(n)),
        (Value::Real(_), Value::Integer(n)) => Ok(Value::Real(n as f64)),
        (Value::Real(_), Value::Real(n)) => Ok(Value::Real(n)),
        (Value::Character(_), Value::Character(c)) => Ok(Value::Character(c)),
        (Value::String(_), Value::String(s)) => Ok(Value::String(s)),
        (Value::Boolean(_), Value::Boolean(b)) => Ok(Value::Boolean(b)),
        (Value::Date(_), Value::Date(date)) => Ok(Value::Date(date)),
        (
            Value::Pointer {
                type_name: expected_type,
                target_type: expected_target,
                ..
            },
            Value::Pointer {
                target_type,
                address,
                ..
            },
        ) if expected_target == &target_type => Ok(Value::Pointer {
            type_name: expected_type.clone(),
            target_type,
            address,
        }),
        (
            Value::Set {
                type_name: expected_type,
                element_type,
                ..
            },
            Value::Set {
                type_name, values, ..
            },
        ) if expected_type == &type_name => {
            let mut coerced = Vec::new();
            for value in values {
                let value = assign_target_type(element_type, value)?;
                if !coerced.contains(&value) {
                    coerced.push(value);
                }
            }
            Ok(Value::Set {
                type_name,
                element_type: element_type.clone(),
                values: coerced,
            })
        }
        (
            Value::Enumeration {
                type_name: expected_type,
                members: expected_members,
                ..
            },
            Value::Enumeration {
                type_name,
                member,
                ordinal,
                members,
            },
        ) if expected_type == &type_name && expected_members == &members => {
            Ok(Value::Enumeration {
                type_name,
                member,
                ordinal,
                members,
            })
        }
        (
            Value::Record {
                type_name: expected_name,
                fields: expected_fields,
            },
            Value::Record { type_name, fields },
        ) => {
            if expected_name != &type_name || expected_fields.len() != fields.len() {
                return Err(runtime_error("record assignment requires matching types"));
            }
            let mut coerced = Vec::with_capacity(fields.len());
            for ((expected_name, expected), (field_name, value)) in
                expected_fields.iter().zip(fields)
            {
                if expected_name != &field_name {
                    return Err(runtime_error(
                        "record fields do not match their declared order",
                    ));
                }
                coerced.push((field_name, assign_target_type(expected, value)?));
            }
            Ok(Value::Record {
                type_name,
                fields: coerced,
            })
        }
        (
            Value::Object {
                class_name: expected_class,
                fields: expected_fields,
            },
            Value::Object { class_name, fields },
        ) => {
            if expected_class != &class_name || expected_fields.len() != fields.len() {
                return Err(runtime_error("object assignment requires matching classes"));
            }
            let mut coerced = Vec::with_capacity(fields.len());
            for ((expected_name, expected), (field_name, value)) in
                expected_fields.iter().zip(fields)
            {
                if expected_name != &field_name {
                    return Err(runtime_error(
                        "object properties do not match their declaration",
                    ));
                }
                coerced.push((field_name, assign_target_type(expected, value)?));
            }
            Ok(Value::Object {
                class_name,
                fields: coerced,
            })
        }
        (
            Value::Array {
                bounds: expected_bounds,
                values: expected_values,
            },
            Value::Array { bounds, values },
        ) => {
            if expected_bounds != &bounds || expected_values.len() != values.len() {
                return Err(runtime_error("array assignment requires matching bounds"));
            }
            let mut coerced = Vec::with_capacity(values.len());
            for (expected, value) in expected_values.iter().zip(values) {
                coerced.push(assign_target_type(expected, value)?);
            }
            Ok(Value::Array {
                bounds,
                values: coerced,
            })
        }
        _ => Err(runtime_error("assigned value has the wrong data type")),
    }
}

pub(super) fn value_matches_type(
    value: &Value,
    type_name: &str,
    types: &HashMap<String, Value>,
) -> bool {
    default_value(type_name, types)
        .is_some_and(|expected| assign_target_type(&expected, value.clone()).is_ok())
}

pub(super) fn as_number(value: Value) -> Result<f64, RuntimeError> {
    match value {
        Value::Integer(n) => Ok(n as f64),
        Value::Real(n) => Ok(n),
        _ => Err(runtime_error("numeric value expected")),
    }
}
pub(super) fn as_integer(value: Value) -> Result<i64, RuntimeError> {
    match value {
        Value::Integer(n) => Ok(n),
        _ => Err(runtime_error("INTEGER value expected")),
    }
}
pub(super) fn as_bool(value: &Value) -> Result<bool, RuntimeError> {
    if let Value::Boolean(b) = value {
        Ok(*b)
    } else {
        Err(runtime_error("BOOLEAN value expected"))
    }
}
pub(super) fn negate(value: Value) -> Result<Value, RuntimeError> {
    match value {
        Value::Integer(n) => n
            .checked_neg()
            .map(Value::Integer)
            .ok_or_else(|| runtime_error("integer negation overflow")),
        Value::Real(n) => Ok(Value::Real(-n)),
        _ => Err(runtime_error("numeric value expected")),
    }
}

pub(super) fn coerce_assignment(expected: &Value, value: Value) -> Result<Value, RuntimeError> {
    assign_target_type(expected, value)
}

pub(super) fn binary(left: Value, op: Op, right: Value) -> Result<Value, RuntimeError> {
    use Op::*;
    match op {
        Add => match (&left, &right) {
            (value @ Value::Enumeration { .. }, Value::Integer(offset)) => {
                shift_enumeration(value, *offset)
            }
            (Value::Integer(a), Value::Integer(b)) => a
                .checked_add(*b)
                .map(Value::Integer)
                .ok_or_else(|| runtime_error("integer addition overflow")),
            (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                Ok(Value::Real(as_number(left)? + as_number(right)?))
            }
            _ => Err(runtime_error("`+` expects numeric values")),
        },
        Sub => match (&left, &right) {
            (value @ Value::Enumeration { .. }, Value::Integer(offset)) => offset
                .checked_neg()
                .ok_or_else(|| runtime_error("enumerated value offset overflow"))
                .and_then(|offset| shift_enumeration(value, offset)),
            (Value::Integer(a), Value::Integer(b)) => a
                .checked_sub(*b)
                .map(Value::Integer)
                .ok_or_else(|| runtime_error("integer subtraction overflow")),
            (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                Ok(Value::Real(as_number(left)? - as_number(right)?))
            }
            _ => Err(runtime_error("`-` expects numeric values")),
        },
        Mul => match (&left, &right) {
            (Value::Integer(a), Value::Integer(b)) => a
                .checked_mul(*b)
                .map(Value::Integer)
                .ok_or_else(|| runtime_error("integer multiplication overflow")),
            (Value::Integer(_) | Value::Real(_), Value::Integer(_) | Value::Real(_)) => {
                Ok(Value::Real(as_number(left)? * as_number(right)?))
            }
            _ => Err(runtime_error("`*` expects numeric values")),
        },
        Div => {
            let divisor = as_number(right)?;
            if divisor == 0.0 {
                Err(runtime_error("division by zero"))
            } else {
                Ok(Value::Real(as_number(left)? / divisor))
            }
        }
        IntDiv | Mod => {
            let a = as_integer(left)?;
            let b = as_integer(right)?;
            if b == 0 {
                return Err(runtime_error("integer division by zero"));
            }
            if op == IntDiv {
                a.checked_div(b)
                    .map(Value::Integer)
                    .ok_or_else(|| runtime_error("integer division overflow"))
            } else {
                a.checked_rem(b)
                    .map(Value::Integer)
                    .ok_or_else(|| runtime_error("integer remainder overflow"))
            }
        }
        Concat => match (left, right) {
            (Value::String(mut a), Value::String(b)) => {
                a.push_str(&b);
                Ok(Value::String(a))
            }
            _ => Err(runtime_error("`&` concatenates two STRING values")),
        },
        Eq | Ne => {
            let numeric = matches!(
                (&left, &right),
                (
                    Value::Integer(_) | Value::Real(_),
                    Value::Integer(_) | Value::Real(_)
                )
            );
            if !numeric && super::value_type_signature(&left) != super::value_type_signature(&right)
            {
                return Err(runtime_error("comparison requires compatible values"));
            }
            let equal = values_equal(&left, &right);
            Ok(Value::Boolean(if op == Eq { equal } else { !equal }))
        }
        Lt | Le | Gt | Ge => {
            let ordering = match (&left, &right) {
                (Value::Integer(a), Value::Integer(b)) => Some(a.cmp(b)),
                (Value::Integer(a), Value::Real(b)) => compare_integer_real(*a, *b),
                (Value::Real(a), Value::Integer(b)) => {
                    compare_integer_real(*b, *a).map(|order| order.reverse())
                }
                (Value::Real(a), Value::Real(b)) => a.partial_cmp(b),
                (Value::Character(a), Value::Character(b)) => Some(a.cmp(b)),
                (Value::String(a), Value::String(b)) => Some(a.cmp(b)),
                (Value::Date(Some(a)), Value::Date(Some(b))) => Some(a.cmp(b)),
                (
                    Value::Enumeration {
                        type_name: left_type,
                        ordinal: left_ordinal,
                        ..
                    },
                    Value::Enumeration {
                        type_name: right_type,
                        ordinal: right_ordinal,
                        ..
                    },
                ) if left_type == right_type => Some(left_ordinal.cmp(right_ordinal)),
                _ => None,
            }
            .ok_or_else(|| runtime_error("comparison requires compatible scalar values"))?;
            Ok(Value::Boolean(match op {
                Lt => ordering.is_lt(),
                Le => !ordering.is_gt(),
                Gt => ordering.is_gt(),
                _ => !ordering.is_lt(),
            }))
        }
        And => Ok(Value::Boolean(as_bool(&left)? && as_bool(&right)?)),
        Or => Ok(Value::Boolean(as_bool(&left)? || as_bool(&right)?)),
    }
}

pub(super) fn shift_enumeration(value: &Value, offset: i64) -> Result<Value, RuntimeError> {
    let Value::Enumeration {
        type_name,
        ordinal,
        members,
        ..
    } = value
    else {
        return Err(runtime_error("enumerated value expected"));
    };
    let target = (*ordinal as i128) + (offset as i128);
    if target < 0 || target >= members.len() as i128 {
        return Err(runtime_error(
            "enumerated value offset is outside its declared range",
        ));
    }
    let ordinal = target as usize;
    Ok(Value::Enumeration {
        type_name: type_name.clone(),
        member: members[ordinal].clone(),
        ordinal,
        members: members.clone(),
    })
}

fn compare_integer_real(integer: i64, real: f64) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    if !real.is_finite() {
        return (integer as f64).partial_cmp(&real);
    }
    let truncated = real as i128;
    let ordering = (integer as i128).cmp(&truncated);
    if ordering != Ordering::Equal {
        return Some(ordering);
    }
    Some(if real.fract() > 0.0 {
        Ordering::Less
    } else if real.fract() < 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    })
}

pub(super) fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Integer(a), Value::Real(b)) | (Value::Real(b), Value::Integer(a)) => {
            compare_integer_real(*a, *b) == Some(std::cmp::Ordering::Equal)
        }
        (
            Value::Set {
                type_name: left_type,
                values: left_values,
                ..
            },
            Value::Set {
                type_name: right_type,
                values: right_values,
                ..
            },
        ) => {
            left_type == right_type
                && left_values.len() == right_values.len()
                && left_values.iter().all(|value| right_values.contains(value))
        }
        (
            Value::Pointer {
                target_type: left_type,
                address: left_address,
                ..
            },
            Value::Pointer {
                target_type: right_type,
                address: right_address,
                ..
            },
        ) => left_type == right_type && left_address == right_address,
        _ => left == right,
    }
}
