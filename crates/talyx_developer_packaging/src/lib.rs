//! Native Developer packaging loops. The original Python owner alone selects
//! paths and policy, opens the ZipFile/file, handles stage/atomic replacement,
//! cleanup, and Host contract generation. No filesystem discovery, path
//! authorization, shell or process launch here.
use pyo3::{
    exceptions::{PyOverflowError, PyTypeError},
    prelude::*,
    types::{PyDict, PyTuple},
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
    1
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

#[pymodule]
fn talyx_developer_packaging(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(archive_members, m)?)?;
    m.add_function(wrap_pyfunction!(digest_stream, m)?)?;
    m.add_function(wrap_pyfunction!(template_targets, m)?)?;
    Ok(())
}
