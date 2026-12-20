use std::path::PathBuf;

use geo_llm::tools::{Format, SPATIAL_JOIN, render, render_one, spatial_join_parameters, specs};
use serde_json::{Value, json};

/// The subset of JSON Schema the fixture uses: const, enum, type, required, properties,
/// additionalProperties (boolean), items, pattern, minLength. Any other keyword is an error, so
/// the fixture cannot quietly outgrow the checker.
fn validate(schema: &Value, value: &Value, at: &str, errors: &mut Vec<String>) {
    let obj = schema.as_object().expect("schema node is an object");
    for key in obj.keys() {
        let known = [
            "$schema",
            "title",
            "description",
            "const",
            "enum",
            "type",
            "required",
            "properties",
            "additionalProperties",
            "items",
            "pattern",
            "minLength",
        ];
        assert!(
            known.contains(&key.as_str()),
            "unsupported keyword {key} at {at}"
        );
    }
    if let Some(c) = obj.get("const")
        && c != value
    {
        errors.push(format!("{at}: expected {c}"));
    }
    if let Some(e) = obj.get("enum").and_then(Value::as_array)
        && !e.contains(value)
    {
        errors.push(format!("{at}: {value} is not in the enum"));
    }
    if let Some(t) = obj.get("type").and_then(Value::as_str) {
        let ok = match t {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            other => panic!("unsupported type {other}"),
        };
        if !ok {
            errors.push(format!("{at}: expected {t}"));
            return;
        }
    }
    if let (Some(p), Some(s)) = (obj.get("pattern").and_then(Value::as_str), value.as_str())
        && !regex::Regex::new(p).unwrap().is_match(s)
    {
        errors.push(format!("{at}: {s:?} does not match {p}"));
    }
    if let (Some(min), Some(s)) = (obj.get("minLength").and_then(Value::as_u64), value.as_str())
        && (s.chars().count() as u64) < min
    {
        errors.push(format!("{at}: shorter than {min}"));
    }
    if let Some(v) = value.as_object() {
        for r in obj
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let r = r.as_str().unwrap();
            if !v.contains_key(r) {
                errors.push(format!("{at}: missing {r}"));
            }
        }
        let props = obj.get("properties").and_then(Value::as_object);
        for (k, sub) in v {
            match props.and_then(|p| p.get(k)) {
                Some(s) => validate(s, sub, &format!("{at}.{k}"), errors),
                None if obj.get("additionalProperties") == Some(&json!(false)) => {
                    errors.push(format!("{at}: unexpected {k}"));
                }
                None => {}
            }
        }
    }
    if let (Some(items), Some(arr)) = (obj.get("items"), value.as_array()) {
        for (i, v) in arr.iter().enumerate() {
            validate(items, v, &format!("{at}[{i}]"), errors);
        }
    }
}

fn fixture() -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/llm/openai-function-tool.schema.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn openai_tools_validate_against_the_function_calling_fixture() {
    let schema = fixture();
    let tools = render(Format::OpenAi);
    let list = tools.as_array().unwrap();
    assert_eq!(list.len(), 7);
    for (i, tool) in list.iter().enumerate() {
        let mut errors = Vec::new();
        validate(&schema, tool, &format!("tools[{i}]"), &mut errors);
        assert!(errors.is_empty(), "{errors:?}");
    }
}

#[test]
fn every_required_parameter_is_declared() {
    for spec in specs() {
        let params = spec.parameters.as_object().unwrap();
        let props = params["properties"].as_object().unwrap();
        for r in params
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            assert!(
                props.contains_key(r.as_str().unwrap()),
                "{} requires undeclared {r}",
                spec.name
            );
        }
    }
}

#[test]
fn tools_are_sorted_and_stable() {
    let names: Vec<&str> = specs().iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        [
            "describe_dataset",
            "list_datasets",
            "match_geography",
            "raster_stats",
            "reaggregate",
            "register_projection",
            "run_sql",
            "spatial_join"
        ]
    );
    assert_eq!(render(Format::Mcp), render(Format::Mcp));
}

#[test]
fn each_format_has_its_own_envelope() {
    let spec = specs().into_iter().find(|s| s.name == "run_sql").unwrap();
    let openai = render_one(Format::OpenAi, &spec);
    assert_eq!(openai["type"], "function");
    assert_eq!(openai["function"]["name"], "run_sql");
    assert!(openai["function"]["parameters"]["properties"]["sql"].is_object());

    let anthropic = render_one(Format::Anthropic, &spec);
    assert_eq!(anthropic["name"], "run_sql");
    assert!(anthropic["input_schema"]["properties"]["sql"].is_object());
    assert!(anthropic.get("type").is_none());

    let mcp = render_one(Format::Mcp, &spec);
    assert_eq!(mcp["inputSchema"], anthropic["input_schema"]);
    assert_eq!(mcp["description"], anthropic["description"]);
}

#[test]
fn format_names_parse_and_unknown_names_do_not() {
    assert_eq!(Format::parse("openai"), Some(Format::OpenAi));
    assert_eq!(Format::parse("anthropic"), Some(Format::Anthropic));
    assert_eq!(Format::parse("mcp"), Some(Format::Mcp));
    assert_eq!(Format::parse("gemini"), None);
    assert_eq!(Format::parse("OpenAI"), None);
}

#[test]
fn the_checker_rejects_a_bad_tool() {
    let mut bad = render_one(Format::OpenAi, &specs()[0]);
    bad["function"]["name"] = json!("bad name!");
    let mut errors = Vec::new();
    validate(&fixture(), &bad, "tool", &mut errors);
    assert!(
        errors.iter().any(|e| e.contains("does not match")),
        "{errors:?}"
    );
}

#[test]
fn spatial_join_takes_ids_only() {
    let p = spatial_join_parameters();
    let mut keys: Vec<&String> = p["properties"].as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, vec!["aggregates", "points", "target"]);
    assert_eq!(p["required"], json!(["points", "target"]));
    assert_eq!(p["properties"]["points"]["type"], "string");
    assert_eq!(p["properties"]["target"]["type"], "string");
    let spec = specs()
        .into_iter()
        .find(|s| s.name == SPATIAL_JOIN)
        .unwrap();
    assert_eq!(spec.parameters, p);
}
