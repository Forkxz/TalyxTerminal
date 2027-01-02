//! Local content-addressed change journal. Original workspace/file access,
//! scan I/O, approval/authorization gates, actual undo effects, Developer
//! history handoff, transaction and runtime card publisher remain authority.
use super::{decode, encode, key, none, one, rows, sql, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PySet, PyTuple},
};
fn oversized(v: &O<'_>) -> PyResult<bool> {
    if v.is_instance_of::<pyo3::types::PyString>() {
        v.call_method1("startswith", ("oversized:",))?.extract()
    } else {
        Ok(false)
    }
}
#[pyfunction]
pub(crate) fn change_keep<'p>(s: &O<'p>, content: &O<'p>) -> PyResult<O<'p>> {
    if content.is_none() || oversized(content)? {
        return Ok(content.clone());
    }
    let digest = s
        .py()
        .import("hashlib")?
        .call_method1("sha256", (content,))?
        .call_method0("hexdigest")?;
    sql(
        s,
        "INSERT OR IGNORE INTO file_images VALUES (?,?)",
        (&digest, content),
    )?;
    Ok(digest)
}
#[pyfunction]
pub(crate) fn change_add(
    s: &O<'_>,
    turn: &O<'_>,
    owner: &O<'_>,
    item: &D<'_>,
    now: &O<'_>,
) -> PyResult<()> {
    sql(s,"INSERT INTO turn_changes(conversation,turn_id,call_id,owner,object_id,item,changed) VALUES(?,?,?,?,?,?,?)",
        (turn.get_item("conversationId")?,turn.get_item("id")?,key(item,"callId")?,owner,key(item,"objectId")?,encode(item)?,now))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn change_record_file<'p>(
    s: &O<'p>,
    turn: &O<'p>,
    id: &O<'p>,
    virtual_path: &O<'p>,
    path: &O<'p>,
    label: &O<'p>,
    before: &O<'p>,
    after: &O<'p>,
    now: &O<'p>,
) -> PyResult<()> {
    let reversible = !(oversized(before)? || oversized(after)?);
    if reversible {
        sql(
            s,
            "INSERT INTO file_changes VALUES (?,?,?,?)",
            (id, path, before, after),
        )?;
    }
    let item = PyDict::new(s.py());
    item.set_item("callId", id)?;
    item.set_item("objectId", virtual_path)?;
    item.set_item("label", label)?;
    item.set_item(
        "kind",
        if before.is_none() {
            "created"
        } else if after.is_none() {
            "deleted"
        } else {
            "updated"
        },
    )?;
    item.set_item("openTarget", s.py().None())?;
    item.set_item("reversible", reversible)?;
    let owner = "files".into_pyobject(s.py())?.into_any();
    change_add(s, turn, &owner, &item, now)
}
#[pyfunction]
pub(crate) fn change_scan_known<'p>(s: &O<'p>, workspace: &O<'p>) -> PyResult<D<'p>> {
    let d = PyDict::new(s.py());
    for r in rows(
        s,
        "SELECT path,size,modified,digest FROM workspace_files WHERE workspace=?",
        (workspace,),
    )? {
        d.set_item(
            r.get_item(0)?,
            PyTuple::new(s.py(), [r.get_item(1)?, r.get_item(2)?, r.get_item(3)?])?,
        )?;
    }
    Ok(d)
}
#[pyfunction]
pub(crate) fn change_scan_commit<'p>(
    s: &O<'p>,
    workspace: &O<'p>,
    found: &D<'p>,
    contents: &O<'p>,
) -> PyResult<D<'p>> {
    for v in contents.try_iter()? {
        change_keep(s, &v?)?;
    }
    sql(
        s,
        "DELETE FROM workspace_files WHERE workspace=?",
        (workspace,),
    )?;
    let result = PyDict::new(s.py());
    for (name, entry) in found.iter() {
        sql(
            s,
            "INSERT INTO workspace_files VALUES (?,?,?,?,?)",
            (
                workspace,
                &name,
                entry.get_item(0)?,
                entry.get_item(1)?,
                entry.get_item(2)?,
            ),
        )?;
        result.set_item(name, entry.get_item(2)?)?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn change_forget_images(s: &O<'_>) -> PyResult<()> {
    sql(s,"DELETE FROM file_images WHERE NOT EXISTS (SELECT 1 FROM file_changes WHERE before=digest OR after=digest) AND NOT EXISTS (SELECT 1 FROM workspace_files w WHERE w.digest=file_images.digest)",PyTuple::empty(s.py()))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn change_scan_diff<'p>(
    before: &O<'p>,
    after: &O<'p>,
    unreadable: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = before.py();
    let a = before.call_method0("keys")?;
    let b = after.call_method0("keys")?;
    let names = p
        .import("builtins")?
        .getattr("sorted")?
        .call1((a.call_method1("__or__", (b,))?,))?;
    let out = PyList::empty(p);
    for n in names.try_iter()? {
        let n = n?;
        if unreadable.contains(&n)? {
            continue;
        }
        let x = before.call_method1("get", (&n,))?;
        let y = after.call_method1("get", (&n,))?;
        if !x.eq(&y)? {
            out.append(PyTuple::new(p, [n, x, y])?)?;
        }
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn change_card<'p>(s: &O<'p>, turn: &O<'p>) -> PyResult<O<'p>> {
    let p = s.py();
    let tid = turn.get_item("id")?;
    let r=rows(s,"SELECT owner,item,undone FROM turn_changes WHERE turn_id=? AND owner!='memory' ORDER BY rowid",(&tid,))?;
    if r.is_empty() {
        return Ok(none(p));
    }
    let items = PyDict::new(p);
    let kinds = PyDict::new(p);
    let undone_by_key = PyDict::new(p);
    for row in r {
        let owner = row.get_item(0)?;
        let item = decode(row.get_item(1)?)?;
        let undone = row.get_item(2)?;
        let obj = key(&item, "objectId")?;
        let k = if obj.is_none() {
            key(&item, "callId")?
        } else {
            PyTuple::new(p, [owner, obj])?.into_any()
        };
        let last = key(&item, "kind")?;
        let first = match kinds.get_item(&k)? {
            Some(v) => v.get_item(0)?,
            None => last.clone(),
        };
        kinds.set_item(&k, PyTuple::new(p, [&first, &last])?)?;
        let prev = items.get_item(&k)?;
        let reversible = key(&item, "reversible")?;
        let merged = item.copy()?;
        if first.eq("created")? {
            merged.set_item("kind", first)?;
        } else if last.eq("deleted")? {
            merged.set_item("kind", last)?;
        } else {
            merged.set_item("kind", "updated")?;
        }
        let combined = if let Some(v) = prev {
            if !v.get_item("reversible")?.is_truthy()? {
                v.get_item("reversible")?
            } else {
                reversible.clone()
            }
        } else {
            reversible.clone()
        };
        merged.set_item("reversible", combined)?;
        items.set_item(&k, merged)?;
        if reversible.is_truthy()? {
            let prior = undone_by_key
                .get_item(&k)?
                .map(|v| v.is_truthy())
                .transpose()?
                .unwrap_or(true);
            undone_by_key.set_item(k, prior && undone.is_truthy()?)?;
        }
    }
    let shown = PyList::empty(p);
    let mut count = 0;
    let mut all = true;
    for (k, item) in items.iter() {
        let pair = kinds.get_item(&k)?.ok_or_else(|| {
            pyo3::exceptions::PyRuntimeError::new_err("Missing same-turn change kind")
        })?;
        if pair.get_item(0)?.eq("created")? && pair.get_item(1)?.eq("deleted")? {
            continue;
        }
        shown.append(&item)?;
        if item.get_item("reversible")?.is_truthy()? {
            count += 1;
            all &= undone_by_key
                .get_item(&k)?
                .map(|v| v.is_truthy())
                .transpose()?
                .unwrap_or(false);
        }
    }
    let card = PyDict::new(p);
    card.set_item("id", format!("changes_{}", tid.extract::<String>()?))?;
    card.set_item("type", "changes")?;
    card.set_item("items", shown)?;
    card.set_item("undone", count > 0 && all)?;
    Ok(card.into_any())
}
#[pyfunction]
pub(crate) fn change_image<'p>(s: &O<'p>, v: &O<'p>) -> PyResult<O<'p>> {
    if v.is_instance_of::<pyo3::types::PyString>() {
        let r = one(s, "SELECT content FROM file_images WHERE digest=?", (v,))?;
        if r.is_none() {
            Ok(r)
        } else {
            r.get_item(0)
        }
    } else {
        Ok(v.clone())
    }
}
#[pyfunction]
pub(crate) fn change_revert_rows<'p>(
    s: &O<'p>,
    turn_id: &O<'p>,
    undo: bool,
    since: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = s.py();
    let irreversible = PySet::empty(p)?;
    for r in rows(s,"SELECT DISTINCT owner, object_id FROM turn_changes WHERE turn_id=? AND object_id IS NOT NULL AND json_extract(item,'$.reversible')=0",(turn_id,))?{
        irreversible.add(PyTuple::new(p,[r.get_item(0)?,r.get_item(1)?])?)?;
    }
    let out = PyList::empty(p);
    for r in rows(s,"SELECT DISTINCT call_id, owner, object_id FROM turn_changes WHERE turn_id=? AND undone=? AND changed>=? AND json_extract(item,'$.reversible')=1 ORDER BY rowid",(turn_id,if undo{0}else{1},since))?{
        let owner=r.get_item(1)?;let obj=r.get_item(2)?;
        if !irreversible.contains(PyTuple::new(p,[&owner,&obj])?)?{out.append(PyTuple::new(p,[r.get_item(0)?,owner])?)?;}
    }
    Ok(out)
}
#[pyfunction]
pub(crate) fn change_revert_mark(
    s: &O<'_>,
    turn_id: &O<'_>,
    id: &O<'_>,
    undo: bool,
) -> PyResult<()> {
    sql(
        s,
        "UPDATE turn_changes SET undone=? WHERE turn_id=? AND call_id=?",
        (undo, turn_id, id),
    )?;
    Ok(())
}
