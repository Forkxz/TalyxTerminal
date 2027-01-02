//! Agent durable journal domain; the original Python SQLite connection and
//! outer transaction remain the only database and commit/event authorities.
use pyo3::{
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};
mod bot;
mod bot_receipts;
mod bot_runtime;
use bot_receipts::*;
use bot_runtime::*;
mod checkpoint_copy;
mod child;
use checkpoint_copy::*;
mod child_execution;
use child_execution::*;
mod execution;
mod graph;
mod provider_runtime;
use provider_runtime::*;
mod history;
use graph::*;
use history::*;
mod attachment;
mod change_journal;
mod config_data;
mod experience_workflow;
mod workflow_data;
use experience_workflow::*;
use workflow_data::*;
mod experience;
mod memory;
use attachment::*;
use change_journal::*;
use config_data::*;
mod settings_domain;
use bot::*;
use child::*;
use execution::*;
use experience::*;
use memory::*;
use settings_domain::*;
type O<'p> = Bound<'p, PyAny>;
type D<'p> = Bound<'p, PyDict>;
fn sql<'p, P: IntoPyObject<'p>>(s: &O<'p>, query: &str, params: P) -> PyResult<O<'p>> {
    s.getattr("db")?.call_method1("execute", (query, params))
}
fn one<'p, P: IntoPyObject<'p>>(s: &O<'p>, q: &str, p: P) -> PyResult<O<'p>> {
    sql(s, q, p)?.call_method0("fetchone")
}
fn rows<'p, P: IntoPyObject<'p>>(s: &O<'p>, q: &str, p: P) -> PyResult<Vec<O<'p>>> {
    sql(s, q, p)?.call_method0("fetchall")?.extract()
}
fn decode<'p>(o: O<'p>) -> PyResult<D<'p>> {
    Ok(o.py()
        .import("json")?
        .call_method1("loads", (o,))?
        .downcast_into::<PyDict>()?)
}
fn encode<'p>(o: &D<'p>) -> PyResult<O<'p>> {
    let kw = PyDict::new(o.py());
    kw.set_item("ensure_ascii", false)?;
    kw.set_item("allow_nan", false)?;
    kw.set_item("separators", (",", ":"))?;
    o.py().import("json")?.call_method("dumps", (o,), Some(&kw))
}
fn at(p: Python<'_>) -> PyResult<O<'_>> {
    p.import("time")?.call_method0("time")
}
fn none(p: Python<'_>) -> O<'_> {
    p.None().into_bound(p)
}
fn err(p: Python<'_>, code: &str, msg: &str) -> PyErr {
    let result = (|| -> PyResult<O<'_>> {
        let translated = p.import("talyx_sdk.i18n")?.getattr("t")?.call1((msg,))?;
        p.import("talyx_sdk")?
            .getattr("ContractError")?
            .call1((code, translated))
    })();
    match result {
        Ok(e) => PyErr::from_value(e),
        Err(e) => e,
    }
}
fn dict<'p>(o: O<'p>) -> PyResult<D<'p>> {
    Ok(o.downcast_into::<PyDict>()?)
}
fn key<'p>(d: &D<'p>, name: &str) -> PyResult<O<'p>> {
    d.as_any().get_item(name)
}
fn eq(o: &O<'_>, v: &str) -> PyResult<bool> {
    o.eq(v)
}
fn terminal(o: &O<'_>) -> PyResult<bool> {
    Ok(matches!(
        o.extract::<String>()?.as_str(),
        "completed" | "failed" | "cancelled" | "interrupted" | "budget_exceeded"
    ))
}
fn raw<'p>(row: O<'p>) -> PyResult<O<'p>> {
    if row.is_none() {
        Ok(row)
    } else {
        Ok(decode(row.get_item(0)?)?.into_any())
    }
}
fn watermark<'p>(s: &O<'p>, id: &O<'p>) -> PyResult<O<'p>> {
    let result = one(s, "SELECT MAX(seq) FROM events WHERE conversation=?", (id,))?.get_item(0)?;
    if result.is_truthy()? {
        Ok(result)
    } else {
        Ok(0i64.into_pyobject(s.py())?.into_any())
    }
}
#[pyfunction]
fn conversation<'p>(s: &O<'p>, id: &O<'p>, workspace: &O<'p>) -> PyResult<D<'p>> {
    let row = one(
        s,
        "SELECT workspace,value FROM conversations WHERE id=?",
        (id,),
    )?;
    if row.is_none() || (!workspace.is_none() && !row.get_item("workspace")?.eq(workspace)?) {
        return Err(err(
            s.py(),
            "target_gone",
            "This conversation is unavailable in this workspace",
        ));
    }
    decode(row.get_item("value")?)
}
#[pyfunction]
fn turn<'p>(s: &O<'p>, id: &O<'p>) -> PyResult<D<'p>> {
    let row = one(s, "SELECT value FROM turns WHERE id=?", (id,))?;
    if row.is_none() {
        return Err(err(s.py(), "target_gone", "This turn is unavailable"));
    }
    decode(row.get_item(0)?)
}
#[pyfunction]
fn active<'p>(s: &O<'p>, id: &O<'p>) -> PyResult<O<'p>> {
    raw(one(s,"SELECT value FROM turns WHERE conversation=? AND state NOT IN ('completed','failed','cancelled','interrupted','budget_exceeded') ORDER BY state NOT IN ('queued','running','waiting_approval'),created LIMIT 1",(id,))?)
}
#[pyfunction]
fn unread(s: &O<'_>, id: &O<'_>) -> PyResult<bool> {
    let row = one(
        s,
        "SELECT seq FROM conversation_seen WHERE conversation=?",
        (id,),
    )?;
    let seq = if row.is_none() {
        0i64.into_pyobject(s.py())?.into_any()
    } else {
        row.get_item(0)?
    };
    Ok(!one(s,"SELECT 1 FROM events WHERE conversation=? AND seq>? AND json_extract(value,'$.type')='card' LIMIT 1",(id,seq))?.is_none())
}
#[pyfunction]
fn seen(s: &O<'_>, id: &O<'_>) -> PyResult<()> {
    sql(s,"INSERT OR REPLACE INTO conversation_seen SELECT ?, COALESCE(MAX(seq), 0) FROM events WHERE conversation=?",(id,id))?;
    Ok(())
}
#[pyfunction]
fn pending_business_turns<'p>(
    s: &O<'p>,
    id: &O<'p>,
    exclude: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let excluded = if exclude.is_truthy()? {
        exclude.extract::<String>()?
    } else {
        String::new()
    };
    let items=rows(s,"SELECT turn_id FROM cards WHERE conversation=? AND id!=? AND json_extract(value,'$.type')='task' UNION SELECT turn_id FROM child_runs WHERE conversation=? AND json_extract(value,'$.businessRunning')=1",(id,format!("task_{excluded}"),id))?;
    let output = PyList::empty(s.py());
    for row in items {
        output.append(row.get_item(0)?)?;
    }
    Ok(output)
}
#[pyfunction]
fn panel_conversation<'p>(s: &O<'p>, workspace: &O<'p>, selected: &O<'p>) -> PyResult<O<'p>> {
    let row=one(s,"SELECT id FROM conversations WHERE workspace=? AND (id=? OR EXISTS (SELECT 1 FROM json_each(conversations.value,'$.copyAncestors') WHERE value=?)) ORDER BY id=? DESC LIMIT 1",(workspace,selected,selected,selected))?;
    if row.is_none() {
        Ok(row)
    } else {
        row.get_item(0)
    }
}
#[pyfunction]
fn list<'p>(s: &O<'p>, workspace: &O<'p>, offset: i64) -> PyResult<D<'p>> {
    let rows=rows(s,"SELECT value FROM conversations WHERE workspace=? AND COALESCE(json_extract(value,'$.kind'),'chat')='chat' ORDER BY json_extract(value,'$.pinned') DESC,updated DESC LIMIT 26 OFFSET ?",(workspace,offset))?;
    let items = PyList::empty(s.py());
    for row in rows.iter().take(25) {
        let item = decode(row.get_item(0)?)?;
        let id = key(&item, "id")?;
        let description = dict(s.call_method1("describe", (&item,))?)?;
        description.set_item("activeTurn", active(s, &id)?)?;
        description.set_item("eventWatermark", watermark(s, &id)?)?;
        description.set_item("unread", unread(s, &id)?)?;
        items.append(description)?;
    }
    let result = PyDict::new(s.py());
    result.set_item("items", items)?;
    result.set_item(
        "nextOffset",
        if rows.len() > 25 {
            Some(offset + 25)
        } else {
            None
        },
    )?;
    Ok(result)
}
#[pyfunction]
fn events<'p>(s: &O<'p>, id: &O<'p>, workspace: &O<'p>, after: &O<'p>) -> PyResult<D<'p>> {
    conversation(s, id, workspace)?;
    let rows = rows(
        s,
        "SELECT seq,value FROM events WHERE conversation=? AND seq>? ORDER BY seq LIMIT 101",
        (id, after),
    )?;
    let items = PyList::empty(s.py());
    for row in rows.iter().take(100) {
        let v = decode(row.get_item("value")?)?;
        v.set_item("seq", row.get_item("seq")?)?;
        items.append(v)?;
    }
    let result = PyDict::new(s.py());
    result.set_item("items", items)?;
    result.set_item(
        "nextAfter",
        if rows.len() > 100 {
            rows[99].get_item("seq")?
        } else {
            none(s.py())
        },
    )?;
    Ok(result)
}
fn before_or_now<'p>(p: Python<'p>, before: &O<'p>) -> PyResult<O<'p>> {
    if before.is_none() {
        at(p)?.call_method1("__add__", (1,))
    } else {
        Ok(before.clone())
    }
}
fn page_time<'p>(p: Python<'p>, row: Option<&O<'p>>) -> PyResult<O<'p>> {
    if let Some(row) = row {
        row.get_item("created")
    } else {
        Ok(0i64.into_pyobject(p)?.into_any())
    }
}
#[pyfunction]
fn read<'p>(s: &O<'p>, id: &O<'p>, workspace: &O<'p>, before: &O<'p>) -> PyResult<D<'p>> {
    let conversation = conversation(s, id, workspace)?;
    let p = s.py();
    let raw=rows(s,"SELECT created,turn_id,value FROM cards WHERE conversation=? AND created<? ORDER BY created DESC LIMIT 51",(id,before_or_now(p,before)?))?;
    let extended = raw.len() > 50;
    let mut page: Vec<_> = raw.into_iter().take(50).collect();
    if extended {
        let mut floor = page_time(p, page.last())?;
        loop {
            let first=one(s,"SELECT MIN(created) FROM cards WHERE conversation=? AND turn_id != '' AND turn_id IN (SELECT turn_id FROM cards WHERE conversation=? AND created>=? AND created<?)",(id,id,&floor,before_or_now(p,before)?))?.get_item(0)?;
            if first.is_none() || first.ge(&floor)? {
                break;
            }
            floor = first;
        }
        page=rows(s,"SELECT created,turn_id,value FROM cards WHERE conversation=? AND created>=? AND created<? ORDER BY created DESC,rowid DESC",(id,floor,before_or_now(p,before)?))?;
    }
    let low = page_time(p, page.last())?;
    let high = page_time(p, page.first())?;
    let more = extended
        && !one(
            s,
            "SELECT 1 FROM cards WHERE conversation=? AND created<? LIMIT 1",
            (id, &low),
        )?
        .is_none();
    let turns=rows(s,"SELECT value FROM turns WHERE conversation=? AND (state NOT IN ('completed','failed','cancelled','interrupted','budget_exceeded') OR id IN (SELECT turn_id FROM cards WHERE conversation=? AND created>=? AND created<=?)) ORDER BY created DESC",(id,id,&low,high))?;
    let water = watermark(s, id)?;
    let parsed = PyList::empty(p);
    for row in turns.into_iter().rev() {
        let v = decode(row.get_item(0)?)?;
        if let Some(wake) = v.get_item("wake")? {
            if let Ok(wake) = wake.downcast_into::<PyDict>() {
                if wake.contains("events")? {
                    let wake = wake.copy()?;
                    wake.del_item("events")?;
                    v.set_item("wake", wake)?;
                }
            }
        }
        parsed.append(v)?;
    }
    let cards = PyList::empty(p);
    for row in page.into_iter().rev() {
        let v = dict(s.call_method1("with_materials", (decode(row.get_item("value")?)?,))?)?;
        v.set_item("turnId", row.get_item("turn_id")?)?;
        cards.append(v)?;
    }
    let result = PyDict::new(p);
    result.set_item("conversation", s.call_method1("describe", (conversation,))?)?;
    result.set_item("cards", cards)?;
    result.set_item("turns", parsed)?;
    result.set_item("watermark", water)?;
    result.set_item("nextBefore", if more { low } else { none(p) })?;
    Ok(result)
}
#[pyfunction]
fn save_conversation<'p>(s: &O<'p>, value: &D<'p>) -> PyResult<D<'p>> {
    let value = value.copy()?;
    value.set_item("updatedAt", at(s.py())?)?;
    sql(
        s,
        "INSERT OR REPLACE INTO conversations VALUES (?,?,?,?)",
        (
            key(&value, "id")?,
            key(&value, "workspaceId")?,
            key(&value, "updatedAt")?,
            encode(&value)?,
        ),
    )?;
    Ok(value)
}
#[pyfunction]
fn event<'p>(
    s: &O<'p>,
    id: &O<'p>,
    turn_id: &O<'p>,
    kind: &str,
    payload: &O<'p>,
) -> PyResult<D<'p>> {
    let payload = if kind == "conversation" {
        s.call_method1("describe", (payload,))?
    } else {
        payload.clone()
    };
    let value = PyDict::new(s.py());
    value.set_item("conversationId", id)?;
    value.set_item(
        "workspaceId",
        key(&conversation(s, id, &none(s.py()))?, "workspaceId")?,
    )?;
    value.set_item("turnId", turn_id)?;
    value.set_item("type", kind)?;
    value.set_item("activity", s.call_method1("activity", (id,))?)?;
    value.set_item("payload", payload)?;
    value.set_item("at", at(s.py())?)?;
    let cursor = sql(
        s,
        "INSERT INTO events(conversation,value) VALUES (?,?)",
        (id, encode(&value)?),
    )?;
    value.set_item("seq", cursor.getattr("lastrowid")?)?;
    s.getattr("pending_events")?
        .call_method1("append", (&value,))?;
    Ok(value)
}
#[pyfunction]
fn save_turn<'p>(s: &O<'p>, value: &D<'p>) -> PyResult<D<'p>> {
    let id = key(value, "id")?;
    let conversation = key(value, "conversationId")?;
    sql(
        s,
        "INSERT OR REPLACE INTO turns VALUES (?,?,?,?,?)",
        (
            &id,
            &conversation,
            key(value, "createdAt")?,
            key(value, "state")?,
            encode(value)?,
        ),
    )?;
    event(s, &conversation, &id, "turn", value.as_any())?;
    Ok(value.clone())
}
#[pyfunction]
fn card<'p>(
    s: &O<'p>,
    id: &O<'p>,
    turn_id: &O<'p>,
    value: &D<'p>,
    stamp: &O<'p>,
) -> PyResult<D<'p>> {
    let value = dict(s.call_method1("with_materials", (value,))?)?;
    let old = one(
        s,
        "SELECT created,value FROM cards WHERE id=?",
        (key(&value, "id")?,),
    )?;
    let previous = if old.is_none() {
        old
    } else {
        decode(old.get_item("value")?)?.into_any()
    };
    let sequence = one(
        s,
        "SELECT COALESCE(MAX(seq),0)+1 FROM events",
        PyTuple::empty(s.py()),
    )?
    .get_item(0)?;
    let value = dict(stamp.call1((value, previous, sequence))?)?;
    let db_turn = if turn_id.is_none() {
        "".into_pyobject(s.py())?.into_any()
    } else {
        turn_id.clone()
    };
    sql(
        s,
        "INSERT OR REPLACE INTO cards VALUES (?,?,?,?,?)",
        (
            key(&value, "id")?,
            id,
            db_turn,
            key(&value, "createdAt")?,
            encode(&value)?,
        ),
    )?;
    event(s, id, turn_id, "card", value.as_any())?;
    Ok(value)
}
#[pyfunction]
fn state<'p>(s: &O<'p>, id: &O<'p>, state: &O<'p>, error: &O<'p>) -> PyResult<D<'p>> {
    let value = turn(s, id)?;
    if terminal(&key(&value, "state")?)? {
        return Ok(value);
    }
    value.set_item("state", state)?;
    value.set_item("error", error)?;
    if eq(state, "running")? && key(&value, "startedAt")?.is_none() {
        value.set_item("startedAt", at(s.py())?)?;
    }
    if terminal(state)? {
        value.set_item("finishedAt", at(s.py())?)?;
    }
    let result = save_turn(s, &value)?;
    if terminal(state)? && !eq(state, "completed")? {
        for row in rows(s,"SELECT value FROM cards WHERE turn_id=? AND json_extract(value,'$.type')='process_group'",(id,))?{
            let card=decode(row.get_item(0)?)?;let mut changed=false;
            for step in key(&card,"steps")?.try_iter()?{let step=dict(step?)?;if eq(&key(&step,"state")?,"running")?{
                changed=true;step.set_item("state",if eq(state,"budget_exceeded")?{"failed".into_pyobject(s.py())?.into_any()}else{state.clone()})?;
                step.set_item("finishedAt",key(&value,"finishedAt")?)?;
            }}
            if changed{s.call_method1("card",(key(&value,"conversationId")?,id,card))?;}
        }
    }
    Ok(result)
}
#[pyfunction]
fn record_call<'p>(
    s: &O<'p>,
    turn: &D<'p>,
    tool: &O<'p>,
    call_id: &O<'p>,
    action: &O<'p>,
    input: &O<'p>,
    child: &O<'p>,
) -> PyResult<D<'p>> {
    let value = PyDict::new(s.py());
    value.set_item("callId", call_id)?;
    value.set_item("toolCallId", tool)?;
    value.set_item("action", action)?;
    value.set_item("input", input)?;
    value.set_item("result", none(s.py()))?;
    value.set_item("response", none(s.py()))?;
    value.set_item("error", none(s.py()))?;
    value.set_item("state", "started")?;
    value.set_item("childRunId", child)?;
    sql(
        s,
        "INSERT INTO calls VALUES (?,?,?,?,?)",
        (
            call_id,
            key(turn, "conversationId")?,
            key(turn, "id")?,
            tool,
            encode(&value)?,
        ),
    )?;
    Ok(value)
}
#[pyfunction]
fn finish_call(
    s: &O<'_>,
    id: &O<'_>,
    host: &O<'_>,
    result: &O<'_>,
    error: &O<'_>,
    response: &O<'_>,
) -> PyResult<()> {
    let row = one(s, "SELECT value FROM calls WHERE id=?", (id,))?;
    let value = decode(row.get_item(0)?)?;
    value.set_item("result", result)?;
    value.set_item("response", response)?;
    value.set_item("error", error)?;
    value.set_item(
        "state",
        if error.is_none() {
            "completed"
        } else {
            "failed"
        },
    )?;
    value.set_item("callId", if host.is_truthy()? { host } else { id })?;
    sql(
        s,
        "UPDATE calls SET id=?,value=? WHERE id=?",
        (key(&value, "callId")?, encode(&value)?, id),
    )?;
    Ok(())
}
#[pyfunction]
fn calls<'p>(s: &O<'p>, id: &O<'p>) -> PyResult<Bound<'p, PyList>> {
    let result = PyList::empty(s.py());
    for row in rows(
        s,
        "SELECT value FROM calls WHERE turn_id=? ORDER BY rowid",
        (id,),
    )? {
        result.append(decode(row.get_item(0)?)?)?;
    }
    Ok(result)
}
#[pyfunction]
fn sent_request<'p>(
    s: &O<'p>,
    conversation: &O<'p>,
    id: &O<'p>,
    identity: &O<'p>,
) -> PyResult<O<'p>> {
    let row = one(
        s,
        "SELECT identity,turn_id FROM send_requests WHERE conversation=? AND request_id=?",
        (conversation, id),
    )?;
    if row.is_none() {
        return Ok(row);
    }
    if !row.get_item(0)?.eq(identity)? {
        return Err(err(
            s.py(),
            "conflict",
            "This send request id was already used for different input",
        ));
    }
    Ok(turn(s, &row.get_item(1)?)?.into_any())
}
#[pyfunction]
fn remember_send(
    s: &O<'_>,
    conversation: &O<'_>,
    id: &O<'_>,
    identity: &O<'_>,
    turn_id: &O<'_>,
) -> PyResult<()> {
    sql(
        s,
        "INSERT INTO send_requests VALUES (?,?,?,?)",
        (conversation, id, identity, turn_id),
    )?;
    Ok(())
}
#[pyfunction]
fn approval_for<'p>(s: &O<'p>, id: &O<'p>, tool: &O<'p>) -> PyResult<O<'p>> {
    raw(one(
        s,
        "SELECT value FROM approvals WHERE turn_id=? AND tool_call=? ORDER BY rowid DESC LIMIT 1",
        (id, tool),
    )?)
}
#[pyfunction]
fn approval<'p>(s: &O<'p>, id: &O<'p>, workspace: &O<'p>) -> PyResult<D<'p>> {
    let row = one(
        s,
        "SELECT conversation,value FROM approvals WHERE id=?",
        (id,),
    )?;
    if row.is_none() {
        return Err(err(s.py(), "target_gone", "This approval is unavailable"));
    }
    conversation(s, &row.get_item("conversation")?, workspace)?;
    decode(row.get_item("value")?)
}
fn approval_card<'p>(value: &D<'p>) -> PyResult<D<'p>> {
    let card = PyDict::new(value.py());
    card.set_item("id", key(value, "id")?)?;
    card.set_item("type", "approval")?;
    card.update(value.as_mapping())?;
    Ok(card)
}
#[pyfunction]
fn decide<'p>(
    s: &O<'p>,
    id: &O<'p>,
    workspace: &O<'p>,
    version: &O<'p>,
    decision: &O<'p>,
    reason: &O<'p>,
    expired: bool,
) -> PyResult<D<'p>> {
    let value = approval(s, id, workspace)?;
    let turned = turn(s, &key(&value, "turnId")?)?;
    let standalone = eq(&key(&value, "action")?, "experience_promote_lesson")?;
    if !eq(&key(&value, "state")?, "waiting")?
        || !key(&value, "version")?.eq(version)?
        || (!standalone && terminal(&key(&turned, "state")?)?)
    {
        return Err(err(
            s.py(),
            "conflict",
            "This approval is no longer waiting",
        ));
    }
    let next = if expired {
        "expired"
    } else if eq(decision, "deny")? {
        "denied"
    } else {
        "allowed"
    };
    value.set_item("state", next)?;
    value.set_item("decision", decision)?;
    value.set_item("reason", reason)?;
    value.set_item("version", version.call_method1("__add__", (1,))?)?;
    sql(
        s,
        "UPDATE approvals SET state=?,value=? WHERE id=?",
        (next, encode(&value)?, id),
    )?;
    s.call_method1(
        "card",
        (
            key(&value, "conversationId")?,
            key(&value, "turnId")?,
            approval_card(&value)?,
        ),
    )?;
    if !terminal(&key(&turned, "state")?)? && !standalone {
        let pending=one(s,"SELECT 1 FROM approvals WHERE turn_id=? AND state='waiting' AND COALESCE(json_extract(value,'$.action'),'')!='experience_promote_lesson'",(key(&value,"turnId")?,))?;
        state(
            s,
            &key(&value, "turnId")?,
            &if pending.is_none() {
                "running"
            } else {
                "waiting_approval"
            }
            .into_pyobject(s.py())?
            .into_any(),
            &none(s.py()),
        )?;
    }
    Ok(value)
}
#[pyfunction]
fn consume_approval<'p>(s: &O<'p>, id: &O<'p>) -> PyResult<D<'p>> {
    let row = one(s, "SELECT value FROM approvals WHERE id=?", (id,))?;
    let value = decode(row.get_item(0)?)?;
    if !eq(&key(&value, "state")?, "allowed")? {
        return Err(err(
            s.py(),
            "permission_denied",
            "This one-time approval has already been consumed",
        ));
    }
    value.set_item("state", "consumed")?;
    sql(
        s,
        "UPDATE approvals SET state='consumed',value=? WHERE id=?",
        (encode(&value)?, id),
    )?;
    Ok(value)
}
#[pyfunction]
fn request_approval(s: &O<'_>, approval: &D<'_>, pause: bool) -> PyResult<()> {
    let turn_id = key(approval, "turnId")?;
    let conversation = key(approval, "conversationId")?;
    sql(
        s,
        "INSERT INTO approvals VALUES (?,?,?,?,?,?)",
        (
            key(approval, "id")?,
            &conversation,
            &turn_id,
            key(approval, "toolCallId")?,
            "waiting",
            encode(approval)?,
        ),
    )?;
    if pause {
        state(
            s,
            &turn_id,
            &"waiting_approval".into_pyobject(s.py())?.into_any(),
            &none(s.py()),
        )?;
    }
    s.call_method1("card", (conversation, turn_id, approval_card(approval)?))?;
    Ok(())
}
#[pyfunction]
fn invalidate_approvals(s: &O<'_>, turn_id: &O<'_>, reason: &O<'_>, child: &O<'_>) -> PyResult<()> {
    for row in rows(
        s,
        "SELECT value FROM approvals WHERE turn_id=? AND state IN ('waiting','allowed')",
        (turn_id,),
    )? {
        let value = decode(row.get_item(0)?)?;
        if let Some(action) = value.get_item("action")? {
            if eq(&action, "experience_promote_lesson")? {
                continue;
            }
        }
        if !child.is_none() && !key(&value, "childRunId")?.eq(child)? {
            continue;
        }
        value.set_item("state", "interrupted")?;
        value.set_item(
            "version",
            key(&value, "version")?.call_method1("__add__", (1,))?,
        )?;
        value.set_item("reason", reason)?;
        sql(
            s,
            "UPDATE approvals SET state='interrupted',value=? WHERE id=?",
            (encode(&value)?, key(&value, "id")?),
        )?;
        let card = PyDict::new(s.py());
        card.set_item("type", "approval")?;
        card.update(value.as_mapping())?;
        s.call_method1("card", (key(&value, "conversationId")?, turn_id, card))?;
    }
    Ok(())
}
#[pyfunction]
fn delete(s: &O<'_>, id: &O<'_>) -> PyResult<()> {
    for table in [
        "turns",
        "cards",
        "events",
        "approvals",
        "calls",
        "send_requests",
        "attachments",
        "references_data",
    ] {
        sql(
            s,
            &format!("DELETE FROM {table} WHERE conversation=?"),
            (id,),
        )?;
    }
    sql(s, "DELETE FROM conversations WHERE id=?", (id,))?;
    sql(
        s,
        "DELETE FROM conversation_seen WHERE conversation=?",
        (id,),
    )?;
    sql(
        s,
        "DELETE FROM context_trim_boundaries WHERE conversation=?",
        (id,),
    )?;
    Ok(())
}
#[pymodule]
fn talyx_agent_store_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("BUNDLE_ABI", 4)?;
    m.add(
        "BUNDLE_SOURCE_SHA256",
        option_env!("TALYX_AGENT_BUNDLE_SOURCE_SHA256"),
    )?;
    m.add_class::<ExecutionCoordinator>()?;
    m.add_class::<ChildExecution>()?;
    m.add_class::<ScopedBotMap>()?;
    m.add_class::<BotRuntime>()?;
    m.add_class::<ProviderLeases>()?;
    m.add_class::<CheckpointCopyPlan>()?;
    m.add_class::<GraphAttempt>()?;
    m.add_class::<GraphStream>()?;
    m.add_class::<ModelProjection>()?;
    macro_rules! add{($($f:ident),*)=>{$(m.add_function(wrap_pyfunction!($f,m)?)?;)*};}
    add!(
        conversation,
        turn,
        active,
        unread,
        seen,
        pending_business_turns,
        panel_conversation,
        list,
        events,
        read,
        save_conversation,
        event,
        save_turn,
        card,
        state,
        record_call,
        finish_call,
        calls,
        sent_request,
        remember_send,
        approval_for,
        approval,
        decide,
        consume_approval,
        request_approval,
        invalidate_approvals,
        delete,
        bot_entries,
        bot_entry,
        bot_put,
        bot_line,
        bot_record_line,
        bot_routine,
        bot_write_routine,
        bot_schedules,
        bot_routines,
        bot_recent_posts,
        bot_message,
        bot_due_run,
        bot_group_handoff,
        bot_queue,
        bot_pending_wakes,
        bot_busy,
        bot_pending,
        bot_pending_result,
        bot_link,
        bot_waiting_notices,
        bot_finish_rows,
        bot_terminal_projection,
        bot_finish_receipt,
        provider_admit,
        provider_thinking_budget,
        provider_search_tools,
        history_thread,
        history_record_branch,
        history_boundary,
        history_cards_at,
        history_dirty,
        history_trim,
        history_copy_answer,
        history_copy_child,
        child_read,
        child_store,
        child_detail,
        child_details,
        child_delete,
        catalog_connection,
        catalog_model,
        catalog_put_connection,
        catalog_put_model,
        catalog_delete_model,
        catalog_delete_connection,
        catalog_models,
        catalog_connections,
        catalog_profiles,
        catalog_profile,
        catalog_price,
        catalog_known,
        catalog_matching,
        catalog_read_test,
        catalog_save_test,
        catalog_invalidate_tests,
        knowledge_folders,
        knowledge_bind,
        knowledge_unbind,
        knowledge_access,
        reference_read,
        usage_settings,
        usage_group_configure,
        usage_group_delete,
        usage_group_ensure,
        usage_request_insert,
        usage_request_finish,
        usage_request_unknown,
        usage_request_reject,
        prefs_overrides,
        prefs_global,
        prefs_write_override,
        prefs_write_global,
        completion_pending,
        completion_record,
        completion_groups,
        completion_consume,
        review_sync,
        review_decisions,
        previous_call,
        model_process_card,
        model_thinking_card,
        reviewed_receipt,
        memory_read,
        memory_save,
        memory_change,
        memory_search,
        memory_list,
        memory_edit,
        memory_undo_prepare,
        memory_undo_apply,
        memory_common,
        memory_forget_bot,
        experience_parse,
        experience_merge_metadata,
        experience_render,
        experience_ledger_count,
        experience_summary_cache,
        experience_cached_summary,
        experience_backup_order,
        attachment_read,
        attachment_upload_read,
        attachment_write,
        attachment_chunk_prepare,
        attachment_chunk_validate,
        attachment_chunk_commit,
        attachment_finish_prepare,
        attachment_remove_prepare,
        attachment_remove,
        change_keep,
        change_add,
        change_record_file,
        change_scan_known,
        change_scan_commit,
        change_forget_images,
        change_scan_diff,
        change_card,
        change_image,
        change_revert_rows,
        change_revert_mark,
        config_count,
        config_history_bytes,
        config_prune,
        config_stale_models,
        config_pause_routines,
        experience_upsert_data,
        experience_standing_apply,
        experience_apply_consolidation,
        routine_event_fields,
        routine_resume_event,
        reference_panel_targets,
        reference_observed_panels,
        reference_read_sources,
        reference_link,
        references_store,
        compact_queue,
        compact_pending,
        compact_consume,
        compact_release,
        memory_card_receipt
    );
    Ok(())
}
