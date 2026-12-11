//! Key-order-preserving JSON values and objects.
//!
//! OpenUI maps positional arguments to schema properties by key order, so the
//! order of object keys is semantic. This module provides [`OrderedJson`], a
//! JSON tree backed by [`IndexMap`], with:
//!
//! - order-preserving deserialization that does not depend on
//!   `serde_json/preserve_order`,
//! - ECMAScript-compatible JSON number formatting (through `ryu-js`),
//! - lossless conversions to and from [`serde_json::Value`].

use std::fmt;

use indexmap::IndexMap;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A JSON object that remembers insertion order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OrderedObject(IndexMap<String, OrderedJson>);

impl OrderedObject {
    /// Creates an empty object.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty object with room for `capacity` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        Self(IndexMap::with_capacity(capacity))
    }

    /// Inserts `value` under `key`, keeping the original position when the key
    /// already exists.
    pub fn insert(&mut self, key: impl Into<String>, value: OrderedJson) -> Option<OrderedJson> {
        self.0.insert(key.into(), value)
    }

    /// Returns the value for `key`.
    pub fn get(&self, key: &str) -> Option<&OrderedJson> {
        self.0.get(key)
    }

    /// Returns a mutable value for `key`.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut OrderedJson> {
        self.0.get_mut(key)
    }

    /// Removes `key` and returns its value.
    pub fn remove(&mut self, key: &str) -> Option<OrderedJson> {
        self.0.shift_remove(key)
    }

    /// Returns `true` when `key` is present.
    pub fn contains_key(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` when the object has no entries.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Iterates entries in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &OrderedJson)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// Iterates keys in insertion order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Iterates values in insertion order.
    pub fn values(&self) -> impl Iterator<Item = &OrderedJson> {
        self.0.values()
    }

    /// Consumes the object, returning its map.
    pub fn into_inner(self) -> IndexMap<String, OrderedJson> {
        self.0
    }
}

impl From<IndexMap<String, OrderedJson>> for OrderedObject {
    fn from(map: IndexMap<String, OrderedJson>) -> Self {
        Self(map)
    }
}

impl FromIterator<(String, OrderedJson)> for OrderedObject {
    fn from_iter<T: IntoIterator<Item = (String, OrderedJson)>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl<'a> IntoIterator for &'a OrderedObject {
    type Item = (&'a String, &'a OrderedJson);
    type IntoIter = indexmap::map::Iter<'a, String, OrderedJson>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl IntoIterator for OrderedObject {
    type Item = (String, OrderedJson);
    type IntoIter = indexmap::map::IntoIter<String, OrderedJson>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// A JSON value that preserves object key order.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum OrderedJson {
    /// JSON `null`.
    #[default]
    Null,
    /// A boolean.
    Bool(bool),
    /// A number. JavaScript has one number type, so this is always `f64`.
    Number(f64),
    /// A string.
    String(String),
    /// An array.
    Array(Vec<OrderedJson>),
    /// An object in insertion order.
    Object(OrderedObject),
}

impl OrderedJson {
    /// Creates an object value from a map builder.
    pub fn object<I, K>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, OrderedJson)>,
        K: Into<String>,
    {
        let mut object = OrderedObject::new();
        for (key, value) in entries {
            object.insert(key, value);
        }
        Self::Object(object)
    }

    /// Returns the value as a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the value as a number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the value as a string slice.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the value as an array.
    pub fn as_array(&self) -> Option<&[OrderedJson]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    /// Returns the value as an object.
    pub fn as_object(&self) -> Option<&OrderedObject> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    /// Returns a mutable object, if this is one.
    pub fn as_object_mut(&mut self) -> Option<&mut OrderedObject> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    /// Returns an array element by index.
    pub fn get_index(&self, index: usize) -> Option<&OrderedJson> {
        self.as_array()?.get(index)
    }

    /// Returns an object field by name.
    pub fn get(&self, key: &str) -> Option<&OrderedJson> {
        self.as_object()?.get(key)
    }

    /// Returns `true` for `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// The name of the JSON type, matching JavaScript's `typeof` where useful.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "boolean",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
        }
    }

    /// Serializes the value to JSON text using ECMAScript number formatting.
    pub fn to_json_string(&self) -> String {
        let mut output = String::new();
        self.write_json(&mut output);
        output
    }

    /// Writes the value as JSON text using ECMAScript number formatting.
    pub fn write_json(&self, output: &mut String) {
        match self {
            Self::Null => output.push_str("null"),
            Self::Bool(true) => output.push_str("true"),
            Self::Bool(false) => output.push_str("false"),
            Self::Number(number) => write_number(*number, output),
            Self::String(string) => write_json_string(string, output),
            Self::Array(values) => {
                output.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    value.write_json(output);
                }
                output.push(']');
            }
            Self::Object(object) => {
                output.push('{');
                for (index, (key, value)) in object.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    write_json_string(key, output);
                    output.push(':');
                    value.write_json(output);
                }
                output.push('}');
            }
        }
    }

    /// Parses JSON text, preserving object key order.
    pub fn parse(input: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(input)
    }

    /// Converts the value into a [`serde_json::Value`].
    ///
    /// Object key order is lost when the `preserve_order` feature is off;
    /// keep using [`OrderedJson`] when order is semantic.
    pub fn to_serde_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Bool(value) => serde_json::Value::Bool(*value),
            Self::Number(value) => serde_json::Number::from_f64(*value)
                .map_or(serde_json::Value::Null, serde_json::Value::Number),
            Self::String(value) => serde_json::Value::String(value.clone()),
            Self::Array(values) => {
                serde_json::Value::Array(values.iter().map(Self::to_serde_json).collect())
            }
            Self::Object(object) => {
                let mut map = serde_json::Map::new();
                for (key, value) in object.iter() {
                    map.insert(key.to_owned(), value.to_serde_json());
                }
                serde_json::Value::Object(map)
            }
        }
    }

    /// Converts from a [`serde_json::Value`].
    ///
    /// Object key order is whatever the source value carries; parse JSON with
    /// [`OrderedJson::parse`] when order is semantic.
    pub fn from_serde_json(value: &serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(value) => Self::Bool(*value),
            serde_json::Value::Number(number) => Self::Number(number.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(value) => Self::String(value.clone()),
            serde_json::Value::Array(values) => {
                Self::Array(values.iter().map(Self::from_serde_json).collect())
            }
            serde_json::Value::Object(map) => {
                let mut object = OrderedObject::with_capacity(map.len());
                for (key, value) in map {
                    object.insert(key.clone(), Self::from_serde_json(value));
                }
                Self::Object(object)
            }
        }
    }
}

/// Writes a JSON string literal, escaped like `JSON.stringify`.
fn write_json_string(value: &str, output: &mut String) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000c}' => output.push_str("\\f"),
            character if (character as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(output, "\\u{:04x}", character as u32);
            }
            character => output.push(character),
        }
    }
    output.push('"');
}

/// Writes a number like JavaScript's `Number::toString`, with `NaN` and
/// infinities becoming `null` as `JSON.stringify` does.
fn write_number(number: f64, output: &mut String) {
    if !number.is_finite() {
        output.push_str("null");
        return;
    }
    let mut buffer = ryu_js::Buffer::new();
    output.push_str(buffer.format_finite(number));
}

impl fmt::Display for OrderedJson {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_json_string())
    }
}

impl From<()> for OrderedJson {
    fn from((): ()) -> Self {
        Self::Null
    }
}

impl From<bool> for OrderedJson {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<f64> for OrderedJson {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}

impl From<f32> for OrderedJson {
    fn from(value: f32) -> Self {
        Self::Number(f64::from(value))
    }
}

impl From<i64> for OrderedJson {
    fn from(value: i64) -> Self {
        Self::Number(value as f64)
    }
}

impl From<i32> for OrderedJson {
    fn from(value: i32) -> Self {
        Self::Number(f64::from(value))
    }
}

impl From<u32> for OrderedJson {
    fn from(value: u32) -> Self {
        Self::Number(f64::from(value))
    }
}

impl From<usize> for OrderedJson {
    fn from(value: usize) -> Self {
        Self::Number(value as f64)
    }
}

impl From<&str> for OrderedJson {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for OrderedJson {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&String> for OrderedJson {
    fn from(value: &String) -> Self {
        Self::String(value.clone())
    }
}

impl<T: Into<OrderedJson>> From<Option<T>> for OrderedJson {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Null, Into::into)
    }
}

impl<T: Into<OrderedJson>> From<Vec<T>> for OrderedJson {
    fn from(values: Vec<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

impl From<OrderedObject> for OrderedJson {
    fn from(value: OrderedObject) -> Self {
        Self::Object(value)
    }
}

impl From<serde_json::Value> for OrderedJson {
    fn from(value: serde_json::Value) -> Self {
        Self::from_serde_json(&value)
    }
}

impl From<OrderedJson> for serde_json::Value {
    fn from(value: OrderedJson) -> Self {
        value.to_serde_json()
    }
}

impl Serialize for OrderedJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Bool(value) => serializer.serialize_bool(*value),
            Self::Number(value) => serializer.serialize_f64(*value),
            Self::String(value) => serializer.serialize_str(value),
            Self::Array(values) => {
                let mut sequence = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    sequence.serialize_element(value)?;
                }
                sequence.end()
            }
            Self::Object(object) => {
                let mut map = serializer.serialize_map(Some(object.len()))?;
                for (key, value) in object.iter() {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for OrderedJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OrderedJsonVisitor;

        impl<'de> Visitor<'de> for OrderedJsonVisitor {
            type Value = OrderedJson;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("any JSON value")
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Null)
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(OrderedJson::Null)
            }

            fn visit_some<D: Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Self::Value, D::Error> {
                deserializer.deserialize_any(self)
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(OrderedJson::Bool(value))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(value as f64))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(value as f64))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
                Ok(OrderedJson::Number(value))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(OrderedJson::String(value.to_owned()))
            }

            fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(OrderedJson::String(value))
            }

            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<Self::Value, A::Error> {
                let mut values = Vec::with_capacity(sequence.size_hint().unwrap_or(0));
                while let Some(value) = sequence.next_element()? {
                    values.push(value);
                }
                Ok(OrderedJson::Array(values))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut object = OrderedObject::with_capacity(map.size_hint().unwrap_or(0));
                while let Some((key, value)) = map.next_entry::<String, OrderedJson>()? {
                    object.insert(key, value);
                }
                Ok(OrderedJson::Object(object))
            }
        }

        deserializer.deserialize_any(OrderedJsonVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_object_key_order_through_deserialization() {
        let value = OrderedJson::parse(r#"{"z":1,"a":2,"m":3}"#).expect("valid JSON");
        let object = value.as_object().expect("object");
        assert_eq!(object.keys().collect::<Vec<_>>(), ["z", "a", "m"]);
        assert_eq!(value.to_json_string(), r#"{"z":1,"a":2,"m":3}"#);
    }

    #[test]
    fn formats_numbers_like_javascript() {
        for (number, expected) in [
            (1.0, "1"),
            (-0.0, "0"),
            (0.1, "0.1"),
            (1.5, "1.5"),
            (1e21, "1e+21"),
            (1e-7, "1e-7"),
            (100000000000000000000.0, "100000000000000000000"),
        ] {
            assert_eq!(OrderedJson::Number(number).to_json_string(), expected);
        }
    }

    #[test]
    fn escapes_strings_like_json_stringify() {
        let value = OrderedJson::String("a\"b\\c\n\t\u{1}".to_owned());
        assert_eq!(value.to_json_string(), r#""a\"b\\c\n\t\u0001""#);
    }

    #[test]
    fn json_serialization_roundtrips() {
        let text = r#"{"a":[1,true,null,"x"],"b":{"c":2.5}}"#;
        let value = OrderedJson::parse(text).expect("valid JSON");
        let json = serde_json::to_string(&value).expect("serialize");
        let back: OrderedJson = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(value, back);
    }

    #[test]
    fn object_equality_ignores_key_order() {
        let first = OrderedJson::parse(r#"{"a":1,"b":2}"#).expect("valid JSON");
        let second = OrderedJson::parse(r#"{"b":2,"a":1}"#).expect("valid JSON");
        assert_eq!(first, second);
    }

    #[test]
    fn converts_to_and_from_serde_json() {
        let value = OrderedJson::parse(r#"{"a":[1,"x",null]}"#).expect("valid JSON");
        let json = value.to_serde_json();
        assert_eq!(json["a"][1], serde_json::json!("x"));
        let back = OrderedJson::from_serde_json(&json);
        assert_eq!(value, back);
    }

    #[test]
    fn non_finite_numbers_serialize_as_null() {
        assert_eq!(OrderedJson::Number(f64::NAN).to_json_string(), "null");
        assert_eq!(OrderedJson::Number(f64::INFINITY).to_json_string(), "null");
    }
}
