//! Original Host public AI contract metadata projections only.
//! No action/caller/permission/workspace or execution authority.
use super::{MAX_MESSAGE, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};

const LOCAL: &str = "#/$defs/";
const SUMMARY: &str = "https://talyx.local/vocab/v2#/$defs/Summary";
const MAX_ACTIONS: usize = 4096;
const MAX_DEFS: usize = 16_384;
const MAX_STEPS: usize = 2_000_000;
const MAX_DEPTH: usize = 128;
const MAX_PATH: usize = 65_536;
type Object = Map<String, Value>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ToolBatch {
    definitions: Object,
    schemas: Vec<ActionSchema>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActionSchema {
    input: Value,
    output: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DetailQuery {
    definitions: Object,
    output: Value,
}

#[derive(Default)]
struct Budget {
    steps: usize,
    bytes: usize,
}
impl Budget {
    fn step(&mut self, depth: usize) -> Result<()> {
        self.steps += 1;
        if self.steps > MAX_STEPS || depth > MAX_DEPTH {
            return Err("AI contract projection traversal bound");
        }
        Ok(())
    }
    fn bytes(&mut self, n: usize) -> Result<()> {
        self.bytes = self
            .bytes
            .checked_add(n)
            .ok_or("AI contract projection size bound")?;
        if self.bytes as u64 > MAX_MESSAGE {
            return Err("AI contract projection size bound");
        }
        Ok(())
    }
}
fn object(v: &Value) -> Result<&Object> {
    v.as_object().ok_or("Unsupported AI contract schema object")
}
fn arrays<'a>(node: &'a Object, key: &str) -> Result<&'a [Value]> {
    match node.get(key) {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .map(Vec::as_slice)
            .ok_or("Unsupported AI contract schema array"),
    }
}
fn properties(node: &Object) -> Result<Option<&Object>> {
    node.get("properties").map(object).transpose()
}
fn merge(mut base: Object, overlay: Object) -> Object {
    // Map uses serde_json preserve_order; updating existing keys does not
    // move them. Python {**target, **node} uses precisely that ordering.
    for (k, v) in overlay {
        base.insert(k, v);
    }
    base
}
fn path_budget(path: &[String]) -> Result<()> {
    if path.iter().map(String::len).sum::<usize>() > MAX_PATH {
        return Err("AI contract path bound");
    }
    Ok(())
}
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Number(n) => {
            // Input has already gone through Python JSON numeric encoding.
            // A zero significand (including signed zero/zero exponent) is
            // false. Do not coerce large exact integers through f64.
            n.to_string()
                .split(['e', 'E'])
                .next()
                .unwrap_or("")
                .bytes()
                .any(|b| matches!(b, b'1'..=b'9'))
        }
    }
}

fn tool_schema(schema: &Value, definitions: &Object, budget: &mut Budget) -> Result<Value> {
    let mut body = object(schema)?.clone();
    let mut root_refs = HashSet::new();
    while let Some(reference) = body.shift_remove("$ref") {
        budget.step(root_refs.len())?;
        let r = reference
            .as_str()
            .ok_or("Unsupported root schema reference")?;
        if !root_refs.insert(r.to_owned()) {
            return Err("Cyclic root schema reference");
        }
        let key = r.strip_prefix(LOCAL).unwrap_or(r);
        let target = definitions
            .get(key)
            .ok_or("Missing root schema definition")?;
        body = merge(object(target)?.clone(), body);
    }
    if !body.contains_key("type") {
        body.insert("type".into(), json!("object"));
    }
    let mut used = BTreeSet::new();
    let body_value = Value::Object(body);
    let mut stack = vec![&body_value];
    while let Some(item) = stack.pop() {
        budget.step(0)?;
        match item {
            Value::Object(node) => {
                if let Some(name) = node
                    .get("$ref")
                    .and_then(Value::as_str)
                    .and_then(|v| v.strip_prefix(LOCAL))
                {
                    if used.insert(name.to_owned()) {
                        stack.push(
                            definitions
                                .get(name)
                                .ok_or("Missing tool schema definition")?,
                        );
                    }
                }
                stack.extend(node.values());
            }
            Value::Array(items) => stack.extend(items),
            _ => (),
        }
        if stack.len() > MAX_STEPS {
            return Err("AI tool schema traversal bound");
        }
    }
    let mut body = match body_value {
        Value::Object(o) => o,
        _ => unreachable!(),
    };
    if !used.is_empty() {
        let mut selected = Object::new();
        for key in used {
            selected.insert(key.clone(), definitions[&key].clone());
        }
        body.insert("$defs".into(), Value::Object(selected));
    }
    Ok(Value::Object(body))
}

fn summary_walk(
    schema: &Value,
    definitions: &Object,
    budget: &mut Budget,
    depth: usize,
    path: &mut Vec<String>,
    seen: &mut HashSet<String>,
    found: &mut BTreeSet<Vec<String>>,
) -> Result<()> {
    budget.step(depth)?;
    let Some(node) = schema.as_object() else {
        return Ok(());
    };
    if node.get("x-talyx-vocabulary").and_then(Value::as_str) == Some(SUMMARY) {
        path_budget(path)?;
        if !found.contains(path) {
            budget.bytes(
                serde_json::to_vec(path)
                    .map_err(|_| "AI summary path encoding")?
                    .len()
                    + 1,
            )?;
            found.insert(path.clone());
        }
        return Ok(());
    }
    if let Some(r) = node.get("$ref").and_then(Value::as_str) {
        if let Some(key) = r.strip_prefix(LOCAL) {
            if !seen.contains(r) {
                if let Some(target) = definitions.get(key).filter(|v| v.is_object()) {
                    seen.insert(r.to_owned());
                    summary_walk(target, definitions, budget, depth + 1, path, seen, found)?;
                    seen.remove(r);
                }
            }
        }
    }
    // Original Summary walks allOf before anyOf before oneOf.
    for key in ["allOf", "anyOf", "oneOf"] {
        for branch in arrays(node, key)? {
            summary_walk(branch, definitions, budget, depth + 1, path, seen, found)?;
        }
    }
    if let Some(props) = properties(node)? {
        for (key, child) in props {
            path.push(key.clone());
            path_budget(path)?;
            summary_walk(child, definitions, budget, depth + 1, path, seen, found)?;
            path.pop();
        }
    }
    for key in ["additionalProperties", "items"] {
        if let Some(child) = node.get(key).filter(|v| v.is_object()) {
            path.push("*".into());
            path_budget(path)?;
            summary_walk(child, definitions, budget, depth + 1, path, seen, found)?;
            path.pop();
        }
    }
    for child in arrays(node, "prefixItems")? {
        path.push("*".into());
        path_budget(path)?;
        summary_walk(child, definitions, budget, depth + 1, path, seen, found)?;
        path.pop();
    }
    Ok(())
}
fn summary_paths(
    schema: &Value,
    definitions: &Object,
    budget: &mut Budget,
) -> Result<Vec<Vec<String>>> {
    let mut found = BTreeSet::new();
    summary_walk(
        schema,
        definitions,
        budget,
        0,
        &mut Vec::new(),
        &mut HashSet::new(),
        &mut found,
    )?;
    // Actual Host public summaryPaths is sorted(set(generator)), not raw
    // generator duplicates. Unicode scalar lexicographic order matches.
    Ok(found.into_iter().collect())
}

struct Field {
    name: String,
    kinds: Vec<String>,
    unit: Value,
}
#[derive(Default)]
struct Fields {
    fields: Vec<Field>,
    index: HashMap<String, usize>,
}
impl Fields {
    fn record(
        &mut self,
        path: &str,
        kind: &Value,
        unit: Option<&Value>,
        budget: &mut Budget,
    ) -> Result<()> {
        let index = if let Some(i) = self.index.get(path) {
            *i
        } else {
            budget.bytes(path.len().checked_mul(6).ok_or("AI output bound")? + 64)?;
            let i = self.fields.len();
            self.index.insert(path.to_owned(), i);
            self.fields.push(Field {
                name: path.to_owned(),
                kinds: Vec::new(),
                unit: Value::Null,
            });
            i
        };
        let field = &mut self.fields[index];
        let kinds = if let Some(a) = kind.as_array() {
            a.as_slice()
        } else {
            std::slice::from_ref(kind)
        };
        for t in kinds {
            let t = t.as_str().ok_or("Unsupported AI output field type")?;
            if !field.kinds.iter().any(|v| v == t) {
                budget.bytes(t.len().checked_mul(6).ok_or("AI output bound")? + 1)?;
                field.kinds.push(t.to_owned());
            }
        }
        if let Some(unit) = unit.filter(|v| truthy(v)) {
            budget.bytes(
                serde_json::to_vec(unit)
                    .map_err(|_| "AI output unit encoding")?
                    .len(),
            )?;
            field.unit = unit.clone();
        }
        Ok(())
    }
}
fn output_walk(
    schema: &Value,
    definitions: &Object,
    budget: &mut Budget,
    depth: usize,
    level: usize,
    path: &str,
    seen: &mut HashSet<String>,
    found: &mut Fields,
) -> Result<()> {
    budget.step(level)?;
    if path.len() > MAX_PATH {
        return Err("AI output field path bound");
    }
    let node = object(schema)?;
    if let Some(r) = node.get("$ref").filter(|v| truthy(v)) {
        let r = r.as_str().ok_or("Unsupported AI output schema reference")?;
        if !seen.contains(r) {
            // As original, resolve the final segment only within the
            // provided static definitions; never network or file resolution.
            let (_, key) = r
                .rsplit_once('/')
                .ok_or("Unsupported AI output schema reference")?;
            let target = object(
                definitions
                    .get(key)
                    .ok_or("Missing AI output schema definition")?,
            )?;
            let siblings = node
                .iter()
                .filter(|(name, _)| name.as_str() != "$ref")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let merged = Value::Object(merge(target.clone(), siblings));
            seen.insert(r.to_owned());
            output_walk(
                &merged,
                definitions,
                budget,
                depth,
                level + 1,
                path,
                seen,
                found,
            )?;
            seen.remove(r);
            return Ok(());
        }
    }
    // Original output field ordering differs from Summary ordering.
    for key in ["anyOf", "oneOf", "allOf"] {
        for branch in arrays(node, key)? {
            output_walk(
                branch,
                definitions,
                budget,
                depth,
                level + 1,
                path,
                seen,
                found,
            )?;
        }
    }
    if !path.is_empty() {
        if let Some(kind) = node.get("type").filter(|v| truthy(v)) {
            found.record(path, kind, node.get("x-unit"), budget)?;
        }
    }
    if depth < 2 {
        if let Some(props) = properties(node)? {
            for (name, child) in props {
                let next = if path.is_empty() {
                    name.clone()
                } else {
                    format!("{path}.{name}")
                };
                output_walk(
                    child,
                    definitions,
                    budget,
                    depth + 1,
                    level + 1,
                    &next,
                    seen,
                    found,
                )?;
            }
        }
        if let Some(item) = node.get("items").filter(|v| v.is_object()) {
            output_walk(
                item,
                definitions,
                budget,
                depth,
                level + 1,
                &format!("{path}[]"),
                seen,
                found,
            )?;
        }
    }
    Ok(())
}
fn output_fields(schema: &Value, definitions: &Object, budget: &mut Budget) -> Result<Value> {
    let mut found = Fields::default();
    output_walk(
        schema,
        definitions,
        budget,
        0,
        0,
        "",
        &mut HashSet::new(),
        &mut found,
    )?;
    Ok(Value::Array(
        found
            .fields
            .into_iter()
            .map(|v| json!({"name":v.name,"type":v.kinds.join("|"),"unit":v.unit}))
            .collect(),
    ))
}

pub(crate) fn project(input: ToolBatch) -> Result<Value> {
    if input.schemas.len() > MAX_ACTIONS || input.definitions.len() > MAX_DEFS {
        return Err("AI contract inventory bound");
    }
    let mut budget = Budget::default();
    let mut result = Vec::new();
    let mut encoded = 2usize;
    for (index, action) in input.schemas.iter().enumerate() {
        let schema = tool_schema(&action.input, &input.definitions, &mut budget)?;
        let paths = summary_paths(&action.output, &input.definitions, &mut budget)?;
        let row = json!({"index":index,"input":schema,"summaryPaths":paths});
        encoded = encoded
            .checked_add(
                serde_json::to_vec(&row)
                    .map_err(|_| "AI tool projection encoding")?
                    .len()
                    + 1,
            )
            .ok_or("AI contract projection size bound")?;
        if encoded as u64 > MAX_MESSAGE {
            return Err("AI contract projection size bound");
        }
        result.push(row);
    }
    Ok(Value::Array(result))
}
pub(crate) fn detail(input: DetailQuery) -> Result<Value> {
    if input.definitions.len() > MAX_DEFS {
        return Err("AI contract inventory bound");
    }
    output_fields(&input.output, &input.definitions, &mut Budget::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tool_order_closure_and_root_cycle() {
        let defs = json!({"Z":{"type":"integer","minimum":123456789012345678901234567890u128},
                        "A":{"type":"object","properties":{"z":{"$ref":"#/$defs/Z"},"cycle":{"$ref":"#/$defs/A"}}},
                        "Unused":{"type":"null"}});
        let defs = defs.as_object().unwrap();
        let result = tool_schema(
            &json!({"$ref":"#/$defs/A","title":"中","type":"object"}),
            defs,
            &mut Budget::default(),
        )
        .unwrap();
        assert_eq!(
            result.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["type", "properties", "title", "$defs"]
        );
        assert_eq!(
            result["$defs"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["A", "Z"]
        );
        assert_eq!(
            result["$defs"]["Z"]["minimum"].to_string(),
            "123456789012345678901234567890"
        );
        let cyclic = json!({"A":{"$ref":"#/$defs/B"},"B":{"$ref":"#/$defs/A"}});
        assert!(
            tool_schema(
                &json!({"$ref":"#/$defs/A"}),
                cyclic.as_object().unwrap(),
                &mut Budget::default()
            )
            .is_err()
        );
        assert!(
            tool_schema(
                &json!({"properties":{"missing":{"$ref":"#/$defs/missing"}}}),
                defs,
                &mut Budget::default()
            )
            .is_err()
        );
    }
    #[test]
    fn summary_sorted_cycle_branch_and_wildcard() {
        let leaf = json!({"x-talyx-vocabulary":SUMMARY});
        let defs = json!({"A":{"properties":{"a":leaf.clone(),"recursive":{"$ref":"#/$defs/A"}}}});
        let schema = json!({"properties":{"direct":leaf.clone(),"bad":true,"map":{"additionalProperties":leaf.clone()},
            "tuple":{"prefixItems":[leaf.clone(),leaf.clone()]},"ref":{"$ref":"#/$defs/A","properties":{"sibling":leaf.clone()}}}});
        let paths =
            summary_paths(&schema, defs.as_object().unwrap(), &mut Budget::default()).unwrap();
        assert_eq!(
            json!(paths),
            json!([
                ["direct"],
                ["map", "*"],
                ["ref", "a"],
                ["ref", "sibling"],
                ["tuple", "*"]
            ])
        );
    }
    #[test]
    fn field_encounter_union_ref_merge_unit_depth() {
        let defs = json!({"Rate":{"type":"number","x-unit":"percent"}});
        let schema = json!({"properties":{"a":{"anyOf":[{"type":"string"},{"type":["number","string"],"x-unit":"first"}],"type":"integer","x-unit":"last"},
            "b":{"type":"object","properties":{"fee":{"$ref":"#/$defs/Rate","x-unit":"basis"},"ignored":{"type":"object","properties":{"deep":{"type":"string"}}}}},
            "c":{"type":"array","items":{"type":"number"}}}});
        let out =
            output_fields(&schema, defs.as_object().unwrap(), &mut Budget::default()).unwrap();
        assert_eq!(
            out,
            json!([{"name":"a","type":"string|number|integer","unit":"last"},
            {"name":"b","type":"object","unit":null},{"name":"b.fee","type":"number","unit":"basis"},
            {"name":"b.ignored","type":"object","unit":null},{"name":"c","type":"array","unit":null},
            {"name":"c[]","type":"number","unit":null}])
        );
    }
}
