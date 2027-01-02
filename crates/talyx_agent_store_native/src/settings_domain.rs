//! Settings and accounting data domain. Original pydantic, secret authority,
//! pricing/Decimal arithmetic, filesystem resolution and Python transaction
//! locks remain authoritative. No network or filesystem access here.
use super::{decode, err, key, one, rows, sql, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};

#[pyfunction]
pub(crate) fn catalog_connection<'p>(s: &O<'p>, id: &O<'p>, config: &O<'p>) -> PyResult<O<'p>> {
    let row = one(s, "SELECT config FROM connections WHERE id=?", (id,))?;
    if row.is_none() {
        return Err(err(
            s.py(),
            "target_gone",
            "Model connection no longer exists",
        ));
    }
    config.call_method1("model_validate_json", (row.get_item(0)?,))
}
#[pyfunction]
pub(crate) fn catalog_model<'p>(s: &O<'p>, id: &O<'p>, config: &O<'p>) -> PyResult<O<'p>> {
    let row = one(s, "SELECT config FROM models WHERE id=?", (id,))?;
    if row.is_none() {
        return Err(err(s.py(), "target_gone", "Model no longer exists"));
    }
    config.call_method1("model_validate_json", (row.get_item(0)?,))
}
#[pyfunction]
pub(crate) fn catalog_put_connection(s: &O<'_>, model: &O<'_>, config: &O<'_>) -> PyResult<()> {
    let id = model.getattr("id")?;
    let row = one(s, "SELECT config FROM connections WHERE id=?", (&id,))?;
    if !row.is_none() {
        let old = config.call_method1("model_validate_json", (row.get_item(0)?,))?;
        let old_site = old.getattr("site")?;
        if !old_site.eq(model.getattr("site")?)?
            || (!old_site.is_none()
                && !old
                    .getattr("providerId")?
                    .eq(model.getattr("providerId")?)?)
        {
            return Err(err(
                s.py(),
                "conflict",
                "Changing provider site requires a new connection and credential",
            ));
        }
    }
    sql(
        s,
        "INSERT OR REPLACE INTO connections VALUES (?,?)",
        (id, model.call_method0("model_dump_json")?),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn catalog_put_model(s: &O<'_>, model: &O<'_>) -> PyResult<()> {
    sql(
        s,
        "INSERT OR REPLACE INTO models VALUES (?,?)",
        (model.getattr("id")?, model.call_method0("model_dump_json")?),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn catalog_delete_model(s: &O<'_>, id: &O<'_>) -> PyResult<()> {
    sql(s, "DELETE FROM models WHERE id=?", (id,))?;
    sql(s, "DELETE FROM tests WHERE model_id=?", (id,))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn catalog_delete_connection(s: &O<'_>, id: &O<'_>) -> PyResult<()> {
    // Preserve existing validation of all model configs before deletion and dependency guard.
    let models = rows(s, "SELECT id FROM models", PyTuple::empty(s.py()))?;
    let mut referenced = false;
    for row in models {
        let model = s.call_method1("model", (row.get_item(0)?,))?;
        if model.getattr("connectionId")?.eq(id)? {
            referenced = true;
        }
    }
    if referenced {
        return Err(err(
            s.py(),
            "conflict",
            "Remove this connection's models before removing the connection",
        ));
    }
    sql(s, "DELETE FROM connections WHERE id=?", (id,))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn catalog_connections<'p>(s: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let list = PyList::empty(s.py());
    for row in rows(
        s,
        "SELECT id FROM connections ORDER BY id",
        PyTuple::empty(s.py()),
    )? {
        list.append(
            s.call_method1("connection", (row.get_item(0)?,))?
                .call_method0("model_dump")?,
        )?;
    }
    Ok(list)
}
#[pyfunction]
pub(crate) fn catalog_models<'p>(s: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let list = PyList::empty(s.py());
    for row in rows(
        s,
        "SELECT id FROM models ORDER BY id",
        PyTuple::empty(s.py()),
    )? {
        list.append(s.call_method1("resolve", (row.get_item(0)?,))?)?;
    }
    Ok(list)
}
#[pyfunction]
pub(crate) fn catalog_profiles<'p>(s: &O<'p>, provider: &O<'p>) -> PyResult<D<'p>> {
    let result = PyDict::new(s.py());
    for row in rows(
        s,
        "SELECT model,value FROM profiles WHERE provider=?",
        (provider,),
    )? {
        result.set_item(row.get_item(0)?, decode(row.get_item(1)?)?)?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn catalog_profile<'p>(s: &O<'p>, provider: &O<'p>, name: &O<'p>) -> PyResult<O<'p>> {
    let row = one(
        s,
        "SELECT value FROM profiles WHERE provider=? AND model=?",
        (provider, name),
    )?;
    if row.is_none() {
        Ok(row)
    } else {
        Ok(decode(row.get_item(0)?)?.into_any())
    }
}
#[pyfunction]
pub(crate) fn catalog_price<'p>(s: &O<'p>, provider: &O<'p>, name: &O<'p>) -> PyResult<O<'p>> {
    let row = one(
        s,
        "SELECT value FROM prices WHERE provider=? AND model=?",
        (provider, name),
    )?;
    if row.is_none() {
        Ok(row)
    } else {
        Ok(decode(row.get_item(0)?)?.into_any())
    }
}
#[pyfunction]
pub(crate) fn catalog_known(s: &O<'_>, provider: &O<'_>, name: &O<'_>) -> PyResult<bool> {
    Ok(!one(
        s,
        "SELECT 1 FROM profiles WHERE provider=? AND model=?",
        (provider, name),
    )?
    .is_none())
}
#[pyfunction]
pub(crate) fn catalog_matching<'p>(s: &O<'p>, name: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let list = PyList::empty(s.py());
    for row in rows(s, "SELECT provider FROM profiles WHERE model=?", (name,))? {
        list.append(row.get_item(0)?)?;
    }
    Ok(list)
}
#[pyfunction]
pub(crate) fn catalog_read_test<'p>(s: &O<'p>, id: &O<'p>) -> PyResult<O<'p>> {
    let row = one(
        s,
        "SELECT fingerprint,result FROM tests WHERE model_id=?",
        (id,),
    )?;
    if row.is_none()
        || !row
            .get_item(0)?
            .eq(s.call_method1("test_fingerprint", (id,))?)?
    {
        let v = PyDict::new(s.py());
        v.set_item("state", "not_tested")?;
        v.set_item("checks", PyDict::new(s.py()))?;
        return Ok(v.into_any());
    }
    Ok(decode(row.get_item(1)?)?.into_any())
}
#[pyfunction]
pub(crate) fn catalog_save_test(
    s: &O<'_>,
    id: &O<'_>,
    fingerprint: &O<'_>,
    result: &O<'_>,
) -> PyResult<()> {
    if !s.call_method1("fingerprint", (id,))?.eq(fingerprint)? {
        return Err(err(
            s.py(),
            "conflict",
            "Model settings changed during the connection test",
        ));
    }
    let data = s.py().import("json")?.call_method1("dumps", (result,))?;
    sql(
        s,
        "INSERT OR REPLACE INTO tests VALUES (?,?,?)",
        (id, s.call_method1("test_fingerprint", (id,))?, data),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn catalog_invalidate_tests(s: &O<'_>, id: &O<'_>) -> PyResult<()> {
    let mut matched = vec![];
    for row in rows(s, "SELECT id FROM models", PyTuple::empty(s.py()))? {
        let mid = row.get_item(0)?;
        if s.call_method1("model", (&mid,))?
            .getattr("connectionId")?
            .eq(id)?
        {
            matched.push(mid);
        }
    }
    for mid in matched {
        sql(s, "DELETE FROM tests WHERE model_id=?", (mid,))?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn knowledge_folders<'p>(s: &O<'p>, workspace: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let out = PyList::empty(s.py());
    let dict_fn = s.py().import("builtins")?.getattr("dict")?;
    for row in rows(
        s,
        "SELECT * FROM knowledge_folders WHERE workspace IS NULL OR workspace=? ORDER BY rowid",
        (workspace,),
    )? {
        out.append(dict_fn.call1((row,))?)?;
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn knowledge_bind(
    s: &O<'_>,
    id: &O<'_>,
    workspace: &O<'_>,
    path: &O<'_>,
    writable: bool,
) -> PyResult<()> {
    sql(
        s,
        "INSERT INTO knowledge_folders VALUES (?,?,?,?)",
        (id, workspace, path, writable),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn knowledge_unbind(s: &O<'_>, workspace: &O<'_>, id: &O<'_>) -> PyResult<()> {
    let cursor = sql(
        s,
        "DELETE FROM knowledge_folders WHERE id=? AND (workspace IS NULL OR workspace=?)",
        (id, workspace),
    )?;
    if !cursor.getattr("rowcount")?.is_truthy()? {
        return Err(err(
            s.py(),
            "not_found",
            "The knowledge folder is unavailable",
        ));
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn knowledge_access(
    s: &O<'_>,
    workspace: &O<'_>,
    id: &O<'_>,
    writable: bool,
) -> PyResult<()> {
    let cursor = sql(
        s,
        "UPDATE knowledge_folders SET writable=? WHERE id=? AND (workspace IS NULL OR workspace=?)",
        (writable, id, workspace),
    )?;
    if !cursor.getattr("rowcount")?.is_truthy()? {
        return Err(err(
            s.py(),
            "not_found",
            "This knowledge folder is unavailable",
        ));
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn reference_read<'p>(s: &O<'p>, id: &O<'p>, workspace: &O<'p>) -> PyResult<D<'p>> {
    let row = one(
        s,
        "SELECT conversation,value FROM references_data WHERE id=?",
        (id,),
    )?;
    if row.is_none() {
        return Err(err(s.py(), "target_gone", "This reference is unavailable"));
    }
    super::conversation(s, &row.get_item("conversation")?, workspace)?;
    decode(row.get_item("value")?)
}
#[pyfunction]
pub(crate) fn usage_settings<'p>(s: &O<'p>) -> PyResult<D<'p>> {
    decode(
        one(
            s,
            "SELECT value FROM settings WHERE id=1",
            PyTuple::empty(s.py()),
        )?
        .get_item(0)?,
    )
}
#[pyfunction]
pub(crate) fn usage_group_configure(
    s: &O<'_>,
    id: &O<'_>,
    ws: &O<'_>,
    amount: &O<'_>,
    version: &O<'_>,
    currency: &O<'_>,
    unlimited: &str,
) -> PyResult<()> {
    let row = one(s, "SELECT * FROM group_budgets WHERE id=?", (id,))?;
    let rev = if row.is_none() {
        0i64.into_pyobject(s.py())?.into_any()
    } else {
        row.get_item("version")?
    };
    if !rev.eq(version)? || (!row.is_none() && !row.get_item("workspace_id")?.eq(ws)?) {
        return Err(err(
            s.py(),
            "conflict",
            "Group budget version or workspace changed",
        ));
    }
    let unit = if !row.is_none() {
        row.get_item("currency")?
    } else if currency.is_truthy()? {
        currency.clone()
    } else {
        key(&usage_settings(s)?, "currency")?
    };
    let value = if amount.is_none() {
        unlimited.into_pyobject(s.py())?.into_any()
    } else {
        amount.str()?.into_any()
    };
    sql(
        s,
        "INSERT OR REPLACE INTO group_budgets VALUES (?,?,?,?,?,NULL,NULL)",
        (id, ws, value, unit, version.call_method1("__add__", (1,))?),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn usage_group_delete(s: &O<'_>, ws: &O<'_>, id: &O<'_>) -> PyResult<()> {
    sql(
        s,
        "DELETE FROM group_budgets WHERE workspace_id=? AND (? IS NULL OR id=?)",
        (ws, id, id),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn usage_group_ensure(
    s: &O<'_>,
    pairs: &O<'_>,
    currency: &O<'_>,
    unlimited: &str,
) -> PyResult<i64> {
    let mut count = 0;
    for pair in pairs.try_iter()? {
        let row = pair?;
        count += sql(
            s,
            "INSERT OR IGNORE INTO group_budgets VALUES (?,?,?,?,1,NULL,NULL)",
            (row.get_item(0)?, row.get_item(1)?, unlimited, currency),
        )?
        .getattr("rowcount")?
        .extract::<i64>()?;
    }
    Ok(count)
}
#[pyfunction]
pub(crate) fn usage_request_insert(
    s: &O<'_>,
    id: &O<'_>,
    connection: &O<'_>,
    model: &O<'_>,
    now: &O<'_>,
    units: &O<'_>,
    price: &O<'_>,
    currency: &O<'_>,
    context: &O<'_>,
) -> PyResult<()> {
    sql(
        s,
        "INSERT INTO requests VALUES (?,?,?,?,NULL,'started',NULL,?,?,?,NULL,'[]')",
        (id, connection, model, now, units, price, currency),
    )?;
    sql(s,"INSERT INTO request_context (request_id, workspace_id, conversation_id, group_id, work_run_id, child_run_id, unattended) VALUES (?,?,?,?,?,?,?)",
        (id,context.getattr("workspace_id")?,context.getattr("conversation_id")?,context.getattr("group_id")?,context.getattr("work_run_id")?,context.getattr("child_run_id")?,context.getattr("unattended")?))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn usage_request_finish(
    s: &O<'_>,
    id: &O<'_>,
    now: &O<'_>,
    usage: &O<'_>,
    units: &O<'_>,
    amount: &O<'_>,
    unpriced: &O<'_>,
) -> PyResult<()> {
    sql(s,"UPDATE requests SET state=?,finished=?,usage=?,search_units=?,amount=?,unpriced=? WHERE id=?",("final",now,usage,units,amount,unpriced,id))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn usage_request_unknown(s: &O<'_>, id: &O<'_>, now: &O<'_>) -> PyResult<()> {
    sql(
        s,
        "UPDATE requests SET state='unknown',finished=? WHERE id=? AND state='started'",
        (now, id),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn usage_request_reject(s: &O<'_>, id: &O<'_>, now: &O<'_>) -> PyResult<()> {
    sql(s,"UPDATE requests SET state='rejected',finished=?,amount='0',search_units='{}',unpriced='[]' WHERE id=? AND state='started'",(now,id))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn prefs_overrides<'p>(s: &O<'p>, workspace: &O<'p>, kind: &O<'p>) -> PyResult<D<'p>> {
    let ws = if workspace.is_truthy()? {
        workspace.clone()
    } else {
        "".into_pyobject(s.py())?.into_any()
    };
    let row = one(
        s,
        "SELECT value FROM scoped_defaults WHERE workspace=? AND kind=?",
        (ws, kind),
    )?;
    if row.is_none() {
        Ok(PyDict::new(s.py()))
    } else {
        decode(row.get_item(0)?)
    }
}
#[pyfunction]
pub(crate) fn prefs_global<'p>(s: &O<'p>) -> PyResult<D<'p>> {
    decode(
        one(
            s,
            "SELECT value FROM runtime_defaults WHERE id=1",
            PyTuple::empty(s.py()),
        )?
        .get_item(0)?,
    )
}
#[pyfunction]
pub(crate) fn prefs_write_override(
    s: &O<'_>,
    workspace: &O<'_>,
    kind: &O<'_>,
    value: &D<'_>,
) -> PyResult<()> {
    let ws = if workspace.is_truthy()? {
        workspace.clone()
    } else {
        "".into_pyobject(s.py())?.into_any()
    };
    sql(
        s,
        "INSERT OR REPLACE INTO scoped_defaults VALUES (?,?,?)",
        (ws, kind, super::encode(value)?),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn prefs_write_global(s: &O<'_>, value: &D<'_>) -> PyResult<()> {
    sql(
        s,
        "UPDATE runtime_defaults SET value=? WHERE id=1",
        (super::encode(value)?,),
    )?;
    Ok(())
}
