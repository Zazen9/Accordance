//! The few JavaScript semantics the port relies on, in one place.
//!
//! A missing key stands for `undefined`; JSON `null` is kept distinct, as in JavaScript.

use serde_json::{Map, Value};

/// JavaScript truthiness
pub(crate) fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `object.key`, with `None` for undefined
pub(crate) fn get<'a>(object: &'a Value, key: &str) -> Option<&'a Value> {
    object.get(key)
}

/// `object.key ?? fallback`
pub(crate) fn get_or(object: &Value, key: &str, fallback: Value) -> Value {
    match object.get(key) {
        None | Some(Value::Null) => fallback,
        Some(value) => value.clone(),
    }
}

/// `a === b` for the primitive values the port compares
pub(crate) fn strict_equal(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.as_f64() == b.as_f64(),
        (Some(a), Some(b)) if a.is_object() || a.is_array() => std::ptr::eq(a, b),
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// an object literal entry whose value may be `undefined`, which JSON drops
pub(crate) fn set_defined(object: &mut Map<String, Value>, key: &str, value: Option<&Value>) {
    if let Some(value) = value {
        object.insert(key.into(), value.clone());
    }
}
