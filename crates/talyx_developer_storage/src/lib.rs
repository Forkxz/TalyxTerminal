//! Actual Developer source CAS and checkpoint commit orchestration.
//! All path authorization and portable file primitives are the original
//! Python owner. Called under its same lock; no new path API or file writer.
use pyo3::{
    exceptions::PyOSError,
    prelude::*,
    types::{PyDict, PyList},
};
type O<'p> = Bound<'p, PyAny>;
type D<'p> = Bound<'p, PyDict>;

fn truth(object: &O<'_>, method: &str) -> PyResult<bool> {
    object.call_method0(method)?.is_truthy()
}
fn hash<'p>(value: &O<'p>) -> PyResult<O<'p>> {
    value
        .py()
        .import("hashlib")?
        .call_method1("sha256", (value,))?
        .call_method0("hexdigest")
}
fn current<'p>(path: &O<'p>, read_bytes: &O<'p>) -> PyResult<O<'p>> {
    if truth(path, "is_file")? {
        hash(&read_bytes.call1((path,))?)
    } else {
        Ok(path.py().None().into_bound(path.py()))
    }
}
fn conflict<'p>(version: &O<'p>, translate: &O<'p>, message: &str) -> PyResult<D<'p>> {
    let out = PyDict::new(version.py());
    out.set_item("status", "conflict")?;
    out.set_item("version", version)?;
    out.set_item("message", translate.call1((message,))?)?;
    Ok(out)
}
fn contract(error_class: &O<'_>, translate: &O<'_>, code: &str, message: &str) -> PyErr {
    let result = (|| error_class.call1((code, translate.call1((message,))?)))();
    match result {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}
#[pyfunction]
fn abi_version() -> u32 {
    2
}

/// Original caller owns ProjectService.lock across this whole operation.
/// Original service performs every get/path check; original platform's shared
/// read, temporary write and atomic replace are the only physical I/O.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn project_write<'p>(
    service: &O<'p>,
    project_id: &O<'p>,
    relative: &O<'p>,
    content: &O<'p>,
    expected: &O<'p>,
    read_bytes: &O<'p>,
    temporary_path: &O<'p>,
    write_temp: &O<'p>,
    replace_atomic: &O<'p>,
    mark: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<D<'p>> {
    let project = service.call_method1("get", (project_id,))?;
    if project.call_method1("get", ("readOnly",))?.is_truthy()? {
        return Err(contract(
            error_class,
            translate,
            "permission_denied",
            "Reference files are read-only.",
        ));
    }
    let mut path = service.call_method1("path", (project_id, relative))?;
    if truth(&path, "exists")? && !truth(&path, "is_file")? {
        return Err(contract(
            error_class,
            translate,
            "invalid_input",
            "Choose a file rather than a directory.",
        ));
    }
    let mut version = current(&path, read_bytes)?;
    if !version.eq(expected)? {
        return conflict(
            &version,
            translate,
            "The file changed outside the editor. Compare the changes before saving.",
        );
    }
    if version.is_none() {
        // Preserve original authority checks before and after creating parent.
        service.call_method1("path", (project_id, relative))?;
        let kwargs = PyDict::new(service.py());
        kwargs.set_item("parents", true)?;
        kwargs.set_item("exist_ok", true)?;
        path.getattr("parent")?
            .call_method("mkdir", (), Some(&kwargs))?;
        path = service.call_method1("path", (project_id, relative))?;
        version = current(&path, read_bytes)?;
        if !version.eq(expected)? {
            return conflict(&version,translate,"The file appeared while creating its directory. Read its current version before saving.");
        }
    }
    if truth(&path, "is_file")? {
        service.call_method1(
            "_capture_history",
            (
                project_id,
                relative,
                read_bytes.call1((&path,))?,
                mark.call1(("Before save",))?,
            ),
        )?;
    }
    // Original Python encoder (same BOM/newline/raw UTF-8 bytes).
    let data = content.call_method1("encode", ("utf-8",))?;
    let temporary = temporary_path.call1((&path,))?;
    let mut replaced = false;
    // Python owner-supplied temporary write context and platform atomic
    // replace. A lost or failed write is not retried or switched to fallback.
    let outcome = (|| -> PyResult<Option<D<'p>>> {
        write_temp.call1((&temporary, &data))?;
        service.call_method1("path", (project_id, relative))?;
        let verified = current(&path, read_bytes)?;
        if !verified.eq(&version)? {
            return Ok(Some(conflict(
                &verified,
                translate,
                "The file changed while saving. Compare the changes before saving.",
            )?));
        }
        replace_atomic.call1((&temporary, &path))?;
        replaced = true;
        Ok(None)
    })();
    if !replaced {
        // Exact original finally semantics: cleanup failure propagates, even
        // if an earlier write failed. Never delete the source/output file.
        let kwargs = PyDict::new(service.py());
        kwargs.set_item("missing_ok", true)?;
        temporary.call_method("unlink", (), Some(&kwargs))?;
    }
    if let Some(refusal) = outcome? {
        return Ok(refusal);
    }
    service.call_method1(
        "_capture_history",
        (project_id, relative, &data, mark.call1(("Saved",))?),
    )?;
    let out = PyDict::new(service.py());
    out.set_item("status", "saved")?;
    out.set_item("version", hash(&data)?)?;
    let warnings = service.getattr("history_warnings")?;
    if warnings.contains(project_id)? {
        out.set_item("historyWarning", warnings.get_item(project_id)?)?;
    }
    Ok(out)
}

/// Original CheckpointStore.lock held; original key/digest/budget/source
/// validation already performed, original atomic writer and summary called
/// exactly as in the original immutable submission transaction.
#[pyfunction]
fn checkpoint_commit<'p>(
    store: &O<'p>,
    submission_id: &O<'p>,
    request: &O<'p>,
    target: &O<'p>,
    record: &O<'p>,
    atomic_write: &O<'p>,
) -> PyResult<O<'p>> {
    let previous = store.call_method1("submission", (submission_id, request))?;
    if previous.is_truthy()? {
        return Ok(previous);
    }
    atomic_write.call1((target, record))?;
    store.call_method1("summary", (record,))
}
/// Execute only the original fully admitted, dual-lock batch of paths.
/// Original single-file CAS/history writer is still the sole replace writer.
/// On partial failure, roll back only a file whose actual digest still
/// matches the version written by this exact batch.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn batch_write<'p>(
    projects: &O<'p>,
    prepared: &D<'p>,
    read_bytes: &O<'p>,
    write_atomic: &O<'p>,
    mark: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<D<'p>> {
    let py = projects.py();
    let changed = PyDict::new(py);
    let outcome = (|| -> PyResult<()> {
        for (path, item) in prepared.iter() {
            let record = item.get_item(0)?;
            let previous = item.get_item(1)?;
            let content = item.get_item(2)?;
            let project = item.get_item(3)?;
            let relative = item.get_item(4)?;
            let version = if content.is_none() {
                if previous.is_none() || !read_bytes.call1((&path,))?.eq(&previous)? {
                    return Err(contract(
                        error_class,
                        translate,
                        "conflict",
                        "The file changed while saving.",
                    ));
                }
                projects.call_method1(
                    "_capture_history",
                    (
                        &project,
                        &relative,
                        &previous,
                        mark.call1(("Before save",))?,
                    ),
                )?;
                path.call_method0("unlink")?;
                py.None().into_bound(py)
            } else {
                let saved = projects.call_method1(
                    "write",
                    (
                        &project,
                        &relative,
                        &content,
                        record.get_item("baseVersion")?,
                    ),
                )?;
                if !saved.get_item("status")?.eq("saved")? {
                    return Err(PyErr::from_value(
                        error_class.call1(("conflict", saved.get_item("message")?))?,
                    ));
                }
                saved.get_item("version")?
            };
            changed.set_item(path, version)?;
        }
        Ok(())
    })();
    if let Err(original_error) = outcome {
        let failed = PyList::empty(py);
        for (path, version) in changed.iter() {
            let rolled = (|| -> PyResult<bool> {
                let current = if truth(&path, "exists")? {
                    hash(&read_bytes.call1((&path,))?)?
                } else {
                    py.None().into_bound(py)
                };
                if !current.eq(&version)? {
                    return Ok(false);
                }
                let original = prepared.as_any().get_item(&path)?.get_item(1)?;
                if original.is_none() {
                    path.call_method0("unlink")?;
                } else {
                    write_atomic.call1((&path, original))?;
                }
                Ok(true)
            })();
            match rolled {
                Ok(true) => {}
                Ok(false) => failed.append(path.str()?)?,
                Err(error) if error.is_instance_of::<PyOSError>(py) => {
                    failed.append(path.str()?)?
                }
                Err(error) => return Err(error),
            }
        }
        if !failed.is_empty() {
            let joined = py
                .import("builtins")?
                .getattr("str")?
                .call1((", ",))?
                .call_method1("join", (&failed,))?;
            let kwargs = PyDict::new(py);
            kwargs.set_item("file", joined)?;
            let message = translate.call(
                ("Another change prevented restoring {file}.",),
                Some(&kwargs),
            )?;
            let details = PyDict::new(py);
            details.set_item("files", failed)?;
            return Err(PyErr::from_value(
                error_class.call1(("conflict", message, details))?,
            ));
        }
        return Err(original_error);
    }
    Ok(changed)
}

/// Original history path authorization and verified history read (retains
/// BOM) precede the original same source writer/expected digest. The Python
/// async owner retains its original post-write refresh callback.
#[pyfunction]
fn restore_revision<'p>(
    service: &O<'p>,
    project: &O<'p>,
    relative: &O<'p>,
    revision: &O<'p>,
    expected: &O<'p>,
) -> PyResult<O<'p>> {
    service.call_method1("history_path", (project, relative))?;
    let kwargs = PyDict::new(service.py());
    kwargs.set_item("keep_bom", true)?;
    let previous = service.getattr("history")?.call_method(
        "read",
        (project, relative, revision),
        Some(&kwargs),
    )?;
    service.call_method1(
        "write",
        (project, relative, previous.get_item("content")?, expected),
    )
}
#[pymodule]
fn talyx_developer_storage(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(project_write, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_commit, m)?)?;
    m.add_function(wrap_pyfunction!(batch_write, m)?)?;
    m.add_function(wrap_pyfunction!(restore_revision, m)?)?;
    Ok(())
}
