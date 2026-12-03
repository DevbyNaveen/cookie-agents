//! Small, safe repairs to a tool call before anything decides on it.
//!
//! Models, the cheaper ones most of all, send a list as text, a number in
//! quotes, or a tool's name with the wrong case. Each repair is made only when
//! the tool's own schema says what was meant and the result fits it; nothing is
//! guessed, no argument is made up, and the policy judges the repaired call.

use serde_json::{Map, Value};

/// The tool a name surely means: itself, or the only one that is the same but for case, `-` and `_`.
pub(crate) fn name<'a>(called: &str, tools: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
    if let Some(exact) = tools.clone().find(|t| *t == called) {
        return Some(exact);
    }
    let plain = |s: &str| s.trim().to_ascii_lowercase().replace('-', "_");
    let want = plain(called);
    let mut like = tools.filter(|t| plain(t) == want);
    match (like.next(), like.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

fn allows(schema: &Value, kind: &str) -> bool {
    match &schema["type"] {
        Value::String(t) => t == kind,
        Value::Array(list) => list.iter().any(|t| t == kind),
        _ => false,
    }
}

/// `args` with each value put in the type its schema asks for, where that is certain.
pub(crate) fn args(schema: &Value, args: &Value) -> Value {
    // The whole object sent as text.
    if let (Value::String(text), true) = (args, allows(schema, "object")) {
        if let Ok(inner @ Value::Object(_)) = serde_json::from_str::<Value>(text.trim()) {
            return self::args(schema, &inner);
        }
    }
    value(schema, args)
}

fn value(schema: &Value, v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let props = &schema["properties"];
            let fixed: Map<String, Value> = map.iter().map(|(k, v)| (k.clone(), if props[k].is_object() { value(&props[k], v) } else { v.clone() })).collect();
            Value::Object(fixed)
        }
        Value::Array(list) if schema["items"].is_object() => Value::Array(list.iter().map(|v| value(&schema["items"], v)).collect()),
        // A string where text is fine is what was meant, whatever it looks like.
        Value::String(_) if allows(schema, "string") || schema["type"].is_null() => v.clone(),
        Value::String(text) => {
            let t = text.trim();
            if allows(schema, "array") || allows(schema, "object") {
                if let Ok(inner) = serde_json::from_str::<Value>(t) {
                    if (inner.is_array() && allows(schema, "array")) || (inner.is_object() && allows(schema, "object")) {
                        return value(schema, &inner);
                    }
                }
            }
            if allows(schema, "boolean") {
                match t.to_ascii_lowercase().as_str() {
                    "true" => return Value::Bool(true),
                    "false" => return Value::Bool(false),
                    _ => {}
                }
            }
            if allows(schema, "integer") || allows(schema, "number") {
                if let Ok(n) = t.parse::<i64>() {
                    return n.into();
                }
                if let (true, Ok(n)) = (allows(schema, "number"), t.parse::<f64>()) {
                    if n.is_finite() {
                        return n.into();
                    }
                }
            }
            v.clone()
        }
        // One thing where a list of them is asked for.
        Value::Number(_) | Value::Bool(_) if allows(schema, "array") && schema["items"].is_object() => Value::Array(vec![v.clone()]),
        _ => v.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_value_is_put_in_its_schemas_type_only_when_that_is_certain() {
        let schema = json!({"type": "object", "properties": {
            "keys": {"type": "array", "items": {"type": "string"}}, "wait": {"type": "integer"}, "all": {"type": "boolean"},
            "text": {"type": "string"}, "edits": {"type": "array", "items": {"type": "object", "properties": {"n": {"type": "integer"}}}}
        }});
        assert_eq!(args(&schema, &json!({"keys": "[\"C-c\"]", "wait": "20", "all": "true", "edits": "[{\"n\": \"3\"}]"})), json!({"keys": ["C-c"], "wait": 20, "all": true, "edits": [{"n": 3}]}));
        let same = json!({"text": "[1, 2]", "wait": "soon", "keys": "C-c", "other": "1"});
        assert_eq!(args(&schema, &same), same, "text stays text, and what isn't certain stays as it came");
        assert_eq!(args(&schema, &json!("{\"wait\": 3}")), json!({"wait": 3}));
    }

    #[test]
    fn a_name_is_mended_only_when_one_tool_fits() {
        let tools = ["read_file", "Read-File2", "send"];
        assert_eq!(name("Read_File", tools.into_iter()), Some("read_file"));
        assert_eq!(name("send", tools.into_iter()), Some("send"));
        assert_eq!(name("shell", tools.into_iter()), None);
        assert_eq!(name("A", ["a", "a_", "A-"].into_iter()), Some("a"));
        assert_eq!(name("x_y", ["X-Y", "x-Y"].into_iter()), None, "two fit: neither is meant for sure");
    }
}
