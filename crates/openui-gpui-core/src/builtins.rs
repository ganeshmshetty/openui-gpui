//! Built-in `@` functions and call definitions.
//!
//! Lazy built-ins (`Action`, `@Each`, `@Run`, `@Set`, `@Reset`) are recognized
//! here but executed by the evaluator and materializer. The eager functions
//! operate on already-evaluated named arguments.

use std::cmp::Ordering;

use indexmap::IndexMap;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::js::{self, to_js_string, to_number};
use crate::types::Value;

/// Whether a built-in is a function or an action step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinKind {
    /// A built-in function such as `@Count`.
    Function,
    /// A built-in action step such as `@Set`.
    Step,
}

/// A built-in call definition.
#[derive(Clone, Copy, Debug)]
pub struct BuiltinDef {
    /// The callee name without `@`.
    pub name: &'static str,
    /// Whether this is a function or an action step.
    pub kind: BuiltinKind,
    /// Positional parameter names.
    pub params: &'static [&'static str],
    /// Whether the arguments stay unevaluated.
    pub lazy: bool,
}

/// Every built-in, in prompt order.
pub const BUILTIN_CALLS: &[BuiltinDef] = &[
    BuiltinDef {
        name: "Count",
        kind: BuiltinKind::Function,
        params: &["array"],
        lazy: false,
    },
    BuiltinDef {
        name: "First",
        kind: BuiltinKind::Function,
        params: &["array"],
        lazy: false,
    },
    BuiltinDef {
        name: "Last",
        kind: BuiltinKind::Function,
        params: &["array"],
        lazy: false,
    },
    BuiltinDef {
        name: "Sum",
        kind: BuiltinKind::Function,
        params: &["numbers"],
        lazy: false,
    },
    BuiltinDef {
        name: "Avg",
        kind: BuiltinKind::Function,
        params: &["numbers"],
        lazy: false,
    },
    BuiltinDef {
        name: "Min",
        kind: BuiltinKind::Function,
        params: &["numbers"],
        lazy: false,
    },
    BuiltinDef {
        name: "Max",
        kind: BuiltinKind::Function,
        params: &["numbers"],
        lazy: false,
    },
    BuiltinDef {
        name: "Sort",
        kind: BuiltinKind::Function,
        params: &["array", "field", "direction"],
        lazy: false,
    },
    BuiltinDef {
        name: "Filter",
        kind: BuiltinKind::Function,
        params: &["array", "field", "operator", "value"],
        lazy: false,
    },
    BuiltinDef {
        name: "Round",
        kind: BuiltinKind::Function,
        params: &["number", "decimals"],
        lazy: false,
    },
    BuiltinDef {
        name: "Abs",
        kind: BuiltinKind::Function,
        params: &["number"],
        lazy: false,
    },
    BuiltinDef {
        name: "Floor",
        kind: BuiltinKind::Function,
        params: &["number"],
        lazy: false,
    },
    BuiltinDef {
        name: "Ceil",
        kind: BuiltinKind::Function,
        params: &["number"],
        lazy: false,
    },
    BuiltinDef {
        name: "Each",
        kind: BuiltinKind::Function,
        params: &["array", "varName", "template"],
        lazy: true,
    },
    BuiltinDef {
        name: "Run",
        kind: BuiltinKind::Step,
        params: &["ref"],
        lazy: true,
    },
    BuiltinDef {
        name: "ToAssistant",
        kind: BuiltinKind::Step,
        params: &["message", "context"],
        lazy: false,
    },
    BuiltinDef {
        name: "OpenUrl",
        kind: BuiltinKind::Step,
        params: &["url"],
        lazy: false,
    },
    BuiltinDef {
        name: "Set",
        kind: BuiltinKind::Step,
        params: &["variable", "value"],
        lazy: true,
    },
    BuiltinDef {
        name: "Reset",
        kind: BuiltinKind::Step,
        params: &["variable"],
        lazy: true,
    },
    BuiltinDef {
        name: "Action",
        kind: BuiltinKind::Step,
        params: &["steps"],
        lazy: true,
    },
];

/// Looks up a built-in by name.
pub fn lookup(name: &str) -> Option<&'static BuiltinDef> {
    BUILTIN_CALLS.iter().find(|builtin| builtin.name == name)
}

/// Returns `true` for any built-in function, step, or `Action`.
pub fn is_builtin(name: &str) -> bool {
    lookup(name).is_some()
}

/// Returns `true` for a built-in action step or `Action`.
pub fn is_step(name: &str) -> bool {
    lookup(name).is_some_and(|builtin| builtin.kind == BuiltinKind::Step)
}

/// Returns `true` for `Query` and `Mutation`.
pub fn is_reserved_call(name: &str) -> bool {
    matches!(name, "Query" | "Mutation")
}

/// Returns `true` when a library function or action may not use this name.
pub fn is_builtin_or_reserved_call(name: &str) -> bool {
    is_builtin(name) || is_reserved_call(name)
}

fn argument<'a>(args: &'a IndexMap<String, Value>, name: &str) -> &'a Value {
    args.get(name).unwrap_or(&Value::Undefined)
}

fn list<'a>(args: &'a IndexMap<String, Value>, name: &str) -> Option<&'a [Value]> {
    argument(args, name).as_array()
}

/// Calls an eager built-in function with named, evaluated arguments.
///
/// Returns `None` for unknown names and lazy built-ins.
pub fn call_builtin(name: &str, args: &IndexMap<String, Value>) -> Option<Value> {
    let result = match name {
        "Count" => Value::Number(list(args, "array").map_or(0.0, |items| items.len() as f64)),
        "First" => list(args, "array")
            .and_then(|items| items.first())
            .cloned()
            .map_or(Value::Null, |value| {
                if value.is_undefined() {
                    Value::Null
                } else {
                    value
                }
            }),
        "Last" => list(args, "array")
            .and_then(|items| items.last())
            .cloned()
            .map_or(Value::Null, |value| {
                if value.is_undefined() {
                    Value::Null
                } else {
                    value
                }
            }),
        "Sum" => Value::Number(
            list(args, "numbers")
                .map(|items| items.iter().map(to_number).sum())
                .unwrap_or(0.0),
        ),
        "Avg" => {
            let items = list(args, "numbers").unwrap_or(&[]);
            if items.is_empty() {
                Value::Number(0.0)
            } else {
                let total: f64 = items.iter().map(to_number).sum();
                Value::Number(total / items.len() as f64)
            }
        }
        "Min" | "Max" => {
            let items = list(args, "numbers").unwrap_or(&[]);
            if items.is_empty() {
                Value::Number(0.0)
            } else {
                let mut accumulator = to_number(&items[0]);
                for item in items {
                    let value = to_number(item);
                    if accumulator.is_nan() || value.is_nan() {
                        accumulator = f64::NAN;
                    } else if name == "Min" {
                        accumulator = accumulator.min(value);
                    } else {
                        accumulator = accumulator.max(value);
                    }
                }
                Value::Number(accumulator)
            }
        }
        "Sort" => sort_builtin(
            argument(args, "array"),
            argument(args, "field"),
            argument(args, "direction"),
        ),
        "Filter" => filter_builtin(
            argument(args, "array"),
            argument(args, "field"),
            argument(args, "operator"),
            argument(args, "value"),
        ),
        "Round" => {
            let decimals = if argument(args, "decimals").is_nullish() {
                0.0
            } else {
                to_number(argument(args, "decimals"))
            };
            let factor = 10_f64.powf(decimals);
            elementwise(argument(args, "number"), &|value| {
                js::js_round(value * factor) / factor
            })
        }
        "Abs" => elementwise(argument(args, "number"), &f64::abs),
        "Floor" => elementwise(argument(args, "number"), &f64::floor),
        "Ceil" => elementwise(argument(args, "number"), &f64::ceil),
        _ => return None,
    };
    Some(result)
}

/// Applies `function` to a number or, recursively, to each list item.
fn elementwise(value: &Value, function: &dyn Fn(f64) -> f64) -> Value {
    match value {
        Value::Array(items) => Value::array(
            items
                .iter()
                .map(|item| elementwise(item, function))
                .collect(),
        ),
        other => Value::Number(function(to_number(other))),
    }
}

fn is_numeric_for_sort(value: &Value) -> bool {
    match value {
        Value::Number(_) => true,
        Value::String(text) => !text.is_empty() && !js::string_to_number(text).is_nan(),
        _ => false,
    }
}

fn nullish_string(value: &Value) -> String {
    if value.is_nullish() {
        String::new()
    } else {
        to_js_string(value)
    }
}

/// Primary collation key: lowercase, decomposed, with combining marks removed.
fn collation_key(text: &str) -> String {
    text.nfd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A deterministic approximation of ECMAScript's `localeCompare` with no
/// locale, used when no ICU collator is linked.
///
/// It compares accent- and case-insensitive base letters first, then prefers
/// lowercase over uppercase, then unaccented over accented forms. This matches
/// the root-locale ordering exercised by the conformance fixtures.
pub fn locale_compare(left: &str, right: &str) -> Ordering {
    let left_key = collation_key(left);
    let right_key = collation_key(right);
    let primary = left_key.cmp(&right_key);
    if primary != Ordering::Equal {
        return primary;
    }
    for (a, b) in left.chars().zip(right.chars()) {
        if a == b {
            continue;
        }
        if a.to_lowercase().eq(b.to_lowercase()) {
            if a.is_lowercase() && b.is_uppercase() {
                return Ordering::Less;
            }
            if a.is_uppercase() && b.is_lowercase() {
                return Ordering::Greater;
            }
        }
        return a.cmp(&b);
    }
    left.chars().count().cmp(&right.chars().count())
}

/// `@Sort(array, field, direction?)`.
pub fn sort_builtin(array: &Value, field: &Value, direction: &Value) -> Value {
    let Some(items) = array.as_array() else {
        return array.clone();
    };
    let field = if field.is_nullish() {
        String::new()
    } else {
        to_js_string(field)
    };
    let descending = if direction.is_nullish() {
        false
    } else {
        to_js_string(direction) == "desc"
    };

    let compare = |left: &Value, right: &Value| -> Ordering {
        let left_value = if field.is_empty() {
            left.clone()
        } else {
            js::resolve_field(left, &field)
        };
        let right_value = if field.is_empty() {
            right.clone()
        } else {
            js::resolve_field(right, &field)
        };
        let ordering = if is_numeric_for_sort(&left_value) && is_numeric_for_sort(&right_value) {
            let difference = to_number(&left_value) - to_number(&right_value);
            if difference.is_nan() {
                Ordering::Equal
            } else if difference < 0.0 {
                Ordering::Less
            } else if difference > 0.0 {
                Ordering::Greater
            } else {
                Ordering::Equal
            }
        } else {
            locale_compare(&nullish_string(&left_value), &nullish_string(&right_value))
        };
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    };

    let sorted = if items.len() < 64 {
        v8_short_sort(items, &compare)
    } else {
        stable_merge_sort(items, &compare)
    };
    Value::array(sorted)
}

/// V8's `Array.prototype.sort` for fewer than 64 items: one run plus binary
/// insertion sort. Reproduced so mixed number/text sorting matches `react-lang`.
fn v8_short_sort(items: &[Value], compare: &dyn Fn(&Value, &Value) -> Ordering) -> Vec<Value> {
    let mut values = items.to_vec();
    let count = values.len();
    if count <= 1 {
        return values;
    }
    let descending = compare(&values[1], &values[0]) == Ordering::Less;
    let mut run = 2;
    while run < count {
        let ordering = compare(&values[run], &values[run - 1]);
        if if descending {
            ordering != Ordering::Less
        } else {
            ordering == Ordering::Less
        } {
            break;
        }
        run += 1;
    }
    if descending {
        values[..run].reverse();
    }
    for start in run..count {
        let pivot = values[start].clone();
        let mut left = 0;
        let mut right = start;
        while left < right {
            let middle = left + (right - left) / 2;
            if compare(&pivot, &values[middle]) == Ordering::Less {
                right = middle;
            } else {
                left = middle + 1;
            }
        }
        values.remove(start);
        values.insert(left, pivot);
    }
    values
}

/// Stable bottom-up merge sort that tolerates inconsistent comparators.
fn stable_merge_sort(items: &[Value], compare: &dyn Fn(&Value, &Value) -> Ordering) -> Vec<Value> {
    let count = items.len();
    let mut source = items.to_vec();
    let mut destination = items.to_vec();
    let mut width = 1;
    while width < count {
        let mut low = 0;
        while low < count {
            let middle = (low + width).min(count);
            let high = (low + 2 * width).min(count);
            let mut left = low;
            let mut right = middle;
            let mut output = low;
            while left < middle && right < high {
                if compare(&source[left], &source[right]) != Ordering::Greater {
                    destination[output] = source[left].clone();
                    left += 1;
                } else {
                    destination[output] = source[right].clone();
                    right += 1;
                }
                output += 1;
            }
            while left < middle {
                destination[output] = source[left].clone();
                left += 1;
                output += 1;
            }
            while right < high {
                destination[output] = source[right].clone();
                right += 1;
                output += 1;
            }
            low = high;
        }
        std::mem::swap(&mut source, &mut destination);
        width *= 2;
    }
    source
}

/// `@Filter(array, field, operator?, value?)`.
pub fn filter_builtin(array: &Value, field: &Value, operator: &Value, value: &Value) -> Value {
    let Some(items) = array.as_array() else {
        return Value::array(Vec::new());
    };
    let field = if field.is_nullish() {
        String::new()
    } else {
        to_js_string(field)
    };
    let operator = if operator.is_nullish() {
        "==".to_owned()
    } else {
        to_js_string(operator)
    };
    let kept = items
        .iter()
        .filter(|item| {
            let candidate = if field.is_empty() {
                (*item).clone()
            } else {
                js::resolve_field(item, &field)
            };
            match operator.as_str() {
                "==" => js::loose_equals(&candidate, value),
                "!=" => !js::loose_equals(&candidate, value),
                ">" => js::greater_than(&candidate, value),
                "<" => js::less_than(&candidate, value),
                ">=" => js::greater_equal(&candidate, value),
                "<=" => js::less_equal(&candidate, value),
                "contains" => nullish_string(&candidate).contains(&nullish_string(value)),
                _ => false,
            }
        })
        .cloned()
        .collect();
    Value::array(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(pairs: &[(&str, Value)]) -> IndexMap<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn strings(values: &[&str]) -> Value {
        Value::array(values.iter().map(|value| Value::string(*value)).collect())
    }

    #[test]
    fn count_and_first_and_last() {
        let array = strings(&["a", "b"]);
        assert_eq!(
            call_builtin("Count", &args(&[("array", array.clone())])),
            Some(Value::Number(2.0))
        );
        assert_eq!(
            call_builtin("First", &args(&[("array", array.clone())])),
            Some(Value::string("a"))
        );
        assert_eq!(
            call_builtin("Last", &args(&[("array", array)])),
            Some(Value::string("b"))
        );
    }

    #[test]
    fn numeric_builtins_coerce() {
        let values = Value::array(vec![
            Value::Number(1.0),
            Value::string("2"),
            Value::Bool(true),
        ]);
        assert_eq!(
            call_builtin("Sum", &args(&[("numbers", values.clone())])),
            Some(Value::Number(4.0))
        );
        assert_eq!(
            call_builtin("Avg", &args(&[("numbers", values)])),
            Some(Value::Number(4.0 / 3.0))
        );
    }

    #[test]
    fn sort_matches_the_locale_fixture() {
        let array = strings(&["b", "B", "a", "é", "Z"]);
        let sorted = sort_builtin(&array, &Value::string(""), &Value::Null);
        assert_eq!(
            sorted.to_json().to_json_string(),
            r#"["a","b","B","é","Z"]"#
        );
    }

    #[test]
    fn sort_compares_numeric_strings_numerically() {
        let array = strings(&["10", "9", "100"]);
        let sorted = sort_builtin(&array, &Value::string(""), &Value::Null);
        assert_eq!(sorted.to_json().to_json_string(), r#"["9","10","100"]"#);
    }

    #[test]
    fn sort_descending_on_a_field() {
        let rows = Value::array(vec![
            Value::object(indexmap::indexmap! {"n".to_owned() => Value::Number(1.0)}),
            Value::object(indexmap::indexmap! {"n".to_owned() => Value::Number(3.0)}),
            Value::object(indexmap::indexmap! {"n".to_owned() => Value::Number(2.0)}),
        ]);
        let sorted = sort_builtin(&rows, &Value::string("n"), &Value::string("desc"));
        assert_eq!(
            sorted.to_json().to_json_string(),
            r#"[{"n":3},{"n":2},{"n":1}]"#
        );
    }

    #[test]
    fn sort_leaves_a_non_array_unchanged() {
        let value = Value::string("x");
        assert_eq!(
            sort_builtin(&value, &Value::string(""), &Value::Null),
            value
        );
    }

    #[test]
    fn sort_places_null_field_values_first() {
        let rows = Value::array(vec![
            Value::object(indexmap::indexmap! {"k".to_owned() => Value::string("b")}),
            Value::object(indexmap::indexmap! {"k".to_owned() => Value::Null}),
            Value::object(indexmap::indexmap! {"k".to_owned() => Value::string("a")}),
        ]);
        let sorted = sort_builtin(&rows, &Value::string("k"), &Value::Null);
        assert_eq!(
            sorted.to_json().to_json_string(),
            r#"[{"k":null},{"k":"a"},{"k":"b"}]"#
        );
    }

    #[test]
    fn filter_by_operator_and_field() {
        let rows = Value::array(vec![
            Value::object(indexmap::indexmap! {
                "status".to_owned() => Value::string("open"),
                "n".to_owned() => Value::Number(2.0),
            }),
            Value::object(indexmap::indexmap! {
                "status".to_owned() => Value::string("closed"),
                "n".to_owned() => Value::Number(1.0),
            }),
        ]);
        let open = filter_builtin(
            &rows,
            &Value::string("status"),
            &Value::string("=="),
            &Value::string("open"),
        );
        assert_eq!(open.as_array().map(<[Value]>::len), Some(1));
        let high = filter_builtin(
            &rows,
            &Value::string("n"),
            &Value::string(">="),
            &Value::Number(2.0),
        );
        assert_eq!(high.as_array().map(<[Value]>::len), Some(1));

        let nan_rows = Value::array(vec![Value::object(indexmap::indexmap! {
            "n".to_owned() => Value::Number(f64::NAN),
        })]);
        let equal = filter_builtin(
            &nan_rows,
            &Value::string("n"),
            &Value::string("=="),
            &Value::Number(f64::NAN),
        );
        assert_eq!(equal.as_array().map(<[Value]>::len), Some(0));
        let unequal = filter_builtin(
            &nan_rows,
            &Value::string("n"),
            &Value::string("!="),
            &Value::Number(f64::NAN),
        );
        assert_eq!(unequal.as_array().map(<[Value]>::len), Some(1));
    }

    #[test]
    fn round_applies_elementwise() {
        let values = Value::array(vec![
            Value::Number(1.234),
            Value::array(vec![Value::Number(5.678)]),
        ]);
        let rounded = call_builtin(
            "Round",
            &args(&[("number", values), ("decimals", Value::Number(2.0))]),
        )
        .expect("round");
        assert_eq!(rounded.to_json().to_json_string(), "[1.23,[5.68]]");
    }

    #[test]
    fn builtin_lookup_distinguishes_steps() {
        assert!(is_builtin("Each"));
        assert!(is_step("Set"));
        assert!(!is_step("Count"));
        assert!(is_reserved_call("Query"));
        assert!(is_builtin_or_reserved_call("Mutation"));
    }
}
