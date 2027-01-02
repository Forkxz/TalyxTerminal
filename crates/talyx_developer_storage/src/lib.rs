//! Actual Developer source CAS and checkpoint commit orchestration.
//! All path authorization and portable file primitives are the original
//! Python owner. Called under its same lock; no new path API or file writer.
use pyo3::{
    exceptions::{PyOSError, PyUnicodeError},
    prelude::*,
    types::{PyDict, PyList, PySet, PyString, PyTuple},
};
type O<'p> = Bound<'p, PyAny>;
type D<'p> = Bound<'p, PyDict>;
mod checkpoints;
use checkpoints::*;
mod recovery;
use recovery::*;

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
    8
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
/// Project index registration lifecycle under original ProjectService RLock.
/// Path expansion, creation, authorization, identity and atomic persistence
/// remain original portable Python primitives. Only original dictionaries.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn project_open<'p>(
    service: &O<'p>,
    root: &O<'p>,
    create: &O<'p>,
    name: &O<'p>,
    identity: &O<'p>,
    normcase: &O<'p>,
    path_cls: &O<'p>,
    uuid: &O<'p>,
    default_name: &O<'p>,
) -> PyResult<O<'p>> {
    let projects = service.getattr("projects")?.downcast_into::<PyDict>()?;
    let removed_projects = service
        .getattr("removed_projects")?
        .downcast_into::<PyDict>()?;
    let root_str = root.str()?;
    let normalized = normcase.call1((&root_str,))?;
    for (_, project) in projects.iter() {
        if normalized.eq(normcase.call1((project.get_item("root")?,))?)? {
            project.set_item("rootIdentity", identity.call1((root,))?)?;
            if name.is_truthy()? {
                project.set_item("name", name)?;
            }
            // Same explicit rebind/persist path and original exception policy.
            service.call_method0("_persist")?;
            return service.call_method1("summary", (project,));
        }
    }
    // Original deepest enclosing project, stable first on tie.
    if !create.is_truthy()? {
        let mut enclosing: Option<(usize, O<'p>)> = None;
        for (_, project) in projects.iter() {
            let registered = project.get_item("root")?;
            if root
                .call_method1("is_relative_to", (path_cls.call1((&registered,))?,))?
                .is_truthy()?
            {
                let len = registered.len()?;
                if enclosing.as_ref().is_none_or(|(n, _)| len > *n) {
                    enclosing = Some((len, project));
                }
            }
        }
        if let Some((_, project)) = enclosing {
            return service.call_method1("summary", (project,));
        }
    }
    let mut id = uuid.call0()?.getattr("hex")?;
    let chosen_name = if name.is_truthy()? {
        name.clone()
    } else {
        default_name.call1((root,))?
    };
    let mut project = PyDict::new(service.py());
    project.set_item("projectId", &id)?;
    project.set_item("name", chosen_name)?;
    project.set_item("root", root_str)?;
    project.set_item("kind", "local")?;
    project.set_item("rootIdentity", identity.call1((root,))?)?;
    for (removed_id, removed) in removed_projects.iter() {
        if normalized.eq(normcase.call1((removed.get_item("root")?,))?)? {
            id = removed_id;
            let restored = PyDict::new(service.py());
            for (key, value) in removed.downcast::<PyDict>()?.iter() {
                if !key.eq("removedAt")? && !key.eq("removalMode")? {
                    restored.set_item(key, value)?;
                }
            }
            restored.set_item("rootIdentity", identity.call1((root,))?)?;
            project = restored;
            break;
        }
    }
    projects.set_item(&id, &project)?;
    let removed = removed_projects.call_method1("pop", (&id, service.py().None()))?;
    if let Err(error) = service.call_method0("_persist") {
        if error.is_instance_of::<PyOSError>(service.py()) {
            projects.del_item(&id)?;
            if !removed.is_none() {
                removed_projects.set_item(&id, &removed)?;
            }
        }
        return Err(error);
    }
    service.call_method1("summary", (project,))
}
/// Restore only original index state, under original caller's lock. No
/// filesystem removal action; original recycler/identity guards stay Python.
#[pyfunction]
fn project_restore_index(
    service: &O<'_>,
    project_id: &O<'_>,
    project: &O<'_>,
    previous: &O<'_>,
) -> PyResult<()> {
    let projects = service.getattr("projects")?;
    let removed = service.getattr("removed_projects")?;
    projects.set_item(project_id, project)?;
    removed.call_method1("pop", (project_id,))?;
    if !previous.is_none() {
        removed.set_item(project_id, previous)?;
    }
    Ok(())
}
/// Commit the original selected listing change, before any source-side action.
/// Original owner supplied selected project, mode, timestamp and approved ACL,
/// invokes recycler only afterward, and translates errors as before.
#[pyfunction]
fn project_remove_index<'p>(
    service: &O<'p>,
    project_id: &O<'p>,
    project: &O<'p>,
    mode: &O<'p>,
    removed_at: &O<'p>,
) -> PyResult<O<'p>> {
    let projects = service.getattr("projects")?;
    let removed = service.getattr("removed_projects")?;
    let previous = removed.call_method1("get", (project_id,))?;
    projects.call_method1("pop", (project_id,))?;
    let record = PyDict::new(service.py());
    record.call_method1("update", (project,))?;
    record.set_item("removedAt", removed_at)?;
    record.set_item("removalMode", mode)?;
    removed.set_item(project_id, &record)?;
    if let Err(error) = service.call_method0("_persist") {
        if error.is_instance_of::<PyOSError>(service.py()) {
            project_restore_index(service, project_id, project, &previous)?;
        }
        return Err(error);
    }
    Ok(previous)
}
/// Original selected root and path authorization, using original portable
/// Path/PurePosixPath/identity semantics. No raw OS path API, new authority,
/// external path search, or bypass of the original registered project.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn project_path<'p>(
    service: &O<'p>,
    project_id: &O<'p>,
    relative: &O<'p>,
    path_cls: &O<'p>,
    pure_cls: &O<'p>,
    identity: &O<'p>,
    normcase: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<O<'p>> {
    let project = service.call_method1("get", (project_id,))?;
    let root = path_cls
        .call1((project.get_item("root")?,))?
        .call_method0("resolve")?;
    if !truth(&root, "is_dir")? {
        return Err(contract(
            error_class,
            translate,
            "source_unavailable",
            "The project directory is unavailable.",
        ));
    }
    let current_identity = identity.call1((&root,))?;
    let registered_identity = project.call_method1("get", ("rootIdentity",))?;
    if registered_identity.is_truthy()?
        && !project.get_item("rootIdentity")?.eq(&current_identity)?
    {
        return Err(contract(
            error_class,
            translate,
            "source_replaced",
            "The project directory was replaced. Reopen the directory before changing files.",
        ));
    }
    let pure = pure_cls.call1((relative.call_method1("replace", ("\\", "/"))?,))?;
    let parts = pure.getattr("parts")?;
    let mut invalid = truth(&pure, "is_absolute")? || parts.contains("..")?;
    if !invalid {
        for part in parts.try_iter()? {
            let part = part?;
            if part.contains(":")? || part.contains("\0")? {
                invalid = true;
                break;
            }
        }
    }
    if invalid {
        return Err(contract(
            error_class,
            translate,
            "invalid_input",
            "The file path must stay inside this project.",
        ));
    }
    if project.call_method1("get", ("readOnly",))?.is_truthy()?
        && !normcase
            .call1((relative,))?
            .eq(normcase.call1((project.get_item("referenceFile")?,))?)?
    {
        return Err(contract(
            error_class,
            translate,
            "permission_denied",
            "This context grants access only to the selected reference file.",
        ));
    }
    let tuple = parts.downcast::<PyTuple>()?;
    let path = root
        .call_method1("__truediv__", (path_cls.call(tuple, None)?,))?
        .call_method0("resolve")?;
    if !path.call_method1("is_relative_to", (&root,))?.is_truthy()? {
        return Err(contract(
            error_class,
            translate,
            "permission_denied",
            "The linked file is outside this project.",
        ));
    }
    Ok(path)
}
/// Original authorized stat; actual platform stat and canonical URI remain
/// original callbacks. The version/identity fields have original order.
#[pyfunction]
fn project_stat<'p>(
    service: &O<'p>,
    project_id: &O<'p>,
    relative: &O<'p>,
    canonical_uri: &O<'p>,
    identity: &O<'p>,
) -> PyResult<D<'p>> {
    let path = service.call_method1("path", (project_id, relative))?;
    let row = PyDict::new(service.py());
    row.set_item("path", relative)?;
    if !truth(&path, "exists")? {
        row.set_item("uri", canonical_uri.call1((&path,))?)?;
        row.set_item("exists", false)?;
        row.set_item("kind", "missing")?;
        row.set_item("version", service.py().None())?;
        row.set_item("size", 0)?;
        return Ok(row);
    }
    let stat = path.call_method0("stat")?;
    let directory = truth(&path, "is_dir")?;
    row.set_item("uri", canonical_uri.call1((&path,))?)?;
    row.set_item("exists", true)?;
    row.set_item("kind", if directory { "directory" } else { "file" })?;
    row.set_item(
        "version",
        PyString::new(service.py(), "{}:{}:{}").call_method1(
            "format",
            (
                stat.getattr("st_mtime_ns")?,
                stat.getattr("st_size")?,
                stat.getattr("st_ino")?,
            ),
        )?,
    )?;
    row.set_item("size", stat.getattr("st_size")?)?;
    row.set_item("identity", identity.call1((&path,))?)?;
    Ok(row)
}
/// Original enumeration of exactly the authorized directory. Each child is
/// passed through the same stat/path checks; unavailable rows preserve the
/// original lexical URI (not target content). Original sort owner unchanged.
#[pyfunction]
fn project_children<'p>(
    service: &O<'p>,
    project_id: &O<'p>,
    relative: &O<'p>,
    pure_cls: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let path = service.call_method1("path", (project_id, relative))?;
    if !truth(&path, "is_dir")? {
        return Err(contract(
            error_class,
            translate,
            "source_unavailable",
            "This directory is unavailable.",
        ));
    }
    let rows = PyList::empty(service.py());
    for child in path.call_method0("iterdir")?.try_iter()? {
        let child = child?;
        let name = pure_cls
            .call1((relative,))?
            .call_method1("__truediv__", (child.getattr("name")?,))?
            .call_method0("as_posix")?;
        match service.call_method1("stat", (project_id, &name)) {
            Ok(stat) => rows.append(stat)?,
            Err(error)
                if error.is_instance_of::<PyOSError>(service.py())
                    || error.is_instance(service.py(), error_class) =>
            {
                let unavailable = PyDict::new(service.py());
                unavailable.set_item("path", name)?;
                unavailable.set_item("kind", "unavailable")?;
                unavailable.set_item("exists", true)?;
                unavailable.set_item("version", service.py().None())?;
                unavailable.set_item("size", 0)?;
                unavailable.set_item("uri", child.call_method0("as_uri")?)?;
                rows.append(unavailable)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(rows)
}
/// Original RLock held by caller. Same path and stat checks, size gate,
/// portable shared read, exact decoder and original history callback.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn project_read<'p>(
    service: &O<'p>,
    project_id: &O<'p>,
    relative: &O<'p>,
    read_bytes: &O<'p>,
    decode: &O<'p>,
    mark: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<D<'p>> {
    let path = service.call_method1("path", (project_id, relative))?;
    let stat = service.call_method1("stat", (project_id, relative))?;
    if !stat.get_item("kind")?.eq("file")? {
        return Err(contract(
            error_class,
            translate,
            "source_unavailable",
            "This file is unavailable.",
        ));
    }
    if stat.get_item("size")?.gt(16 * 1024 * 1024)? {
        return Err(contract(
            error_class,
            translate,
            "resource_too_large",
            "This file is too large for the text editor. Open it in an external editor.",
        ));
    }
    let data = read_bytes.call1((&path,))?;
    let binary = || {
        contract(
            error_class,
            translate,
            "binary_resource",
            "This resource is preserved on disk. Open it with an external application.",
        )
    };
    let content = match decode.call1((&data,)) {
        Ok(content) => content,
        Err(error) if error.is_instance_of::<PyUnicodeError>(service.py()) => return Err(binary()),
        Err(error) => return Err(error),
    };
    if content.contains("\0")? {
        return Err(binary());
    }
    if !service
        .call_method1("get", (project_id,))?
        .call_method1("get", ("readOnly",))?
        .is_truthy()?
    {
        service.call_method1(
            "_capture_history",
            (
                project_id,
                relative,
                &data,
                mark.call1(("External change",))?,
            ),
        )?;
    }
    let out = PyDict::new(service.py());
    out.call_method1("update", (stat,))?;
    out.set_item("content", content)?;
    out.set_item("version", hash(&data)?)?;
    Ok(out)
}
/// Original selected synthetic reference availability and stable identity;
/// the caller acquires original RLock before enrolling in its original map.
#[pyfunction]
fn reference_key<'p>(
    file: &O<'p>,
    identity: &O<'p>,
    normcase: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<(O<'p>, O<'p>)> {
    if !truth(file, "is_file")? {
        return Err(contract(
            error_class,
            translate,
            "source_unavailable",
            "This reference file is unavailable.",
        ));
    }
    let parent_identity = identity.call1((file.getattr("parent")?,))?;
    let normalized = normcase.call1((file.str()?,))?;
    let value = normalized
        .call_method1("__add__", (":",))?
        .call_method1("__add__", (&parent_identity,))?;
    let digest = hash(&value.call_method0("encode")?)?;
    let id = PyString::new(file.py(), "reference-").call_method1(
        "__add__",
        (digest.get_item(pyo3::types::PySlice::new(file.py(), 0, 32, 1))?,),
    )?;
    Ok((id, parent_identity))
}
/// Only original owner's non-project reference map under the original RLock.
/// No additional file or root authority.
#[pyfunction]
fn reference_enroll<'p>(
    service: &O<'p>,
    file: &O<'p>,
    id: &O<'p>,
    parent_identity: &O<'p>,
) -> PyResult<O<'p>> {
    let project = PyDict::new(service.py());
    project.set_item("projectId", id)?;
    project.set_item("name", file.getattr("name")?)?;
    project.set_item("root", file.getattr("parent")?.str()?)?;
    project.set_item("kind", "reference")?;
    project.set_item("rootIdentity", parent_identity)?;
    project.set_item("readOnly", true)?;
    project.set_item("referenceFile", file.getattr("name")?)?;
    let enlisted = service
        .getattr("references")?
        .call_method1("setdefault", (id, project))?;
    service.call_method1("summary", (enlisted,))
}
/// Original caller resolved URI via platform file_path once. Exact registered
/// project/reference matching, deepest stable ordering and previous-root alias
/// rules. Every selected existing path re-enters original path authorization.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn project_locate<'p>(
    service: &O<'p>,
    file: &O<'p>,
    project_id: &O<'p>,
    register: &O<'p>,
    reference: &O<'p>,
    path_cls: &O<'p>,
    normcase: &O<'p>,
    canonical_uri: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<D<'p>> {
    let mut file = file.clone();
    let explicit = project_id.is_truthy()?;
    let allow_register = register.is_truthy()?;
    let refs = service.getattr("references")?;
    if explicit
        && project_id
            .call_method1("startswith", ("reference-",))?
            .is_truthy()?
        && !refs.contains(project_id)?
    {
        let restored = service.call_method1("_reference", (&file,))?;
        if !restored.get_item("projectId")?.eq(project_id)? {
            return Err(contract(
                error_class,
                translate,
                "source_replaced",
                "The reference directory changed. Open the reference again.",
            ));
        }
    }
    let mut candidates = Vec::new();
    if explicit {
        candidates.push(service.call_method1("get", (project_id,))?);
    } else {
        candidates.extend(
            service
                .call_method0("list")?
                .try_iter()?
                .collect::<PyResult<Vec<_>>>()?,
        );
        if !allow_register {
            for project in refs.call_method0("values")?.try_iter()? {
                candidates.push(service.call_method1("summary", (project?,))?);
            }
        }
    }
    let mut ranked = Vec::new();
    for project in candidates {
        ranked.push((project.get_item("root")?.len()?, project));
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, project) in ranked {
        let root = path_cls
            .call1((project.get_item("root")?,))?
            .call_method0("resolve")?;
        let previous = project.call_method1("get", ("previousRoot",))?;
        if explicit
            && previous.is_truthy()?
            && file
                .call_method1("is_relative_to", (&previous,))?
                .is_truthy()?
        {
            file = root.call_method1(
                "__truediv__",
                (file.call_method1("relative_to", (&previous,))?,),
            )?;
        }
        if !file.call_method1("is_relative_to", (&root,))?.is_truthy()? {
            continue;
        }
        if project.call_method1("get", ("readOnly",))?.is_truthy()? {
            let selected =
                root.call_method1("__truediv__", (project.get_item("referenceFile")?,))?;
            if !normcase
                .call1((file.str()?,))?
                .eq(normcase.call1((selected.str()?,))?)?
            {
                continue;
            }
        }
        let relative = file
            .call_method1("relative_to", (&root,))?
            .call_method0("as_posix")?;
        service.call_method1("path", (project.get_item("projectId")?, &relative))?;
        let out = PyDict::new(service.py());
        out.set_item("project", project)?;
        out.set_item("path", relative)?;
        out.set_item("uri", canonical_uri.call1((&file,))?)?;
        return Ok(out);
    }
    if allow_register {
        let project = if reference.is_truthy()? {
            service.call_method1("_reference", (&file,))?
        } else {
            service.call_method1("open", (file.getattr("parent")?.str()?,))?
        };
        let out = PyDict::new(service.py());
        out.set_item("project", project)?;
        out.set_item("path", file.getattr("name")?)?;
        out.set_item("uri", canonical_uri.call1((&file,))?)?;
        return Ok(out);
    }
    Err(contract(
        error_class,
        translate,
        "source_unavailable",
        "This file does not belong to an open project.",
    ))
}
/// Actual original shared buffer identity; original identity encoding/hash
/// callback and original records dict preserve existing identity and order.
#[pyfunction]
fn document_existing<'p>(
    service: &O<'p>,
    source: &O<'p>,
    source_identity: &O<'p>,
) -> PyResult<O<'p>> {
    let identity = source_identity.call1((source,))?;
    for record in service
        .getattr("records")?
        .call_method0("values")?
        .try_iter()?
    {
        let record = record?;
        if source_identity
            .call1((record.get_item("source")?,))?
            .eq(&identity)?
        {
            return Ok(record);
        }
    }
    Ok(service.py().None().into_bound(service.py()))
}
/// Select exactly the original enabled provider snapshot. No invocation,
/// credentials, authorization/permission override or provider lookup outside
/// the user's original Developer instance.
#[pyfunction]
fn document_provider(
    developer: &O<'_>,
    source: &O<'_>,
    translate: &O<'_>,
    error_class: &O<'_>,
) -> PyResult<bool> {
    let parts = source
        .get_item("providerId")?
        .call_method1("partition", (":",))?;
    let module = parts.get_item(0)?;
    let provider = parts.get_item(2)?;
    let mut first = None;
    let implementations = developer.call_method1("implementations", ("document_source",))?;
    for item in implementations.try_iter()? {
        let item = item?;
        if item.get_item("moduleId")?.eq(&module)?
            && item.get_item("id")?.eq(&provider)?
            && first.is_none()
        {
            first = Some(item);
        }
    }
    if let Some(item) = first {
        return item
            .get_item("descriptor")?
            .call_method1("get", ("readOnly",))?
            .is_truthy();
    }
    Err(contract(
        error_class,
        translate,
        "unavailable",
        "Choose an available document source provider.",
    ))
}
/// Prepare file source/context at original owner and original async lock,
/// using same canonical/locate/path callbacks. Caller deep-copied source.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn document_file_context<'p>(
    service: &O<'p>,
    source: &O<'p>,
    value: &O<'p>,
    register: &O<'p>,
    file_path: &O<'p>,
    canonical_uri: &O<'p>,
    path_cls: &O<'p>,
) -> PyResult<Bound<'p, PyTuple>> {
    let uri = canonical_uri.call1((file_path.call1((source.get_item("uri")?,))?,))?;
    source.set_item("uri", &uri)?;
    let kwargs = PyDict::new(service.py());
    kwargs.set_item("register", register)?;
    kwargs.set_item(
        "reference",
        value.call_method1("get", ("reference", false))?,
    )?;
    let located = service.getattr("projects")?.call_method(
        "locate",
        (&uri, source.call_method1("get", ("projectId",))?),
        Some(&kwargs),
    )?;
    let project = located.get_item("project")?;
    let uri = located.get_item("uri")?;
    let name = path_cls
        .call1((located.get_item("path")?,))?
        .getattr("name")?;
    let source = PyDict::new(service.py());
    source.set_item("kind", "file")?;
    source.set_item("uri", &uri)?;
    source.set_item("projectId", project.get_item("projectId")?)?;
    let context = PyDict::new(service.py());
    context.set_item("contextId", project.get_item("contextId")?)?;
    context.set_item("projectId", project.get_item("projectId")?)?;
    context.set_item("rootUri", project.get_item("rootUri")?)?;
    context.set_item("languageMaterials", PyList::empty(service.py()))?;
    let readonly = project.call_method1("get", ("readOnly",))?.is_truthy()?;
    PyTuple::new(
        service.py(),
        [
            source.into_any(),
            uri,
            name,
            context.into_any(),
            readonly.into_pyobject(service.py())?.to_owned().into_any(),
        ],
    )
}
/// Real original document admission after the original awaited source_read.
/// The original caller holds async lock; original existing/reloaded, UUID,
/// copy and source identity semantics are retained. Returned candidate is
/// committed once by original Python recovery writer/event publisher.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn document_admit<'p>(
    service: &O<'p>,
    source: &O<'p>,
    loaded: &O<'p>,
    existing: &O<'p>,
    register: &O<'p>,
    uri: &O<'p>,
    name: &O<'p>,
    context: &O<'p>,
    read_only: &O<'p>,
    source_identity: &O<'p>,
    uuid: &O<'p>,
    path_cls: &O<'p>,
    languages: &O<'p>,
    deepcopy: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<O<'p>> {
    if !register.is_truthy()?
        && existing.is_none()
        && !loaded.call_method1("get", ("exists", true))?.is_truthy()?
    {
        return Err(contract(
            error_class,
            translate,
            "not_found",
            "This source does not exist and has no shared buffer.",
        ));
    }
    let mut uri = uri.clone();
    let mut name = name.clone();
    let mut context = context.clone();
    let mut read_only = read_only.clone();
    if source.get_item("kind")?.eq("contribution")? {
        uri = loaded.call_method1("get", ("canonicalUri",))?;
        if !uri.is_truthy()? {
            uri = PyString::new(service.py(), "talyx-source:/")
                .call_method1("__add__", (source_identity.call1((source,))?,))?;
        }
        context = loaded.get_item("context")?;
        name = loaded.get_item("name")?;
        if !read_only.is_truthy()? {
            read_only = loaded.call_method1("get", ("readOnly", false))?;
        }
    }
    if existing.is_truthy()? {
        let record = deepcopy.call1((existing,))?;
        record.set_item("source", source)?;
        record.set_item("context", context)?;
        record.set_item("readOnly", read_only)?;
        service.call_method1("reloaded", (&record, loaded))?;
        return Ok(record);
    }
    let record = PyDict::new(service.py());
    record.set_item(
        "documentId",
        PyString::new(service.py(), "document:")
            .call_method1("__add__", (uuid.call0()?.getattr("hex")?,))?,
    )?;
    record.set_item("source", source)?;
    record.set_item("uri", uri)?;
    record.set_item("name", &name)?;
    record.set_item("context", context)?;
    record.set_item("content", loaded.get_item("content")?)?;
    record.set_item("baseContent", loaded.get_item("content")?)?;
    record.set_item("baseVersion", loaded.get_item("version")?)?;
    record.set_item("version", 1)?;
    record.set_item("conflict", false)?;
    record.set_item("readOnly", read_only)?;
    record.set_item("error", service.py().None())?;
    record.set_item("stat", loaded.call_method1("get", ("stat",))?)?;
    let mut language = loaded.call_method1("get", ("language",))?;
    if !language.is_truthy()? {
        let suffix = path_cls
            .call1((name,))?
            .getattr("suffix")?
            .call_method0("lower")?;
        language = languages.call_method1("get", (suffix, "plaintext"))?;
    }
    record.set_item("language", language)?;
    record.set_item(
        "externalState",
        if loaded.call_method1("get", ("exists", true))?.is_truthy()? {
            "present"
        } else {
            "deleted"
        },
    )?;
    Ok(record.into_any())
}
/// Original FileHistory's validated project-key storage root, never source
/// directory. Every physical read/write uses original portable callbacks.
#[pyfunction]
fn history_index<'p>(
    history: &O<'p>,
    project_id: &O<'p>,
    read_bytes: &O<'p>,
    loads: &O<'p>,
) -> PyResult<O<'p>> {
    let path = history
        .call_method1("_directory", (project_id,))?
        .call_method1("__truediv__", ("index.json",))?;
    if truth(&path, "is_file")? {
        return loads.call1((read_bytes
            .call1((&path,))?
            .call_method1("decode", ("utf-8",))?,));
    }
    let index = PyDict::new(history.py());
    index.set_item("version", 1)?;
    index.set_item("files", PyDict::new(history.py()))?;
    Ok(index.into_any())
}
#[pyfunction]
fn history_source<'p>(
    index: &O<'p>,
    relative: &O<'p>,
    path_key: &O<'p>,
    uuid: &O<'p>,
) -> PyResult<O<'p>> {
    let key = path_key.call1((relative,))?;
    let value = PyDict::new(index.py());
    value.set_item("sourceId", uuid.call0()?.getattr("hex")?)?;
    value.set_item("path", relative)?;
    value.set_item("revisions", PyList::empty(index.py()))?;
    index
        .get_item("files")?
        .call_method1("setdefault", (key, value))
}
/// Same original length/digest/dedup rule. Original portable atomic writer
/// writes only a content-addressed blob under the selected history directory.
/// Preserve UUID/timestamp generation and original stable sort callback.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn history_append(
    history: &O<'_>,
    project_id: &O<'_>,
    source: &O<'_>,
    data: &O<'_>,
    reason: &O<'_>,
    max_file: usize,
    atomic_bytes: &O<'_>,
    uuid: &O<'_>,
    now: &O<'_>,
    created_key: &O<'_>,
) -> PyResult<()> {
    if data.len()? > max_file {
        return Ok(());
    }
    let version = hash(data)?;
    let revisions = source.get_item("revisions")?;
    if revisions.is_truthy()? && revisions.get_item(-1)?.get_item("version")?.eq(&version)? {
        return Ok(());
    }
    let blob = history
        .call_method1("_directory", (project_id,))?
        .call_method1("__truediv__", ("blobs",))?
        .call_method1("__truediv__", (&version,))?;
    if !truth(&blob, "is_file")? {
        atomic_bytes.call1((&blob, data))?;
    }
    let revision = PyDict::new(history.py());
    revision.set_item("revisionId", uuid.call0()?.getattr("hex")?)?;
    revision.set_item("createdAt", now.call0()?)?;
    revision.set_item("reason", reason)?;
    revision.set_item("size", data.len()?)?;
    revision.set_item("version", version)?;
    revisions.call_method1("append", (revision,))?;
    let kwargs = PyDict::new(history.py());
    kwargs.set_item("key", created_key)?;
    revisions.call_method("sort", (), Some(&kwargs))?;
    Ok(())
}
/// Original retention plan and original JSON/atomic serializer; only after
/// committed index write, remove unreferenced ORIGINAL history material via
/// original portable Path. No source file references in this operation.
#[pyfunction]
fn history_save(
    history: &O<'_>,
    project_id: &O<'_>,
    index: &O<'_>,
    retention: &O<'_>,
    atomic_bytes: &O<'_>,
    dumps: &O<'_>,
) -> PyResult<()> {
    let files = index.get_item("files")?;
    let sources = files
        .call_method0("values")?
        .try_iter()?
        .collect::<PyResult<Vec<_>>>()?;
    let input = PyList::empty(history.py());
    for source in &sources {
        input.append(source.get_item("revisions")?)?;
    }
    let plan = retention.call1((input,))?;
    for (source, positions) in sources.iter().zip(plan.try_iter()?) {
        let revisions = source.get_item("revisions")?;
        let kept = PyList::empty(history.py());
        for position in positions?.try_iter()? {
            kept.append(revisions.get_item(position?)?)?;
        }
        source.set_item("revisions", kept)?;
    }
    let directory = history.call_method1("_directory", (project_id,))?;
    let kwargs = PyDict::new(history.py());
    kwargs.set_item("ensure_ascii", false)?;
    let bytes = dumps
        .call((index,), Some(&kwargs))?
        .call_method1("__add__", ("\n",))?
        .call_method1("encode", ("utf-8",))?;
    atomic_bytes.call1((
        directory.call_method1("__truediv__", ("index.json",))?,
        bytes,
    ))?;
    let used = PySet::empty(history.py())?;
    for source in files.call_method0("values")?.try_iter()? {
        for revision in source?.get_item("revisions")?.try_iter()? {
            used.add(revision?.get_item("version")?)?;
        }
    }
    for blob in directory
        .call_method1("__truediv__", ("blobs",))?
        .call_method1("glob", ("*",))?
        .try_iter()?
    {
        let blob = blob?;
        if truth(&blob, "is_file")? && !used.contains(blob.getattr("name")?)? {
            blob.call_method0("unlink")?;
        }
    }
    Ok(())
}
/// Actual original capture flow under original FileHistory.lock. Use owner
/// methods to preserve exact callbacks/hooks and one storage writer.
#[pyfunction]
fn history_capture(
    history: &O<'_>,
    project_id: &O<'_>,
    relative: &O<'_>,
    data: &O<'_>,
    reason: &O<'_>,
) -> PyResult<()> {
    let index = history.call_method1("_index", (project_id,))?;
    let source = history.call_method1("_source", (&index, relative))?;
    let revisions = source.get_item("revisions")?;
    if revisions.is_truthy()?
        && revisions
            .get_item(-1)?
            .get_item("version")?
            .eq(hash(data)?)?
    {
        return Ok(());
    }
    history.call_method1("_append", (project_id, source, data, reason))?;
    history.call_method1("_save", (project_id, index))?;
    Ok(())
}
#[pyfunction]
fn history_list<'p>(history: &O<'p>, project_id: &O<'p>, relative: &O<'p>) -> PyResult<D<'p>> {
    let source = history.call_method1(
        "_source",
        (history.call_method1("_index", (project_id,))?, relative),
    )?;
    let listed = PyList::empty(history.py());
    for revision in source
        .get_item("revisions")?
        .call_method0("__reversed__")?
        .try_iter()?
    {
        let row = PyDict::new(history.py());
        for (key, value) in revision?.downcast::<PyDict>()?.iter() {
            if !key.eq("version")? {
                row.set_item(key, value)?;
            }
        }
        listed.append(row)?;
    }
    let out = PyDict::new(history.py());
    out.set_item("sourceId", source.get_item("sourceId")?)?;
    out.set_item("path", source.get_item("path")?)?;
    out.set_item("revisions", listed)?;
    Ok(out)
}
/// Original selected revision lookup, physical shared blob read, original
/// digest integrity and UTF-8/BOM error policy under original lock.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
fn history_read<'p>(
    history: &O<'p>,
    project_id: &O<'p>,
    relative: &O<'p>,
    revision_id: &O<'p>,
    keep_bom: &O<'p>,
    select: &O<'p>,
    read_bytes: &O<'p>,
    decode: &O<'p>,
    translate: &O<'p>,
    error_class: &O<'p>,
) -> PyResult<D<'p>> {
    let source = history.call_method1(
        "_source",
        (history.call_method1("_index", (project_id,))?, relative),
    )?;
    let item = select.call1((source.get_item("revisions")?, revision_id))?;
    if !item.is_truthy()? {
        return Err(contract(
            error_class,
            translate,
            "source_unavailable",
            "This file revision is no longer available.",
        ));
    }
    let version = item.get_item("version")?;
    let path = history
        .call_method1("_directory", (project_id,))?
        .call_method1("__truediv__", ("blobs",))?
        .call_method1("__truediv__", (&version,))?;
    let data = read_bytes.call1((&path,))?;
    if !hash(&data)?.eq(&version)? {
        return Err(contract(
            error_class,
            translate,
            "invalid_material",
            "The saved revision is damaged. The current file is unchanged.",
        ));
    }
    let binary = || {
        contract(
            error_class,
            translate,
            "binary_resource",
            "This revision is a binary resource.",
        )
    };
    let content = match decode.call1((&data, keep_bom)) {
        Ok(content) => content,
        Err(error) if error.is_instance_of::<PyUnicodeError>(history.py()) => return Err(binary()),
        Err(error) => return Err(error),
    };
    if content.contains("\0")? {
        return Err(binary());
    }
    let out = PyDict::new(history.py());
    out.set_item("content", content)?;
    out.set_item("version", version)?;
    Ok(out)
}
#[pymodule]
fn talyx_developer_storage(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(project_write, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_commit, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_load, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_summary, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_submission, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_read, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_release, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_capture, m)?)?;
    m.add_function(wrap_pyfunction!(checkpoint_restore_apply, m)?)?;
    m.add_function(wrap_pyfunction!(batch_write, m)?)?;
    m.add_function(wrap_pyfunction!(restore_revision, m)?)?;
    m.add_function(wrap_pyfunction!(project_open, m)?)?;
    m.add_function(wrap_pyfunction!(project_remove_index, m)?)?;
    m.add_function(wrap_pyfunction!(project_restore_index, m)?)?;
    m.add_function(wrap_pyfunction!(project_path, m)?)?;
    m.add_function(wrap_pyfunction!(project_stat, m)?)?;
    m.add_function(wrap_pyfunction!(project_children, m)?)?;
    m.add_function(wrap_pyfunction!(project_read, m)?)?;
    m.add_function(wrap_pyfunction!(reference_key, m)?)?;
    m.add_function(wrap_pyfunction!(reference_enroll, m)?)?;
    m.add_function(wrap_pyfunction!(project_locate, m)?)?;
    m.add_function(wrap_pyfunction!(document_existing, m)?)?;
    m.add_function(wrap_pyfunction!(document_provider, m)?)?;
    m.add_function(wrap_pyfunction!(document_file_context, m)?)?;
    m.add_function(wrap_pyfunction!(document_admit, m)?)?;
    m.add_function(wrap_pyfunction!(history_index, m)?)?;
    m.add_function(wrap_pyfunction!(history_source, m)?)?;
    m.add_function(wrap_pyfunction!(history_append, m)?)?;
    m.add_function(wrap_pyfunction!(history_save, m)?)?;
    m.add_function(wrap_pyfunction!(history_capture, m)?)?;
    m.add_function(wrap_pyfunction!(history_list, m)?)?;
    m.add_function(wrap_pyfunction!(history_read, m)?)?;
    m.add_function(wrap_pyfunction!(recovery_load, m)?)?;
    m.add_function(wrap_pyfunction!(recovery_commit, m)?)?;
    m.add_function(wrap_pyfunction!(recovery_purge, m)?)?;
    m.add_function(wrap_pyfunction!(document_save_prepare, m)?)?;
    m.add_function(wrap_pyfunction!(document_save_finish, m)?)?;
    m.add_function(wrap_pyfunction!(document_discard_apply, m)?)?;
    m.add_function(wrap_pyfunction!(document_resolve_apply, m)?)?;
    m.add_function(wrap_pyfunction!(document_revert_flags, m)?)?;
    m.add_function(wrap_pyfunction!(document_redo_snapshot, m)?)?;
    m.add_function(wrap_pyfunction!(document_revert_disk_text, m)?)?;
    m.add_function(wrap_pyfunction!(document_revert_finish, m)?)?;
    m.add_function(wrap_pyfunction!(document_unsaved, m)?)?;
    m.add_function(wrap_pyfunction!(document_refresh_candidates, m)?)?;
    m.add_function(wrap_pyfunction!(document_refresh_finish, m)?)?;
    m.add_function(wrap_pyfunction!(document_refresh_error, m)?)?;
    Ok(())
}
