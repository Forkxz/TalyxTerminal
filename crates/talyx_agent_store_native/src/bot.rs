//! Original Bot durable domain, sharing the original conversation SQLite
//! connection. No worker spawning, provider calls or dispatch effects here.
use super::{at, decode, dict, encode, err, key, none, one, rows, sql, D, O};
use pyo3::{
    prelude::*,
    types::{PyDict, PyList},
};
fn values<'p>(rows: Vec<O<'p>>, p: Python<'p>) -> PyResult<Bound<'p, PyList>> {
    let result = PyList::empty(p);
    for r in rows {
        result.append(decode(r.get_item(0)?)?)?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn bot_entries<'p>(s: &O<'p>, ws: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    values(
        rows(
            s,
            "SELECT value FROM bot_entries WHERE workspace=? ORDER BY rowid DESC",
            (ws,),
        )?,
        s.py(),
    )
}
#[pyfunction]
pub(crate) fn bot_entry<'p>(s: &O<'p>, ws: &O<'p>, id: &O<'p>, kind: &O<'p>) -> PyResult<D<'p>> {
    let row = one(
        s,
        "SELECT value,kind FROM bot_entries WHERE id=? AND workspace=?",
        (id, ws),
    )?;
    if row.is_none() || (kind.is_truthy()? && !kind.eq(row.get_item("kind")?)?) {
        return Err(err(
            s.py(),
            "not_found",
            "This bot or group is unavailable in this workspace",
        ));
    }
    decode(row.get_item("value")?)
}
#[pyfunction]
pub(crate) fn bot_put(s: &O<'_>, ws: &O<'_>, kind: &O<'_>, data: &D<'_>) -> PyResult<()> {
    sql(s,"INSERT INTO bot_entries VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET value=excluded.value",(key(data,"id")?,ws,kind,encode(data)?))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn bot_line<'p>(s: &O<'p>, bot: &O<'p>, line: &O<'p>) -> PyResult<O<'p>> {
    let row = one(
        s,
        "SELECT conversation FROM bot_lines WHERE bot=? AND line=?",
        (bot, line),
    )?;
    if row.is_none() {
        Ok(row)
    } else {
        row.get_item(0)
    }
}
#[pyfunction]
pub(crate) fn bot_record_line(
    s: &O<'_>,
    bot: &O<'_>,
    line: &O<'_>,
    conversation: &O<'_>,
) -> PyResult<()> {
    sql(
        s,
        "INSERT INTO bot_lines VALUES(?,?,?)",
        (bot, line, conversation),
    )?;
    Ok(())
}
#[pyfunction]
pub(crate) fn bot_routine<'p>(s: &O<'p>, ws: &O<'p>, id: &O<'p>) -> PyResult<D<'p>> {
    let row = one(
        s,
        "SELECT value FROM bot_routines WHERE workspace=? AND id=?",
        (ws, id),
    )?;
    if row.is_none() {
        return Err(err(s.py(), "not_found", "This routine is unavailable"));
    }
    decode(row.get_item(0)?)
}
#[pyfunction]
pub(crate) fn bot_write_routine(s: &O<'_>, ws: &O<'_>, value: &D<'_>) -> PyResult<()> {
    sql(s,"INSERT INTO bot_routines VALUES(?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET bot=excluded.bot,conversation=excluded.conversation,value=excluded.value",(key(value,"id")?,ws,key(value,"botId")?,key(value,"conversationId")?,encode(value)?))?;
    Ok(())
}
#[pyfunction]
pub(crate) fn bot_schedules<'p>(s: &O<'p>, ws: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    values(
        rows(
            s,
            "SELECT value FROM bot_routines WHERE workspace=? AND bot IS NULL ORDER BY rowid",
            (ws,),
        )?,
        s.py(),
    )
}
#[pyfunction]
pub(crate) fn bot_routines<'p>(s: &O<'p>, ws: &O<'p>, bot: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    values(
        rows(
            s,
            "SELECT value FROM bot_routines WHERE workspace=? AND bot=? ORDER BY rowid",
            (ws, bot),
        )?,
        s.py(),
    )
}
#[pyfunction]
pub(crate) fn bot_recent_posts<'p>(
    s: &O<'p>,
    ws: &O<'p>,
    line: &O<'p>,
    bot: &O<'p>,
    before: &O<'p>,
    excluding: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let raw=one(s,"SELECT MAX(queued) FROM bot_wakes WHERE bot=? AND line=? AND queued<? AND turn_id IS NOT NULL AND turn_id IS NOT ?",(bot,line,before,excluding))?.get_item(0)?;
    let last = if raw.is_truthy()? {
        raw
    } else {
        0i64.into_pyobject(s.py())?.into_any()
    };
    let result = PyList::empty(s.py());
    for r in rows(s,"SELECT speaker,text,reply FROM bot_messages WHERE workspace=? AND line=? AND at>=? AND at<=? ORDER BY seq",(ws,line,last,before))?{
        let v=PyDict::new(s.py());let speaker=r.get_item("speaker")?;let reply=r.get_item("reply")?;
        v.set_item("from",if speaker.is_truthy()?{speaker}else{"user".into_pyobject(s.py())?.into_any()})?;
        v.set_item("text",r.get_item("text")?)?;
        v.set_item("replyTo",if reply.is_truthy()?{s.py().import("json")?.call_method1("loads",(reply,))?}else{none(s.py())})?;
        result.append(v)?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn bot_message(
    bots: &O<'_>,
    ws: &O<'_>,
    line: &O<'_>,
    speaker: &O<'_>,
    text: &O<'_>,
    mentions: &O<'_>,
    reply: &O<'_>,
    turn: &O<'_>,
    stamp: &O<'_>,
) -> PyResult<()> {
    let p = bots.py();
    let now = at(p)?;
    let encode_value = |value: &O<'_>| -> PyResult<Py<PyAny>> {
        let kw = PyDict::new(p);
        kw.set_item("ensure_ascii", false)?;
        kw.set_item("allow_nan", false)?;
        kw.set_item("separators", (",", ":"))?;
        Ok(p.import("json")?
            .call_method("dumps", (value,), Some(&kw))?
            .unbind())
    };
    let mentions = p.import("builtins")?.getattr("list")?.call1((mentions,))?;
    let reply = if reply.is_truthy()? {
        encode_value(reply)?.into_bound(p)
    } else {
        none(p)
    };
    sql(bots,"INSERT INTO bot_messages(workspace,line,speaker,at,text,mentions,reply,turn_id) VALUES(?,?,?,?,?,?,?,?)",(ws,line,speaker,&now,text,encode_value(&mentions)?,reply,turn))?;
    let entry = dict(bots.call_method1("entry", (ws, line))?)?;
    let last = PyDict::new(p);
    last.set_item("at", stamp.call1((now,))?)?;
    last.set_item("text", text)?;
    entry.set_item("last", last)?;
    let visible = bots
        .getattr("visible")?
        .call_method1("get", (ws, PyDict::new(p)))?
        .call_method0("values")?;
    entry.set_item("unread", !visible.contains(line)?)?;
    bots.call_method1(
        "put",
        (
            ws,
            if entry.contains("members")? {
                "group"
            } else {
                "bot"
            },
            entry,
        ),
    )?;
    Ok(())
}
// The original IANA timezone/dateutil RRULE adapter is retained as an explicit
// calendar callback. This only migrates due-plan coalescing, not scheduling
// dispatch, networking, authorization, or recurrence interpretation.
#[pyfunction]
pub(crate) fn bot_due_run<'p>(
    routine: &D<'p>,
    now: &O<'p>,
    returning: bool,
    paused: bool,
    next_due: &O<'p>,
) -> PyResult<(O<'p>, O<'p>)> {
    let due = key(routine, "nextDue")?;
    if due.is_none() || due.gt(now)? {
        return Ok((none(now.py()), due));
    }
    let next = next_due.call1((
        key(routine, "rrule")?,
        key(routine, "zone")?,
        key(routine, "start")?,
        now,
    ))?;
    let cause = PyDict::new(now.py());
    cause.set_item(
        "kind",
        if paused {
            "skipped"
        } else if returning {
            "catchup"
        } else {
            "schedule"
        },
    )?;
    cause.set_item("due", due)?;
    cause.set_item("routine", key(routine, "name")?)?;
    cause.set_item("routineId", key(routine, "id")?)?;
    Ok((cause.into_any(), next))
}
#[pyfunction]
pub(crate) fn bot_group_handoff(group: &D<'_>, limit: &O<'_>) -> PyResult<(bool, bool)> {
    let rounds = key(group, "rounds")?;
    if limit.is_truthy()? && rounds.ge(limit)? {
        let notify = !key(group, "limitNotified")?.is_truthy()?;
        group.set_item("limitNotified", true)?;
        return Ok((false, notify));
    }
    let next = rounds.call_method1("__add__", (1,))?;
    group.set_item("rounds", &next)?;
    if limit.is_truthy()? && next.eq(limit)? {
        group.set_item("limitNotified", true)?;
        Ok((true, true))
    } else {
        Ok((true, false))
    }
}

/// The caller already applied the original event prompt truncation and backlog
/// cap. Merge only the existing queue record under the original transaction;
/// no provider invocation or dispatch. Keep original sequence summary adapter.
#[pyfunction]
pub(crate) fn bot_queue<'p>(
    s: &O<'p>,
    ws: &O<'p>,
    bot: &O<'p>,
    line: &O<'p>,
    conversation: &O<'p>,
    cause: &D<'p>,
    text: &O<'p>,
    now: &O<'p>,
    skipped: bool,
    queue_key: &O<'p>,
    identity: &O<'p>,
    merge_range: &O<'p>,
    max_backlog: usize,
) -> PyResult<O<'p>> {
    let p = s.py();
    if let Some(routine) = cause.get_item("routineId")? {
        if routine.is_truthy()? && !skipped {
            let kind = key(cause, "kind")?;
            let schedule = kind.eq("schedule")? || kind.eq("catchup")?;
            let query="SELECT id,cause,instruction FROM bot_wakes WHERE workspace=? AND conversation=? AND turn_id IS NULL AND result IS NULL AND json_extract(cause,'$.routineId')=? AND json_extract(cause,'$.kind') IN ";
            let row = if schedule {
                one(
                    s,
                    &format!("{query}(?,?) ORDER BY queued LIMIT 1"),
                    (ws, conversation, routine, "schedule", "catchup"),
                )?
            } else {
                one(
                    s,
                    &format!("{query}(?) ORDER BY queued LIMIT 1"),
                    (ws, conversation, routine, kind),
                )?
            };
            if !row.is_none() {
                let previous = decode(row.get_item("cause")?)?;
                let count = if let Some(v) = previous.get_item("count")? {
                    v
                } else {
                    1i64.into_pyobject(p)?.into_any()
                };
                previous.set_item("count", count.call_method1("__add__", (1,))?)?;
                if let Some(events) = cause.get_item("events")? {
                    let combined = PyList::empty(p);
                    if let Some(old) = previous.get_item("events")? {
                        for item in old.try_iter()? {
                            combined.append(item?)?;
                        }
                    }
                    for item in events.try_iter()? {
                        combined.append(item?)?;
                    }
                    let overflow = combined.len().saturating_sub(max_backlog);
                    let prior = |d: &D<'p>| -> PyResult<O<'p>> {
                        let v = d
                            .get_item("omittedEvents")?
                            .unwrap_or(0i64.into_pyobject(p)?.into_any());
                        p.import("builtins")?.getattr("int")?.call1((v,))
                    };
                    let kept = if overflow > 0 {
                        let dropped = combined.get_slice(0, overflow);
                        previous.set_item(
                            "omittedEvents",
                            prior(&previous)?
                                .call_method1("__add__", (prior(cause)?,))?
                                .call_method1("__add__", (overflow,))?,
                        )?;
                        merge_range.call1((&previous, dropped, cause))?;
                        combined.get_slice(overflow, combined.len())
                    } else {
                        if let Some(omitted) = cause.get_item("omittedEvents")? {
                            if omitted.is_truthy()? {
                                previous.set_item(
                                    "omittedEvents",
                                    prior(&previous)?.call_method1("__add__", (prior(cause)?,))?,
                                )?;
                                merge_range.call1((&previous, PyList::empty(p), cause))?;
                            }
                        }
                        combined
                    };
                    previous.set_item("events", kept)?;
                }
                let id = row.get_item("id")?;
                sql(
                    s,
                    "UPDATE bot_wakes SET cause=? WHERE id=?",
                    (encode(&previous)?, &id),
                )?;
                return Ok(id);
            }
        }
    }
    let id = if queue_key.is_truthy()? {
        queue_key.clone()
    } else {
        identity.call0()?
    };
    let result = if skipped {
        "skipped".into_pyobject(p)?.into_any()
    } else {
        none(p)
    };
    sql(
        s,
        "INSERT INTO bot_wakes VALUES(?,?,?,?,?,?,?,?,NULL,?,NULL)",
        (
            &id,
            ws,
            bot,
            line,
            conversation,
            now,
            encode(cause)?,
            text,
            result,
        ),
    )?;
    Ok(id)
}
