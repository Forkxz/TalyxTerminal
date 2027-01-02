//! Native Developer packaging loops. The original Python owner alone selects
//! paths and policy, opens the ZipFile/file, handles stage/atomic replacement,
//! cleanup, and Host contract generation. No filesystem discovery, path
//! authorization, shell or process launch here.
use pyo3::{
    exceptions::{PyOverflowError, PyTypeError},
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};
type O<'p> = Bound<'p, PyAny>;

fn exact_entry<'p>(entry: O<'p>) -> PyResult<Bound<'p, PyTuple>> {
    let tuple = entry.downcast_into::<PyTuple>()?;
    if tuple.len() != 2 {
        return Err(PyTypeError::new_err("Original authorized pair required"));
    }
    Ok(tuple)
}
fn count_add(count: u64, increment: u64) -> PyResult<u64> {
    count
        .checked_add(increment)
        .ok_or_else(|| PyOverflowError::new_err("Native packaging count overflow"))
}
#[pyfunction]
fn abi_version() -> u32 {
    2
}

/// Write the original lazily authorized archive members to its already-open
/// ZipFile. The Python owner controls context enter/exit, commit and cleanup.
#[pyfunction]
fn archive_members(zip: &O<'_>, members: &O<'_>) -> PyResult<u64> {
    let expected = zip.py().import("zipfile")?.getattr("ZipFile")?;
    if !zip.is_instance(&expected)? {
        return Err(PyTypeError::new_err("Original open ZipFile required"));
    }
    let mut count = 0;
    for entry in members.try_iter()? {
        let pair = exact_entry(entry?)?;
        zip.call_method1("write", (pair.get_item(0)?, pair.get_item(1)?))?;
        count = count_add(count, 1)?;
    }
    Ok(count)
}

/// Hash the stream already opened by the original owner. Identical chunks,
/// original hashlib implementation. No path open/close in the native loop.
#[pyfunction]
fn digest_stream(file: &O<'_>) -> PyResult<(u64, String)> {
    let hash = file.py().import("hashlib")?.call_method0("sha256")?;
    let mut size = 0;
    loop {
        let chunk = file.call_method1("read", (65536,))?;
        if !chunk.is_truthy()? {
            break;
        }
        hash.call_method1("update", (&chunk,))?;
        size = count_add(size, chunk.len()? as u64)?;
    }
    Ok((size, hash.call_method0("hexdigest")?.extract()?))
}

/// Write only the original validated template targets in the staging dir.
/// The Python owner constructs exact target Path objects and owns rename and
/// failed staging cleanup. No arbitrary relative-path parsing in Rust.
#[pyfunction]
fn template_targets(targets: &O<'_>) -> PyResult<u64> {
    let py = targets.py();
    let path_class = py.import("pathlib")?.getattr("Path")?;
    let mkdir = PyDict::new(py);
    mkdir.set_item("parents", true)?;
    mkdir.set_item("exist_ok", true)?;
    let options = PyDict::new(py);
    options.set_item("encoding", "utf-8")?;
    options.set_item("newline", "\n")?;
    let mut count = 0;
    for entry in targets.try_iter()? {
        let pair = exact_entry(entry?)?;
        let target = pair.get_item(0)?;
        if !target.is_instance(&path_class)? {
            return Err(PyTypeError::new_err("Original validated Path required"));
        }
        target
            .getattr("parent")?
            .call_method("mkdir", (), Some(&mkdir))?;
        target.call_method("write_text", (pair.get_item(1)?,), Some(&options))?;
        count = count_add(count, 1)?;
    }
    Ok(count)
}

// Development support metadata on the original SDK-authorized implementation
// snapshot. Every matching rule uses the original object semantics;
// Python still owns extension dispatch and returned-file validation.
fn or_empty<'p>(obj: O<'p>) -> PyResult<O<'p>> {
    if obj.is_truthy()? {
        Ok(obj)
    } else {
        Ok(PyList::empty(obj.py()).into_any())
    }
}
fn descriptor<'p>(item: &O<'p>) -> PyResult<O<'p>> {
    let desc = item.call_method1("get", ("descriptor",))?;
    if desc.is_truthy()? {
        Ok(desc)
    } else {
        Ok(PyDict::new(item.py()).into_any())
    }
}
#[pyfunction]
fn support_applicable<'p>(
    implementations: &O<'p>,
    document: &O<'p>,
    project: &O<'p>,
    fnmatch: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let selected = PyList::empty(implementations.py());
    for item in implementations.try_iter()? {
        let item = item?;
        let applies = item
            .get_item("descriptor")?
            .call_method1("get", ("appliesTo", PyDict::new(item.py())))?;
        let source = document.get_item("source")?;
        let source_kinds = applies.call_method1("get", ("sourceKinds",))?;
        if source_kinds.is_truthy()? && !source_kinds.contains(source.get_item("kind")?)? {
            continue;
        }
        let patterns = applies.call_method1("get", ("filePatterns",))?;
        if patterns.is_truthy()? {
            let mut matched = false;
            for pattern in patterns.try_iter()? {
                if fnmatch
                    .call1((
                        document.get_item("name")?.call_method0("lower")?,
                        pattern?.call_method0("lower")?,
                    ))?
                    .is_truthy()?
                {
                    matched = true;
                    break;
                }
            }
            if !matched {
                continue;
            }
        }
        let providers = applies.call_method1("get", ("providerIds",))?;
        if providers.is_truthy()?
            && !providers.contains(source.call_method1("get", ("providerId",))?)?
        {
            continue;
        }
        if project.is_truthy()? {
            let kinds = applies.call_method1("get", ("projectKinds",))?;
            if kinds.is_truthy()? && !kinds.contains(project.get_item("kind")?)? {
                continue;
            }
        }
        selected.append(item)?;
    }
    Ok(selected)
}
#[pyfunction]
fn support_catalog<'p>(
    implementation: &O<'p>,
    builtin: &O<'p>,
    template: bool,
) -> PyResult<Bound<'p, PyList>> {
    let py = implementation.py();
    let result = PyList::empty(py);
    if template {
        let dict = py.import("builtins")?.getattr("dict")?;
        for item in builtin.try_iter()? {
            result.append(dict.call1((item?,))?)?;
        }
    }
    let (capability, group, identifier, output_id, default_category) = if template {
        (
            "template",
            "templates",
            "templateId",
            "templateId",
            "module",
        )
    } else {
        ("entry", "entries", "id", "entryId", "script")
    };
    for item in implementation.try_iter()? {
        let item = item?;
        let desc = descriptor(&item)?;
        if !or_empty(desc.call_method1("get", ("capabilities",))?)?.contains(capability)? {
            continue;
        }
        // Original formatted provider and raw ID fields; no normalization.
        let module = item.get_item("moduleId")?;
        let support = item.get_item("id")?;
        let provider = module
            .str()?
            .call_method1("__add__", (":",))?
            .call_method1("__add__", (support.str()?,))?;
        for declared in or_empty(desc.call_method1("get", (group,))?)?.try_iter()? {
            let declared = declared?;
            let category = declared.call_method1("get", ("category",))?;
            let row = PyDict::new(py);
            row.set_item("provider", &provider)?;
            row.set_item("moduleId", &module)?;
            row.set_item("supportId", &support)?;
            row.set_item(output_id, declared.get_item(identifier)?)?;
            row.set_item("title", declared.get_item("title")?)?;
            row.set_item("help", declared.get_item("help")?)?;
            if category.is_truthy()? {
                row.set_item("category", category)?;
            } else {
                row.set_item("category", default_category)?;
            }
            row.set_item("icon", declared.call_method1("get", ("icon",))?)?;
            result.append(row)?;
        }
    }
    Ok(result)
}
/// Exact original provider identity and declared capability/entry. Returns
/// decision only. Python owner retains its original error text and dispatch.
#[pyfunction]
fn support_admission<'p>(
    implementations: &O<'p>,
    module_id: &O<'p>,
    support_id: &O<'p>,
    requested_id: &O<'p>,
    template: bool,
) -> PyResult<&'static str> {
    let (capability, group, identifier) = if template {
        ("template", "templates", "templateId")
    } else {
        ("entry", "entries", "id")
    };
    for item in implementations.try_iter()? {
        let item = item?;
        if item.get_item("moduleId")?.eq(module_id)? && item.get_item("id")?.eq(support_id)? {
            let desc = descriptor(&item)?;
            if !or_empty(desc.call_method1("get", ("capabilities",))?)?.contains(capability)? {
                return Ok("capability");
            }
            for declared in or_empty(desc.call_method1("get", (group,))?)?.try_iter()? {
                if declared?
                    .call_method1("get", (identifier,))?
                    .eq(requested_id)?
                {
                    return Ok("admitted");
                }
            }
            return Ok("undeclared");
        }
    }
    Ok("missing")
}
#[pymodule]
fn talyx_developer_packaging(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(archive_members, m)?)?;
    m.add_function(wrap_pyfunction!(digest_stream, m)?)?;
    m.add_function(wrap_pyfunction!(template_targets, m)?)?;
    m.add_function(wrap_pyfunction!(support_applicable, m)?)?;
    m.add_function(wrap_pyfunction!(support_catalog, m)?)?;
    m.add_function(wrap_pyfunction!(support_admission, m)?)?;
    Ok(())
}
