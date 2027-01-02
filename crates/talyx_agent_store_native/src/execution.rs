//! Agent execution coordinator. Owns admission, exact original asyncio task
//! handles, per-turn pass and callback retirement, and deterministic lifecycle
//! decisions. Actual graph, approvals, capabilities and asynchronous effects
//! are invoked only by the original Python adapter. No native provider/tool.
use super::{key, D, O};
use pyo3::{
    exceptions::PyRuntimeError,
    gc::{PyTraverseError, PyVisit},
    prelude::*,
    types::PyList,
};
use std::collections::{BTreeMap, BTreeSet};
struct Running {
    generation: u64,
    workspace: String,
    resume: bool,
    task: Option<Py<PyAny>>,
    pass: Option<Pass>,
}
struct Pass {
    token: u64,
    turn: String,
    engine_receipt: Option<bool>,
    prepared: Option<String>,
    committed: Option<String>,
    post_failure: bool,
}
#[pyclass]
pub(crate) struct ExecutionCoordinator {
    runners: BTreeMap<String, Running>,
    stopping: BTreeSet<String>,
    next: u64,
}
fn bad(message: &str) -> PyErr {
    PyRuntimeError::new_err(message.to_owned())
}
impl ExecutionCoordinator {
    fn token(&mut self) -> PyResult<u64> {
        let n = self.next;
        self.next = n
            .checked_add(1)
            .ok_or_else(|| bad("Agent execution generation exhausted"))?;
        Ok(n)
    }
    fn runner(&mut self, chat: &str, generation: u64) -> PyResult<&mut Running> {
        self.runners
            .get_mut(chat)
            .filter(|r| r.generation == generation)
            .ok_or_else(|| bad("Stale Agent runner generation"))
    }
    fn pass(&mut self, chat: &str, generation: u64, token: u64, turn: &str) -> PyResult<&mut Pass> {
        self.runner(chat, generation)?
            .pass
            .as_mut()
            .filter(|p| p.token == token && p.turn == turn)
            .ok_or_else(|| bad("Stale or foreign Agent turn pass"))
    }
}
#[pymethods]
impl ExecutionCoordinator {
    #[new]
    fn new() -> Self {
        Self {
            runners: BTreeMap::new(),
            stopping: BTreeSet::new(),
            next: 1,
        }
    }
    fn __contains__(&self, chat: &str) -> bool {
        self.runners.contains_key(chat)
    }
    fn __len__(&self) -> usize {
        self.runners.len()
    }
    fn get(&self, py: Python<'_>, chat: &str) -> Option<Py<PyAny>> {
        self.runners
            .get(chat)?
            .task
            .as_ref()
            .map(|v| v.clone_ref(py))
    }
    fn values<'p>(&self, py: Python<'p>) -> PyResult<Bound<'p, PyList>> {
        let out = PyList::empty(py);
        let mut ordered = self.runners.values().collect::<Vec<_>>();
        ordered.sort_by_key(|r| r.generation);
        for r in ordered {
            if let Some(task) = &r.task {
                out.append(task.bind(py))?;
            }
        }
        Ok(out)
    }
    fn reserve(&mut self, chat: &str, workspace: &str, resume: bool) -> PyResult<Option<u64>> {
        if chat.is_empty() || workspace.is_empty() {
            return Err(bad("Invalid Agent runner scope"));
        }
        if self.runners.contains_key(chat) {
            return Ok(None);
        }
        let generation = self.token()?;
        self.runners.insert(
            chat.to_owned(),
            Running {
                generation,
                workspace: workspace.into(),
                resume,
                task: None,
                pass: None,
            },
        );
        Ok(Some(generation))
    }
    fn attach(&mut self, chat: &str, generation: u64, task: Py<PyAny>) -> PyResult<()> {
        let r = self.runner(chat, generation)?;
        if r.task.is_some() {
            return Err(bad("Agent runner already attached"));
        }
        r.task = Some(task);
        Ok(())
    }
    fn abandon_reservation(&mut self, chat: &str, generation: u64) -> bool {
        if self
            .runners
            .get(chat)
            .is_some_and(|r| r.generation == generation && r.task.is_none())
        {
            self.runners.remove(chat);
            true
        } else {
            false
        }
    }
    fn retire(
        &mut self,
        py: Python<'_>,
        chat: &str,
        generation: u64,
        task: &O<'_>,
    ) -> PyResult<bool> {
        // Exact original completed asyncio object and generation: no stale,
        // duplicate or premature callback can remove a newer active owner.
        if self.runners.get(chat).is_some_and(|r| {
            r.generation == generation && r.task.as_ref().is_some_and(|v| v.bind(py).is(task))
        }) && task.call_method0("done")?.is_truthy()?
        {
            self.runners.remove(chat);
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn begin_pass(
        &mut self,
        chat: &str,
        generation: u64,
        turn: &D<'_>,
        review_ready: bool,
        task: &O<'_>,
    ) -> PyResult<Option<(u64, bool)>> {
        let id = key(turn, "id")?.extract::<String>()?;
        let owner = key(turn, "conversationId")?.extract::<String>()?;
        let ws = key(turn, "workspaceId")?.extract::<String>()?;
        let state = key(turn, "state")?.extract::<String>()?;
        let resume = {
            let runner = self.runner(chat, generation)?;
            if !runner
                .task
                .as_ref()
                .is_some_and(|v| v.bind(task.py()).is(task))
                || runner.pass.is_some()
                || owner != chat
                || ws != runner.workspace
                || id.is_empty()
            {
                return Err(bad("Agent turn pass owner mismatch"));
            }
            if matches!(
                state.as_str(),
                "completed" | "failed" | "cancelled" | "interrupted" | "budget_exceeded"
            ) {
                return Err(bad("Terminal turn cannot start an Agent pass"));
            }
            if state == "waiting_approval" && !(runner.resume && review_ready) {
                return Ok(None);
            }
            runner.resume
        };
        let token = self.token()?;
        self.runner(chat, generation)?.pass = Some(Pass {
            token,
            turn: id,
            engine_receipt: None,
            prepared: None,
            committed: None,
            post_failure: false,
        });
        Ok(Some((token, resume)))
    }
    fn engine_result(
        &mut self,
        chat: &str,
        generation: u64,
        token: u64,
        turn: &str,
        completed: bool,
    ) -> PyResult<bool> {
        let pass = self.pass(chat, generation, token, turn)?;
        if pass.engine_receipt.is_some() || pass.prepared.is_some() || pass.committed.is_some() {
            return Err(bad("Duplicate Agent graph outcome receipt"));
        }
        pass.engine_receipt = Some(completed);
        Ok(completed)
    }
    fn prepare_outcome(
        &mut self,
        chat: &str,
        generation: u64,
        token: u64,
        turn: &str,
        kind: &str,
    ) -> PyResult<String> {
        let stopping = self.stopping.contains(turn);
        let pass = self.pass(chat, generation, token, turn)?;
        if pass.prepared.is_some() {
            return Err(bad("Agent pass has an unconfirmed durable outcome"));
        }
        if let Some(state) = pass.committed.as_deref() {
            // Original post-completion notification/business observation can
            // fail. It cannot replace the committed terminal state or count
            // as another successful graph pass.
            if state != "completed" || pass.post_failure || matches!(kind, "complete" | "pause") {
                return Err(bad("Agent turn pass already settled"));
            }
            pass.post_failure = true;
        } else if (kind == "complete" && pass.engine_receipt != Some(true))
            || (kind == "pause" && pass.engine_receipt != Some(false))
        {
            return Err(bad(
                "Agent terminal/pause decision lacks exact graph receipt",
            ));
        }
        let requested = match kind {
            "complete" => "completed",
            "pause" => "pause",
            "timeout" | "context" | "provider" | "recursion" | "contract" => "failed",
            "budget" => "budget_exceeded",
            "cancel" => {
                if stopping {
                    "cancelled"
                } else {
                    "interrupted"
                }
            }
            _ => return Err(bad("Unknown Agent execution outcome")),
        };
        pass.prepared = Some(requested.into());
        Ok(requested.into())
    }
    fn acknowledge(
        &mut self,
        chat: &str,
        generation: u64,
        token: u64,
        turn: &str,
        requested: &str,
        receipt: &D<'_>,
    ) -> PyResult<()> {
        let original_scope = self.runner(chat, generation)?.workspace.clone();
        if !key(receipt, "id")?.eq(turn)?
            || !key(receipt, "conversationId")?.eq(chat)?
            || !key(receipt, "workspaceId")?.eq(original_scope)?
        {
            return Err(bad("Foreign Agent durable outcome receipt"));
        }
        let actual_value = key(receipt, "state")?.extract::<String>()?;
        let actual = actual_value.as_str();
        let pass = self.pass(chat, generation, token, turn)?;
        if pass.prepared.as_deref() != Some(requested) {
            return Err(bad("Wrong Agent durable outcome receipt"));
        }
        let terminal = matches!(
            actual,
            "completed" | "failed" | "cancelled" | "interrupted" | "budget_exceeded"
        );
        // Original store.state preserves an already-terminal owner instead
        // of overwriting it; retain that authoritative receipt. Pause has
        // no state write: original graph may have written waiting state.
        if requested != "pause" && !terminal {
            return Err(bad("Agent terminal state was not committed"));
        }
        if requested == "pause" && actual.is_empty() {
            return Err(bad("Agent pause receipt missing owner state"));
        }
        pass.prepared = None;
        if pass.committed.is_none() {
            pass.committed = Some(if requested == "pause" {
                "pause".into()
            } else {
                actual.into()
            });
        }
        Ok(())
    }
    fn end_pass(&mut self, chat: &str, generation: u64, token: u64, turn: &str) -> PyResult<()> {
        self.pass(chat, generation, token, turn)?;
        let r = self.runner(chat, generation)?;
        // A pass may unwind before recording a known outcome. The original
        // finished callback marks an internal failure/unknown effects. Never
        // synthesize success or retry an uncertain provider/tool receipt.
        r.pass = None;
        r.resume = false;
        self.stopping.remove(turn);
        Ok(())
    }
    fn mark_stopping(&mut self, turn: &str) {
        self.stopping.insert(turn.into());
    }
    fn is_stopping(&self, turn: &str) -> bool {
        self.stopping.contains(turn)
    }
    fn clear_stopping(&mut self, turn: &str) {
        self.stopping.remove(turn);
    }
    fn next_after_retire(
        &self,
        cancelled: bool,
        state: Option<&str>,
        review_ready: bool,
    ) -> Option<bool> {
        if state == Some("queued") {
            Some(false)
        } else if !cancelled && state.is_some() && review_ready {
            Some(true)
        } else {
            None
        }
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        for r in self.runners.values() {
            if let Some(task) = &r.task {
                visit.call(task)?;
            }
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.runners.clear();
        self.stopping.clear();
    }
}
#[pyclass]
pub(crate) struct GraphAttempt {
    resume: bool,
    continuation: bool,
    state: u8,
}
#[pymethods]
impl GraphAttempt {
    #[new]
    fn new(resume: bool, continuation: bool) -> Self {
        Self {
            resume,
            continuation,
            state: 0,
        }
    }
    fn start(&mut self) -> PyResult<(bool, bool)> {
        if self.state != 0 {
            return Err(bad("Original graph attempt already started"));
        }
        self.state = 1;
        Ok((self.resume, self.continuation))
    }
    /// Only the original ModelSelectionChanged receipt permits this rebuild.
    fn selection_changed(&mut self) -> PyResult<()> {
        if self.state != 1 {
            return Err(bad("Stale graph model selection receipt"));
        }
        self.resume = false;
        self.continuation = true;
        self.state = 0;
        Ok(())
    }
    fn finish(&mut self) -> PyResult<()> {
        if self.state != 1 {
            return Err(bad("Stale graph completion receipt"));
        }
        self.state = 2;
        Ok(())
    }
}

// Durable accepted-business receipt projection. The Python adapter alone
// observes original tasks and validates their terminal receipts; these
// routines do not poll, cancel or dispatch a task.
#[pyfunction]
pub(crate) fn completion_pending<'p>(completions: &O<'p>, turn: &D<'p>) -> PyResult<bool> {
    use super::one;
    let s = completions.getattr("store")?;
    let scope = completions.call_method1("scope", (turn,))?;
    let tid = key(turn, "id")?;
    if !one(&s, "SELECT 1 FROM turn_activities WHERE turn_id=?", (&tid,))?.is_none() {
        return Ok(true);
    }
    for call in s.call_method1("calls", (tid,))?.try_iter()? {
        let call = super::dict(call?)?;
        let scoped = pyo3::types::PyDict::new(s.py());
        for (k, v) in call.iter() {
            if !v.is_none() {
                scoped.set_item(k, v)?;
            }
        }
        if !completions.call_method1("scope", (scoped,))?.eq(&scope)? {
            continue;
        }
        let row = one(
            &s,
            "SELECT 1 FROM completion_inbox WHERE call_id=?",
            (key(&call, "callId")?,),
        )?;
        let response = key(&call, "response")?;
        if !response.is_none() && response.get_item("status")?.eq("accepted")? && row.is_none() {
            return Ok(true);
        }
    }
    Ok(false)
}
#[pyfunction]
pub(crate) fn completion_record<'p>(
    completions: &O<'p>,
    identity: &O<'p>,
    turn: &D<'p>,
    call: &O<'p>,
    value: &O<'p>,
) -> PyResult<bool> {
    use super::{one, sql};
    let s = completions.getattr("store")?;
    let arrival = one(
        &s,
        "SELECT COALESCE(MAX(seq),0) FROM events",
        pyo3::types::PyTuple::empty(s.py()),
    )?
    .get_item(0)?;
    let id = key(turn, "id")?;
    let scope = completions.call_method1("scope", (turn,))?;
    let kw = pyo3::types::PyDict::new(s.py());
    kw.set_item("ensure_ascii", false)?;
    kw.set_item("allow_nan", false)?;
    kw.set_item("separators", (",", ":"))?;
    let encoded = s
        .py()
        .import("json")?
        .call_method("dumps", (value,), Some(&kw))?;
    let inserted = sql(
        &s,
        "INSERT OR IGNORE INTO completion_inbox VALUES (?,?,?,?,?,?,?,0)",
        (
            identity,
            key(turn, "conversationId")?,
            &id,
            scope,
            call,
            encoded,
            arrival,
        ),
    )?
    .getattr("rowcount")?
    .is_truthy()?;
    if !inserted {
        return Ok(false);
    }
    let current = super::turn(&s, &id)?;
    if key(&current, "state")?.eq("waiting_business")? {
        current.set_item("state", "queued")?;
        current.set_item("businessContinuation", true)?;
        s.call_method1("save_turn", (current,))?;
    }
    Ok(true)
}
#[pyfunction]
pub(crate) fn completion_groups<'p>(completions: &O<'p>, turn: &D<'p>) -> PyResult<Vec<O<'p>>> {
    let s = completions.getattr("store")?;
    super::rows(&s,"SELECT i.id,i.value,i.arrival FROM completion_inbox i JOIN turns t ON t.id=i.turn_id WHERE i.conversation=? AND i.scope=? AND i.consumed=0 AND (i.turn_id=? OR t.state=?) ORDER BY i.arrival,i.rowid",(key(turn,"conversationId")?,completions.call_method1("scope",(turn,))?,key(turn,"id")?,"interrupted"))
}
#[pyfunction]
pub(crate) fn completion_consume(s: &O<'_>, messages: &O<'_>) -> PyResult<()> {
    for item in messages.try_iter()? {
        let id = item?.getattr("id")?;
        if !id.is_none()
            && id
                .call_method1("startswith", ("completion_",))?
                .is_truthy()?
        {
            super::sql(
                s,
                "UPDATE completion_inbox SET consumed=1 WHERE id=?",
                (id,),
            )?;
        }
    }
    Ok(())
}
