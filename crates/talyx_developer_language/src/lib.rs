//! Developer-owned language state transitions on the original service object.
//! No independent identity, process, transport, path or command API.
//! Calls are synchronous under the original asyncio loop; no await is moved.
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PySet, PySlice, PyString, PyTuple},
};
type O<'p> = Bound<'p, PyAny>;
type D<'p> = Bound<'p, PyDict>;
fn dictionary<'p>(owner: &O<'p>, name: &str) -> PyResult<D<'p>> {
    Ok(owner.getattr(name)?.downcast_into::<PyDict>()?)
}
fn first<'p>(obj: &O<'p>) -> PyResult<O<'p>> {
    match obj.try_iter()?.next() {
        Some(v) => v,
        None => Ok(obj.py().None().into_bound(obj.py())),
    }
}
fn missing<'p>(obj: &O<'p>, key: &O<'p>) -> PyResult<()> {
    obj.call_method1("pop", (key, obj.py().None()))?;
    Ok(())
}
fn get<'p>(m: &D<'p>, k: &O<'p>) -> PyResult<O<'p>> {
    Ok(m.get_item(k)?
        .unwrap_or_else(|| m.py().None().into_bound(m.py())))
}
#[pyfunction]
fn abi_version() -> u32 {
    2
}

#[pyfunction]
fn root_value<'p>(server: &O<'p>, root: &O<'p>, norm: &O<'p>) -> PyResult<O<'p>> {
    let roots = dictionary(server, "roots")?;
    if root.is_truthy()? {
        if let Some(value) = roots.get_item(root)? {
            if !value.is_none() {
                return Ok(value);
            }
        }
        let target = norm.call1((root,))?;
        let mut best: Option<(usize, O<'p>)> = None;
        for (key, value) in roots.iter() {
            let normalized = norm.call1((&key,))?;
            // Original longest match measures the original URI's Python length.
            let length = key.len()?;
            if (target.eq(&normalized)?
                || target
                    .call_method1("startswith", (normalized.call_method1("__add__", ("/",))?,))?
                    .is_truthy()?)
                && best.as_ref().is_none_or(|(n, _)| length > *n)
            {
                best = Some((length, value));
            }
        }
        if let Some((_, v)) = best {
            return Ok(v);
        }
    }
    if roots.len() == 1 {
        return first(&roots.call_method0("values")?);
    }
    let out = PyDict::new(server.py());
    out.set_item("paths", PyList::empty(server.py()))?;
    out.set_item("declared", false)?;
    out.set_item("mode", "standard")?;
    Ok(out.into_any())
}
#[pyfunction]
fn settings<'p>(server: &O<'p>, root: &O<'p>, section: &O<'p>, norm: &O<'p>) -> PyResult<O<'p>> {
    let value = root_value(server, root, norm)?;
    let analysis = PyDict::new(server.py());
    analysis.set_item("extraPaths", value.get_item("paths")?)?;
    analysis.set_item("autoSearchPaths", !value.get_item("declared")?.is_truthy()?)?;
    analysis.set_item("diagnosticMode", "openFilesOnly")?;
    analysis.set_item("useLibraryCodeForTypes", true)?;
    analysis.set_item("typeCheckingMode", value.get_item("mode")?)?;
    if section.eq("python")? {
        let out = PyDict::new(server.py());
        out.set_item("pythonPath", server.getattr("interpreter")?)?;
        return Ok(out.into_any());
    }
    if PySet::new(server.py(), ["python.analysis", "basedpyright.analysis"])?.contains(section)? {
        return Ok(analysis.into_any());
    }
    if section.eq("basedpyright")? {
        let out = PyDict::new(server.py());
        out.set_item("analysis", analysis)?;
        return Ok(out.into_any());
    }
    Ok(server.py().None().into_bound(server.py()))
}
/// Update root and return original notification decision, before any await.
#[pyfunction]
fn set_root(server: &O<'_>, uri: &O<'_>, value: &O<'_>) -> PyResult<&'static str> {
    let roots = dictionary(server, "roots")?;
    let known = get(&roots, uri)?;
    roots.set_item(uri, value)?;
    if server.getattr("state")?.eq("ready")? {
        if !server.getattr("announced")?.contains(uri)? {
            return Ok("announce");
        }
        if !known.eq(value)? {
            return Ok("configure");
        }
    }
    Ok("none")
}
#[pyfunction]
fn announce<'p>(server: &O<'p>, folder_name: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let announced = server.getattr("announced")?;
    let added = PyList::empty(server.py());
    for (uri, _) in dictionary(server, "roots")?.iter() {
        if !announced.contains(&uri)? {
            let entry = PyDict::new(server.py());
            entry.set_item("uri", &uri)?;
            entry.set_item("name", folder_name.call1((&uri,))?)?;
            added.append(entry)?;
        }
    }
    // Same update before actual original async notify.
    for item in added.iter() {
        announced.call_method1("add", (item.get_item("uri")?,))?;
    }
    Ok(added)
}
/// Actual admitted editor-open transition. Returns whether the original
/// relay must send a close before forwarding the replacement open.
#[pyfunction]
fn open_document(server: &O<'_>, connection: &O<'_>, uri: &O<'_>) -> PyResult<bool> {
    let docs = dictionary(server, "doc_connections")?;
    let holders = docs.call_method1("setdefault", (uri, PySet::empty(server.py())?))?;
    let existed = holders.is_truthy()?;
    holders.call_method1("add", (connection,))?;
    dictionary(server, "owners")?.set_item(uri, connection)?;
    connection
        .getattr("documents")?
        .call_method1("add", (uri,))?;
    Ok(existed)
}
/// True means forward the original didClose (last holder or no entry).
#[pyfunction]
fn close_document(server: &O<'_>, connection: &O<'_>, uri: &O<'_>) -> PyResult<bool> {
    let docs = dictionary(server, "doc_connections")?;
    let owners = dictionary(server, "owners")?;
    connection
        .getattr("documents")?
        .call_method1("discard", (uri,))?;
    let holders = get(&docs, uri)?;
    if !holders.is_none() {
        holders.call_method1("discard", (connection,))?;
        if holders.is_truthy()? {
            if get(&owners, uri)?.is(connection) {
                owners.set_item(uri, first(&holders)?)?;
            }
            return Ok(false);
        }
        missing(docs.as_any(), uri)?;
    }
    missing(owners.as_any(), uri)?;
    Ok(true)
}
/// Release transitions before the original close notifications await, but
/// documents/pending are cleared only via finish_release after the awaits.
#[pyfunction]
fn begin_release<'p>(server: &O<'p>, connection: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let docs = dictionary(server, "doc_connections")?;
    let owners = dictionary(server, "owners")?;
    let closing = PyList::empty(server.py());
    let snapshot = PyTuple::new(
        server.py(),
        connection
            .getattr("documents")?
            .try_iter()?
            .collect::<PyResult<Vec<_>>>()?,
    )?;
    for uri in snapshot.iter() {
        let holders = get(&docs, &uri)?;
        if !holders.is_none() {
            holders.call_method1("discard", (connection,))?;
            if !holders.is_truthy()? {
                missing(docs.as_any(), &uri)?;
                missing(owners.as_any(), &uri)?;
                closing.append(uri)?;
            } else if get(&owners, &uri)?.is(connection) {
                owners.set_item(uri, first(&holders)?)?;
            }
        } else {
            missing(owners.as_any(), &uri)?;
            closing.append(uri)?;
        }
    }
    Ok(closing)
}
#[pyfunction]
fn finish_release(server: &O<'_>, connection: &O<'_>) -> PyResult<()> {
    connection.getattr("documents")?.call_method0("clear")?;
    let pending = dictionary(server, "pending")?;
    let mut keys = Vec::new();
    for (key, value) in pending.iter() {
        if let Ok(tuple) = value.downcast::<PyTuple>() {
            if tuple.get_item(0)?.is(connection) {
                keys.push(key)
            }
        }
    }
    for key in keys {
        pending.del_item(key)?;
    }
    Ok(())
}
/// Original future or original (connection, opaque id) tuple is sole owner
/// of request; Python's own int increment avoids range or float changes.
#[pyfunction]
fn register<'p>(server: &O<'p>, waiting: &O<'p>) -> PyResult<O<'p>> {
    let seq = server.getattr("sequence")?.call_method1("__add__", (1,))?;
    server.setattr("sequence", &seq)?;
    dictionary(server, "pending")?.set_item(&seq, waiting)?;
    Ok(seq)
}
#[pyfunction]
fn cancel_id<'p>(server: &O<'p>, connection: &O<'p>, original: &O<'p>) -> PyResult<O<'p>> {
    for (id, value) in dictionary(server, "pending")?.iter() {
        if let Ok(pair) = value.downcast::<PyTuple>() {
            if pair.get_item(0)?.is(connection) && pair.get_item(1)?.eq(original)? {
                return Ok(id);
            }
        }
    }
    Ok(server.py().None().into_bound(server.py()))
}
/// Original diagnostics targets with Python set iteration and fallback.
#[pyfunction]
fn diagnostic_targets<'p>(server: &O<'p>, uri: &O<'p>, norm: &O<'p>) -> PyResult<Bound<'p, PySet>> {
    let targets = PySet::empty(server.py())?;
    if uri.is_truthy()? {
        let normalized = norm.call1((uri,))?;
        for (open_uri, conns) in dictionary(server, "doc_connections")?.iter() {
            if norm.call1((open_uri,))?.eq(&normalized)? {
                targets.call_method1("update", (conns,))?;
            }
        }
    }
    if targets.is_empty() {
        targets.call_method1("update", (server.getattr("connections")?,))?;
    }
    Ok(targets)
}
/// Remove comments from original UTF-8 JSONC read by the Python owner.
/// Preserve Python Unicode slicing and existing malformed-input exceptions.
/// Trailing-comma normalization and JSON decoder remain original Python.
#[pyfunction]
fn jsonc_strip<'p>(text: &O<'p>) -> PyResult<O<'p>> {
    let py = text.py();
    let output = PyList::empty(py);
    let mut index = 0usize;
    let length = text.len()?;
    while index < length {
        let ch = text.get_item(index)?;
        if ch.eq("\"")? {
            let mut end = index + 1;
            while !text.get_item(end)?.eq("\"")? {
                end += if text.get_item(end)?.eq("\\")? { 2 } else { 1 };
            }
            output.append(text.get_item(PySlice::new(
                py,
                index as isize,
                (end + 1) as isize,
                1,
            ))?)?;
            index = end + 1;
        } else if text
            .call_method1("startswith", ("//", index))?
            .is_truthy()?
        {
            let newline: isize = text.call_method1("find", ("\n", index))?.extract()?;
            index = if newline < 0 {
                length
            } else {
                newline as usize
            };
        } else if text
            .call_method1("startswith", ("/*", index))?
            .is_truthy()?
        {
            let end: usize = text.call_method1("index", ("*/", index))?.extract()?;
            index = end + 2;
        } else {
            output.append(ch)?;
            index += 1;
        }
    }
    PyString::new(py, "").call_method1("join", (output,))
}
/// Original owner validated launch object and selected intended configurations.
/// Only its exact named configurations are replaced, preserving author fields.
#[pyfunction]
fn launch_merge<'p>(existing: &O<'p>, configurations: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let names = PySet::empty(existing.py())?;
    for item in configurations.try_iter()? {
        names.add(item?.get_item("name")?)?;
    }
    let merged = PyList::empty(existing.py());
    for item in existing.try_iter()? {
        let item = item?;
        if !names.contains(item.call_method1("get", ("name",))?)? {
            merged.append(item)?;
        }
    }
    merged.call_method1("extend", (configurations,))?;
    Ok(merged)
}
/// Prepare metadata for an already selected original Host PID. No discovery
/// of PID, process attach, file write, debugger or external executable here.
#[pyfunction]
fn module_attach<'p>(root: &O<'p>, name: &O<'p>, pid: &O<'p>, prefix: &O<'p>) -> PyResult<D<'p>> {
    let py = root.py();
    let mapping = PyDict::new(py);
    mapping.set_item("localRoot", "${workspaceFolder}")?;
    mapping.set_item("remoteRoot", root.str()?)?;
    let mappings = PyList::empty(py);
    mappings.append(mapping)?;
    let config = PyDict::new(py);
    config.set_item("name", prefix.call_method1("__add__", (name,))?)?;
    config.set_item("type", "debugpy")?;
    config.set_item("request", "attach")?;
    config.set_item("processId", pid)?;
    config.set_item("justMyCode", true)?;
    config.set_item("pathMappings", mappings)?;
    Ok(config)
}
#[pymodule]
fn talyx_developer_language(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(root_value, m)?)?;
    m.add_function(wrap_pyfunction!(settings, m)?)?;
    m.add_function(wrap_pyfunction!(set_root, m)?)?;
    m.add_function(wrap_pyfunction!(announce, m)?)?;
    m.add_function(wrap_pyfunction!(open_document, m)?)?;
    m.add_function(wrap_pyfunction!(close_document, m)?)?;
    m.add_function(wrap_pyfunction!(begin_release, m)?)?;
    m.add_function(wrap_pyfunction!(finish_release, m)?)?;
    m.add_function(wrap_pyfunction!(register, m)?)?;
    m.add_function(wrap_pyfunction!(cancel_id, m)?)?;
    m.add_function(wrap_pyfunction!(diagnostic_targets, m)?)?;
    m.add_function(wrap_pyfunction!(jsonc_strip, m)?)?;
    m.add_function(wrap_pyfunction!(launch_merge, m)?)?;
    m.add_function(wrap_pyfunction!(module_attach, m)?)?;
    Ok(())
}
