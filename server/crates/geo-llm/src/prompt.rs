//! The prompt fragment: a syntax reminder, one line per requested component, then the rules.
//!
//! The output depends only on the requested names and the embedded contract. It is sorted, has
//! no timestamps and no request-specific text, so hosts can cache it as a prompt prefix.

use std::fmt::Write as _;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::Value;

use crate::{CONTRACT_JSON, CONTRACT_VERSION};

/// One component of the contract, as the contract file records it.
#[derive(Debug, Clone, Deserialize)]
pub struct Component {
    pub name: String,
    pub description: String,
    /// The props in positional order, as OpenUI Lang passes them. Empty in an older contract.
    #[serde(default)]
    pub args: Vec<String>,
    /// JSON Schema of the props object.
    pub props: Value,
}

#[derive(Debug, Deserialize)]
struct ContractFile {
    components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FragmentError {
    #[error("No components were requested. Pass names such as GeoMap,VectorLayer.")]
    Empty,
    #[error("Unknown component: {0}.")]
    Unknown(String),
}

/// Every component in the embedded contract, sorted by name.
pub fn contract() -> &'static [Component] {
    static CONTRACT: OnceLock<Vec<Component>> = OnceLock::new();
    CONTRACT.get_or_init(|| {
        let file: ContractFile =
            serde_json::from_str(CONTRACT_JSON).expect("the embedded contract parses");
        let mut components = file.components;
        components.sort_by(|a, b| a.name.cmp(&b.name));
        components
    })
}

/// The names of every component in the contract, sorted.
pub fn component_names() -> Vec<&'static str> {
    contract().iter().map(|c| c.name.as_str()).collect()
}

const SYNTAX: &str = "Syntax: OpenUI Lang. Call a component with positional arguments, \
for example root = GeoMap([0, 20], 3, \"light\", []). Refer to a child by its variable name.";

const RULES: &str = "Rules:\n\
- Data props take a dataset ID (ds_...) or a read-only SQL string over dataset IDs. \
Never write coordinates, geometry or raw rows.\n\
- Projected values come from registered projections. Never compute or estimate them, and \
show them as projected.\n\
- Layers and controls go inside GeoMap's children, and nowhere else.";

/// The fragment for the named components. Names are sorted and de-duplicated, so the order and
/// repetition of the input do not change the output.
pub fn fragment<S: AsRef<str>>(names: &[S]) -> Result<String, FragmentError> {
    let mut wanted: Vec<&str> = names
        .iter()
        .map(|n| n.as_ref().trim())
        .filter(|n| !n.is_empty())
        .collect();
    if wanted.is_empty() {
        return Err(FragmentError::Empty);
    }
    wanted.sort_unstable();
    wanted.dedup();

    let all = contract();
    let mut picked: Vec<&Component> = Vec::with_capacity(wanted.len());
    for name in &wanted {
        let c = all
            .binary_search_by(|c| c.name.as_str().cmp(*name))
            .map_err(|_| FragmentError::Unknown((*name).to_string()))?;
        picked.push(&all[c]);
    }

    let mut out = format!("Map components, contract {CONTRACT_VERSION}. {SYNTAX}\n");
    for c in picked {
        out.push_str(&component_line(c));
        out.push('\n');
    }
    out.push_str(RULES);
    out.push('\n');
    Ok(out)
}

/// `Name(prop: type, prop?: type): description`. `?` marks an optional prop.
fn component_line(c: &Component) -> String {
    let required: Vec<&str> = c
        .props
        .get("required")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let all: Vec<(&str, &Value)> = c
        .props
        .get("properties")
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.as_str(), v)).collect())
        .unwrap_or_default();
    // Positional order: the contract's `args`. Without it (an older contract), required props
    // come first in declaration order and the optional ones follow alphabetically.
    let mut props: Vec<(&str, &Value)> = required
        .iter()
        .filter_map(|r| all.iter().find(|(k, _)| k == r).copied())
        .collect();
    let mut optional: Vec<(&str, &Value)> = all
        .into_iter()
        .filter(|(k, _)| !required.contains(k))
        .collect();
    optional.sort_by(|a, b| a.0.cmp(b.0));
    props.extend(optional);
    if !c.args.is_empty() {
        let by_args: Vec<(&str, &Value)> = c
            .args
            .iter()
            .filter_map(|a| props.iter().find(|(k, _)| k == a).copied())
            .collect();
        if by_args.len() == props.len() {
            props = by_args;
        }
    }
    let args: Vec<String> = props
        .iter()
        .map(|(name, schema)| {
            let mark = if required.contains(name) { "" } else { "?" };
            format!("{name}{mark}: {}", type_text(schema, 0))
        })
        .collect();
    let mut line = String::new();
    let _ = write!(line, "- {}({}): {}", c.name, args.join(", "), c.description);
    line
}

/// A short type summary of a JSON Schema node. Nested objects are shown as `object` below the
/// first level, which keeps the fragment compact.
fn type_text(schema: &Value, depth: usize) -> String {
    if let Some(values) = schema.get("enum").and_then(Value::as_array) {
        let parts: Vec<String> = values.iter().map(literal).collect();
        return parts.join("|");
    }
    if let Some(v) = schema.get("const") {
        return literal(v);
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = schema.get(key).and_then(Value::as_array) {
            let mut parts: Vec<String> = Vec::new();
            for b in branches {
                let t = type_text(b, depth);
                if !parts.contains(&t) {
                    parts.push(t);
                }
            }
            return parts.join(" | ");
        }
    }
    match schema.get("type") {
        Some(Value::Array(types)) => types
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("|"),
        Some(Value::String(t)) if t == "array" => array_text(schema, depth),
        Some(Value::String(t)) if t == "object" => object_text(schema, depth),
        Some(Value::String(t)) => t.clone(),
        _ => "any".to_string(),
    }
}

fn array_text(schema: &Value, depth: usize) -> String {
    if let Some(items) = schema.get("prefixItems").and_then(Value::as_array) {
        let parts: Vec<String> = items.iter().map(|i| type_text(i, depth + 1)).collect();
        return format!("[{}]", parts.join(", "));
    }
    match schema.get("items") {
        Some(items @ Value::Object(_)) => format!("{}[]", type_text(items, depth + 1)),
        _ => "array".to_string(),
    }
}

fn object_text(schema: &Value, depth: usize) -> String {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else {
        return "object".to_string();
    };
    if depth > 0 {
        return "object".to_string();
    }
    let parts: Vec<String> = props
        .iter()
        .map(|(k, v)| format!("{k}?: {}", type_text(v, depth + 1)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

fn literal(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
