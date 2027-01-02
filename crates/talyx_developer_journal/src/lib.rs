//! Native Developer document-change journal. Uses the exact caller-owned
//! Python sqlite3.Connection (same SQLite implementation/schema/transaction).
//! No database path, SQLite client, connection creation, commit or checkpoint
//! store ownership in this crate. Original Python remains lifecycle authority.
use pyo3::{
    exceptions::PyTypeError,
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};
type Object<'p> = Bound<'p, PyAny>;

fn checked_connection(db: &Object<'_>) -> PyResult<()> {
    let expected = db.py().import("sqlite3")?.getattr("Connection")?;
    if !db.is_instance(&expected)? {
        return Err(PyTypeError::new_err(
            "Existing original SQLite connection required",
        ));
    }
    Ok(())
}
fn sql<'p, P: IntoPyObject<'p>>(db: &Object<'p>, query: &str, params: P) -> PyResult<Object<'p>> {
    checked_connection(db)?;
    db.call_method1("execute", (query, params))
}
fn one<'p, P: IntoPyObject<'p>>(db: &Object<'p>, query: &str, params: P) -> PyResult<Object<'p>> {
    sql(db, query, params)?.call_method0("fetchone")
}

#[pyfunction]
fn abi_version() -> u32 {
    1
}

#[pyfunction]
fn initialize(db: &Object<'_>) -> PyResult<()> {
    checked_connection(db)?;
    db.call_method1(
        "execute",
        ("CREATE TABLE IF NOT EXISTS changes (
                call_id TEXT PRIMARY KEY, workspace TEXT, run_id TEXT, document TEXT NOT NULL,
                uri TEXT NOT NULL, name TEXT NOT NULL, operation TEXT NOT NULL,
                original TEXT NOT NULL, changed TEXT NOT NULL)",),
    )?;
    Ok(())
}

#[pyfunction]
fn insert<'p>(db: &Object<'p>, values: &Bound<'p, PyTuple>) -> PyResult<()> {
    sql(db, "INSERT INTO changes VALUES (?,?,?,?,?,?,?,?,?)", values)?;
    Ok(())
}

#[pyfunction]
fn list_changes<'p>(
    db: &Object<'p>,
    call_ids_json: &Object<'p>,
    run_id: &Object<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let cursor = sql(
        db,
        "SELECT call_id,document,uri,name,operation FROM changes
                WHERE call_id IN (SELECT value FROM json_each(?)) AND (? IS NULL OR run_id=?)",
        (call_ids_json, run_id, run_id),
    )?;
    let out = PyList::empty(db.py());
    // Drain the same original cursor before the caller's connection closes.
    for row in cursor.try_iter()? {
        let row = row?;
        let item = PyDict::new(db.py());
        item.set_item("callId", row.get_item(0)?)?;
        item.set_item("objectId", row.get_item(1)?)?;
        item.set_item(
            "kind",
            if row.get_item(4)?.eq("create")? {
                "created"
            } else {
                "updated"
            },
        )?;
        item.set_item("label", row.get_item(3)?)?;
        let uri: String = row.get_item(2)?.extract()?;
        if uri.starts_with("file:") {
            let target = PyDict::new(db.py());
            target.set_item("module", "developer")?;
            target.set_item("panelType", "main")?;
            target.set_item("objectId", format!("file:{uri}"))?;
            item.set_item("openTarget", target)?;
        } else {
            item.set_item("openTarget", db.py().None())?;
        }
        out.append(item)?;
    }
    Ok(out)
}

#[pyfunction]
fn read_pair<'p>(db: &Object<'p>, call_id: &Object<'p>) -> PyResult<Object<'p>> {
    one(
        db,
        "SELECT operation,original,changed FROM changes WHERE call_id=?",
        (call_id,),
    )
}

#[pyfunction]
fn redo_target<'p>(db: &Object<'p>, call_id: &Object<'p>) -> PyResult<Object<'p>> {
    one(
        db,
        "SELECT changed FROM changes WHERE call_id=?",
        (call_id,),
    )
}

#[pyfunction]
fn update_redo<'p>(
    db: &Object<'p>,
    call_id: &Object<'p>,
    reference_json: &Object<'p>,
) -> PyResult<()> {
    sql(
        db,
        "UPDATE changes SET changed=? WHERE call_id=?",
        (reference_json, call_id),
    )?;
    Ok(())
}

#[pyfunction]
fn workspace_refs<'p>(db: &Object<'p>, workspace: &Object<'p>) -> PyResult<Object<'p>> {
    // Keep the original cursor alive while the Python owner releases each
    // checkpoint in its original transaction. Do not materialize or commit.
    sql(
        db,
        "SELECT original,changed FROM changes WHERE workspace=?",
        (workspace,),
    )
}

#[pyfunction]
fn forget_workspace<'p>(db: &Object<'p>, workspace: &Object<'p>) -> PyResult<()> {
    sql(db, "DELETE FROM changes WHERE workspace=?", (workspace,))?;
    Ok(())
}

#[pymodule]
fn talyx_developer_journal(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(initialize, m)?)?;
    m.add_function(wrap_pyfunction!(insert, m)?)?;
    m.add_function(wrap_pyfunction!(list_changes, m)?)?;
    m.add_function(wrap_pyfunction!(read_pair, m)?)?;
    m.add_function(wrap_pyfunction!(redo_target, m)?)?;
    m.add_function(wrap_pyfunction!(update_redo, m)?)?;
    m.add_function(wrap_pyfunction!(workspace_refs, m)?)?;
    m.add_function(wrap_pyfunction!(forget_workspace, m)?)?;
    Ok(())
}
