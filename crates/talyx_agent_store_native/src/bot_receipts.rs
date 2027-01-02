//! Durable Bot wake receipt bookkeeping only. The original BotWorker owns
//! dispatch, capability/approval/budget admission, notification and timers.
//! All writes operate under its existing SQLite transaction.
use super::{decode, key, one, rows, sql, D, O};
use pyo3::{exceptions::PyRuntimeError, prelude::*};
fn stale() -> PyErr {
    PyRuntimeError::new_err("Stale or foreign Bot wake receipt")
}
fn transaction(s: &O<'_>) -> PyResult<()> {
    if !s.getattr("db")?.getattr("in_transaction")?.is_truthy()? {
        return Err(PyRuntimeError::new_err(
            "Bot receipt requires original transaction",
        ));
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn bot_pending_wakes<'p>(s: &O<'p>, ws: &O<'p>) -> PyResult<Vec<O<'p>>> {
    rows(s,"SELECT * FROM bot_wakes WHERE workspace=? AND turn_id IS NULL AND result IS NULL ORDER BY queued,rowid",(ws,))
}
#[pyfunction]
pub(crate) fn bot_busy<'p>(s: &O<'p>, ws: &O<'p>) -> PyResult<Vec<O<'p>>> {
    rows(s,"SELECT DISTINCT w.bot FROM bot_wakes w JOIN turns t ON w.turn_id=t.id WHERE w.workspace=? AND t.state IN ('queued','running','stopping')",(ws,))?.into_iter().map(|r|r.get_item(0)).collect()
}
#[pyfunction]
pub(crate) fn bot_pending<'p>(s: &O<'p>, ws: &O<'p>, id: &O<'p>) -> PyResult<bool> {
    Ok(!one(
        s,
        "SELECT 1 FROM bot_wakes WHERE workspace=? AND id=? AND result IS NULL AND turn_id IS NULL",
        (ws, id),
    )?
    .is_none())
}
#[pyfunction]
pub(crate) fn bot_pending_result(s: &O<'_>, ws: &O<'_>, id: &O<'_>, result: &str) -> PyResult<()> {
    transaction(s)?;
    if !matches!(result, "skipped" | "failed") {
        return Err(stale());
    }
    if sql(s,"UPDATE bot_wakes SET result=? WHERE workspace=? AND id=? AND result IS NULL AND turn_id IS NULL",(result,ws,id))?.getattr("rowcount")?.extract::<usize>()?!=1{return Err(stale())}
    Ok(())
}
#[pyfunction]
pub(crate) fn bot_link(
    s: &O<'_>,
    ws: &O<'_>,
    id: &O<'_>,
    conversation: &O<'_>,
    turn: &D<'_>,
) -> PyResult<()> {
    transaction(s)?;
    if !key(turn, "workspaceId")?.eq(ws)? || !key(turn, "conversationId")?.eq(conversation)? {
        return Err(stale());
    }
    let turn_id = key(turn, "id")?;
    let found=one(s,"SELECT t.value FROM turns t JOIN conversations c ON c.id=t.conversation WHERE t.id=? AND c.workspace=? AND c.id=?",(&turn_id,ws,conversation))?;
    if found.is_none() {
        return Err(stale());
    }
    let durable = decode(found.get_item(0)?)?;
    if !key(&durable, "id")?.eq(&turn_id)?
        || !key(&durable, "workspaceId")?.eq(ws)?
        || !key(&durable, "conversationId")?.eq(conversation)?
    {
        return Err(stale());
    }
    if sql(s,"UPDATE bot_wakes SET turn_id=? WHERE workspace=? AND id=? AND conversation=? AND result IS NULL AND turn_id IS NULL",(&turn_id,ws,id,conversation))?.getattr("rowcount")?.extract::<usize>()?!=1{return Err(stale())}
    Ok(())
}
#[pyfunction]
pub(crate) fn bot_waiting_notices<'p>(s: &O<'p>, ws: &O<'p>) -> PyResult<Vec<O<'p>>> {
    rows(s,"SELECT a.value, w.id AS wake_id, w.bot, w.line FROM approvals a JOIN bot_wakes w ON w.turn_id=a.turn_id WHERE w.workspace=? AND w.bot IS NOT NULL AND a.state='waiting' AND COALESCE(json_extract(a.value,'$.notified'),0)=0 ORDER BY w.queued",(ws,))
}
#[pyfunction]
pub(crate) fn bot_finish_rows<'p>(s: &O<'p>, ws: &O<'p>) -> PyResult<Vec<O<'p>>> {
    rows(s,"SELECT w.*,t.state,t.value FROM bot_wakes w JOIN turns t ON w.turn_id=t.id WHERE w.workspace=? AND w.result IS NULL ORDER BY w.queued",(ws,))
}
#[pyfunction]
pub(crate) fn bot_terminal_projection<'p>(
    s: &O<'p>,
    turn: &D<'p>,
) -> PyResult<Option<(String, String)>> {
    let state = key(turn, "state")?.extract::<String>()?;
    if !matches!(
        state.as_str(),
        "completed" | "failed" | "budget_exceeded" | "cancelled" | "interrupted"
    ) {
        return Ok(None);
    }
    let assistant=one(s,"SELECT json_extract(value,'$.text') FROM cards WHERE turn_id=? AND json_extract(value,'$.role')='assistant' ORDER BY rowid DESC LIMIT 1",(key(turn,"id")?,))?;
    let answer = if assistant.is_none() {
        String::new()
    } else {
        let value = assistant.get_item(0)?;
        if !value.is_truthy()? {
            String::new()
        } else {
            value.call_method0("strip")?.extract()?
        }
    };
    let outcome = match state.as_str() {
        "completed" if !answer.is_empty() && answer != "NO_REPLY" => "done",
        "completed" => "quiet",
        "failed" => "failed",
        "budget_exceeded" => "skipped",
        "cancelled" | "interrupted" => "stopped",
        _ => unreachable!(),
    };
    Ok(Some((answer, outcome.into())))
}
#[pyfunction]
pub(crate) fn bot_finish_receipt(
    s: &O<'_>,
    ws: &O<'_>,
    id: &O<'_>,
    turn: &D<'_>,
    outcome: &str,
) -> PyResult<()> {
    transaction(s)?;
    let tid = key(turn, "id")?;
    let conversation = key(turn, "conversationId")?;
    if !key(turn, "workspaceId")?.eq(ws)? {
        return Err(stale());
    }
    let current=one(s,"SELECT t.value FROM turns t JOIN bot_wakes w ON w.turn_id=t.id WHERE t.id=? AND w.id=? AND w.workspace=? AND w.conversation=? AND w.result IS NULL",(&tid,id,ws,&conversation))?;
    if current.is_none() {
        return Err(stale());
    }
    let current = decode(current.get_item(0)?)?;
    if !current.as_any().eq(turn.as_any())? {
        return Err(stale());
    }
    if bot_terminal_projection(s, &current)?.is_none_or(|(_, result)| result != outcome) {
        return Err(stale());
    }
    if sql(
        s,
        "UPDATE bot_wakes SET result=? WHERE workspace=? AND id=? AND turn_id=? AND result IS NULL",
        (outcome, ws, id, &tid),
    )?
    .getattr("rowcount")?
    .extract::<usize>()?
        != 1
    {
        return Err(stale());
    }
    Ok(())
}
