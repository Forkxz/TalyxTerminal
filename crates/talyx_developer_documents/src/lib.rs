//! Pure Developer document domain. The original Python worker retains its
//! locks, identity/permissions, file and SQLite I/O, history and event dispatch.
//! Native operations return candidate values/patches; never touch storage.
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{CString, c_char};

const SNAPSHOT_KEYS: [&str; 14] = [
    "documentId",
    "uri",
    "name",
    "source",
    "context",
    "content",
    "version",
    "language",
    "conflict",
    "readOnly",
    "externalState",
    "baseContent",
    "error",
    "baseVersion",
];
const INVALID: &str = "invalid_input";
type Result<T> = std::result::Result<T, &'static str>;
fn str_field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v.get(k).and_then(Value::as_str).ok_or(INVALID)
}
fn next_version(record: &Value) -> Result<u64> {
    record
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|v| v.checked_add(1))
        .ok_or(INVALID)
}
fn text_lines(content: &str) -> Vec<&str> {
    // Exact Python str.splitlines(keepends=True): Unicode line separators
    // count as lines, but only CR/LF are normalized by replace_lines.
    let mut lines = Vec::new();
    let mut start = 0;
    let mut iter = content.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if matches!(
            c,
            '\n' | '\r'
                | '\u{000b}'
                | '\u{000c}'
                | '\u{001c}'
                | '\u{001d}'
                | '\u{001e}'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            let mut end = i + c.len_utf8();
            if c == '\r' && iter.peek().is_some_and(|(_, c)| *c == '\n') {
                let (j, c) = iter.next().unwrap();
                end = j + c.len_utf8()
            }
            lines.push(&content[start..end]);
            start = end;
        }
    }
    if start < content.len() {
        lines.push(&content[start..])
    }
    lines
}
fn first_ending(s: &str) -> Option<&str> {
    for (i, c) in s.char_indices() {
        if c == '\r' {
            return Some(if s[i..].starts_with("\r\n") {
                "\r\n"
            } else {
                "\r"
            });
        }
        if c == '\n' {
            return Some("\n");
        }
    }
    None
}
fn ending(s: &str) -> &str {
    &s[s.trim_end_matches(['\r', '\n']).len()..]
}
fn convert_newlines(text: &str, ending: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut iter = text.chars().peekable();
    while let Some(c) = iter.next() {
        match c {
            '\r' => {
                if iter.peek() == Some(&'\n') {
                    iter.next();
                }
                out.push_str(ending)
            }
            '\n' => out.push_str(ending),
            _ => out.push(c),
        }
    }
    out
}
pub fn replace_lines(content: &str, edits: &Value) -> Result<String> {
    let lines = text_lines(content);
    let first = first_ending(content);
    let mut edits = edits
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .map(|e| {
            let start = e["startLine"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .and_then(|v| v.checked_sub(1))
                .ok_or(INVALID)?;
            let end = e["endLine"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or(INVALID)?;
            Ok((start, end, str_field(e, "text")?))
        })
        .collect::<Result<Vec<_>>>()?;
    edits.sort_by_key(|e| e.0);
    let mut out = String::new();
    let mut consumed = 0;
    for (start, end, text) in edits {
        if !(consumed <= start && start < end && end <= lines.len()) {
            return Err(INVALID);
        }
        for s in &lines[consumed..start] {
            out.push_str(s)
        }
        let mut replacement = if let Some(first) = first {
            let last = ending(lines[start]);
            convert_newlines(text, if last.is_empty() { first } else { last })
        } else {
            text.to_owned()
        };
        if !replacement.is_empty() && !replacement.ends_with(['\r', '\n']) {
            replacement.push_str(ending(lines[end - 1]))
        }
        out.push_str(&replacement);
        consumed = end;
    }
    for s in &lines[consumed..] {
        out.push_str(s)
    }
    Ok(out)
}
fn snapshot(record: &Value) -> Result<Value> {
    let mut out = serde_json::Map::new();
    for key in SNAPSHOT_KEYS {
        let value = record.get(key).ok_or(INVALID)?.clone();
        out.insert(
            if key == "baseVersion" {
                "sourceVersion"
            } else {
                key
            }
            .into(),
            value,
        );
    }
    out.insert(
        "dirty".into(),
        json!(str_field(record, "content")? != str_field(record, "baseContent")?),
    );
    Ok(Value::Object(out))
}
fn reloaded(record: &Value, loaded: &Value) -> Result<Value> {
    let exists = loaded
        .get("exists")
        .map_or(Some(true), Value::as_bool)
        .ok_or(INVALID)?;
    let mut patch = json!({"stat":loaded.get("stat").cloned().unwrap_or(Value::Null)});
    let version = loaded.get("version").ok_or(INVALID)?;
    let current_version = record.get("baseVersion").ok_or(INVALID)?;
    if version == current_version && (str_field(record, "externalState")? == "present") == exists {
        return Ok(json!({"changed":false,"patch":patch}));
    }
    patch["externalState"] = json!(if exists { "present" } else { "deleted" });
    if str_field(record, "content")? != str_field(record, "baseContent")? {
        patch["conflict"] = json!(true);
    } else {
        let content = str_field(loaded, "content")?;
        if str_field(record, "content")? != content {
            patch["version"] = json!(next_version(record)?)
        }
        patch["content"] = json!(content);
        patch["baseContent"] = json!(content);
        patch["baseVersion"] = version.clone();
        patch["conflict"] = json!(false);
    }
    Ok(json!({"changed":true,"patch":patch}))
}
fn edit(record: &Value, content: &str) -> Result<Value> {
    if str_field(record, "content")? == content {
        return Ok(Value::Null);
    }
    Ok(json!({"content":content,"version":next_version(record)?}))
}
fn saved(content: &str, receipt: &Value, stat: &Value) -> Result<Value> {
    let status = str_field(receipt, "status")?;
    if status == "saved" {
        Ok(
            json!({"baseContent":content,"baseVersion":receipt.get("version").ok_or(INVALID)?,"conflict":false,"externalState":"present","stat":stat}),
        )
    } else {
        Ok(json!({"conflict":status=="conflict"}))
    }
}
/// Return retained revision positions in original source/insertion order.
/// The original history owner applies the result and alone deletes blobs.
fn history_plan(v: &Value) -> Result<Value> {
    let files = v["files"].as_array().ok_or(INVALID)?;
    let max_bytes = v["maxBytes"].as_u64().ok_or(INVALID)? as u128;
    let max_revisions = v["maxRevisions"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or(INVALID)?;
    struct Revision<'a> {
        id: &'a str,
        version: &'a str,
        date: &'a str,
        size: u64,
    }
    let mut all = Vec::new();
    for revisions in files {
        for item in revisions.as_array().ok_or(INVALID)? {
            all.push(Revision {
                id: str_field(item, "revisionId")?,
                version: str_field(item, "version")?,
                date: str_field(item, "createdAt")?,
                size: item["size"].as_u64().ok_or(INVALID)?,
            });
        }
    }
    // Stable sort is required for equal createdAt (original Python ordering).
    all.sort_by(|a, b| a.date.cmp(b.date));
    let mut keep: BTreeSet<&str> = all.iter().map(|item| item.id).collect();
    let mut sizes = BTreeMap::new();
    for item in &all {
        sizes.insert(item.version, item.size);
    }
    let mut first = 0;
    while sizes.values().map(|n| *n as u128).sum::<u128>() > max_bytes && first < all.len() {
        let removed = &all[first];
        first += 1;
        keep.remove(removed.id);
        if !all[first..]
            .iter()
            .any(|item| item.version == removed.version)
        {
            sizes.remove(removed.version);
        }
    }
    let mut plan = Vec::new();
    for source in files {
        let revisions = source.as_array().ok_or(INVALID)?;
        let mut positions = Vec::new();
        for (index, item) in revisions
            .iter()
            .enumerate()
            .skip(revisions.len().saturating_sub(max_revisions))
        {
            if keep.contains(str_field(item, "revisionId")?) {
                positions.push(index);
            }
        }
        plan.push(positions);
    }
    Ok(json!(plan))
}
fn checkpoint_order(v: &Value) -> Result<Value> {
    let sources = v["sourceKeys"].as_array().ok_or(INVALID)?;
    let mut keys = Vec::new();
    let mut unique = BTreeSet::new();
    for (index, key) in sources.iter().enumerate() {
        let key = key.as_str().ok_or(INVALID)?;
        if !unique.insert(key) {
            return Err("duplicate_source");
        }
        keys.push((key, index));
    }
    keys.sort_by(|a, b| a.0.cmp(b.0));
    Ok(json!(keys.into_iter().map(|(_, i)| i).collect::<Vec<_>>()))
}
fn checkpoint_select(v: &Value) -> Result<Value> {
    let keys = v["sourceKeys"].as_array().ok_or(INVALID)?;
    let selected = v.get("selected").ok_or(INVALID)?;
    if selected.is_null() {
        return Ok(json!((0..keys.len()).collect::<Vec<_>>()));
    }
    let selected: BTreeSet<&str> = selected
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .map(|x| x.as_str().ok_or(INVALID))
        .collect::<Result<_>>()?;
    let available: BTreeSet<&str> = keys
        .iter()
        .map(|x| x.as_str().ok_or(INVALID))
        .collect::<Result<_>>()?;
    if !selected.is_subset(&available) {
        return Err("source_unavailable");
    }
    Ok(json!(
        keys.iter()
            .enumerate()
            .filter_map(|(i, key)| key.as_str().filter(|s| selected.contains(s)).map(|_| i))
            .collect::<Vec<_>>()
    ))
}
fn history_select(v: &Value) -> Result<Value> {
    let id = str_field(v, "revisionId")?;
    let keys = v["revisionIds"].as_array().ok_or(INVALID)?;
    Ok(json!(
        keys.iter().position(|value| value.as_str() == Some(id))
    ))
}
fn project_summary(v: &Value) -> Result<Value> {
    let available = v["available"].as_bool().ok_or(INVALID)?;
    let matched = v["identityMatches"].as_bool().ok_or(INVALID)?;
    let reference = v["readOnly"].as_bool().ok_or(INVALID)?;
    let reference_exists = v["referenceExists"].as_bool().ok_or(INVALID)?;
    let status = if !available {
        "unavailable"
    } else if !matched {
        "replaced"
    } else if reference {
        if reference_exists {
            "reference"
        } else {
            "unavailable"
        }
    } else {
        "available"
    };
    Ok(json!({"status":status,"contextId":format!("project:{}",str_field(v,"projectId")?)}))
}
fn tree_order(v: &Value) -> Result<Value> {
    let items = v["items"].as_array().ok_or(INVALID)?;
    let mut rows = Vec::new();
    for (index, item) in items.iter().enumerate() {
        rows.push((
            item["directory"].as_bool().ok_or(INVALID)?,
            str_field(item, "sortKey")?,
            index,
        ))
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    Ok(json!(
        rows.into_iter().map(|(_, _, i)| i).collect::<Vec<_>>()
    ))
}
fn portal_catalog(v: &Value) -> Result<Value> {
    let registered = v["registered"].as_array().ok_or(INVALID)?;
    let candidates = v["candidates"].as_array().ok_or(INVALID)?;
    let installed = v["installed"].as_array().ok_or(INVALID)?;
    let known_sources: BTreeSet<&str> = v["sourceIds"]
        .as_array()
        .ok_or(INVALID)?
        .iter()
        .map(|x| x.as_str().ok_or(INVALID))
        .collect::<Result<_>>()?;
    let mut roots = BTreeSet::new();
    let mut module_ids = BTreeSet::new();
    let mut local = Vec::new();
    for (index, row) in registered.iter().enumerate() {
        roots.insert(str_field(row, "rootKey")?);
        if let Some(mid) = row["moduleId"].as_str().filter(|s| !s.is_empty()) {
            module_ids.insert(mid);
        }
        local.push((
            "registered",
            index,
            str_field(row, "lastOpened")?,
            str_field(row, "nameKey")?,
        ));
    }
    for (index, row) in candidates.iter().enumerate() {
        let root = str_field(row, "rootKey")?;
        let mid = str_field(row, "moduleId")?;
        if roots.contains(root) || known_sources.contains(mid) {
            continue;
        }
        roots.insert(root);
        module_ids.insert(mid);
        local.push((
            "candidate",
            index,
            str_field(row, "lastOpened")?,
            str_field(row, "nameKey")?,
        ));
    }
    local.sort_by(|a, b| b.2.cmp(a.2).then(b.3.cmp(a.3)));
    let mut external = Vec::new();
    for (index, row) in installed.iter().enumerate() {
        if !module_ids.contains(str_field(row, "moduleId")?) {
            external.push((str_field(row, "nameKey")?, index));
        }
    }
    external.sort_by(|a, b| a.0.cmp(b.0));
    Ok(
        json!({"local":local.into_iter().map(|(kind,index,_,_)|json!({"kind":kind,"index":index})).collect::<Vec<_>>(),
              "external":external.into_iter().map(|(_,index)|index).collect::<Vec<_>>()}),
    )
}
pub fn decode_source(bytes: &[u8]) -> Result<&str> {
    let raw = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let text = std::str::from_utf8(raw).map_err(|_| "binary_resource")?;
    if text.contains('\0') {
        Err("binary_resource")
    } else {
        Ok(text)
    }
}
pub fn operation(op: u32, input: &[u8]) -> Result<Value> {
    if op == 6 || op == 11 {
        return if op == 6 {
            decode_source(input)
        } else {
            let text = std::str::from_utf8(input).map_err(|_| "binary_resource")?;
            if text.contains('\0') {
                Err("binary_resource")
            } else {
                Ok(text)
            }
        }
        .map(|s| json!(s));
    }
    let v: Value = serde_json::from_slice(input).map_err(|_| INVALID)?;
    match op {
        1 => replace_lines(str_field(&v, "content")?, &v["edits"]).map(|s| json!(s)),
        2 => snapshot(&v["record"]),
        3 => reloaded(&v["record"], &v["loaded"]),
        4 => edit(&v["record"], str_field(&v, "content")?),
        5 => saved(str_field(&v, "content")?, &v["receipt"], &v["stat"]),
        7 => history_plan(&v),
        8 => checkpoint_order(&v),
        9 => checkpoint_select(&v),
        10 => history_select(&v),
        12 => project_summary(&v),
        13 => tree_order(&v),
        14 => portal_catalog(&v),
        _ => Err(INVALID),
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn talyx_developer_documents_abi() -> u32 {
    3
}
/// Safety: caller retains readable input (or null for zero bytes) until return.
/// Returned allocation belongs to this library and must be freed exactly once
/// via talyx_developer_documents_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_developer_documents_call(
    op: u32,
    input: *const u8,
    len: usize,
) -> *mut c_char {
    let outcome = std::panic::catch_unwind(|| {
        if len > 128 * 1024 * 1024 || (len > 0 && input.is_null()) {
            return Err(INVALID);
        }
        let bytes = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(input, len) }
        };
        operation(op, bytes)
    })
    .unwrap_or(Err("native_document_error"));
    let answer = match outcome {
        Ok(v) => json!({"ok":v}),
        Err(e) => json!({"error":e}),
    };
    CString::new(answer.to_string())
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}
/// Safety: pointer must be returned by this version of the call function and
/// not previously freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talyx_developer_documents_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) })
    }
}
