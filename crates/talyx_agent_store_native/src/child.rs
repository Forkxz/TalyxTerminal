//! Existing ChildRuns durable storage and projection journal. Middleware and
//! actual asynchronous model execution/stop scheduling remain Python.
use super::{conversation, decode, dict, err, key, none, one, rows, sql, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};
fn encoded<'p>(d: &D<'p>) -> PyResult<O<'p>> {
    let kw = PyDict::new(d.py());
    kw.set_item("ensure_ascii", false)?;
    kw.set_item("allow_nan", false)?;
    kw.set_item("sort_keys", true)?;
    kw.set_item("separators", (",", ":"))?;
    d.py().import("json")?.call_method("dumps", (d,), Some(&kw))
}
#[pyfunction]
pub(crate) fn child_read<'p>(
    s: &O<'p>,
    identity: &O<'p>,
    workspace: &O<'p>,
    owner: &O<'p>,
) -> PyResult<D<'p>> {
    let row = one(s, "SELECT value FROM child_runs WHERE id=?", (identity,))?;
    if row.is_none() {
        return Err(err(s.py(), "target_gone", "The child run is unavailable"));
    }
    let child = decode(row.get_item(0)?)?;
    let parent = key(&child, "conversationId")?;
    conversation(s, &parent, workspace)?;
    if !owner.is_none() && !parent.eq(owner)? {
        return Err(err(
            s.py(),
            "permission_denied",
            "Child run belongs to another conversation",
        ));
    }
    Ok(child)
}
#[pyfunction]
pub(crate) fn child_store(s: &O<'_>, value: &D<'_>) -> PyResult<()> {
    sql(
        s,
        "INSERT OR REPLACE INTO child_runs VALUES (?,?,?,?)",
        (
            key(value, "id")?,
            key(value, "conversationId")?,
            key(value, "turnId")?,
            encoded(value)?,
        ),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn child_detail<'p>(
    runs: &O<'p>,
    turn: &D<'p>,
    card: &D<'p>,
    stamp: &O<'p>,
) -> PyResult<()> {
    let s = runs.getattr("store")?;
    let p = s.py();
    let identity = key(turn, "childRunId")?;
    let raw_id = key(card, "id")?;
    let previous = one(
        &s,
        "SELECT value FROM child_details WHERE child=? AND card_id=? ORDER BY seq DESC LIMIT 1",
        (&identity, &raw_id),
    )?;
    let sequence = one(
        &s,
        "SELECT COALESCE(MAX(seq),0)+1 FROM child_details",
        PyTuple::empty(p),
    )?
    .get_item(0)?;
    let material = card.copy()?;
    material.set_item("childRunId", &identity)?;
    let old = if previous.is_none() {
        none(p)
    } else {
        decode(previous.get_item(0)?)?.into_any()
    };
    let value = dict(stamp.call1((material, old, sequence))?)?;
    let cursor = sql(
        &s,
        "INSERT INTO child_details(child,card_id,value) VALUES (?,?,?)",
        (&identity, &raw_id, encoded(&value)?),
    )?;
    let child = child_read(&s, &identity, &none(p), &none(p))?;
    let event = PyDict::new(p);
    event.set_item("childRunId", &identity)?;
    let seq = cursor.getattr("lastrowid")?;
    event.set_item("seq", &seq)?;
    event.set_item("card", value)?;
    s.call_method1(
        "event",
        (
            key(turn, "conversationId")?,
            key(turn, "id")?,
            "child_detail",
            event,
        ),
    )?;
    child.set_item("detailCursor", seq)?;
    let kind = key(card, "type")?;
    let card_id = raw_id.extract::<String>()?;
    if kind.eq("process_group")? && (previous.is_none() || !card_id.starts_with("model_")) {
        let models=one(&s,"SELECT COUNT(DISTINCT card_id) FROM child_details WHERE child=? AND card_id LIKE 'model_%'",(&identity,))?.get_item(0)?;
        let calls = one(
            &s,
            "SELECT COUNT(*) FROM calls WHERE json_extract(value,'$.childRunId')=?",
            (&identity,),
        )?
        .get_item(0)?;
        child.set_item("steps", models.call_method1("__add__", (calls,))?)?;
    }
    if card_id.starts_with("process_") {
        let steps = key(card, "steps")?;
        if steps.is_truthy()? {
            child.set_item("lastAction", steps.get_item(-1)?.get_item("title")?)?;
        }
    }
    if kind.eq("task")? || kind.eq("result")? {
        let running=!one(&s,"SELECT 1 FROM child_details d WHERE child=? AND seq=(SELECT MAX(seq) FROM child_details c WHERE c.child=d.child AND c.card_id=d.card_id) AND json_extract(value,'$.type')='task' LIMIT 1",(&identity,))?.is_none();
        child.set_item("businessRunning", running)?;
    }
    runs.call_method1("save", (child,))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn child_details<'p>(
    runs: &O<'p>,
    identity: &O<'p>,
    workspace: &O<'p>,
    owner: &O<'p>,
    after: &O<'p>,
) -> PyResult<D<'p>> {
    let s = runs.getattr("store")?;
    let p = s.py();
    let child = child_read(&s, identity, workspace, owner)?;
    let raw = rows(
        &s,
        "SELECT seq,value FROM child_details WHERE child=? AND seq>? ORDER BY seq LIMIT 51",
        (identity, after),
    )?;
    let items = PyList::empty(p);
    for row in raw.iter().take(50) {
        let item = PyDict::new(p);
        item.set_item("seq", row.get_item("seq")?)?;
        item.set_item("card", decode(row.get_item("value")?)?)?;
        items.append(item)?;
    }
    let result = PyDict::new(p);
    result.set_item("child", runs.call_method1("project", (child,))?)?;
    result.set_item("items", items)?;
    result.set_item(
        "nextAfter",
        if raw.len() > 50 {
            raw[49].get_item("seq")?
        } else {
            none(p)
        },
    )?;
    Ok(result)
}
#[pyfunction]
pub(crate) fn child_delete(s: &O<'_>, owner: &O<'_>) -> PyResult<()> {
    sql(
        s,
        "DELETE FROM child_details WHERE child IN (SELECT id FROM child_runs WHERE conversation=?)",
        (owner,),
    )?;
    sql(s, "DELETE FROM child_runs WHERE conversation=?", (owner,))?;
    Ok(())
}
