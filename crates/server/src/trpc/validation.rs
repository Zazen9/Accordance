//! zod's validation errors, which the reference sends as the error message: a
//! pretty-printed JSON array of issues. Clients show `message` from the first issue.

use super::TrpcError;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, TrpcError>;

/// one issue, as zod reports it
pub fn issue_error(issue: Value) -> TrpcError {
    TrpcError::new(
        "BAD_REQUEST",
        &serde_json::to_string_pretty(&[issue]).expect("JSON issue"),
    )
}

pub fn invalid_type(expected: &str, value: Option<&Value>, path: Value) -> TrpcError {
    let received = match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    };
    issue_error(json!({
        "expected": expected, "code": "invalid_type", "path": path,
        "message": format!("Invalid input: expected {expected}, received {received}")
    }))
}

/// `z.string().regex(pattern, message)`
pub fn regex_error(field: &str, pattern: &str, message: &str) -> TrpcError {
    issue_error(json!({
        "origin": "string", "code": "invalid_format", "format": "regex",
        "pattern": pattern, "path": [field], "message": message
    }))
}

/// `z.enum(values)` failing at `path`
pub fn enum_error(path: Value, values: &[&str]) -> TrpcError {
    let expected = values
        .iter()
        .map(|v| format!("\"{v}\""))
        .collect::<Vec<_>>()
        .join("|");

    issue_error(json!({
        "code": "invalid_value", "values": values, "path": path,
        "message": format!("Invalid option: expected one of {expected}")
    }))
}

pub fn size_error(origin: &str, field: &str, minimum: bool, bound: usize) -> TrpcError {
    size_error_at(origin, json!([field]), minimum, bound)
}

/// `size_error` at any path: `[]` for the input itself, `[index, "field"]` in a list
pub fn size_error_at(origin: &str, path: Value, minimum: bool, bound: usize) -> TrpcError {
    let (code, key, direction, relation) = if minimum {
        ("too_small", "minimum", "Too small", ">=")
    } else {
        ("too_big", "maximum", "Too big", "<=")
    };
    let description = match origin {
        "string" => format!("{direction}: expected string to have {relation}{bound} characters"),
        "array" => format!("{direction}: expected array to have {relation}{bound} items"),
        _ => format!("{direction}: expected number to be {relation}{bound}"),
    };
    let issue = json!({
        "origin": origin, "code": code, (key): bound, "inclusive": true,
        "path": path, "message": description
    });
    issue_error(issue)
}

/// `string_length` for a field of the list item at `index`
pub fn string_length_at(
    index: usize,
    field: &str,
    value: &str,
    min: usize,
    max: usize,
) -> Result<()> {
    let length = value.encode_utf16().count();
    if length < min {
        return Err(size_error_at("string", json!([index, field]), true, min));
    }
    if length > max {
        return Err(size_error_at("string", json!([index, field]), false, max));
    }
    Ok(())
}

pub fn string_length(field: &str, value: &str, min: usize, max: usize) -> Result<()> {
    let length = value.encode_utf16().count();
    if length < min {
        return Err(size_error("string", field, true, min));
    }
    if length > max {
        return Err(size_error("string", field, false, max));
    }
    Ok(())
}

/// `z.number().int()`: a whole number within the safe integer range, at `path`
pub fn safe_int_at(value: f64, path: Value) -> Result<i64> {
    const MAX: i64 = 9_007_199_254_740_991;
    if value.fract() != 0.0 {
        return Err(issue_error(json!({
            "expected": "int", "format": "safeint", "code": "invalid_type", "path": path,
            "message": "Invalid input: expected int, received number"
        })));
    }
    if value.abs() > MAX as f64 {
        let (code, bound_key, bound, direction) = if value < 0.0 {
            (
                "too_small",
                "minimum",
                -MAX,
                "Too small: expected int to be >=",
            )
        } else {
            ("too_big", "maximum", MAX, "Too big: expected int to be <=")
        };
        return Err(issue_error(json!({
            "code": code, (bound_key): bound, "note": "Integers must be within the safe integer range.",
            "origin": "int", "inclusive": true, "path": path, "message": format!("{direction}{bound}"),
        })));
    }
    Ok(value as i64)
}

pub fn positive_id(field: &str, id: i64) -> Result<()> {
    if id < 1 {
        return Err(size_error("number", field, true, 1));
    }
    Ok(())
}

/// every failing field at once, as zod reports a whole input
#[derive(Default)]
pub struct Issues(Vec<Value>);

impl Issues {
    /// adds the first issue of a failed check
    pub fn check(&mut self, result: Result<()>) {
        if let Err(error) = result
            && let Ok(Value::Array(issues)) = serde_json::from_str::<Value>(&error.message)
        {
            self.0.extend(issues);
        }
    }

    pub fn push(&mut self, issue: Value) {
        self.0.push(issue);
    }

    pub fn finish(self) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }

        Err(TrpcError::new(
            "BAD_REQUEST",
            &serde_json::to_string_pretty(&self.0).expect("JSON issues"),
        ))
    }
}
