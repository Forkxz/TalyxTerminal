//! Read-only Host catalog boundary. Never runs module code or authorizes actions.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
const MAX_MESSAGE: u64 = 64 * 1024 * 1024;
const MAX_MODULES: usize = 4096;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Source {
    Official,
    Installed,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Discovery {
    official_root: PathBuf,
    installed_root: PathBuf,
}
#[derive(Serialize)]
struct Candidate {
    source: Source,
    directory: String,
}
fn present(path: &Path, directory: bool) -> Result<bool> {
    match fs::metadata(path) {
        Ok(m) => Ok(!directory || m.is_dir()),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(_) => Err("Configured module directory cannot be inspected"),
    }
}
fn discover(input: Discovery) -> Result<Value> {
    let mut result = Vec::new();
    for (source, root) in [
        (Source::Official, input.official_root),
        (Source::Installed, input.installed_root),
    ] {
        if !root.is_absolute() {
            return Err("Configured catalog roots must be absolute");
        }
        if !present(&root, false)? {
            continue;
        }
        let entries =
            fs::read_dir(&root).map_err(|_| "Configured catalog root cannot be enumerated")?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| "Configured catalog entry cannot be read")?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "Non-UTF8 catalog directory unsupported")?;
            if !name.starts_with('.')
                && present(&entry.path(), true)?
                && present(&entry.path().join("talyx.module.json"), false)?
            {
                names.push(name);
                if names.len() + result.len() > MAX_MODULES {
                    return Err("Catalog candidate limit exceeded");
                }
            }
        }
        names.sort();
        result.extend(
            names
                .into_iter()
                .map(|directory| Candidate { source, directory }),
        );
    }
    serde_json::to_value(result).map_err(|_| "Catalog discovery serialization")
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decode {
    text: String,
}
// serde_json's arbitrary_precision implementation uses a reserved map
// key internally. Never reinterpret an ordinary user JSON object as a
// synthetic Number: reject this exceptional key even when escaped.
fn reserved_number_key(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => {
                    i += 2;
                }
                b'"' => break,
                _ => i += 1,
            }
        }
        if i >= bytes.len() {
            return false;
        }
        let end = i + 1;
        i = end;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len()
            && bytes[i] == b':'
            && serde_json::from_str::<String>(&text[start..end])
                .is_ok_and(|v| v == "$serde_json::private::Number")
        {
            return true;
        }
    }
    false
}
fn decode(input: Decode) -> Value {
    if reserved_number_key(&input.text) {
        return json!({"parsed":false});
    }
    match serde_json::from_str::<Value>(&input.text) {
        Ok(value) => json!({"parsed":true,"value":value}),
        Err(_) => json!({"parsed":false}),
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Process {
    state: String,
    problem: Option<String>,
    pid: Option<i64>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Module {
    id: String,
    source: Source,
    enabled: bool,
    manifest: Value,
    contract: Value,
    digest: String,
    environment_problem: Option<String>,
    process: Option<Process>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Unreadable {
    id: String,
    name: String,
    source: Source,
    problem: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Inventory {
    modules: Vec<Module>,
    skipped: Vec<Unreadable>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Definitions {
    modules: Vec<Module>,
    platform_contract: Value,
    platform_locales: Value,
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or("Missing validated module catalog field")
}
fn verify_modules(modules: &[Module]) -> Result<()> {
    if modules.len() > MAX_MODULES {
        return Err("Catalog module limit exceeded");
    }
    let mut ids = HashSet::new();
    for module in modules {
        if module.id.is_empty()
            || module.id == "platform"
            || !ids.insert(&module.id)
            || string(&module.manifest, "id")? != module.id
            || string(&module.contract, "module")? != module.id
            || module.digest.is_empty()
        {
            return Err("Invalid validated catalog identity");
        }
        string(&module.manifest, "name")?;
        string(&module.manifest, "version")?;
        if module
            .manifest
            .get("description")
            .is_some_and(|v| !v.is_string())
        {
            return Err("Invalid validated catalog description");
        }
        if module.process.as_ref().is_some_and(|p| {
            !matches!(
                p.state.as_str(),
                "starting" | "ready" | "failed" | "stopped"
            )
        }) {
            return Err("Invalid original process state");
        }
    }
    Ok(())
}
fn state(m: &Module) -> Result<Value> {
    let process_state = m
        .process
        .as_ref()
        .map(|v| v.state.as_str())
        .unwrap_or("stopped");
    let problem = m
        .process
        .as_ref()
        .and_then(|p| p.problem.as_deref())
        .filter(|p| !p.is_empty())
        .or(m.environment_problem.as_deref());
    Ok(
        json!({"id":m.id,"name":string(&m.manifest,"name")?,"version":string(&m.manifest,"version")?,
        "description":m.manifest.get("description").and_then(Value::as_str).unwrap_or(""),
        "source":m.source,"enabled":m.enabled,"state":process_state,"problem":problem,
        "pid":m.process.as_ref().and_then(|p|p.pid)}),
    )
}
fn inventory(input: Inventory) -> Result<Value> {
    verify_modules(&input.modules)?;
    if input.skipped.len() + input.modules.len() > MAX_MODULES {
        return Err("Catalog inventory limit exceeded");
    }
    let mut result = input
        .modules
        .iter()
        .map(state)
        .collect::<Result<Vec<_>>>()?;
    for failed in input.skipped {
        result.push(json!({"id":failed.id,"name":failed.name,"source":failed.source,
            "problem":failed.problem,"state":"failed","enabled":true,"description":"","version":"","pid":null}));
    }
    Ok(Value::Array(result))
}
fn definitions(input: Definitions) -> Result<Value> {
    verify_modules(&input.modules)?;
    if !input.platform_contract.is_object() || !input.platform_locales.is_object() {
        return Err("Invalid original platform metadata");
    }
    let mut result = Vec::with_capacity(input.modules.len() + 1);
    for m in input.modules {
        let mut item = state(&m)?;
        let fields = item.as_object_mut().ok_or("Catalog state object")?;
        fields.insert(
            "assetBase".into(),
            Value::String(format!("/api/modules/{}/files/{}/", m.id, m.digest)),
        );
        fields.insert("digest".into(), Value::String(m.digest));
        fields.insert("manifest".into(), m.manifest);
        fields.insert("contract".into(), m.contract);
        result.push(item);
    }
    result.push(json!({"id":"platform","name":"TALYX","version":"0.5.0","description":"",
        "source":"official","enabled":true,"state":"ready","problem":null,"pid":null,"digest":"platform",
        "manifest":{"id":"platform","name":"TALYX","entries":{},"locales":input.platform_locales},
        "contract":input.platform_contract,"assetBase":"/api/platform/files/"}));
    Ok(Value::Array(result))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtensionModule {
    id: String,
    enabled: bool,
    provides: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Extensions {
    point: String,
    modules: Vec<ExtensionModule>,
}
fn implementations(input: Extensions) -> Result<Value> {
    if input.modules.len() > MAX_MODULES {
        return Err("Extension catalog limit exceeded");
    }
    let mut result = Vec::new();
    for m in input.modules {
        if !m.enabled {
            continue;
        }
        let provides = m
            .provides
            .as_object()
            .ok_or("Invalid validated extension declaration")?;
        let Some(entries) = provides.get(&input.point) else {
            continue;
        };
        for entry in entries
            .as_array()
            .ok_or("Invalid validated extension inventory")?
        {
            let descriptor = entry
                .get("descriptor")
                .filter(|v| v.is_object())
                .ok_or("Invalid validated extension descriptor")?;
            result.push(json!({"moduleId":m.id,"id":string(entry,"id")?,"descriptor":descriptor}));
        }
    }
    Ok(Value::Array(result))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    operation: String,
    payload: Value,
}
fn input<T: serde::de::DeserializeOwned>(v: Value) -> Result<T> {
    serde_json::from_value(v).map_err(|_| "Invalid bounded catalog operation schema")
}
fn evaluate(request: Request) -> Result<Value> {
    if request.version != 1 {
        return Err("Unsupported catalog protocol version");
    }
    match request.operation.as_str() {
        "discover" => discover(input(request.payload)?),
        "decode-json" => Ok(decode(input(request.payload)?)),
        "list" => inventory(input(request.payload)?),
        "definitions" => definitions(input(request.payload)?),
        "implementations" => implementations(input(request.payload)?),
        _ => Err("Unsupported catalog operation"),
    }
}
fn run() -> Result<()> {
    if std::env::args_os().len() != 1 {
        return Err("Catalog does not accept path or command arguments");
    }
    let mut raw = Vec::new();
    io::stdin()
        .take(MAX_MESSAGE + 1)
        .read_to_end(&mut raw)
        .map_err(|_| "Cannot read catalog request")?;
    if raw.is_empty() || raw.len() as u64 > MAX_MESSAGE {
        return Err("Catalog request bound exceeded");
    }
    if reserved_number_key(std::str::from_utf8(&raw).map_err(|_| "Invalid catalog UTF-8")?) {
        return Err("Reserved JSON number key unsupported");
    }
    let request = serde_json::from_slice::<Request>(&raw).map_err(|_| "Invalid catalog request")?;
    let result = evaluate(request)?;
    let output = serde_json::to_vec(
        &json!({"version":1,"requestSha256":format!("{:x}",Sha256::digest(&raw)),"result":result}),
    )
    .map_err(|_| "Catalog response encoding")?;
    if output.len() as u64 > MAX_MESSAGE {
        return Err("Catalog response bound exceeded");
    }
    io::stdout()
        .lock()
        .write_all(&output)
        .map_err(|_| "Catalog response write")
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("TALYX read-only catalog refused: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_preserves_order_integer_and_duplicate() {
        let result = decode(Decode {
            text: r#"{"z":1,"a":123456789012345678901234567890,"z":2}"#.into(),
        });
        let value = result.get("value").unwrap();
        assert_eq!(
            serde_json::to_string(value).unwrap(),
            r#"{"z":2,"a":123456789012345678901234567890}"#
        );
        assert_eq!(
            decode(Decode {
                text: "{bad".into()
            })["parsed"],
            false
        );
        assert_eq!(
            decode(Decode {
                text: r#"{"\u0024serde_json::private::Number":"123"}"#.into()
            })["parsed"],
            false
        );
    }
    #[test]
    fn rejects_unknown_request_and_invalid_identity() {
        assert!(
            evaluate(Request {
                version: 2,
                operation: "discover".into(),
                payload: json!({})
            })
            .is_err()
        );
        assert!(
            evaluate(Request {
                version: 1,
                operation: "not-a-catalog-op".into(),
                payload: json!({})
            })
            .is_err()
        );
        assert!(
            serde_json::from_value::<Request>(
                json!({"version":1,"operation":"list","payload":{},"path":"bad"})
            )
            .is_err()
        );
    }
}
