//! ECMAScript-compatible coercion and operators used by OpenUI Lang.
//!
//! The language deliberately exposes JavaScript semantics for `toNumber`,
//! truthiness, loose equality, string concatenation, member access, and
//! number formatting. This module centralizes them so the evaluator and the
//! built-ins cannot drift apart.

use std::sync::Arc;

use crate::types::Value;

/// Maximum length of a built string, in UTF-16 code units.
///
/// Matches the native resource limit in the implementation plan. Exceeding it
/// during `+` is a `runtime-error` for the prop being evaluated.
pub const MAX_STRING_LENGTH: usize = 4_194_304;

/// Why a JavaScript operation could not produce a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsError {
    /// A `+` result would exceed [`MAX_STRING_LENGTH`].
    InvalidStringLength,
}

impl std::fmt::Display for JsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidStringLength => formatter.write_str("Invalid string length"),
        }
    }
}

impl std::error::Error for JsError {}

/// JavaScript whitespace, including the byte-order mark.
fn is_js_whitespace(character: char) -> bool {
    character.is_whitespace() || character == '\u{FEFF}'
}

/// Trims JavaScript whitespace from both ends.
pub fn trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

/// `Number(value)`, keeping `NaN` for an unparsable string.
pub fn string_to_number(text: &str) -> f64 {
    let text = trim(text);
    if text.is_empty() {
        return 0.0;
    }
    match text {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }

    let bytes = text.as_bytes();
    if bytes.len() > 2 && bytes[0] == b'0' {
        let radix = match bytes[1] {
            b'x' | b'X' => Some(16.0),
            b'o' | b'O' => Some(8.0),
            b'b' | b'B' => Some(2.0),
            _ => None,
        };
        if let Some(radix) = radix {
            let mut value = 0.0_f64;
            for character in text[2..].chars() {
                let digit = character.to_digit(16);
                let Some(digit) = digit else {
                    return f64::NAN;
                };
                if f64::from(digit) >= radix {
                    return f64::NAN;
                }
                value = value * radix + f64::from(digit);
            }
            return value;
        }
    }

    if decimal_literal_length(text) != text.len() {
        return f64::NAN;
    }
    parse_decimal(text)
}

/// Parses a string already known to match the decimal literal grammar.
fn parse_decimal(text: &str) -> f64 {
    let mut normalized = String::with_capacity(text.len() + 2);
    if text.starts_with('.') {
        normalized.push('0');
    } else if text.starts_with("+.") || text.starts_with("-.") {
        normalized.push_str(&text[..1]);
        normalized.push('0');
        normalized.push_str(&text[1..]);
        return normalized.parse().unwrap_or(f64::NAN);
    }
    normalized.push_str(text);
    if normalized.ends_with('.') {
        normalized.push('0');
    }
    normalized.parse().unwrap_or(f64::NAN)
}

/// Length in bytes of the longest prefix matching
/// `[+-]?(digits[.digits?]|.digits)([eE][+-]?digits)?`, or 0.
fn decimal_literal_length(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut index = 0;
    if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        index += 1;
    }
    let integer_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    let mut digits = index > integer_start;
    if index < bytes.len() && bytes[index] == b'.' {
        let fraction_start = index + 1;
        let mut cursor = fraction_start;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if digits || cursor > fraction_start {
            digits = true;
            index = cursor;
        }
    }
    if !digits {
        return 0;
    }
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        let mut cursor = index + 1;
        if cursor < bytes.len() && matches!(bytes[cursor], b'+' | b'-') {
            cursor += 1;
        }
        let exponent_start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor > exponent_start {
            index = cursor;
        }
    }
    index
}

/// `parseFloat(string)`: the longest numeric prefix after leading whitespace.
/// Returns `NaN` when there is no numeric prefix.
pub fn parse_float(text: &str) -> f64 {
    let text = text.trim_start_matches(is_js_whitespace);
    let mut chars = text.char_indices();
    let mut sign = 1.0;
    let mut body = text;
    if let Some((_, first)) = chars.next() {
        if first == '+' || first == '-' {
            if first == '-' {
                sign = -1.0;
            }
            body = &text[1..];
        }
    }
    if body.starts_with("Infinity") {
        return sign * f64::INFINITY;
    }
    let length = decimal_literal_length(text);
    if length == 0 {
        return f64::NAN;
    }
    parse_decimal(&text[..length])
}

/// `Number(value)` as OpenUI's DSL uses it: an unparsable string becomes 0.
pub fn to_number(value: &Value) -> f64 {
    match value {
        Value::Number(number) => *number,
        Value::String(text) => {
            let number = string_to_number(text);
            if number.is_nan() { 0.0 } else { number }
        }
        Value::Bool(true) => 1.0,
        Value::Bool(false) => 0.0,
        _ => 0.0,
    }
}

/// JavaScript truthiness.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Undefined | Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => *number != 0.0 && !number.is_nan(),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

/// `Number.prototype.toString()` / `String(number)`.
pub fn number_to_string(number: f64) -> String {
    if number.is_nan() {
        return "NaN".to_owned();
    }
    if number == f64::INFINITY {
        return "Infinity".to_owned();
    }
    if number == f64::NEG_INFINITY {
        return "-Infinity".to_owned();
    }
    let mut buffer = ryu_js::Buffer::new();
    buffer.format_finite(number).to_owned()
}

/// `String(value)`.
///
/// Arrays join their items with `,` and nullish items become empty, matching
/// JavaScript's `Array.prototype.toString`. Objects read `[object Object]`.
/// `undefined` reads `"undefined"` here; use [`to_concat_string`] for `+`.
pub fn to_js_string(value: &Value) -> String {
    match value {
        Value::Undefined => "undefined".to_owned(),
        Value::Null => "null".to_owned(),
        Value::Bool(value) => {
            if *value {
                "true".to_owned()
            } else {
                "false".to_owned()
            }
        }
        Value::Number(number) => number_to_string(*number),
        Value::String(text) => text.to_string(),
        Value::Array(values) => {
            let mut output = String::new();
            for (index, item) in values.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                if item.is_nullish() {
                    continue;
                }
                output.push_str(&to_js_string(item));
            }
            output
        }
        Value::Object(_)
        | Value::Element(_)
        | Value::Plan(_)
        | Value::Binding(_)
        | Value::Expression(_) => "[object Object]".to_owned(),
    }
}

/// The string form used by `+`, where null and undefined become empty.
pub fn to_concat_string(value: &Value) -> String {
    if value.is_nullish() {
        String::new()
    } else {
        to_js_string(value)
    }
}

/// Length of a string in UTF-16 code units.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `a + b`, with JavaScript string concatenation or numeric addition.
pub fn add(left: &Value, right: &Value) -> Result<Value, JsError> {
    let left_text = match left {
        Value::String(text) => Some(text.as_ref()),
        _ => None,
    };
    let right_text = match right {
        Value::String(text) => Some(text.as_ref()),
        _ => None,
    };
    if left_text.is_some() || right_text.is_some() {
        let left_string = to_concat_string(left);
        let right_string = to_concat_string(right);
        let length = utf16_len(&left_string).saturating_add(utf16_len(&right_string));
        if length > MAX_STRING_LENGTH {
            return Err(JsError::InvalidStringLength);
        }
        let mut output = left_string;
        output.push_str(&right_string);
        return Ok(Value::String(Arc::from(output)));
    }
    Ok(Value::Number(to_number(left) + to_number(right)))
}

/// `a - b`.
pub fn subtract(left: &Value, right: &Value) -> Value {
    Value::Number(to_number(left) - to_number(right))
}

/// `a * b`.
pub fn multiply(left: &Value, right: &Value) -> Value {
    Value::Number(to_number(left) * to_number(right))
}

/// `a / b`. A zero divisor gives 0, as the language requires.
pub fn divide(left: &Value, right: &Value) -> Value {
    let divisor = to_number(right);
    if divisor == 0.0 {
        Value::Number(0.0)
    } else {
        Value::Number(to_number(left) / divisor)
    }
}

/// `a % b`. A zero divisor gives 0.
pub fn modulo(left: &Value, right: &Value) -> Value {
    let divisor = to_number(right);
    if divisor == 0.0 {
        Value::Number(0.0)
    } else {
        Value::Number(to_number(left) % divisor)
    }
}

/// JavaScript `==`.
pub fn loose_equals(left: &Value, right: &Value) -> bool {
    let mut a = left.clone();
    let mut b = right.clone();
    for _ in 0..16 {
        match (&a, &b) {
            (Value::Undefined | Value::Null, Value::Undefined | Value::Null) => return true,
            (Value::Bool(value), _) => {
                a = Value::Number(if *value { 1.0 } else { 0.0 });
                continue;
            }
            (_, Value::Bool(value)) => {
                b = Value::Number(if *value { 1.0 } else { 0.0 });
                continue;
            }
            (Value::Number(x), Value::Number(y)) => {
                return x == y;
            }
            (Value::String(x), Value::String(y)) => return x == y,
            (Value::Number(x), Value::String(y)) => {
                let number = string_to_number(y);
                return !number.is_nan() && *x == number;
            }
            (Value::String(x), Value::Number(y)) => {
                let number = string_to_number(x);
                return !number.is_nan() && number == *y;
            }
            (
                Value::Array(_) | Value::Object(_) | Value::Element(_),
                Value::Array(_) | Value::Object(_) | Value::Element(_),
            ) => {
                return match (a.container_identity(), b.container_identity()) {
                    (Some(x), Some(y)) => std::ptr::eq(x, y),
                    _ => false,
                };
            }
            (
                Value::Plan(_) | Value::Binding(_) | Value::Expression(_),
                Value::Plan(_) | Value::Binding(_) | Value::Expression(_),
            ) => {
                return match (a.container_identity(), b.container_identity()) {
                    (Some(x), Some(y)) => std::ptr::eq(x, y),
                    _ => false,
                };
            }
            (
                Value::Array(_)
                | Value::Object(_)
                | Value::Element(_)
                | Value::Plan(_)
                | Value::Binding(_)
                | Value::Expression(_),
                Value::Number(_) | Value::String(_),
            ) => {
                a = Value::String(Arc::from(to_js_string(&a)));
                continue;
            }
            (
                Value::Number(_) | Value::String(_),
                Value::Array(_)
                | Value::Object(_)
                | Value::Element(_)
                | Value::Plan(_)
                | Value::Binding(_)
                | Value::Expression(_),
            ) => {
                b = Value::String(Arc::from(to_js_string(&b)));
                continue;
            }
            _ => return false,
        }
    }
    false
}

/// JavaScript `a > b`.
pub fn greater_than(left: &Value, right: &Value) -> bool {
    to_number(left) > to_number(right)
}

/// JavaScript `a < b`.
pub fn less_than(left: &Value, right: &Value) -> bool {
    to_number(left) < to_number(right)
}

/// JavaScript `a >= b`.
pub fn greater_equal(left: &Value, right: &Value) -> bool {
    to_number(left) >= to_number(right)
}

/// JavaScript `a <= b`.
pub fn less_equal(left: &Value, right: &Value) -> bool {
    to_number(left) <= to_number(right)
}

/// Reads an own property, or plucks a field from an array.
pub fn member(object: &Value, field: &str) -> Value {
    match object {
        Value::Undefined | Value::Null => Value::Null,
        Value::Array(values) => {
            if field == "length" {
                return Value::Number(values.len() as f64);
            }
            Value::Array(Arc::new(
                values
                    .iter()
                    .map(|item| match item {
                        Value::Undefined | Value::Null => Value::Null,
                        other => match member(other, field) {
                            Value::Undefined => Value::Null,
                            value => value,
                        },
                    })
                    .collect(),
            ))
        }
        Value::Object(map) => map.get(field).cloned().unwrap_or(Value::Undefined),
        _ => Value::Undefined,
    }
}

/// Reads an own property by index or key.
pub fn index(object: &Value, key: &Value) -> Value {
    if object.is_nullish() || key.is_nullish() {
        return Value::Null;
    }
    match object {
        Value::Array(values) => match key {
            Value::Number(number) => {
                if number.is_finite() && *number >= 0.0 && number.fract() == 0.0 {
                    let index = *number as usize;
                    values.get(index).cloned().unwrap_or(Value::Undefined)
                } else {
                    Value::Undefined
                }
            }
            _ => Value::Undefined,
        },
        Value::Object(map) => {
            let key = to_js_string(key);
            map.get(&key).cloned().unwrap_or(Value::Undefined)
        }
        _ => Value::Undefined,
    }
}

/// JavaScript `Math.round`.
pub fn js_round(number: f64) -> f64 {
    if !number.is_finite() {
        return number;
    }
    let floor = number.floor();
    let rounded = if number - floor < 0.5 {
        floor
    } else {
        floor + 1.0
    };
    if rounded == 0.0 && number < 0.0 {
        -0.0
    } else {
        rounded
    }
}

/// Resolves a dot path on a value, as built-in field arguments do.
pub fn resolve_field(value: &Value, path: &str) -> Value {
    if path.is_empty() || value.is_nullish() {
        return Value::Undefined;
    }
    let mut current = value.clone();
    for part in path.split('.') {
        if current.is_nullish() {
            return Value::Undefined;
        }
        current = member(&current, part);
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formatting_matches_ecmascript() {
        assert_eq!(number_to_string(1.0), "1");
        assert_eq!(number_to_string(1.5), "1.5");
        assert_eq!(number_to_string(-0.0), "0");
        assert_eq!(number_to_string(1e21), "1e+21");
        assert_eq!(number_to_string(1e-7), "1e-7");
        assert_eq!(number_to_string(f64::NAN), "NaN");
        assert_eq!(number_to_string(f64::INFINITY), "Infinity");
    }

    #[test]
    fn string_to_number_handles_the_grammar() {
        assert_eq!(string_to_number(""), 0.0);
        assert_eq!(string_to_number("  "), 0.0);
        assert_eq!(string_to_number("12"), 12.0);
        assert_eq!(string_to_number(" 12 "), 12.0);
        assert_eq!(string_to_number("1."), 1.0);
        assert_eq!(string_to_number(".5"), 0.5);
        assert_eq!(string_to_number("1e3"), 1000.0);
        assert_eq!(string_to_number("0x10"), 16.0);
        assert_eq!(string_to_number("0b101"), 5.0);
        assert_eq!(string_to_number("0o17"), 15.0);
        assert!(string_to_number("12abc").is_nan());
        assert_eq!(string_to_number("Infinity"), f64::INFINITY);
    }

    #[test]
    fn parse_float_takes_the_numeric_prefix() {
        assert_eq!(parse_float("12abc"), 12.0);
        assert_eq!(parse_float("  -3.5px"), -3.5);
        assert!(parse_float("abc").is_nan());
        assert_eq!(parse_float("Infinity!"), f64::INFINITY);
    }

    #[test]
    fn dsl_to_number_coerces_unparsable_strings_to_zero() {
        assert_eq!(to_number(&Value::string("12abc")), 0.0);
        assert_eq!(to_number(&Value::string("12")), 12.0);
        assert_eq!(to_number(&Value::Bool(true)), 1.0);
        assert_eq!(to_number(&Value::Null), 0.0);
    }

    #[test]
    fn truthiness_matches_javascript() {
        assert!(!truthy(&Value::Undefined));
        assert!(!truthy(&Value::Null));
        assert!(!truthy(&Value::Number(0.0)));
        assert!(!truthy(&Value::string("")));
        assert!(truthy(&Value::array(vec![])));
        assert!(truthy(&Value::empty_object()));
    }

    #[test]
    fn loose_equality_follows_javascript() {
        assert!(loose_equals(&Value::Number(5.0), &Value::string("5")));
        assert!(loose_equals(&Value::Null, &Value::Undefined));
        assert!(loose_equals(&Value::Number(0.0), &Value::string("")));
        let shared = Value::array(vec![Value::Number(1.0)]);
        assert!(loose_equals(&shared, &shared));
        assert!(!loose_equals(
            &Value::array(vec![Value::Number(1.0)]),
            &Value::array(vec![Value::Number(1.0)])
        ));
        assert!(loose_equals(&Value::array(vec![]), &Value::Number(0.0)));
        assert!(!loose_equals(
            &Value::Number(f64::NAN),
            &Value::Number(f64::NAN)
        ));
    }

    #[test]
    fn member_access_plucks_from_arrays() {
        let rows = Value::array(vec![
            Value::object(indexmap::indexmap! {
                "name".to_owned() => Value::string("a"),
            }),
            Value::object(indexmap::indexmap! {
                "name".to_owned() => Value::string("b"),
            }),
            Value::object(indexmap::indexmap! {
                "other".to_owned() => Value::string("c"),
            }),
        ]);
        let names = member(&rows, "name");
        assert_eq!(
            names,
            Value::array(vec![Value::string("a"), Value::string("b"), Value::Null])
        );
        assert_eq!(member(&rows, "length"), Value::Number(3.0));
    }

    #[test]
    fn index_reads_arrays_and_objects() {
        let array = Value::array(vec![Value::string("a"), Value::string("b")]);
        assert_eq!(index(&array, &Value::Number(1.0)), Value::string("b"));
        assert_eq!(index(&array, &Value::Number(9.0)), Value::Undefined);
        assert_eq!(index(&Value::Null, &Value::Number(0.0)), Value::Null);
    }

    #[test]
    fn concat_caps_at_the_native_limit() {
        let big = "x".repeat(MAX_STRING_LENGTH);
        let left = Value::string(big.clone());
        let right = Value::string("y");
        assert_eq!(add(&left, &right), Err(JsError::InvalidStringLength));
        assert_eq!(
            add(&Value::Null, &Value::string("a")),
            Ok(Value::string("a"))
        );
    }

    #[test]
    fn math_round_rounds_half_up() {
        assert_eq!(js_round(1.5), 2.0);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-1.5), -1.0);
        assert_eq!(js_round(-0.5), -0.0);
    }
}
