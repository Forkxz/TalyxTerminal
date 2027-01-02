//! Actual Developer source CAS and checkpoint commit orchestration.
//! All path authorization and portable file primitives are the original
//! Python owner. Called under its same lock; no new path API or file writer.
use pyo3::{prelude::*, types::PyDict};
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
    1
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
#[pymodule]
fn talyx_developer_storage(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(project_write, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_commit, m)?)?;
    Ok(())
}
