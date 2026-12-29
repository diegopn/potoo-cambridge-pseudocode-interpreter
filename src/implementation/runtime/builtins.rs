use std::collections::HashMap;

use super::super::model::{Expr, Value};
use super::super::normalize;
use super::operations::as_integer;
use super::{Host, Runtime, RuntimeError, runtime_error};

pub(super) fn builtin<H: Host>(
    name: &str,
    args: &[Expr],
    variables: &mut HashMap<String, Value>,
    runtime: &mut Runtime<'_, H>,
) -> Result<Option<Value>, RuntimeError> {
    let key = normalize(name);
    if !matches!(
        key.as_str(),
        "length" | "right" | "mid" | "lcase" | "ucase" | "int" | "rand" | "eof"
    ) {
        return Ok(None);
    }
    let values = args
        .iter()
        .map(|arg| runtime.evaluate(variables, arg))
        .collect::<Result<Vec<_>, _>>()?;
    let value = match key.as_str() {
        "eof" => {
            if values.len() != 1 {
                return Err(runtime_error("EOF expects one file identifier"));
            }
            let Value::String(path) = &values[0] else {
                return Err(runtime_error("EOF expects a STRING file identifier"));
            };
            Some(Value::Boolean(runtime.file_eof(path)?))
        }
        "length" => {
            if values.len() != 1 {
                return Err(runtime_error("LENGTH expects one argument"));
            }
            let Value::String(text) = &values[0] else {
                return Err(runtime_error("LENGTH expects a STRING"));
            };
            Some(Value::Integer(text.chars().count() as i64))
        }
        "right" => {
            if values.len() != 2 {
                return Err(runtime_error("RIGHT expects two arguments"));
            }
            let Value::String(text) = &values[0] else {
                return Err(runtime_error("RIGHT expects a STRING and an INTEGER"));
            };
            let count = as_integer(values[1].clone())?;
            if count < 0 {
                return Err(runtime_error("RIGHT length is outside the string"));
            }
            let count = usize::try_from(count)
                .map_err(|_| runtime_error("RIGHT length is outside the string"))?;
            let byte_start = if count == 0 {
                text.len()
            } else {
                text.char_indices()
                    .rev()
                    .nth(count - 1)
                    .map(|(byte_index, _)| byte_index)
                    .ok_or_else(|| runtime_error("RIGHT length is outside the string"))?
            };
            Some(Value::String(text[byte_start..].to_owned()))
        }
        "mid" => {
            if values.len() != 3 {
                return Err(runtime_error("MID expects three arguments"));
            }
            let Value::String(text) = &values[0] else {
                return Err(runtime_error("MID expects a STRING"));
            };
            let start = as_integer(values[1].clone())?;
            let count = as_integer(values[2].clone())?;
            if start < 1 || count < 0 {
                return Err(runtime_error("MID range is outside the string"));
            }
            let start = usize::try_from(start - 1)
                .map_err(|_| runtime_error("MID range is outside the string"))?;
            let count = usize::try_from(count)
                .map_err(|_| runtime_error("MID range is outside the string"))?;
            let end = start
                .checked_add(count)
                .ok_or_else(|| runtime_error("MID range is outside the string"))?;
            let byte_start = character_boundary(text, start)
                .ok_or_else(|| runtime_error("MID range is outside the string"))?;
            let byte_end = character_boundary(text, end)
                .ok_or_else(|| runtime_error("MID range is outside the string"))?;
            Some(Value::String(text[byte_start..byte_end].to_owned()))
        }
        "lcase" | "ucase" => {
            if values.len() != 1 {
                return Err(runtime_error(format!(
                    "{} expects one argument",
                    key.to_ascii_uppercase()
                )));
            }
            let Value::Character(character) = values[0] else {
                return Err(runtime_error(format!(
                    "{} expects a CHAR",
                    key.to_ascii_uppercase()
                )));
            };
            let result = if key == "lcase" {
                character.to_lowercase().next().unwrap_or(character)
            } else {
                character.to_uppercase().next().unwrap_or(character)
            };
            Some(Value::Character(result))
        }
        "int" => {
            if values.len() != 1 {
                return Err(runtime_error("INT expects one argument"));
            }
            let result = match values[0] {
                Value::Integer(n) => n,
                Value::Real(n) => n.trunc() as i64,
                _ => return Err(runtime_error("INT expects a numeric argument")),
            };
            Some(Value::Integer(result))
        }
        "rand" => {
            if values.len() != 1 {
                return Err(runtime_error("RAND expects one argument"));
            }
            let upper = as_integer(values[0].clone())? as f64;
            if upper <= 0.0 || !upper.is_finite() {
                return Err(runtime_error(
                    "RAND upper limit must be positive and finite",
                ));
            }
            let result = runtime.host.random(upper).map_err(runtime_error)?;
            if !result.is_finite() || result < 0.0 || result >= upper {
                return Err(runtime_error("host RAND value must be in [0, upper)"));
            }
            Some(Value::Real(result))
        }
        _ => unreachable!("recognized built-in name"),
    };
    Ok(value)
}

fn character_boundary(text: &str, index: usize) -> Option<usize> {
    if index == 0 {
        return Some(0);
    }
    let mut count = 0;
    for (byte_index, _) in text.char_indices() {
        if count == index {
            return Some(byte_index);
        }
        count += 1;
    }
    (count == index).then_some(text.len())
}
