//! Local Agent memory journal/FTS data domain. Original caller scope, memory
//! enabled checks, token estimator, SQLite connection and transaction are
//! authoritative. No provider invocation or permission changes.
use super::{decode, err, key, one, rows, sql, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};
const VISIBLE: &str =
    "status='active' AND (workspace IS NULL OR workspace=?) AND (bot IS NULL OR bot=?)";
fn encoded<'p>(v: &O<'p>) -> PyResult<O<'p>> {
    let p = v.py();
    let kw = PyDict::new(p);
    kw.set_item("ensure_ascii", false)?;
    kw.set_item("allow_nan", false)?;
    kw.set_item("sort_keys", true)?;
    kw.set_item("separators", (",", ":"))?;
    p.import("json")?.call_method("dumps", (v,), Some(&kw))
}
#[pyfunction]
pub(crate) fn memory_read<'p>(s: &O<'p>, id: &O<'p>, workspace: &O<'p>) -> PyResult<D<'p>> {
    let r = one(
        s,
        "SELECT value FROM agent_memories WHERE id=? AND (workspace IS NULL OR workspace=?)",
        (id, workspace),
    )?;
    if r.is_none() {
        return Err(err(
            s.py(),
            "target_gone",
            "Memory is unavailable in this workspace",
        ));
    }
    decode(r.get_item("value")?)
}
#[pyfunction]
pub(crate) fn memory_save(s: &O<'_>, value: &D<'_>) -> PyResult<()> {
    let id = key(value, "id")?;
    let status = key(value, "status")?;
    sql(
        s,
        "INSERT OR REPLACE INTO agent_memories VALUES (?,?,?,?,?,?)",
        (
            &id,
            key(value, "workspaceId")?,
            key(value, "botId")?,
            key(value, "revision")?,
            &status,
            encoded(value.as_any())?,
        ),
    )?;
    sql(s, "DELETE FROM agent_memory_search WHERE id=?", (&id,))?;
    if status.eq("active")? {
        sql(
            s,
            "INSERT INTO agent_memory_search VALUES (?,?)",
            (id, key(value, "body")?),
        )?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn memory_change(
    s: &O<'_>,
    identity: &O<'_>,
    conversation: &O<'_>,
    before: &O<'_>,
    after: &O<'_>,
    now: &O<'_>,
) -> PyResult<()> {
    sql(
        s,
        "INSERT INTO agent_memory_changes VALUES (?,?,?,?,?,0)",
        (
            identity,
            conversation,
            encoded(before)?,
            encoded(after)?,
            now,
        ),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn memory_search<'p>(
    s: &O<'p>,
    workspace: &O<'p>,
    bot: &O<'p>,
    query: &O<'p>,
    limit: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    // Original FTS5 trigram query is quoted, not a caller-provided expression.
    let (clause, argument) = if query.len()? >= 3 {
        (
            "id IN (SELECT id FROM agent_memory_search WHERE agent_memory_search MATCH ?)",
            format!("\"{}\"", query.extract::<String>()?.replace('"', "\"\"")),
        )
    } else {
        (
            "instr(json_extract(value,'$.body'),?)>0",
            query.extract::<String>()?,
        )
    };
    let out = PyList::empty(s.py());
    for r in rows(
        s,
        &format!("SELECT value FROM agent_memories WHERE {VISIBLE} AND {clause} LIMIT ?"),
        (workspace, bot, argument, limit),
    )? {
        out.append(decode(r.get_item(0)?)?)?;
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn memory_list<'p>(
    s: &O<'p>,
    workspace: &O<'p>,
    bot: &O<'p>,
    status: &O<'p>,
    offset: &O<'p>,
) -> PyResult<D<'p>> {
    let found=rows(s,"SELECT value FROM agent_memories WHERE (workspace IS NULL OR workspace=?) AND bot IS ? AND (? IS NULL OR status=?) ORDER BY rowid DESC LIMIT 51 OFFSET ?",(workspace,bot,status,status,offset))?;
    let out = PyList::empty(s.py());
    for r in found.iter().take(50) {
        out.append(decode(r.get_item(0)?)?)?;
    }
    let result = PyDict::new(s.py());
    result.set_item("items", out)?;
    if found.len() > 50 {
        result.set_item("nextOffset", offset.call_method1("__add__", (50,))?)?;
    } else {
        result.set_item("nextOffset", s.py().None())?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn memory_edit<'p>(
    s: &O<'p>,
    workspace: &O<'p>,
    id: &O<'p>,
    expected: &O<'p>,
    body: &O<'p>,
    delete: bool,
    source: &O<'p>,
) -> PyResult<D<'p>> {
    let updated = memory_read(s, id, workspace)?;
    if !key(&updated, "revision")?.eq(expected)? {
        return Err(err(
            s.py(),
            "conflict",
            "Memory changed since it was displayed",
        ));
    }
    if !delete {
        updated.set_item("body", body)?;
    }
    updated.set_item("revision", expected.call_method1("__add__", (1,))?)?;
    if delete {
        updated.set_item("status", "deleted")?;
    }
    updated.set_item("sourceKind", source)?;
    memory_save(s, &updated)?;
    let result = PyDict::new(s.py());
    result.set_item("memory", updated)?;
    Ok(result)
}
#[pyfunction]
pub(crate) fn memory_undo_prepare<'p>(
    s: &O<'p>,
    conversation: &O<'p>,
    id: &O<'p>,
    redo: bool,
) -> PyResult<Bound<'p, PyTuple>> {
    let row = one(
        s,
        "SELECT * FROM agent_memory_changes WHERE id=? AND conversation=?",
        (id, conversation),
    )?;
    if row.is_none() || row.get_item("undone")?.is_truthy()? != redo {
        return Err(err(
            s.py(),
            "conflict",
            "Memory change is missing or already undone",
        ));
    }
    let json = s.py().import("json")?;
    PyTuple::new(
        s.py(),
        [
            json.call_method1("loads", (row.get_item("before_image")?,))?,
            json.call_method1("loads", (row.get_item("after_image")?,))?,
        ],
    )
}
#[pyfunction]
pub(crate) fn memory_undo_apply<'p>(
    s: &O<'p>,
    workspace: &O<'p>,
    id: &O<'p>,
    before: &O<'p>,
    after: &O<'p>,
    redo: bool,
) -> PyResult<Bound<'p, PyList>> {
    let originals = PyDict::new(s.py());
    for v in before.try_iter()? {
        let v = v?;
        originals.set_item(v.get_item("id")?, v.clone())?;
    }
    let result = PyList::empty(s.py());
    for v in after.try_iter()? {
        let v = v?;
        let keyid = v.get_item("id")?;
        let original = originals.get_item(&keyid)?;
        let template = if redo {
            v.clone()
        } else {
            original.clone().unwrap_or_else(|| v.clone())
        };
        let value = template.downcast::<PyDict>()?.copy()?;
        value.set_item(
            "revision",
            key(&memory_read(s, &keyid, workspace)?, "revision")?.call_method1("__add__", (1,))?,
        )?;
        if !redo && original.is_none() {
            value.set_item("status", "deleted")?;
        }
        memory_save(s, &value)?;
        result.append(value)?;
    }
    sql(
        s,
        "UPDATE agent_memory_changes SET undone=? WHERE id=?",
        (!redo, id),
    )?;
    Ok(result)
}
#[pyfunction]
pub(crate) fn memory_common<'p>(
    s: &O<'p>,
    workspace: &O<'p>,
    bot: &O<'p>,
    budget: &O<'p>,
    message: &O<'p>,
    counter: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = s.py();
    let out = PyList::empty(p);
    for r in sql(s,&format!("SELECT value FROM agent_memories WHERE {VISIBLE} AND json_extract(value,'$.frequent')=1 ORDER BY rowid DESC"),(workspace,bot))?.try_iter()?{
        let item=decode(r?.get_item(0)?)?;
        let preview=PyList::new(p,out.iter())?;preview.append(&item)?;
        let kw=PyDict::new(p);kw.set_item("content",encoded(preview.as_any())?)?;
        let request=PyList::new(p,[message.call((),Some(&kw))?])?;
        let count=counter.call1((request,))?;
        if count.le(budget)?{out.append(item)?;}
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn memory_forget_bot(s: &O<'_>, bot: &O<'_>) -> PyResult<()> {
    sql(
        s,
        "DELETE FROM agent_memory_search WHERE id IN (SELECT id FROM agent_memories WHERE bot=?)",
        (bot,),
    )?;
    sql(s, "DELETE FROM agent_memories WHERE bot=?", (bot,))?;
    Ok(())
}
