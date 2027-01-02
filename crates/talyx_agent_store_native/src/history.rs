//! Original history/checkpoint data decisions. Original LangGraph saver,
//! files, undo authorization and scheduling remain Python authorities.
use super::{decode, err, key, none, one, rows, sql, D, O};
use pyo3::{
    exceptions::PyRuntimeError,
    prelude::*,
    types::{PyDict, PyList, PySet, PyTuple},
};
fn default_attr<'p>(o: &O<'p>, name: &str) -> PyResult<O<'p>> {
    o.py()
        .import("builtins")?
        .getattr("getattr")?
        .call1((o, name, none(o.py())))
}
fn get<'p>(o: &O<'p>, key: &str) -> PyResult<O<'p>> {
    o.call_method1("get", (key,))
}
fn transaction(s: &O<'_>) -> PyResult<()> {
    if !s.getattr("db")?.getattr("in_transaction")?.is_truthy()? {
        return Err(PyRuntimeError::new_err(
            "History write requires original transaction",
        ));
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn history_thread<'p>(s: &O<'p>, cid: &O<'p>) -> PyResult<O<'p>> {
    let row = one(
        s,
        "SELECT thread FROM graph_branches WHERE conversation=? ORDER BY rowid DESC LIMIT 1",
        (cid,),
    )?;
    if row.is_none() {
        Ok(cid.clone())
    } else {
        row.get_item(0)
    }
}
#[pyfunction]
pub(crate) fn history_record_branch(s: &O<'_>, cid: &O<'_>, dest: &O<'_>) -> PyResult<()> {
    transaction(s)?;
    sql(s, "INSERT INTO graph_branches VALUES (?,?)", (dest, cid))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn history_boundary<'p>(
    s: &O<'p>,
    cid: &O<'p>,
    ws: &O<'p>,
    item: &O<'p>,
    role: &str,
) -> PyResult<(O<'p>, O<'p>, D<'p>, O<'p>)> {
    let p = s.py();
    let conversation = s.call_method1("conversation", (cid, ws))?;
    if !conversation
        .call_method1("get", ("kind", "chat"))?
        .eq("chat")?
        || s.call_method1("active", (cid,))?.is_truthy()?
    {
        return Err(err(
            p,
            "conflict",
            "Choose a finished chat before changing its history",
        ));
    }
    let row = one(
        s,
        "SELECT turn_id,value FROM cards WHERE id=? AND conversation=?",
        (item, cid),
    )?;
    if row.is_none() {
        return Err(err(p, "not_found", "This message is unavailable"));
    }
    let card = decode(row.get_item("value")?)?;
    if !get(card.as_any(), "role")?.eq(role)? || !card.contains("checkpointId")? {
        return Err(err(
            p,
            "invalid_input",
            "This message has no saved boundary for this operation",
        ));
    }
    let event=one(s,"SELECT MIN(seq) FROM events WHERE conversation=? AND json_extract(value,'$.type')='card' AND json_extract(value,'$.payload.id')=?",(cid,item))?.get_item(0)?;
    Ok((conversation, row.get_item("turn_id")?, card, event))
}
#[pyfunction]
pub(crate) fn history_cards_at<'p>(s: &O<'p>, cid: &O<'p>, seq: &O<'p>) -> PyResult<D<'p>> {
    let p = s.py();
    let cards = PyDict::new(p);
    for row in rows(s,"SELECT value FROM events WHERE conversation=? AND seq<=? AND json_extract(value,'$.type')='card' ORDER BY seq",(cid,seq))?{
        let event=decode(row.get_item(0)?)?;
        let card=key(&event,"payload")?;
        let mut turn=key(&event,"turnId")?;
        if !turn.is_truthy()?{turn="".into_pyobject(p)?.into_any()}
        cards.set_item(card.get_item("id")?,(turn,card))?;
    }
    Ok(cards)
}
#[pyfunction]
pub(crate) fn history_dirty(item: &O<'_>, ai_type: &O<'_>, tool_type: &O<'_>) -> PyResult<bool> {
    if item.is_none() {
        return Ok(false);
    }
    let writes = item.getattr("pending_writes")?;
    if writes.is_truthy()? {
        for write in writes.try_iter()? {
            let write = write?;
            if write.len()? >= 2 && write.get_item(1)?.eq("__interrupt__")? {
                return Ok(true);
            }
        }
    }
    let values = get(&item.getattr("checkpoint")?, "channel_values")?;
    if !values.is_truthy()? {
        return Ok(false);
    }
    let messages = get(&values, "messages")?;
    if !messages.is_truthy()? {
        return Ok(false);
    }
    let answered = PySet::empty(item.py())?;
    for msg in messages.try_iter()? {
        let msg = msg?;
        if msg.is_instance(tool_type)? {
            let id = default_attr(&msg, "tool_call_id")?;
            if id.is_truthy()? {
                answered.add(id)?;
            }
        }
    }
    for msg in messages.try_iter()? {
        let msg = msg?;
        if !msg.is_instance(ai_type)? {
            continue;
        }
        let calls = default_attr(&msg, "tool_calls")?;
        if !calls.is_truthy()? {
            continue;
        }
        for call in calls.try_iter()? {
            let call = call?;
            let id = if call.is_instance_of::<PyDict>() {
                get(&call, "id")?
            } else {
                default_attr(&call, "id")?
            };
            if id.is_truthy()? && !answered.contains(id)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
#[pyfunction]
pub(crate) fn history_trim<'p>(
    row: &O<'p>,
    messages: &Bound<'p, PyList>,
    tool_type: &O<'p>,
    encode: &O<'p>,
) -> PyResult<O<'p>> {
    let p = row.py();
    if messages.is_empty() {
        return Ok(none(p));
    }
    let boundary = row.get_item("boundary_message_id")?;
    let mut resolved = None;
    if boundary.is_truthy()? {
        for (idx, msg) in messages.iter().enumerate() {
            if default_attr(&msg, "id")?.eq(&boundary)? {
                resolved = Some(idx + 1);
                break;
            }
        }
    }
    let stored = p
        .import("json")?
        .call_method1("loads", (row.get_item("trimmed_tool_calls")?,))?;
    let ids = PySet::empty(p)?;
    for msg in messages.iter().take(resolved.unwrap_or(messages.len())) {
        if msg.is_instance(tool_type)? {
            let id = default_attr(&msg, "tool_call_id")?;
            if id.is_truthy()? {
                ids.add(id)?;
            }
        }
    }
    let kept = PyList::empty(p);
    for id in stored.try_iter()? {
        let id = id?;
        if ids.contains(&id)? {
            kept.append(id)?;
        }
    }
    let index = if let Some(index) = resolved {
        index
    } else {
        if kept.is_empty() {
            return Ok(none(p));
        }
        let kept_ids = PySet::new(p, kept.iter())?;
        let mut last = 0;
        for (idx, msg) in messages.iter().enumerate() {
            if msg.is_instance(tool_type)?
                && kept_ids.contains(default_attr(&msg, "tool_call_id")?)?
            {
                last = idx + 1;
            }
        }
        last
    };
    if index == 0 {
        return Ok(none(p));
    }
    let id = default_attr(&messages.get_item(index - 1)?, "id")?;
    let encoded = encode.call1((kept,))?;
    Ok(PyTuple::new(
        p,
        [
            index.into_pyobject(p)?.into_any(),
            id,
            encoded,
            none(p),
            row.get_item("updated_at")?,
        ],
    )?
    .into_any())
}
#[pyfunction]
pub(crate) fn history_copy_answer<'p>(
    s: &O<'p>,
    saved: &D<'p>,
    cid: &O<'p>,
    turn: &O<'p>,
    uuid: &O<'p>,
    encode: &O<'p>,
) -> PyResult<()> {
    transaction(s)?;
    let p = s.py();
    let refs = PyList::empty(p);
    for source in saved
        .call_method1("get", ("references", PyList::empty(p)))?
        .try_iter()?
    {
        let source = source?;
        let reference = PyDict::new(p);
        reference.call_method1("update", (&source,))?;
        let id = uuid.call0()?.getattr("hex")?;
        reference.set_item("id", &id)?;
        sql(
            s,
            "INSERT INTO references_data VALUES (?,?,?,?)",
            (&id, cid, turn, encode.call1((&reference,))?),
        )?;
        let old = source.get_item("id")?.extract::<String>()?;
        let new = id.extract::<String>()?;
        let text = key(saved, "text")?.call_method1(
            "replace",
            (format!("[[ref:{old}]]"), format!("[[ref:{new}]]")),
        )?;
        saved.set_item("text", text)?;
        refs.append(reference)?;
    }
    saved.set_item("references", refs)?;
    Ok(())
}
#[pyfunction]
pub(crate) fn history_copy_child<'p>(
    s: &O<'p>,
    children: &O<'p>,
    saved: &D<'p>,
    source_id: &O<'p>,
    cid: &O<'p>,
    turn: &O<'p>,
    encode: &O<'p>,
) -> PyResult<()> {
    transaction(s)?;
    let p = s.py();
    let source = children.call_method1("read", (source_id,))?;
    let id = key(saved, "id")?;
    let mut cursor = 0u64.into_pyobject(p)?.into_any();
    for row in rows(
        s,
        "SELECT card_id,value FROM child_details WHERE child=? AND seq<=? ORDER BY seq",
        (source_id, key(saved, "detailCursor")?),
    )? {
        let detail = decode(row.get_item("value")?)?;
        detail.set_item("childRunId", &id)?;
        cursor = sql(
            s,
            "INSERT INTO child_details(child,card_id,value) VALUES (?,?,?)",
            (&id, row.get_item("card_id")?, encode.call1((detail,))?),
        )?
        .getattr("lastrowid")?;
    }
    saved.set_item("conversationId", cid)?;
    saved.set_item("turnId", turn)?;
    saved.set_item("detailCursor", cursor)?;
    let child = PyDict::new(p);
    child.call_method1("update", (source,))?;
    child.call_method1("update", (saved,))?;
    sql(
        s,
        "INSERT INTO child_runs VALUES (?,?,?,?)",
        (&id, cid, turn, encode.call1((child,))?),
    )?;
    Ok(())
}
