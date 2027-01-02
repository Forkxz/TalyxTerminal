//! Original Agent config archive data projection on the original already-open
//! SQLite copy/import connection. SDK archive/path checks, copy/backup,
//! transaction, secret authority, path remap, and scheduling remain original.
//! No filesystem or network I/O.
use super::{decode, encode, key, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PySet, PyTuple},
};
fn exec<'p, P: IntoPyObject<'p>>(db: &O<'p>, q: &str, v: P) -> PyResult<O<'p>> {
    db.call_method1("execute", (q, v))
}
fn rows<'p>(db: &O<'p>, q: &str) -> PyResult<Vec<O<'p>>> {
    db.call_method1("execute", (q,))?
        .call_method0("fetchall")?
        .extract()
}
fn get<'p>(v: &O<'p>, k: &str) -> PyResult<O<'p>> {
    v.call_method1("get", (k,))
}
#[pyfunction]
pub(crate) fn config_count<'p>(db: &O<'p>, tables: &O<'p>, models: bool) -> PyResult<D<'p>> {
    let result = PyDict::new(db.py());
    let queries = if models {
        vec![("models", "models", "SELECT COUNT(*) FROM models")]
    } else {
        vec![
            (
                "bots",
                "bot_entries",
                "SELECT COUNT(*) FROM bot_entries WHERE kind='bot'",
            ),
            (
                "routines",
                "bot_routines",
                "SELECT COUNT(*) FROM bot_routines",
            ),
            (
                "memories",
                "agent_memories",
                "SELECT COUNT(*) FROM agent_memories WHERE status='active'",
            ),
        ]
    };
    for (key, table, q) in queries {
        if tables.contains(table)? {
            result.set_item(
                key,
                db.call_method1("execute", (q,))?
                    .call_method0("fetchone")?
                    .get_item(0)?,
            )?;
        }
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn config_history_bytes<'p>(
    db: &O<'p>,
    tables: &O<'p>,
    specs: &O<'p>,
    total: &O<'p>,
) -> PyResult<Bound<'p, PyTuple>> {
    // Only the original module's fixed _HISTORY_SIZE_SPECS is supplied by
    // its archive inspector; user-controlled table names are never accepted.
    let p = db.py();
    let mut payload = 0i64.into_pyobject(p)?.into_any();
    for spec in specs.try_iter()? {
        let spec = spec?;
        let table = spec.get_item(0)?.extract::<String>()?;
        if tables.contains(&table)? {
            let expr = spec.get_item(1)?.extract::<String>()?;
            let row = db
                .call_method1(
                    "execute",
                    (format!("SELECT COALESCE(SUM({expr}), 0) FROM {table}"),),
                )?
                .call_method0("fetchone")?;
            if row.is_truthy()? && row.get_item(0)?.is_truthy()? {
                payload = payload.call_method1("__add__", (row.get_item(0)?,))?;
            }
        }
    }
    let builtins = p.import("builtins")?;
    let history = if payload.gt(0)? {
        builtins.getattr("min")?.call1((
            total,
            builtins
                .getattr("int")?
                .call1((p.import("operator")?.call_method1("mul", (payload, 0.28))?,))?,
        ))?
    } else {
        0i64.into_pyobject(p)?.into_any()
    };
    let base = p
        .import("builtins")?
        .getattr("max")?
        .call1((0, total.call_method1("__sub__", (&history,))?))?;
    PyTuple::new(p, [base, history])
}
#[pyfunction]
pub(crate) fn config_prune(db: &O<'_>, tables: &O<'_>) -> PyResult<()> {
    let p = db.py();
    let preserved = PySet::empty(p)?;
    if tables.contains("conversations")? {
        for row in rows(db,"SELECT id FROM conversations WHERE COALESCE(json_extract(value, '$.kind'), 'chat') != 'chat'")?{preserved.add(row.get_item("id")?)?;}
    }
    for table in ["bot_lines", "bot_routines"] {
        if tables.contains(table)? {
            for row in rows(
                db,
                &format!("SELECT conversation FROM {table} WHERE conversation IS NOT NULL"),
            )? {
                preserved.add(row.get_item("conversation")?)?;
            }
        }
    }
    if tables.contains("conversations")? {
        if preserved.is_empty() {
            db.call_method1("execute", ("DELETE FROM conversations",))?;
        } else {
            for row in rows(db, "SELECT id, value FROM conversations")? {
                let cid = row.get_item("id")?;
                if !preserved.contains(&cid)? {
                    exec(db, "DELETE FROM conversations WHERE id=?", (cid,))?;
                    continue;
                }
                let value = decode(row.get_item("value")?)?;
                let mut changed = false;
                if !get(value.as_any(), "context")?.is_none() {
                    value.set_item("context", p.None())?;
                    changed = true;
                }
                if get(value.as_any(), "queued")?.is_truthy()? {
                    value.set_item("queued", PyList::empty(p))?;
                    changed = true;
                }
                if changed {
                    exec(
                        db,
                        "UPDATE conversations SET value=? WHERE id=?",
                        (encode(&value)?, cid),
                    )?;
                }
            }
        }
    }
    if tables.contains("conversation_allowances")? {
        if preserved.is_empty() {
            db.call_method1("execute", ("DELETE FROM conversation_allowances",))?;
        } else {
            for row in rows(
                db,
                "SELECT DISTINCT conversation FROM conversation_allowances",
            )? {
                let cid = row.get_item(0)?;
                if !preserved.contains(&cid)? {
                    exec(
                        db,
                        "DELETE FROM conversation_allowances WHERE conversation=?",
                        (cid,),
                    )?;
                }
            }
        }
    }
    if tables.contains("bot_entries")? {
        let json = p.import("json")?;
        for r in rows(db, "SELECT id, kind, value FROM bot_entries")? {
            let value = json.call_method1("loads", (r.get_item("value")?,))?;
            if let Ok(v) = value.downcast::<PyDict>() {
                let mut changed = false;
                if get(v.as_any(), "unread")?.is_truthy()? {
                    v.set_item("unread", false)?;
                    changed = true;
                }
                let kind = r.get_item("kind")?;
                if kind.eq("bot")? && get(v.as_any(), "failures")?.is_truthy()? {
                    v.set_item("failures", 0)?;
                    changed = true;
                }
                if kind.eq("group")? {
                    if get(v.as_any(), "rounds")?.is_truthy()? {
                        v.set_item("rounds", 0)?;
                        changed = true;
                    }
                    if get(v.as_any(), "limitNotified")?.is_truthy()? {
                        v.set_item("limitNotified", false)?;
                        changed = true;
                    }
                }
                if changed {
                    exec(
                        db,
                        "UPDATE bot_entries SET value=? WHERE id=?",
                        (encode(v)?, r.get_item("id")?),
                    )?;
                }
            }
        }
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn config_stale_models<'p>(
    db: &O<'p>,
    connection_ids: &O<'p>,
    local: bool,
) -> PyResult<Bound<'p, PyList>> {
    let p = db.py();
    let json = p.import("json")?;
    let local_ids = PySet::empty(p)?;
    if local {
        for r in rows(db, "SELECT id, config FROM connections")? {
            match json.call_method1("loads", (r.get_item(1)?,)) {
                Ok(v) => {
                    if v.is_instance_of::<PyDict>()
                        && (get(&v, "kind")?.eq("local")? || !get(&v, "secretRef")?.is_truthy()?)
                    {
                        local_ids.add(r.get_item(0)?)?;
                    }
                }
                Err(e) => {
                    if !e.is_instance_of::<pyo3::exceptions::PyValueError>(p) {
                        return Err(e);
                    }
                }
            }
        }
        if local_ids.is_empty() {
            return Ok(PyList::empty(p));
        }
    }
    let ids = if local {
        local_ids.as_any()
    } else {
        connection_ids
    };
    let out = PyList::empty(p);
    for r in rows(db, "SELECT id, config FROM models")? {
        let v = json.call_method1("loads", (r.get_item(1)?,))?;
        if ids.contains(get(&v, "connectionId")?)? {
            out.append(PyTuple::new(p, [r.get_item(0)?])?)?;
        }
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn config_pause_routines<'p>(
    db: &O<'p>,
    tables: &O<'p>,
    now: &O<'p>,
    next_due: &O<'p>,
    contract_error: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = db.py();
    let paused = PyList::empty(p);
    if tables.contains("bot_routines")? {
        for row in rows(db, "SELECT id, workspace, value FROM bot_routines")? {
            let id = row.get_item(0)?;
            let ws = row.get_item(1)?;
            let routine = decode(row.get_item(2)?)?;
            let mut changed = false;
            if get(routine.as_any(), "active")?.is_truthy()? {
                routine.set_item("active", false)?;
                let k = get(routine.as_any(), "kind")?;
                let kind = if k.is_truthy()? {
                    k.str()?.into_any()
                } else {
                    "schedule".into_pyobject(p)?.into_any()
                };
                paused.append(PyTuple::new(p, [ws, id.clone(), kind])?)?;
                changed = true;
            }
            let kind = get(routine.as_any(), "kind")?;
            if kind.eq("event")? {
                if !get(routine.as_any(), "cursor")?.is_none() {
                    routine.set_item("cursor", p.None())?;
                    changed = true;
                }
                for k in ["subscriptionError", "subscriptionErrorCode"] {
                    if routine.contains(k)? {
                        routine.del_item(k)?;
                        changed = true;
                    }
                }
            } else if kind.eq("schedule")? {
                let due = get(routine.as_any(), "nextDue")?;
                if !due.is_none()
                    && due.le(now)?
                    && get(routine.as_any(), "rrule")?.is_truthy()?
                    && get(routine.as_any(), "zone")?.is_truthy()?
                {
                    let start = routine.call_method1("get", ("start", now))?;
                    match next_due.call1((
                        key(&routine, "rrule")?,
                        key(&routine, "zone")?,
                        start,
                        now,
                    )) {
                        Ok(v) => {
                            routine.set_item("nextDue", v)?;
                            changed = true;
                        }
                        Err(e) => {
                            if !e.value(p).is_instance(contract_error)? {
                                return Err(e);
                            }
                        }
                    }
                }
            }
            if changed {
                exec(
                    db,
                    "UPDATE bot_routines SET value=? WHERE id=?",
                    (encode(&routine)?, id),
                )?;
            }
        }
    }
    if tables.contains("bot_wakes")? {
        db.call_method1(
            "execute",
            ("UPDATE bot_wakes SET result='stopped' WHERE turn_id IS NULL AND result IS NULL",),
        )?;
    }
    Ok(paused)
}
