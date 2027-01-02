//! Original within-graph receipt/control and projection domain. All provider,
//! graph invocation, approval operation/schema validation, tool capability
//! dispatch and actual checkpoint execution stay on the original adapter.
use super::{at, dict, key, none, D, O};
use pyo3::{
    exceptions::PyRuntimeError,
    gc::{PyTraverseError, PyVisit},
    prelude::*,
    types::{PyDict, PyList, PyTuple},
};
fn invalid(s: &str) -> PyErr {
    PyRuntimeError::new_err(s.to_owned())
}

#[pyclass]
pub(crate) struct GraphStream {
    result: Option<Py<PyDict>>,
    interrupts: Option<Py<PyDict>>,
    todos: Option<Py<PyAny>>,
    phase: u8,
}
#[pymethods]
impl GraphStream {
    #[new]
    fn new(py: Python<'_>) -> Self {
        Self {
            result: Some(PyDict::new(py).unbind()),
            interrupts: Some(PyDict::new(py).unbind()),
            todos: None,
            phase: 0,
        }
    }
    fn push<'p>(
        &mut self,
        py: Python<'p>,
        mode: &str,
        chunk: &D<'p>,
    ) -> PyResult<Option<Py<PyAny>>> {
        if self.phase != 0 {
            return Err(invalid("Agent graph receipt already finalized"));
        }
        if mode != "values" {
            return Ok(None);
        }
        let mut todo = None;
        if let Some(next) = chunk.get_item("todos")? {
            let changed = match &self.todos {
                Some(last) => !last.bind(py).eq(&next)?,
                None => !next.is_none(),
            };
            if changed {
                if next.is_truthy()? {
                    todo = Some(next.clone().unbind());
                }
                self.todos = Some(next.unbind());
            }
        }
        if let Some(interrupts) = chunk.get_item("__interrupt__")? {
            let mapping = self
                .interrupts
                .as_ref()
                .ok_or_else(|| invalid("Graph stream retired"))?
                .bind(py);
            for item in interrupts.try_iter()? {
                let item = item?;
                mapping.set_item(item.getattr("id")?, item)?;
            }
        } else {
            self.result = Some(chunk.clone().unbind());
        }
        Ok(todo)
    }
    fn finish<'p>(&mut self, py: Python<'p>) -> PyResult<D<'p>> {
        if self.phase != 0 {
            return Err(invalid("Duplicate Agent graph stream result"));
        }
        let result = self
            .result
            .as_ref()
            .ok_or_else(|| invalid("Graph stream retired"))?
            .bind(py)
            .copy()?;
        let interrupts = self
            .interrupts
            .as_ref()
            .ok_or_else(|| invalid("Graph stream retired"))?
            .bind(py);
        if !interrupts.is_empty() {
            result.set_item(
                "__interrupt__",
                PyTuple::new(py, interrupts.values().iter())?,
            )?;
        }
        self.phase = 1;
        Ok(result)
    }
    fn after_graph(&mut self, py: Python<'_>, stopping: bool) -> PyResult<&'static str> {
        if self.phase != 1 {
            return Err(invalid("Stale Agent graph outcome"));
        }
        let interrupted = !self
            .interrupts
            .as_ref()
            .ok_or_else(|| invalid("Graph stream retired"))?
            .bind(py)
            .is_empty();
        if stopping {
            self.phase = 4;
            Ok("cancel")
        } else if interrupted {
            self.phase = 4;
            Ok("interrupt")
        } else {
            self.phase = 2;
            Ok("drain")
        }
    }
    fn after_drain(&mut self, messages: bool) -> PyResult<bool> {
        if self.phase != 2 {
            return Err(invalid("Unexpected Agent graph message drain result"));
        }
        self.phase = if messages { 4 } else { 3 };
        Ok(messages)
    }
    fn after_business(&mut self, pending: bool) -> PyResult<bool> {
        if self.phase != 3 {
            return Err(invalid("Unexpected Agent business state receipt"));
        }
        self.phase = 4;
        Ok(pending)
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        if let Some(v) = &self.result {
            visit.call(v)?;
        }
        if let Some(v) = &self.interrupts {
            visit.call(v)?;
        }
        if let Some(v) = &self.todos {
            visit.call(v)?;
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.result = None;
        self.interrupts = None;
        self.todos = None;
        self.phase = 4;
    }
}

#[pyfunction]
pub(crate) fn review_sync<'p>(
    reviews: &O<'p>,
    interrupts: &O<'p>,
    proposal: &O<'p>,
) -> PyResult<D<'p>> {
    let service = reviews.getattr("service")?;
    let store = service.getattr("store")?;
    let turn = dict(reviews.getattr("turn")?)?;
    let tid = key(&turn, "id")?;
    let mapping = PyDict::new(reviews.py());
    for item in interrupts.try_iter()? {
        let item = item?;
        let value = dict(item.getattr("value")?)?;
        let call = key(&value, "tool_call_id")?;
        let mut saved = store.call_method1("approval_for", (&tid, &call))?;
        if saved.is_none() {
            let operation =
                reviews.call_method1("operation", (key(&value, "name")?, key(&value, "args")?))?;
            let kwargs = PyDict::new(reviews.py());
            kwargs.set_item(
                "child_run_id",
                reviews.getattr("children")?.call_method1("get", (&call,))?,
            )?;
            // Only the original operation/schema and proposal callbacks choose
            // effects; the original store creates and authorizes the approval.
            saved = store.call_method(
                "request_approval",
                (
                    &tid,
                    &call,
                    &call,
                    operation.get_item(0)?,
                    operation.get_item(1)?,
                    proposal.call1((operation.get_item(2)?,))?,
                ),
                Some(&kwargs),
            )?;
        }
        mapping.set_item(item.getattr("id")?, saved.get_item("id")?)?;
    }
    let current = dict(store.call_method1("turn", (&tid,))?)?;
    current.set_item("interrupts", &mapping)?;
    current.set_item(
        "state",
        if mapping.is_empty() {
            "running"
        } else {
            "waiting_approval"
        },
    )?;
    store.call_method1("save_turn", (current,))?;
    Ok(mapping)
}
#[pyfunction]
pub(crate) fn review_decisions<'p>(store: &O<'p>, turn: &D<'p>) -> PyResult<D<'p>> {
    let p = store.py();
    let result = PyDict::new(p);
    let consumed = PyDict::new(p);
    let ws = key(turn, "workspaceId")?;
    let interrupts = dict(key(turn, "interrupts")?)?;
    for (interrupt, identity) in interrupts.iter() {
        let card = dict(store.call_method1("approval", (identity, &ws))?)?;
        let state = key(&card, "state")?.extract::<String>()?;
        match state.as_str() {
            "allowed" | "consumed" => {
                let receipt = PyDict::new(p);
                receipt.set_item("type", "approve")?;
                if state == "allowed" {
                    result.set_item(interrupt, receipt)?;
                } else {
                    consumed.set_item(interrupt, receipt)?;
                }
            }
            "denied" | "expired" | "interrupted" => {
                let receipt = PyDict::new(p);
                receipt.set_item("type", "reject")?;
                let reason = key(&card, "reason")?;
                receipt.set_item(
                    "message",
                    if reason.is_truthy()? {
                        reason
                    } else {
                        "The user declined this action."
                            .into_pyobject(p)?
                            .into_any()
                    },
                )?;
                result.set_item(interrupt, receipt)?;
            }
            _ => {}
        }
    }
    if !result.is_empty() && !consumed.is_empty() {
        result.update(consumed.as_mapping())?;
    }
    Ok(result)
}
#[pyfunction]
pub(crate) fn previous_call<'p>(
    store: &O<'p>,
    turn: &O<'p>,
    tool: &O<'p>,
    action: &O<'p>,
    arguments: &O<'p>,
) -> PyResult<O<'p>> {
    // Exact original replay identity. Does not issue, approve or dispatch
    // a tool; the existing ToolExecutor interprets the original receipt.
    let calls: Vec<O<'p>> = store.call_method1("calls", (turn,))?.extract()?;
    for call in calls.into_iter().rev() {
        if call.get_item("toolCallId")?.eq(tool)?
            && call.get_item("action")?.eq(action)?
            && call.get_item("input")?.eq(arguments)?
        {
            return Ok(call);
        }
    }
    Ok(none(store.py()))
}

#[pyclass]
pub(crate) struct ModelProjection {
    running: Option<Py<PyDict>>,
    completed: Option<Py<PyDict>>,
}
impl ModelProjection {
    fn running<'p>(&self, py: Python<'p>) -> PyResult<&Bound<'p, PyDict>> {
        self.running
            .as_ref()
            .map(|v| v.bind(py))
            .ok_or_else(|| invalid("Retired model projection"))
    }
    fn completed_map<'p>(&self, py: Python<'p>) -> PyResult<&Bound<'p, PyDict>> {
        self.completed
            .as_ref()
            .map(|v| v.bind(py))
            .ok_or_else(|| invalid("Retired model projection"))
    }
}
#[pymethods]
impl ModelProjection {
    #[new]
    fn new(py: Python<'_>) -> Self {
        Self {
            running: Some(PyDict::new(py).unbind()),
            completed: Some(PyDict::new(py).unbind()),
        }
    }
    /// Original callback adapter already checked exact metadata and CHILD
    /// scope. This records that original model callback identity only.
    fn start(&self, py: Python<'_>, run: &str, owner: &D<'_>) -> PyResult<()> {
        let record = PyDict::new(py);
        record.set_item("turn", owner)?;
        record.set_item("startedAt", at(py)?)?;
        record.set_item("text", "")?;
        record.set_item("reasoning", "")?;
        record.set_item("lastEmitted", 0.0)?;
        self.running(py)?.set_item(run, record)?;
        Ok(())
    }
    fn has(&self, py: Python<'_>, run: &str) -> PyResult<bool> {
        self.running(py)?.contains(run)
    }
    fn token<'p>(
        &self,
        py: Python<'p>,
        run: &str,
        token: &O<'p>,
        reasoning: &O<'p>,
    ) -> PyResult<Option<D<'p>>> {
        let Some(record) = self.running(py)?.get_item(run)? else {
            return Ok(None);
        };
        let record = dict(record)?;
        // Provider block interpretation remains in the original adapter.
        for piece in reasoning.try_iter()? {
            let combined = key(&record, "reasoning")?.call_method1("__add__", (piece?,))?;
            record.set_item("reasoning", combined)?;
        }
        let text = key(&record, "text")?.call_method1("__add__", (token,))?;
        record.set_item("text", text)?;
        let elapsed = at(py)?.extract::<f64>()? - key(&record, "lastEmitted")?.extract::<f64>()?;
        if elapsed >= 0.15 {
            Ok(Some(record))
        } else {
            Ok(None)
        }
    }
    fn mark_emitted(&self, py: Python<'_>, run: &str) -> PyResult<()> {
        if let Some(record) = self.running(py)?.get_item(run)? {
            dict(record)?.set_item("lastEmitted", at(py)?)?;
        }
        Ok(())
    }
    fn pop<'p>(&self, py: Python<'p>, run: &str) -> PyResult<Option<D<'p>>> {
        let map = self.running(py)?;
        let Some(record) = map.get_item(run)? else {
            return Ok(None);
        };
        map.del_item(run)?;
        Ok(Some(dict(record)?))
    }
    fn final_record(&self, record: &D<'_>, projected: &D<'_>) -> PyResult<()> {
        record.set_item("text", key(projected, "text")?)?;
        let mut pieces = vec![];
        for item in key(projected, "contentBlocks")?.try_iter()? {
            let block = dict(item?)?;
            if key(&block, "type")?.eq("reasoning")? {
                if let Some(v) = block.get_item("reasoning")? {
                    pieces.push(v.extract::<String>()?);
                }
            }
        }
        let reasoning = pieces.join("\n");
        if !reasoning.is_empty() {
            record.set_item("reasoning", reasoning)?;
        }
        Ok(())
    }
    fn add_completed(
        &self,
        py: Python<'_>,
        message_id: &O<'_>,
        projected: &D<'_>,
        run: &str,
    ) -> PyResult<()> {
        let value = projected.copy()?;
        value.set_item("modelStepId", run)?;
        self.completed_map(py)?.set_item(message_id, value)?;
        Ok(())
    }
    fn completed<'p>(&self, py: Python<'p>) -> PyResult<D<'p>> {
        self.completed_map(py)?.copy()
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        if let Some(v) = &self.running {
            visit.call(v)?;
        }
        if let Some(v) = &self.completed {
            visit.call(v)?;
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.running = None;
        self.completed = None;
    }
}
#[pyfunction]
pub(crate) fn model_process_card<'p>(
    record: &D<'p>,
    run: &str,
    state: &str,
    title: &O<'p>,
    step_title: &O<'p>,
) -> PyResult<D<'p>> {
    let p = record.py();
    let step = PyDict::new(p);
    step.set_item("id", run)?;
    step.set_item("title", step_title)?;
    step.set_item("state", state)?;
    step.set_item("startedAt", key(record, "startedAt")?)?;
    step.set_item(
        "finishedAt",
        if state == "running" { none(p) } else { at(p)? },
    )?;
    let details = PyDict::new(p);
    details.set_item("text", key(record, "text")?)?;
    step.set_item("details", details)?;
    let card = PyDict::new(p);
    card.set_item("id", format!("model_{run}"))?;
    card.set_item("type", "process_group")?;
    card.set_item("title", title)?;
    card.set_item("steps", PyList::new(p, [step])?)?;
    Ok(card)
}
#[pyfunction]
pub(crate) fn model_thinking_card<'p>(
    record: &D<'p>,
    run: &str,
    state: &str,
) -> PyResult<Option<D<'p>>> {
    let reasoning = key(record, "reasoning")?;
    if !reasoning.is_truthy()? {
        return Ok(None);
    }
    let p = record.py();
    let card = PyDict::new(p);
    card.set_item("id", format!("thinking_{run}"))?;
    card.set_item("type", "thinking")?;
    card.set_item("text", reasoning)?;
    card.set_item("startedAt", key(record, "startedAt")?)?;
    card.set_item(
        "finishedAt",
        if state == "running" { none(p) } else { at(p)? },
    )?;
    Ok(Some(card))
}

#[pyfunction]
pub(crate) fn reviewed_receipt<'p>(card: &D<'p>, content: &O<'p>) -> PyResult<O<'p>> {
    let p = card.py();
    let state = key(card, "state")?.extract::<String>()?;
    let happened = match state.as_str() {
        "allowed" | "consumed" => {
            "The tool paused for approval. The user approved this call before it ran."
        }
        "denied" => "The tool paused for approval. The user declined this call; it did not run.",
        "expired" => "The tool waited for user approval. The request expired without execution.",
        "interrupted" => {
            "The tool waited for user approval. The request was interrupted without execution."
        }
        _ => return Err(pyo3::exceptions::PyKeyError::new_err(state)),
    };
    let receipt = PyDict::new(p);
    receipt.set_item("whatHappened", happened)?;
    receipt.set_item("decision", key(card, "decision")?)?;
    receipt.set_item("reason", key(card, "reason")?)?;
    let json = p.import("json")?;
    if let Ok(parts) = content.downcast::<PyList>() {
        let note = PyDict::new(p);
        note.set_item("approval", &receipt)?;
        let text = PyDict::new(p);
        text.set_item("type", "text")?;
        text.set_item("text", json.call_method1("dumps", (note,))?)?;
        let result = PyList::empty(p);
        result.append(text)?;
        for item in parts.iter() {
            result.append(item)?;
        }
        return Ok(result.into_any());
    }
    let value = match json.call_method1("loads", (content,)) {
        Ok(v) => v,
        Err(e) if e.is_instance_of::<pyo3::exceptions::PyValueError>(p) => content.clone(),
        Err(e) => return Err(e),
    };
    let payload = PyDict::new(p);
    payload.set_item("result", &value)?;
    payload.set_item("approval", receipt)?;
    if let Ok(v) = value.downcast::<PyDict>() {
        if let Some(status) = v.get_item("status")? {
            payload.set_item("status", status)?;
        }
    }
    let kwargs = PyDict::new(p);
    kwargs.set_item("ensure_ascii", false)?;
    json.call_method("dumps", (payload,), Some(&kwargs))
}
