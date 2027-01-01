//! Read-only Host catalog boundary. Never runs module code or authorizes actions.
mod ai_projection;
mod package_version;
mod ready;
mod zip_plan;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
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
// Host dependency planner. Inputs preserve the original insertion order for
// missing required diagnostics; traversal uses sorted edges irrespective of
// optional/enabled status, exactly as the original reachable-cycle check.
const MAX_GRAPH_EDGES: usize = 65_536;
const MAX_GRAPH_DEPTH: usize = 512;
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dependency {
    id: String,
    optional: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphModule {
    id: String,
    enabled: bool,
    requires: Vec<Dependency>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DependencyCheck {
    module_id: String,
    requires: Vec<Dependency>,
    require_enabled: bool,
    modules: Vec<GraphModule>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DependentsQuery {
    module_id: String,
    modules: Vec<GraphModule>,
}
fn validate_requires(requires: &[Dependency], total: &mut usize) -> Result<()> {
    *total = total
        .checked_add(requires.len())
        .ok_or("Catalog dependency edge bound")?;
    if *total > MAX_GRAPH_EDGES {
        return Err("Catalog dependency edge bound");
    }
    let mut names = HashSet::new();
    if requires.iter().any(|d| !names.insert(&d.id)) {
        return Err("Duplicate dependency name in ordered facts");
    }
    Ok(())
}
fn validate_graph(modules: &[GraphModule], proposed: &[Dependency]) -> Result<()> {
    if modules.len() > MAX_MODULES {
        return Err("Catalog dependency module bound");
    }
    let mut ids = HashSet::new();
    let mut total = 0;
    for item in modules {
        if item.id.is_empty() || !ids.insert(&item.id) {
            return Err("Duplicate or invalid dependency module identity");
        }
        validate_requires(&item.requires, &mut total)?;
    }
    validate_requires(proposed, &mut total)
}
fn sorted_edges(deps: &[Dependency]) -> Vec<String> {
    let mut res: Vec<String> = deps.iter().map(|d| d.id.clone()).collect();
    res.sort();
    res
}
fn first_cycle(graph: &HashMap<String, Vec<String>>, start: &str) -> Result<Option<String>> {
    // Iterative equivalent of the Python recursive DFS; explicit conservative
    // resource bounds fail closed on excessively deep graphs.
    let mut visiting = HashSet::from([start.to_owned()]);
    let mut visited = HashSet::new();
    let mut stack = vec![(start.to_owned(), 0usize)];
    while let Some((node, next)) = stack.last_mut() {
        let edges = graph.get(node).ok_or("Dependency traversal node missing")?;
        if *next == edges.len() {
            let (done, _) = stack.pop().ok_or("Dependency traversal stack missing")?;
            visiting.remove(&done);
            visited.insert(done);
            continue;
        }
        let dep = edges[*next].clone();
        *next += 1;
        if dep == *node || visiting.contains(&dep) {
            return Ok(Some(dep));
        }
        if graph.contains_key(&dep) && !visited.contains(&dep) {
            if stack.len() >= MAX_GRAPH_DEPTH {
                return Err("Catalog dependency depth bound");
            }
            visiting.insert(dep.clone());
            stack.push((dep, 0));
        }
    }
    Ok(None)
}
fn check_dependencies(input: DependencyCheck) -> Result<Value> {
    validate_graph(&input.modules, &input.requires)?;
    if input.module_id.is_empty() {
        return Err("Invalid proposed dependency module identity");
    }
    if input.require_enabled {
        let enabled: HashMap<&str, bool> = input
            .modules
            .iter()
            .map(|m| (m.id.as_str(), m.enabled))
            .collect();
        let missing: Vec<&str> = input
            .requires
            .iter()
            .filter(|dep| !dep.optional && !enabled.get(dep.id.as_str()).copied().unwrap_or(false))
            .map(|dep| dep.id.as_str())
            .collect();
        if !missing.is_empty() {
            return Ok(json!({"kind":"missing","ids":missing}));
        }
    }
    let mut graph: HashMap<String, Vec<String>> = input
        .modules
        .iter()
        .map(|m| (m.id.clone(), sorted_edges(&m.requires)))
        .collect();
    // Replace the candidate module's edges with the proposed declaration;
    // it may not yet exist (install), or may be disabled (upgrade/reload).
    graph.insert(input.module_id.clone(), sorted_edges(&input.requires));
    match first_cycle(&graph, &input.module_id)? {
        Some(dep) => Ok(json!({"kind":"cycle","dep":dep})),
        None => Ok(json!({"kind":"ok"})),
    }
}
fn dependents(input: DependentsQuery) -> Result<Value> {
    validate_graph(&input.modules, &[])?;
    let mut result: Vec<String> = input
        .modules
        .into_iter()
        .filter(|m| {
            m.enabled
                && m.id != input.module_id
                && m.requires
                    .iter()
                    .any(|d| d.id == input.module_id && !d.optional)
        })
        .map(|m| m.id)
        .collect();
    result.sort();
    serde_json::to_value(result).map_err(|_| "Dependency inventory encoding")
}

// The only accepted manifest schema is the actual repository v5 schema
// compiled into this executable. No request-supplied schema, resolver URL
// or filesystem path. HTTP/file retrieval features are disabled.
const MANIFEST_SCHEMA: &str = include_str!("../../../contracts/manifest_v5.schema.json");
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ManifestValidation {
    schema_sha256: String,
    manifest: Value,
}
fn manifest_validation(input: ManifestValidation) -> Result<Value> {
    let schema_hash = format!("{:x}", Sha256::digest(MANIFEST_SCHEMA.as_bytes()));
    if schema_hash != input.schema_sha256 {
        return Err("Exact repository manifest v5 schema SHA256 differs");
    }
    let schema: Value = serde_json::from_str(MANIFEST_SCHEMA)
        .map_err(|_| "Cannot parse embedded manifest v5 schema")?;
    let validator = jsonschema::draft202012::new(&schema)
        .map_err(|_| "Cannot compile embedded manifest v5 Draft 2020-12 schema")?;
    // No partial hand-coded schema or caller-supplied references. A false
    // response is final refusal; original Python can explain diagnostics.
    Ok(json!({"schemaSha256":schema_hash,"valid":validator.is_valid(&input.manifest)}))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContractIdentity {
    module_id: String,
    contract: Value,
}
fn contract_identity(input: ContractIdentity) -> Value {
    // Mirrors the complete identity checks Catalog.load presently does
    // on public/contract.json. This is NOT a nonexistent contract schema.
    let kind = if !input.contract.is_object() {
        "not-object"
    } else if input.contract.get("module").and_then(Value::as_str) != Some(input.module_id.as_str())
    {
        "module-mismatch"
    } else {
        "ok"
    };
    json!({"kind":kind})
}
// Pure route selection only: no caller authorization, effects, endpoints,
// worker process state or invocation data enter this plan.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RouteKind {
    Call,
    Sub,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RouteDeclarations {
    owner: String,
    actions: Vec<String>,
    streams: Vec<String>,
    events: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RouteQuery {
    capability: String,
    kind: RouteKind,
    declarations: Option<RouteDeclarations>,
}
fn route_selection(input: RouteQuery) -> Result<Value> {
    let (owner, name) = input
        .capability
        .split_once('.')
        .unwrap_or((&input.capability, ""));
    if let Some(declared) = &input.declarations {
        if declared.owner != owner {
            return Err("Mismatched route declaration owner");
        }
        for names in [&declared.actions, &declared.streams, &declared.events] {
            if names.len() > 65_536 || names.iter().collect::<HashSet<_>>().len() != names.len() {
                return Err("Invalid route declaration inventory");
            }
        }
    }
    let call = matches!(input.kind, RouteKind::Call);
    // Platform namespace always precedes extension interpretation.
    let plan = if owner == "platform" {
        let declared = input.declarations.ok_or("Missing platform declarations")?;
        if !call && declared.events.iter().any(|v| v == name) {
            "platform-event"
        } else if call && declared.actions.iter().any(|v| v == name) {
            "platform-call"
        } else if !call && declared.streams.iter().any(|v| v == name) {
            "platform-stream"
        } else {
            "platform-missing"
        }
    } else if name.contains(':') {
        // Original split(':', 2) retains further colons in the rest.
        // A malformed one-colon name cannot yield an invocation.
        if name.splitn(3, ':').count() != 3 {
            return Err("Malformed extension capability");
        }
        "implementation"
    } else if let Some(declared) = input.declarations {
        if call {
            if declared.actions.iter().any(|v| v == name) {
                "module-call"
            } else {
                "missing-action"
            }
        } else if declared.events.iter().any(|v| v == name) {
            "module-event"
        } else if declared.streams.iter().any(|v| v == name) {
            "module-stream"
        } else {
            "missing-stream"
        }
    } else {
        "missing-module"
    };
    Ok(json!({"kind":plan}))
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
        "check-dependencies" => check_dependencies(input(request.payload)?),
        "dependents" => dependents(input(request.payload)?),
        "validate-manifest-v5" => manifest_validation(input(request.payload)?),
        "contract-identity" => Ok(contract_identity(input(request.payload)?)),
        "route-selection" => route_selection(input(request.payload)?),
        "ai-tool-projection" => ai_projection::project(input(request.payload)?),
        "ai-output-fields" => ai_projection::detail(input(request.payload)?),
        "zip-member" => Ok(zip_plan::member(input(request.payload)?)),
        "zip-scan" => zip_plan::scan(input(request.payload)?),
        "check-ready" => Ok(ready::check(input(request.payload)?)),
        "compare-package-versions" => Ok(package_version::compare(input(request.payload)?)),
        _ => Err("Unsupported catalog operation"),
    }
}
fn evaluate_raw(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.is_empty() || raw.len() as u64 > MAX_MESSAGE {
        return Err("Catalog request bound exceeded");
    }
    if reserved_number_key(std::str::from_utf8(raw).map_err(|_| "Invalid catalog UTF-8")?) {
        return Err("Reserved JSON number key unsupported");
    }
    let request = serde_json::from_slice::<Request>(raw).map_err(|_| "Invalid catalog request")?;
    let result = evaluate(request)?;
    let output = serde_json::to_vec(
        &json!({"version":1,"requestSha256":format!("{:x}",Sha256::digest(raw)),"result":result}),
    )
    .map_err(|_| "Catalog response encoding")?;
    if output.is_empty() || output.len() as u64 > MAX_MESSAGE {
        return Err("Catalog response bound exceeded");
    }
    Ok(output)
}
// One-shot preserves exit-on-rejection. Private server returns a digest-
// bound generic operation rejection, but corruption is terminal.
fn private_frames(mut input: impl Read, mut output: impl Write) -> Result<()> {
    let mut sequence = 1u64;
    loop {
        let mut header = [0u8; 12];
        // Clean EOF at frame boundary, partial EOF is not a message.
        let first = loop {
            match input.read(&mut header[..1]) {
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err("Private catalog header read"),
            }
        };
        if first == 0 {
            return Ok(());
        }
        input
            .read_exact(&mut header[1..])
            .map_err(|_| "Truncated private catalog header")?;
        let received = u64::from_be_bytes(header[..8].try_into().unwrap());
        let size = u32::from_be_bytes(header[8..].try_into().unwrap()) as u64;
        if received != sequence || size == 0 || size > MAX_MESSAGE {
            return Err("Invalid private catalog sequence or bound");
        }
        let mut raw = vec![0u8; size as usize];
        input
            .read_exact(&mut raw)
            .map_err(|_| "Truncated private catalog body")?;
        let response = match evaluate_raw(&raw) {
            Ok(reply) => reply,
            Err(_) => serde_json::to_vec(&json!({"version":1,"requestSha256":format!("{:x}",Sha256::digest(&raw)),"rejected":true}))
                .map_err(|_| "Private catalog rejection encoding")?,
        };
        let len = u32::try_from(response.len()).map_err(|_| "Private catalog response bound")?;
        if len == 0 || u64::from(len) > MAX_MESSAGE {
            return Err("Private catalog response bound");
        }
        output
            .write_all(&sequence.to_be_bytes())
            .and_then(|_| output.write_all(&len.to_be_bytes()))
            .and_then(|_| output.write_all(&response))
            .and_then(|_| output.flush())
            .map_err(|_| "Private catalog response write")?;
        sequence = sequence
            .checked_add(1)
            .ok_or("Private catalog sequence exhausted")?;
    }
}
#[cfg(target_os = "linux")]
fn private_parent(parent: i32) -> Result<()> {
    if parent <= 1 {
        return Err("Invalid private catalog parent");
    }
    // Kernel SIGKILL when actual creating parent disappears, even if busy.
    // Check exact PPID on both sides of prctl to close setup race.
    // SAFETY: getppid/prctl take only scalar arguments.
    unsafe {
        if libc::getppid() != parent
            || libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
            ) != 0
            || libc::getppid() != parent
        {
            return Err("Private catalog parent identity unavailable");
        }
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn private_parent(_parent: i32) -> Result<()> {
    Err("Private catalog transport requires Linux")
}
fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    match args.len() {
        1 => {
            let mut raw = Vec::new();
            io::stdin()
                .take(MAX_MESSAGE + 1)
                .read_to_end(&mut raw)
                .map_err(|_| "Cannot read catalog request")?;
            let response = evaluate_raw(&raw)?;
            io::stdout()
                .lock()
                .write_all(&response)
                .map_err(|_| "Catalog response write")
        }
        3 if args[1] == "--serve-private" => {
            let parent = args[2]
                .to_str()
                .ok_or("Invalid private catalog parent")?
                .parse::<i32>()
                .map_err(|_| "Invalid private catalog parent")?;
            private_parent(parent)?;
            private_frames(io::stdin().lock(), io::stdout().lock())
        }
        _ => Err("Catalog does not accept path or command arguments"),
    }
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
    fn dep(id: &str, optional: bool) -> Dependency {
        Dependency {
            id: id.into(),
            optional,
        }
    }
    fn node(id: &str, enabled: bool, requires: Vec<Dependency>) -> GraphModule {
        GraphModule {
            id: id.into(),
            enabled,
            requires,
        }
    }
    #[test]
    fn dependencies_missing_order_before_cycle_and_optional_semantics() {
        let modules = vec![
            node("a", true, vec![]),
            node("b", false, vec![dep("a", true)]),
        ];
        let result = check_dependencies(DependencyCheck {
            module_id: "a".into(),
            requires: vec![
                dep("z", false),
                dep("b", false),
                dep("a", true),
                dep("absent", true),
            ],
            require_enabled: true,
            modules: modules.clone(),
        })
        .unwrap();
        assert_eq!(result, json!({"kind":"missing","ids":["z","b"]}));
        let result = check_dependencies(DependencyCheck {
            module_id: "a".into(),
            requires: vec![dep("b", true)],
            require_enabled: false,
            modules,
        })
        .unwrap();
        assert_eq!(result, json!({"kind":"cycle","dep":"a"}));
    }
    #[test]
    fn dependencies_replacement_reachability_and_sorted_dependents() {
        let modules = vec![
            node("z", true, vec![dep("a", false)]),
            node("q", false, vec![dep("a", false)]),
            node("b", true, vec![dep("a", false)]),
            node("a", true, vec![dep("a", true)]),
            node("o", true, vec![dep("a", true)]),
            node("u", true, vec![dep("u", true)]),
        ];
        assert_eq!(
            dependents(DependentsQuery {
                module_id: "a".into(),
                modules: modules.clone()
            })
            .unwrap(),
            json!(["b", "z"])
        );
        assert_eq!(
            check_dependencies(DependencyCheck {
                module_id: "a".into(),
                requires: vec![dep("missing", true)],
                require_enabled: true,
                modules
            })
            .unwrap(),
            json!({"kind":"ok"})
        );
    }
    #[test]
    fn dependencies_duplicate_and_depth_bounds_fail_closed() {
        let modules = vec![node("a", true, vec![dep("b", false), dep("b", true)])];
        assert!(
            dependents(DependentsQuery {
                module_id: "b".into(),
                modules
            })
            .is_err()
        );
        let modules = (0..=MAX_GRAPH_DEPTH)
            .map(|n| {
                node(
                    &n.to_string(),
                    true,
                    if n == MAX_GRAPH_DEPTH {
                        vec![]
                    } else {
                        vec![dep(&(n + 1).to_string(), true)]
                    },
                )
            })
            .collect();
        assert!(
            check_dependencies(DependencyCheck {
                module_id: "0".into(),
                requires: vec![dep("1", true)],
                require_enabled: false,
                modules
            })
            .is_err()
        );
    }
    #[test]
    fn pinned_full_manifest_schema_and_preview_pattern() {
        let sha = format!("{:x}", Sha256::digest(MANIFEST_SCHEMA.as_bytes()));
        let mut manifest = json!({"manifestVersion":5,"id":"fixture","name":"Fixture","version":"1.0.0","entries":{"backend":"backend.entry"},"preview":"frontend/a.png"});
        let verify = |value: Value| {
            manifest_validation(ManifestValidation {
                schema_sha256: sha.clone(),
                manifest: value,
            })
            .unwrap()["valid"]
                .as_bool()
                .unwrap()
        };
        assert!(verify(manifest.clone()));
        manifest["preview"] = json!("frontend/../a.png");
        assert!(!verify(manifest.clone()));
        manifest["preview"] = json!("frontend/a.png");
        manifest["provides"] = json!({"echo.point":[{"id":"f","descriptor":{"arbitrary":{"$ref":"https://example.invalid/not-a-schema-resolver"}}}]});
        assert!(verify(manifest.clone()));
        manifest["provides"]["echo.point"][0]["extra"] = json!(true);
        assert!(!verify(manifest));
        assert!(
            manifest_validation(ManifestValidation {
                schema_sha256: "0".repeat(64),
                manifest: json!({})
            })
            .is_err()
        );
    }
    #[test]
    fn private_frames_sequence_hash_and_operation_refusal() {
        fn frame(seq: u64, raw: &[u8]) -> Vec<u8> {
            let mut out = seq.to_be_bytes().to_vec();
            out.extend_from_slice(&(raw.len() as u32).to_be_bytes());
            out.extend_from_slice(raw);
            out
        }
        let valid = br#"{"version":1,"operation":"route-selection","payload":{"capability":"x.a","kind":"call","declarations":null}}"#;
        let invalid = br#"{"version":1,"operation":"unrecognized","payload":{}}"#;
        let mut requests = frame(1, valid);
        requests.extend_from_slice(&frame(2, invalid));
        requests.extend_from_slice(&frame(3, valid));
        let mut replies = Vec::new();
        private_frames(&requests[..], &mut replies).unwrap();
        let mut cursor = io::Cursor::new(replies);
        for (seq, raw, rejected) in [
            (1, valid.as_slice(), false),
            (2, invalid.as_slice(), true),
            (3, valid.as_slice(), false),
        ] {
            let mut header = [0u8; 12];
            cursor.read_exact(&mut header).unwrap();
            assert_eq!(u64::from_be_bytes(header[..8].try_into().unwrap()), seq);
            let mut body = vec![0; u32::from_be_bytes(header[8..].try_into().unwrap()) as usize];
            cursor.read_exact(&mut body).unwrap();
            let result: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(
                result["requestSha256"],
                format!("{:x}", Sha256::digest(raw))
            );
            if rejected {
                assert_eq!(result["rejected"], true);
            } else {
                assert_eq!(result["result"]["kind"], "missing-module");
            }
        }
        assert_eq!(cursor.position() as usize, cursor.get_ref().len());
        for bytes in [
            frame(2, valid),
            frame(1, valid)[..9].to_vec(),
            frame(1, valid)[..20].to_vec(),
            {
                let mut head = 1u64.to_be_bytes().to_vec();
                head.extend_from_slice(&((MAX_MESSAGE + 1) as u32).to_be_bytes());
                head
            },
        ] {
            let mut reply = Vec::new();
            assert!(private_frames(&bytes[..], &mut reply).is_err());
            assert!(reply.is_empty());
        }
    }

    #[test]
    fn route_selection_exact_precedence_and_namespace() {
        let select = |cap: &str, kind: RouteKind, owner: Option<&str>| {
            route_selection(RouteQuery {
                capability: cap.into(),
                kind,
                declarations: owner.map(|owner| RouteDeclarations {
                    owner: owner.into(),
                    actions: vec!["both".into(), "point:m:rest".into()],
                    streams: vec!["both".into(), "stream".into()],
                    events: vec!["both".into(), "event".into()],
                }),
            })
        };
        for (cap, kind, owner, expected) in [
            (
                "platform.both",
                RouteKind::Call,
                Some("platform"),
                "platform-call",
            ),
            (
                "platform.both",
                RouteKind::Sub,
                Some("platform"),
                "platform-event",
            ),
            (
                "platform.stream",
                RouteKind::Sub,
                Some("platform"),
                "platform-stream",
            ),
            (
                "platform.point:m:rest",
                RouteKind::Call,
                Some("platform"),
                "platform-call",
            ),
            (
                "platform.unknown:m:rest",
                RouteKind::Call,
                Some("platform"),
                "platform-missing",
            ),
            ("m.both", RouteKind::Call, Some("m"), "module-call"),
            ("m.both", RouteKind::Sub, Some("m"), "module-event"),
            ("m.stream", RouteKind::Sub, Some("m"), "module-stream"),
            ("m.event", RouteKind::Call, Some("m"), "missing-action"),
            ("m", RouteKind::Sub, Some("m"), "missing-stream"),
            ("missing.action", RouteKind::Call, None, "missing-module"),
            (
                "missing.point:m:rest:extra",
                RouteKind::Call,
                None,
                "implementation",
            ),
            (
                "m.point:m:rest",
                RouteKind::Sub,
                Some("m"),
                "implementation",
            ),
        ] {
            assert_eq!(select(cap, kind, owner).unwrap(), json!({"kind":expected}));
        }
        assert!(select("m.point:m", RouteKind::Call, None).is_err());
        assert!(select("platform.both", RouteKind::Call, None).is_err());
        assert!(select("m.both", RouteKind::Call, Some("other")).is_err());
    }
    #[test]
    fn original_contract_identity_complete() {
        for (contract, kind) in [
            (json!([]), "not-object"),
            (json!({"module":true}), "module-mismatch"),
            (json!({}), "module-mismatch"),
            (json!({"module":"fixture","opaque":7}), "ok"),
        ] {
            assert_eq!(
                contract_identity(ContractIdentity {
                    module_id: "fixture".into(),
                    contract
                })["kind"],
                kind
            );
        }
    }
}
