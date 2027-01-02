//! Original Developer document recovery and synchronous state orchestration.
//! Async source reads/writes, project authority and event destination remain
//! original Python. No additional recovery root, writer, provider or lock.
use super::*;

/// Original recovery directory only, original JSON/read_text semantics and
/// original document IDs.
#[pyfunction]
pub(super) fn recovery_load<'p>(root: &O<'p>, loads: &O<'p>) -> PyResult<D<'p>> {
    let records = PyDict::new(root.py());
    let kwargs = PyDict::new(root.py());
    kwargs.set_item("encoding", "utf-8")?;
    for path in root.call_method1("glob", ("*.json",))?.try_iter()? {
        let record = loads.call1((path?.call_method("read_text", (), Some(&kwargs))?,))?;
        records.set_item(record.get_item("documentId")?, record)?;
    }
    Ok(records)
}
fn recovery_path<'p>(service: &O<'p>, id: &O<'p>) -> PyResult<O<'p>> {
    let key = id.call_method1("split", (":",))?.get_item(1)?;
    let name = key.call_method1("__add__", (".json",))?;
    service
        .getattr("root")?
        .call_method1("__truediv__", (name,))
}
fn unlink_missing(path: &O<'_>) -> PyResult<()> {
    let kwargs = PyDict::new(path.py());
    kwargs.set_item("missing_ok", true)?;
    path.call_method("unlink", (), Some(&kwargs))?;
    Ok(())
}
/// Actual original commit: recovery file first, then original record
/// publication and event, then original snapshot. On failed original writer
/// there is no new live buffer or event; same sole atomic callback.
#[pyfunction]
pub(super) fn recovery_commit<'p>(
    service: &O<'p>,
    record: &O<'p>,
    kind: &O<'p>,
    by: &O<'p>,
    atomic_json: &O<'p>,
) -> PyResult<O<'p>> {
    let id = record.get_item("documentId")?;
    let path = recovery_path(service, &id)?;
    if !record
        .get_item("content")?
        .eq(record.get_item("baseContent")?)?
    {
        atomic_json.call1((&path, record))?;
    } else {
        unlink_missing(&path)?;
    }
    service.getattr("records")?.set_item(&id, record)?;
    let event = PyDict::new(service.py());
    event.set_item("documentId", &id)?;
    event.set_item("version", record.get_item("version")?)?;
    event.set_item("kind", kind)?;
    event.set_item("origin", by)?;
    event.set_item("externalState", record.get_item("externalState")?)?;
    service
        .getattr("developer")?
        .call_method1("publish", ("document_changed", event))?;
    service.call_method1("snapshot", (record,))
}
#[pyfunction]
pub(super) fn recovery_purge(service: &O<'_>, id: &O<'_>) -> PyResult<()> {
    // Original explicit purge removes live entry before unlink; preserve
    // existing error semantics rather than retroactively relabel effects.
    service
        .getattr("records")?
        .call_method1("pop", (id, service.py().None()))?;
    unlink_missing(&recovery_path(service, id)?)
}
/// Capture the exact save request under original async lock; original
/// version/readonly guards and original terminal clean/conflict states.
#[pyfunction]
pub(super) fn document_save_prepare<'p>(
    service: &O<'p>,
    value: &O<'p>,
    deepcopy: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<(O<'p>, D<'p>, bool)> {
    let record =
        deepcopy.call1((service.call_method1("record", (value.get_item("documentId")?,))?,))?;
    let expected = value.call_method1("get", ("expectedVersion",))?;
    if !expected.is_none() {
        service.call_method1(
            "check_version",
            (&record, value.get_item("expectedVersion")?),
        )?;
    }
    if record.get_item("readOnly")?.is_truthy()? {
        return Err(contract(
            error_class,
            translate,
            "permission_denied",
            "This source is read-only.",
        ));
    }
    let result = PyDict::new(service.py());
    result.set_item("documentId", record.get_item("documentId")?)?;
    result.set_item("version", record.get_item("version")?)?;
    result.set_item("message", service.py().None())?;
    if record.get_item("conflict")?.is_truthy()? {
        result.set_item("status", "conflict")?;
        result.set_item(
            "message",
            translate.call1(("Compare the external source before saving.",))?,
        )?;
        return Ok((record, result, true));
    }
    if record
        .get_item("content")?
        .eq(record.get_item("baseContent")?)?
        && record.get_item("externalState")?.eq("present")?
    {
        result.set_item("status", "clean")?;
        return Ok((record, result, true));
    }
    Ok((record, result, false))
}
/// After original async source I/O, under same original lock. Saved
/// and journal remember remain original callbacks. Original receipt uses
/// captured generation while preserving newer provider edits at commit.
#[pyfunction]
pub(super) fn document_save_finish<'p>(
    service: &O<'p>,
    record: &O<'p>,
    content: &O<'p>,
    saved: &O<'p>,
    stat: &O<'p>,
    call: &O<'p>,
    result: &O<'p>,
) -> PyResult<D<'p>> {
    let id = record.get_item("documentId")?;
    service.call_method1("saved", (&id, content, saved, stat, call))?;
    if saved.get_item("status")?.eq("saved")? {
        let current = service.call_method1("record", (&id,))?;
        service
            .getattr("changes")?
            .call_method1("remember", (call, record, current, "save"))?;
    }
    let receipt = PyDict::new(service.py());
    receipt.call_method1("update", (result,))?;
    receipt.set_item("status", saved.get_item("status")?)?;
    receipt.set_item("message", saved.call_method1("get", ("message",))?)?;
    Ok(receipt)
}
fn next_document_version<'p>(record: &O<'p>) -> PyResult<O<'p>> {
    record.get_item("version")?.call_method1("__add__", (1,))
}
fn external_base(record: &O<'_>, external: &O<'_>, state: &str) -> PyResult<()> {
    record.set_item("baseContent", external.get_item("content")?)?;
    record.set_item("baseVersion", external.get_item("version")?)?;
    record.set_item("conflict", false)?;
    record.set_item("stat", external.call_method1("get", ("stat",))?)?;
    record.set_item("externalState", state)?;
    Ok(())
}
#[pyfunction]
pub(super) fn document_discard_apply<'p>(
    service: &O<'p>,
    id: &O<'p>,
    record: &O<'p>,
    external: &O<'p>,
) -> PyResult<D<'p>> {
    let removed = !external
        .call_method1("get", ("exists", true))?
        .is_truthy()?;
    if removed {
        service.call_method1("_purge_record", (id,))?;
    } else {
        external_base(record, external, "present")?;
        if !record
            .get_item("content")?
            .eq(external.get_item("content")?)?
        {
            record.set_item("content", external.get_item("content")?)?;
            record.set_item("version", next_document_version(record)?)?;
        }
        service.call_method1("commit", (record, "resolved", "user"))?;
    }
    let result = PyDict::new(service.py());
    result.set_item("documentId", id)?;
    result.set_item("discarded", true)?;
    result.set_item("removed", removed)?;
    Ok(result)
}
#[allow(clippy::too_many_arguments)]
#[pyfunction]
pub(super) fn document_resolve_apply<'p>(
    service: &O<'p>,
    record: &O<'p>,
    external: &O<'p>,
    mode: &O<'p>,
    expected_source_version: &O<'p>,
    by: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<O<'p>> {
    if !external.get_item("version")?.eq(expected_source_version)? {
        return Err(contract(
            error_class,
            translate,
            "conflict",
            "The external version changed again. Compare it before resolving.",
        ));
    }
    let state = if external
        .call_method1("get", ("exists", true))?
        .is_truthy()?
    {
        "present"
    } else {
        "deleted"
    };
    external_base(record, external, state)?;
    if mode.eq("external")?
        && !record
            .get_item("content")?
            .eq(external.get_item("content")?)?
    {
        record.set_item("content", external.get_item("content")?)?;
        record.set_item("version", next_document_version(record)?)?;
    }
    service.call_method1("commit", (record, "resolved", by))
}
/// Original undo decision and exact redo checkpoint candidate. Original
/// async source/history reads, physical undo/recycler and journal remain
/// original; these synchronous values retain the original effects.
#[pyfunction]
pub(super) fn document_revert_flags(
    record: &O<'_>,
    current: &O<'_>,
    writes_source: &O<'_>,
    changed: &O<'_>,
) -> PyResult<(bool, bool, bool, bool)> {
    let disk_exists =
        current.is_truthy()? && current.call_method1("get", ("exists", true))?.is_truthy()?;
    let disk_modified = writes_source.is_truthy()?
        && !current.is_none()
        && !current
            .get_item("version")?
            .eq(changed.get_item("sourceVersion")?)?;
    let buffer_modified = !record
        .get_item("content")?
        .eq(changed.get_item("content")?)?;
    Ok((
        disk_exists,
        disk_modified,
        buffer_modified,
        disk_modified || buffer_modified,
    ))
}
#[pyfunction]
pub(super) fn document_redo_snapshot<'p>(
    record: &O<'p>,
    current: &O<'p>,
    disk_modified: bool,
    buffer_modified: bool,
    deepcopy: &O<'p>,
) -> PyResult<D<'p>> {
    let out = PyDict::new(record.py());
    out.set_item("capturedDocumentId", record.get_item("documentId")?)?;
    out.set_item("source", deepcopy.call1((record.get_item("source")?,))?)?;
    out.set_item("name", record.get_item("name")?)?;
    out.set_item("version", record.get_item("version")?)?;
    out.set_item(
        "content",
        if disk_modified && !buffer_modified && !current.is_none() {
            current.get_item("content")?
        } else {
            record.get_item("content")?
        },
    )?;
    out.set_item(
        "baseContent",
        if !current.is_none() {
            current.get_item("content")?
        } else {
            record.get_item("baseContent")?
        },
    )?;
    out.set_item(
        "sourceVersion",
        if !current.is_none() {
            current.get_item("version")?
        } else {
            record.get_item("baseVersion")?
        },
    )?;
    Ok(out)
}
#[pyfunction]
pub(super) fn document_revert_disk_text<'p>(
    content: &O<'p>,
    snapshot: &O<'p>,
    digest: &O<'p>,
) -> PyResult<O<'p>> {
    let bom = PyString::new(content.py(), "\u{feff}").call_method1("__add__", (content,))?;
    if digest
        .call1((&bom,))?
        .eq(snapshot.get_item("sourceVersion")?)?
    {
        Ok(bom)
    } else {
        Ok(content.clone())
    }
}
#[pyfunction]
pub(super) fn document_revert_finish(
    service: &O<'_>,
    record: &O<'_>,
    snapshot: &O<'_>,
    writes_source: &O<'_>,
    version: &O<'_>,
) -> PyResult<()> {
    if writes_source.is_truthy()? {
        record.set_item("baseContent", snapshot.get_item("baseContent")?)?;
        record.set_item("baseVersion", version)?;
        record.set_item(
            "externalState",
            if version.is_none() {
                "deleted"
            } else {
                "present"
            },
        )?;
    }
    record.set_item("content", snapshot.get_item("content")?)?;
    record.set_item("conflict", false)?;
    record.set_item("version", next_document_version(record)?)?;
    service.call_method1("commit", (record, "changed", "source"))?;
    Ok(())
}
#[pyfunction]
pub(super) fn document_unsaved<'p>(service: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let result = PyList::empty(service.py());
    for record in service
        .getattr("records")?
        .call_method0("values")?
        .try_iter()?
    {
        let record = record?;
        if !record
            .get_item("content")?
            .eq(record.get_item("baseContent")?)?
        {
            result.append(record)?;
        }
    }
    Ok(result)
}
/// Original watcher candidates before the original threaded stat read and
/// original async lock/refresh. Exclude original removed project registry.
#[pyfunction]
pub(super) fn document_refresh_candidates<'p>(service: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let result = PyList::empty(service.py());
    let snapshot = service
        .getattr("records")?
        .call_method0("values")?
        .try_iter()?
        .collect::<PyResult<Vec<_>>>()?;
    for record in snapshot {
        let source = record.get_item("source")?;
        if source.get_item("kind")?.eq("file")? {
            let project = source.call_method1("get", ("projectId",))?;
            if !service
                .getattr("projects")?
                .getattr("removed_projects")?
                .contains(&project)?
            {
                result.append(PyTuple::new(
                    service.py(),
                    [
                        record.get_item("documentId")?,
                        record.get_item("uri")?,
                        project,
                    ],
                )?)?;
            }
        }
    }
    Ok(result)
}
#[pyfunction]
pub(super) fn document_refresh_finish(
    service: &O<'_>,
    id: &O<'_>,
    record: &O<'_>,
    updated: &O<'_>,
    changed: &O<'_>,
) -> PyResult<()> {
    if changed.is_truthy()? || !record.get_item("error")?.is_none() {
        updated.set_item("error", service.py().None())?;
        service.call_method1("commit", (updated, "changed", "disk"))?;
    } else {
        service.getattr("records")?.set_item(id, updated)?;
    }
    Ok(())
}
#[pyfunction]
pub(super) fn document_refresh_error(
    service: &O<'_>,
    record: &O<'_>,
    updated: &O<'_>,
    message: &O<'_>,
) -> PyResult<()> {
    if !record.get_item("error")?.eq(message)? {
        let copy = PyDict::new(service.py());
        copy.call_method1("update", (updated,))?;
        copy.set_item("error", message)?;
        service.call_method1("commit", (copy, "changed", "source"))?;
    }
    Ok(())
}
