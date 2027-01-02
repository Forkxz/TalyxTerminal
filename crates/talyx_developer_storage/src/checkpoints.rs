//! Immutable Developer document checkpoint domain. The original store holds
//! the same RLock; original JSON/hash/Path methods preserve opaque provider
//! values, file format and platform behavior. No second storage owner.
use super::*;
use pyo3::exceptions::{PyKeyError, PyValueError};

fn checkpoint_path<'p>(store: &O<'p>, id: &O<'p>) -> PyResult<O<'p>> {
    store
        .getattr("root")?
        .call_method1("__truediv__", (id.call_method1("__add__", (".json",))?,))
}

#[pyfunction]
pub(super) fn checkpoint_load<'p>(
    store: &O<'p>,
    id: &O<'p>,
    digest: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<O<'p>> {
    let py = store.py();
    if !id.is_instance_of::<PyString>()
        || py
            .import("re")?
            .call_method1("fullmatch", (r"[0-9a-f]{64}", id))?
            .is_none()
    {
        return Err(contract(
            error_class,
            translate,
            "invalid_input",
            "The saved document checkpoint reference is invalid.",
        ));
    }
    let path = checkpoint_path(store, id)?;
    if !truth(&path, "is_file")? {
        return Ok(py.None().into_bound(py));
    }
    let damaged = || {
        contract(
            error_class,
            translate,
            "checkpoint_damaged",
            "The saved source checkpoint could not be read. Keep the workspace and current edits.",
        )
    };
    let loaded: PyResult<O<'p>> = (|| {
        let kwargs = PyDict::new(py);
        kwargs.set_item("encoding", "utf-8")?;
        let raw = path.call_method("read_text", (), Some(&kwargs))?;
        let record = py.import("json")?.call_method1("loads", (raw,))?;
        let valid = record.get_item("formatVersion")?.eq(1)?
            && record
                .get_item("checkpoint")?
                .get_item("checkpointId")?
                .eq(id)?
            && digest
                .call1((record.get_item("documents")?,))?
                .eq(record.get_item("checkpoint")?.get_item("digest")?)?;
        if !valid {
            return Err(PyValueError::new_err("integrity"));
        }
        Ok(record)
    })();
    match loaded {
        Ok(record) => Ok(record),
        Err(error)
            if error.is_instance_of::<PyValueError>(py)
                || error.is_instance_of::<PyKeyError>(py)
                || error.is_instance_of::<PyOSError>(py) =>
        {
            Err(damaged())
        }
        Err(error) => Err(error),
    }
}

#[pyfunction]
pub(super) fn checkpoint_summary<'p>(record: &O<'p>) -> PyResult<D<'p>> {
    let py = record.py();
    let documents = PyList::empty(py);
    for item in record.get_item("documents")?.try_iter()? {
        let item = item?;
        let selected = PyDict::new(py);
        for (key, value) in item.downcast::<PyDict>()?.iter() {
            if !key.eq("content")? && !key.eq("baseContent")? {
                selected.set_item(key, value)?;
            }
        }
        documents.append(selected)?;
    }
    let out = PyDict::new(py);
    out.set_item("checkpoint", record.get_item("checkpoint")?)?;
    out.set_item("documents", documents)?;
    Ok(out)
}
#[pyfunction]
pub(super) fn checkpoint_submission<'p>(
    store: &O<'p>,
    submission: &O<'p>,
    request: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<O<'p>> {
    let record = store.call_method1("_load", (store.call_method1("key", (submission,))?,))?;
    if !record.is_truthy()? {
        return Ok(store.py().None().into_bound(store.py()));
    }
    if !record.get_item("request")?.eq(request)? {
        return Err(contract(
            error_class,
            translate,
            "conflict",
            "This checkpoint submission already captured a different document selection. Use a new submission identity.",
        ));
    }
    Ok(store.call_method1("summary", (record,))?)
}
#[pyfunction]
pub(super) fn checkpoint_read<'p>(
    store: &O<'p>,
    checkpoint: &O<'p>,
    keys: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<D<'p>> {
    let record = store.call_method1(
        "_load",
        (checkpoint.call_method1("get", ("checkpointId",))?,),
    )?;
    if !record.is_truthy()? {
        return Err(contract(
            error_class,
            translate,
            "source_unavailable",
            "The saved source checkpoint is unavailable. Keep the workspace and current edits.",
        ));
    }
    let reference = record.get_item("checkpoint")?;
    if !reference.eq(checkpoint)? {
        return Err(contract(
            error_class,
            translate,
            "checkpoint_damaged",
            "The saved source checkpoint reference does not match its content.",
        ));
    }
    let py = store.py();
    let selection = if keys.is_none() {
        None
    } else {
        let selected = PySet::empty(py)?;
        for key in keys.try_iter()? {
            selected.add(key?)?;
        }
        Some(selected)
    };
    let documents = PyList::empty(py);
    let source_keys = PySet::empty(py)?;
    for item in record.get_item("documents")?.try_iter()? {
        let item = item?;
        let key = item.get_item("sourceKey")?;
        source_keys.add(&key)?;
        if selection.is_none() || selection.as_ref().unwrap().contains(key)? {
            documents.append(item)?;
        }
    }
    if let Some(selection) = selection {
        if selection
            .call_method1("difference", (&source_keys,))?
            .is_truthy()?
        {
            return Err(contract(
                error_class,
                translate,
                "source_unavailable",
                "A selected document is absent from this source checkpoint.",
            ));
        }
    }
    let output = PyDict::new(py);
    output.set_item("checkpoint", reference)?;
    output.set_item("documents", documents)?;
    Ok(output)
}
#[pyfunction]
pub(super) fn checkpoint_release(
    store: &O<'_>,
    checkpoint: &O<'_>,
    translate: &O<'_>,
    error_class: &O<'_>,
) -> PyResult<()> {
    let id = checkpoint.get_item("checkpointId")?;
    let record = store.call_method1("_load", (&id,))?;
    if !record.is_none() {
        if !record.get_item("checkpoint")?.eq(checkpoint)? {
            return Err(contract(
                error_class,
                translate,
                "checkpoint_damaged",
                "The retained document checkpoint differs from its reference",
            ));
        }
        checkpoint_path(store, &id)?.call_method0("unlink")?;
    }
    Ok(())
}
fn captured<'p>(record: &O<'p>) -> PyResult<D<'p>> {
    let out = PyDict::new(record.py());
    out.set_item("capturedDocumentId", record.get_item("documentId")?)?;
    for key in ["source", "name", "content", "version", "baseContent"] {
        out.set_item(key, record.get_item(key)?)?;
    }
    out.set_item("sourceVersion", record.get_item("baseVersion")?)?;
    Ok(out)
}
/// Original DocumentService.lock held throughout capture and commit.
#[pyfunction]
pub(super) fn checkpoint_capture<'p>(
    documents: &O<'p>,
    submission: &O<'p>,
    request: &O<'p>,
) -> PyResult<O<'p>> {
    let records = PyList::empty(documents.py());
    for item in request.try_iter()? {
        let item = item?;
        let record = documents.call_method1("record", (item.get_item("documentId")?,))?;
        documents.call_method1(
            "check_version",
            (&record, item.get_item("expectedVersion")?),
        )?;
        records.append(captured(&record)?)?;
    }
    documents
        .getattr("checkpoints")?
        .call_method1("create", (submission, request, records))
}
/// Original awaited provider open occurs first; DocumentService.lock held.
/// Update the original result in order (including preserved checkpoint on an
/// original ContractError); original set_content remains sole buffer writer.
#[pyfunction]
pub(super) fn checkpoint_restore_apply<'p>(
    documents: &O<'p>,
    document_id: &O<'p>,
    saved: &O<'p>,
    resolutions: &O<'p>,
    result: &D<'p>,
    call: &O<'p>,
    origin: &O<'p>,
    translate: &O<'p>,
) -> PyResult<()> {
    let py = documents.py();
    let record = py.import("copy")?.call_method1(
        "deepcopy",
        (documents.call_method1("record", (document_id,))?,),
    )?;
    let version = record.get_item("version")?;
    let source_version = record.get_item("baseVersion")?;
    result.set_item("version", &version)?;
    result.set_item("sourceVersion", &source_version)?;
    let selection = resolutions.call_method1("get", (saved.get_item("sourceKey")?,))?;
    let explicit = selection.is_truthy()?;
    // Preserve Python equality and short circuit for opaque source versions.
    let matches = source_version.eq(saved.get_item("sourceVersion")?)?;
    let accepted = if explicit {
        version.eq(selection.get_item("expectedVersion")?)?
            && source_version.eq(selection.get_item("expectedSourceVersion")?)?
    } else {
        matches
            && !record.get_item("conflict")?.is_truthy()?
            && ((record
                .get_item("documentId")?
                .eq(saved.get_item("capturedDocumentId")?)?
                && version.eq(saved.get_item("version")?)?)
                || (record
                    .get_item("content")?
                    .eq(record.get_item("baseContent")?)?
                    && record
                        .get_item("baseContent")?
                        .eq(saved.get_item("baseContent")?)?))
    };
    if record.get_item("readOnly")?.is_truthy()? {
        result.set_item("status", "read_only")?;
        result.set_item("message", translate.call1(("This source is read-only.",))?)?;
    } else if record.get_item("content")?.eq(saved.get_item("content")?)?
        && !record.get_item("conflict")?.is_truthy()?
        && record.get_item("externalState")?.eq("present")?
    {
        result.set_item("status", "unchanged")?;
    } else if !accepted {
        result.set_item("status", "conflict")?;
        result.set_item(
            "message",
            translate.call1((
                "Current input and the saved version are both kept. Compare before replacing.",
            ))?,
        )?;
    } else {
        if explicit {
            let id = py.import("uuid")?.call_method0("uuid4")?.getattr("hex")?;
            let prefix = PyString::new(py, "restore:");
            let submission = prefix.call_method1("__add__", (id,))?;
            let captures = PyList::empty(py);
            captures.append(captured(&record)?)?;
            let preserved = documents
                .getattr("checkpoints")?
                .call_method1("create", (submission, PyList::empty(py), captures))?;
            result.set_item("preservedCheckpoint", preserved.get_item("checkpoint")?)?;
        }
        let restored = documents.call_method1(
            "set_content",
            (record, saved.get_item("content")?, origin.call1((call,))?),
        )?;
        result.set_item("status", "restored")?;
        result.set_item("version", restored.get_item("version")?)?;
    }
    Ok(())
}
