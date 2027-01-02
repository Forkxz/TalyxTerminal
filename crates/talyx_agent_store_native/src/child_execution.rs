//! Native child task lifecycle ownership under the original parent graph.
//! The original ChildDisplay/DeepAgents handler, CHILD context, provider
//! leases, approvals and actual cancellation remain Python authorities.
use super::{key, D, O};
use pyo3::{
    exceptions::PyRuntimeError,
    gc::{PyTraverseError, PyVisit},
    prelude::*,
    types::PyList,
};
use std::collections::{BTreeMap, BTreeSet};
fn bad(s: &str) -> PyErr {
    PyRuntimeError::new_err(s.to_owned())
}
#[derive(Clone, PartialEq, Eq)]
struct Scope {
    child: String,
    turn: String,
    workspace: String,
    conversation: String,
}
impl Scope {
    fn read(record: &D<'_>) -> PyResult<Self> {
        Ok(Self {
            child: key(record, "id")?.extract()?,
            turn: key(record, "turnId")?.extract()?,
            workspace: key(record, "workspaceId")?.extract()?,
            conversation: key(record, "conversationId")?.extract()?,
        })
    }
    fn valid(&self) -> bool {
        !self.child.is_empty()
            && !self.turn.is_empty()
            && !self.workspace.is_empty()
            && !self.conversation.is_empty()
    }
}
struct Entry {
    scope: Scope,
    generation: u64,
    task: Option<Py<PyAny>>,
    prepared: Option<String>,
    committed: Option<String>,
}
#[pyclass]
pub(crate) struct ChildExecution {
    entries: BTreeMap<String, Entry>,
    stopping: BTreeSet<String>,
    next: u64,
}
impl ChildExecution {
    fn entry(&mut self, id: &str, generation: u64) -> PyResult<&mut Entry> {
        self.entries
            .get_mut(id)
            .filter(|e| e.generation == generation)
            .ok_or_else(|| bad("Stale child task generation"))
    }
}
#[pymethods]
impl ChildExecution {
    #[new]
    fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            stopping: BTreeSet::new(),
            next: 1,
        }
    }
    fn __contains__(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }
    fn __len__(&self) -> usize {
        self.entries.len()
    }
    fn get(&self, py: Python<'_>, id: &str) -> Option<Py<PyAny>> {
        self.entries.get(id)?.task.as_ref().map(|v| v.clone_ref(py))
    }
    fn values<'p>(&self, py: Python<'p>) -> PyResult<Bound<'p, PyList>> {
        let out = PyList::empty(py);
        let mut ordered = self.entries.values().collect::<Vec<_>>();
        ordered.sort_by_key(|e| e.generation);
        for e in ordered {
            if let Some(task) = &e.task {
                out.append(task.bind(py))?;
            }
        }
        Ok(out)
    }
    fn reserve(&mut self, record: &D<'_>, parent: &D<'_>) -> PyResult<u64> {
        let scope = Scope::read(record)?;
        if !scope.valid()
            || !key(parent, "id")?.eq(&scope.turn)?
            || !key(parent, "workspaceId")?.eq(&scope.workspace)?
            || !key(parent, "conversationId")?.eq(&scope.conversation)?
        {
            return Err(bad("Foreign child execution owner"));
        }
        if self.entries.contains_key(&scope.child) {
            return Err(bad("Child execution already active"));
        }
        if let Some(state) = record.get_item("state")? {
            if state.eq("cancelled")? {
                return Err(bad("Cancelled child execution cannot be admitted"));
            }
        }
        let generation = self.next;
        self.next = generation
            .checked_add(1)
            .ok_or_else(|| bad("Child execution generation exhausted"))?;
        self.entries.insert(
            scope.child.clone(),
            Entry {
                scope,
                generation,
                task: None,
                prepared: None,
                committed: None,
            },
        );
        Ok(generation)
    }
    fn attach(&mut self, id: &str, generation: u64, task: Py<PyAny>) -> PyResult<()> {
        let entry = self.entry(id, generation)?;
        if entry.task.is_some() {
            return Err(bad("Child task already attached"));
        }
        entry.task = Some(task);
        Ok(())
    }
    fn abandon(&mut self, id: &str, generation: u64) -> bool {
        if self
            .entries
            .get(id)
            .is_some_and(|e| e.generation == generation && e.task.is_none())
        {
            self.entries.remove(id);
            true
        } else {
            false
        }
    }
    fn prepare(&mut self, id: &str, generation: u64, task: &O<'_>, kind: &str) -> PyResult<String> {
        let entry = self.entry(id, generation)?;
        if !entry
            .task
            .as_ref()
            .is_some_and(|v| v.bind(task.py()).is(task))
            || !task.call_method0("done")?.is_truthy()?
            || entry.prepared.is_some()
            || entry.committed.is_some()
        {
            return Err(bad("Stale, duplicate or unfinished child task receipt"));
        }
        let state = match kind {
            "complete" => "completed",
            "interrupt" => "waiting_approval",
            "cancel" => "cancelled",
            _ => return Err(bad("Invalid child outcome")),
        };
        entry.prepared = Some(state.into());
        Ok(state.into())
    }
    fn acknowledge(&mut self, id: &str, generation: u64, receipt: &D<'_>) -> PyResult<()> {
        let actual = Scope::read(receipt)?;
        let state = key(receipt, "state")?.extract::<String>()?;
        let entry = self.entry(id, generation)?;
        if actual != entry.scope || entry.prepared.as_deref() != Some(&state) {
            return Err(bad("Foreign or mismatched durable child receipt"));
        }
        entry.prepared = None;
        entry.committed = Some(state);
        Ok(())
    }
    fn retire(&mut self, id: &str, generation: u64, task: &O<'_>) -> PyResult<bool> {
        if self.entries.get(id).is_some_and(|e| {
            e.generation == generation
                && e.task.as_ref().is_some_and(|v| v.bind(task.py()).is(task))
        }) && task.call_method0("done")?.is_truthy()?
        {
            self.entries.remove(id);
            self.stopping.remove(id);
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn mark_stop(&mut self, record: &D<'_>, workspace: &str, conversation: &str) -> PyResult<()> {
        let scope = Scope::read(record)?;
        if !scope.valid()
            || scope.workspace != workspace
            || scope.conversation != conversation
            || self
                .entries
                .get(&scope.child)
                .is_some_and(|entry| entry.scope != scope)
        {
            return Err(bad("Foreign child stop owner"));
        }
        self.stopping.insert(scope.child);
        Ok(())
    }
    fn is_stopping(&self, id: &str) -> bool {
        self.stopping.contains(id)
    }
    fn clear_stopping(&mut self, id: &str) {
        self.stopping.remove(id);
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        for entry in self.entries.values() {
            if let Some(task) = &entry.task {
                visit.call(task)?;
            }
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.entries.clear();
        self.stopping.clear();
    }
}
