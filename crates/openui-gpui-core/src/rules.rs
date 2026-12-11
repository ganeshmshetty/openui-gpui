//! Structured form validation rules.
//!
//! Rules are an object argument on input components:
//! `{ required: true, email: true, maxLength: 80 }`.

use regex::Regex;

use crate::js::{self, parse_float, trim, utf16_len};
use crate::types::Value;

/// One parsed validation rule.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedRule {
    /// The rule name, for example `required` or `minLength`.
    pub rule_type: String,
    /// The rule argument; `None` for boolean rules.
    pub argument: Option<Value>,
}

/// Parses a rules object. `false`, `null`, and `undefined` rules are skipped;
/// `true` and any other value activate the rule.
pub fn parse_structured_rules(rules: &Value) -> Vec<ParsedRule> {
    let Some(object) = rules.as_object() else {
        return Vec::new();
    };
    let mut parsed = Vec::new();
    for (rule_type, value) in object {
        match value {
            Value::Undefined | Value::Null | Value::Bool(false) => {}
            Value::Bool(true) => parsed.push(ParsedRule {
                rule_type: rule_type.clone(),
                argument: None,
            }),
            other => parsed.push(ParsedRule {
                rule_type: rule_type.clone(),
                argument: Some(other.clone()),
            }),
        }
    }
    parsed
}

/// Validates `value` against `rules` and returns the first failing message.
///
/// Unknown rule names are skipped. A rule whose argument is missing behaves as
/// its zero-argument form.
pub fn validate(value: &Value, rules: &[ParsedRule]) -> Option<String> {
    for rule in rules {
        if let Some(message) = apply_rule(value, rule) {
            return Some(message);
        }
    }
    None
}

/// Parses a rules object and validates a value in one step.
pub fn validate_value(value: &Value, rules: &Value) -> Option<String> {
    validate(value, &parse_structured_rules(rules))
}

/// Returns `true` when a value counts as empty for rule skipping.
///
/// Form fields stored as `{ value, componentType }` are unwrapped, matching
/// `lang-core`. `required` fails empty values; every other rule skips them.
pub fn is_empty_value(value: &Value) -> bool {
    let mut current = value.clone();
    loop {
        match &current {
            Value::Undefined | Value::Null => return true,
            Value::String(text) => return text.is_empty(),
            Value::Array(items) => return items.is_empty(),
            Value::Object(object) => {
                if let Some(inner) = object.get("value") {
                    current = inner.clone();
                    continue;
                }
                return object.is_empty();
            }
            _ => return false,
        }
    }
}

fn rule_number(argument: Option<&Value>) -> f64 {
    argument.map_or(0.0, |value| {
        // `jsNumber()`: unparsable strings are NaN, null is 0.
        match value {
            Value::Number(number) => *number,
            Value::String(text) => js::string_to_number(text),
            Value::Bool(value) => {
                if *value {
                    1.0
                } else {
                    0.0
                }
            }
            _ => js::string_to_number(&js::to_js_string(value)),
        }
    })
}

fn is_email(text: &str) -> bool {
    if text.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.contains('@') || domain.is_empty() {
        return false;
    }
    let length = domain.len();
    domain
        .char_indices()
        .any(|(index, character)| character == '.' && index > 0 && index + 1 < length)
}

fn apply_rule(value: &Value, rule: &ParsedRule) -> Option<String> {
    let argument = rule.argument.as_ref();
    let empty = is_empty_value(value);
    match rule.rule_type.as_str() {
        "required" => {
            if empty {
                return Some("This field is required".to_owned());
            }
            if let Some(object) = value.as_object() {
                let all_booleans = !object.is_empty()
                    && object.values().all(|value| matches!(value, Value::Bool(_)));
                let any_selected = object.values().any(js::truthy);
                if all_booleans && !any_selected {
                    return Some("At least one option is required".to_owned());
                }
            }
            None
        }
        "email" => {
            if empty {
                return None;
            }
            let Some(text) = value.as_str() else {
                return Some("Please enter a valid email".to_owned());
            };
            if is_email(text) {
                None
            } else {
                Some("Please enter a valid email".to_owned())
            }
        }
        "url" => {
            if empty {
                return None;
            }
            let Some(text) = value.as_str() else {
                return Some("Please enter a valid URL".to_owned());
            };
            if is_absolute_url(text) {
                None
            } else {
                Some("Please enter a valid URL".to_owned())
            }
        }
        "numeric" => {
            if empty {
                return None;
            }
            match value {
                Value::Number(number) if !number.is_nan() => None,
                Value::String(text) => {
                    if !parse_float(text).is_nan() && !trim(text).is_empty() {
                        None
                    } else {
                        Some("Must be a number".to_owned())
                    }
                }
                _ => Some("Must be a number".to_owned()),
            }
        }
        "min" => {
            if empty {
                return None;
            }
            let number = match value {
                Value::Number(number) => *number,
                other => parse_float(&js::to_js_string(other)),
            };
            if number.is_nan() {
                return None;
            }
            let minimum = rule_number(argument);
            if number >= minimum {
                None
            } else {
                Some(format!(
                    "Must be at least {}",
                    js::number_to_string(minimum)
                ))
            }
        }
        "max" => {
            if empty {
                return None;
            }
            let number = match value {
                Value::Number(number) => *number,
                other => parse_float(&js::to_js_string(other)),
            };
            if number.is_nan() {
                return None;
            }
            let maximum = rule_number(argument);
            if number <= maximum {
                None
            } else {
                Some(format!(
                    "Must be no more than {}",
                    js::number_to_string(maximum)
                ))
            }
        }
        "minLength" => {
            if empty {
                return None;
            }
            let text = value.as_str()?;
            let minimum = rule_number(argument);
            if utf16_len(text) as f64 >= minimum {
                None
            } else {
                Some(format!(
                    "Must be at least {} characters",
                    js::number_to_string(minimum)
                ))
            }
        }
        "maxLength" => {
            if empty {
                return None;
            }
            let text = value.as_str()?;
            let maximum = rule_number(argument);
            if utf16_len(text) as f64 <= maximum {
                None
            } else {
                Some(format!(
                    "Must be no more than {} characters",
                    js::number_to_string(maximum)
                ))
            }
        }
        "pattern" => {
            if empty {
                return None;
            }
            let text = value.as_str()?;
            let pattern = argument.and_then(Value::as_str)?;
            // A pattern Rust rejects passes, matching lang-core's catch.
            let Ok(regex) = Regex::new(pattern) else {
                return None;
            };
            if regex.is_match(text) {
                None
            } else {
                Some("Invalid format".to_owned())
            }
        }
        _ => None,
    }
}

/// A pragmatic absolute-URL check: a scheme, `://`, and a non-empty host.
fn is_absolute_url(raw: &str) -> bool {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|character| !matches!(character, '\t' | '\n' | '\r'))
        .collect();
    let Some((scheme, rest)) = cleaned.split_once("://") else {
        return false;
    };
    let mut characters = scheme.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if !characters
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.'))
    {
        return false;
    }
    rest.split(['/', '?', '#'])
        .next()
        .is_some_and(|host| !host.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_validation_fixture_passes() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/1.0/state/005-validation-rules/validation.json");
        let text = std::fs::read_to_string(path).expect("validation fixture");
        let fixture: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        let cases = fixture["cases"].as_array().expect("cases array");
        assert_eq!(cases.len(), 19);
        for case in cases {
            let rules = Value::from_serde_json(&case["rules"]);
            let value = Value::from_serde_json(&case["value"]);
            let valid = case["valid"].as_bool().expect("valid boolean");
            let result = validate_value(&value, &rules);
            assert_eq!(
                result.is_none(),
                valid,
                "case rules={} value={} expected valid={valid}, got {result:?}",
                case["rules"],
                case["value"]
            );
        }
    }

    #[test]
    fn empty_rules_skip_everything_but_required() {
        let rules = parse_structured_rules(&Value::from_serde_json(
            &serde_json::json!({"email": true, "minLength": 3}),
        ));
        assert!(validate(&Value::string(""), &rules).is_none());
        let required = parse_structured_rules(&Value::from_serde_json(
            &serde_json::json!({"required": true}),
        ));
        assert!(validate(&Value::string(""), &required).is_some());
    }

    #[test]
    fn empty_form_field_values_are_unwrapped() {
        let field =
            Value::from_serde_json(&serde_json::json!({"value": "", "componentType": "input"}));
        assert!(is_empty_value(&field));
    }

    #[test]
    fn url_requires_a_scheme_and_host() {
        assert!(is_absolute_url("https://openui.com/x"));
        assert!(!is_absolute_url("openui.com"));
        assert!(!is_absolute_url("https:///path"));
        assert!(is_absolute_url("ftp://example.com"));
    }
}
