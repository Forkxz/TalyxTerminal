//! Exact source/destination checkpoint copy receipts. The original authorized
//! History/Workspace copy caller and LangGraph saver remain the only async
//! transport, serializer, storage and rollback authorities.
use super::{none, O};
use pyo3::{
    exceptions::PyRuntimeError,
    gc::{PyTraverseError, PyVisit},
    prelude::*,
    types::{PyDict, PyList, PySet, PyTuple},
};
use std::collections::{BTreeSet, VecDeque};
fn bad() -> PyErr {
    PyRuntimeError::new_err("Stale or foreign original checkpoint copy receipt")
}
fn identity(config: &O<'_>) -> PyResult<(String, String, Option<String>)> {
    let c = config.get_item("configurable")?;
    Ok((
        c.get_item("thread_id")?.extract()?,
        c.get_item("checkpoint_ns")?.extract()?,
        c.call_method1("get", ("checkpoint_id",))?.extract()?,
    ))
}
fn item_identity(item: &O<'_>, thread: &str, namespace: &str) -> PyResult<String> {
    let (owner, ns, id) = identity(&item.getattr("config")?)?;
    let actual = item
        .getattr("checkpoint")?
        .get_item("id")?
        .extract::<String>()?;
    if owner != thread || ns != namespace || id.as_deref() != Some(&actual) || actual.is_empty() {
        return Err(bad());
    }
    Ok(actual)
}
fn configuration<'p>(p: Python<'p>, thread: &str, namespace: &str) -> PyResult<O<'p>> {
    let conf = PyDict::new(p);
    conf.set_item("thread_id", thread)?;
    conf.set_item("checkpoint_ns", namespace)?;
    let value = PyDict::new(p);
    value.set_item("configurable", conf)?;
    Ok(value.into_any())
}
fn namespaces(v: &O<'_>, tool_type: &O<'_>, out: &Bound<'_, PySet>, depth: usize) -> PyResult<()> {
    if depth > 1024 {
        return Err(PyRuntimeError::new_err(
            "Checkpoint namespace nesting exceeds safe limit",
        ));
    }
    if v.is_instance(tool_type)? {
        let artifact = v.getattr("artifact")?;
        if artifact.is_instance_of::<PyDict>() {
            let ns = artifact.call_method1("get", ("checkpoint_ns",))?;
            if ns.is_truthy()? {
                out.add(ns)?;
            }
        }
    } else if let Ok(dict) = v.downcast::<PyDict>() {
        for (_, item) in dict.iter() {
            namespaces(&item, tool_type, out, depth + 1)?;
        }
    } else if v.is_instance_of::<PyList>() || v.is_instance_of::<PyTuple>() {
        for item in v.try_iter()? {
            namespaces(&item?, tool_type, out, depth + 1)?;
        }
    }
    Ok(())
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Collect,
    Copy,
    AwaitPut,
    Writes,
    AwaitWrite,
    Children,
    AwaitChild,
    Done,
}
#[pyclass]
pub(crate) struct CheckpointCopyPlan {
    source: String,
    destination: String,
    tool_type: Py<PyAny>,
    pending: Py<PyDict>,
    copied: Py<PySet>,
    children: Py<PySet>,
    phase: Phase,
    namespace: Option<String>,
    expected_source: Option<String>,
    seen: BTreeSet<String>,
    chain: Vec<Py<PyAny>>,
    dest_parent: Option<Py<PyAny>>,
    inflight: Option<Py<PyAny>>,
    inflight_id: Option<String>,
    writes: VecDeque<(Py<PyAny>, Py<PyAny>)>,
    child_queue: VecDeque<String>,
    await_child: Option<String>,
}
impl CheckpointCopyPlan {
    fn ns(&self) -> PyResult<&str> {
        self.namespace.as_deref().ok_or_else(bad)
    }
    fn expect(&self, phase: Phase) -> PyResult<()> {
        if self.phase == phase {
            Ok(())
        } else {
            Err(bad())
        }
    }
}
#[pymethods]
impl CheckpointCopyPlan {
    #[new]
    fn new(
        py: Python<'_>,
        source: String,
        destination: String,
        head: &O<'_>,
        tool_type: Py<PyAny>,
    ) -> PyResult<Self> {
        if source.is_empty() || destination.is_empty() || source == destination {
            return Err(bad());
        }
        item_identity(head, &source, "")?;
        let pending = PyDict::new(py);
        pending.set_item("", head)?;
        Ok(Self {
            source,
            destination,
            tool_type,
            pending: pending.unbind(),
            copied: PySet::empty(py)?.unbind(),
            children: PySet::empty(py)?.unbind(),
            phase: Phase::Idle,
            namespace: None,
            expected_source: None,
            seen: BTreeSet::new(),
            chain: vec![],
            dest_parent: None,
            inflight: None,
            inflight_id: None,
            writes: VecDeque::new(),
            child_queue: VecDeque::new(),
            await_child: None,
        })
    }
    fn take_namespace<'p>(&mut self, py: Python<'p>) -> PyResult<O<'p>> {
        self.expect(Phase::Idle)?;
        let pending = self.pending.bind(py);
        if pending.is_empty() {
            self.phase = Phase::Done;
            return Ok(none(py));
        }
        let pair = pending.call_method0("popitem")?;
        let ns = pair.get_item(0)?.extract::<String>()?;
        let item = pair.get_item(1)?;
        let id = item_identity(&item, &self.source, &ns)?;
        self.copied.bind(py).add(&ns)?;
        self.children = PySet::empty(py)?.unbind();
        self.namespace = Some(ns.clone());
        self.expected_source = Some(id);
        self.seen.clear();
        self.dest_parent = Some(configuration(py, &self.destination, &ns)?.unbind());
        self.phase = Phase::Collect;
        Ok(pair)
    }
    fn observe<'p>(&mut self, item: &O<'p>) -> PyResult<O<'p>> {
        self.expect(Phase::Collect)?;
        let p = item.py();
        let actual = item_identity(item, &self.source, self.ns()?)?;
        if self.expected_source.as_deref() != Some(&actual) || !self.seen.insert(actual) {
            return Err(bad());
        }
        let checkpoint = item.getattr("checkpoint")?;
        namespaces(
            &checkpoint.get_item("channel_values")?,
            self.tool_type.bind(p),
            self.children.bind(p),
            0,
        )?;
        namespaces(
            &item.getattr("pending_writes")?,
            self.tool_type.bind(p),
            self.children.bind(p),
            0,
        )?;
        let parent = item.getattr("parent_config")?;
        self.expected_source = if parent.is_truthy()? {
            let (thread, ns, id) = identity(&parent)?;
            if thread != self.source || ns != self.ns()? || id.as_ref().is_none_or(String::is_empty)
            {
                return Err(bad());
            }
            id
        } else {
            None
        };
        self.chain.push(item.clone().unbind());
        Ok(parent)
    }
    fn finish_collect(&mut self) -> PyResult<()> {
        self.expect(Phase::Collect)?;
        if self.chain.is_empty() {
            return Err(bad());
        }
        // Original saver may have pruned an ancestor; no missing item is
        // fabricated. Copy only the actual source chain that was returned.
        self.phase = Phase::Copy;
        self.expected_source = None;
        Ok(())
    }
    fn next_step<'p>(&mut self, py: Python<'p>) -> PyResult<O<'p>> {
        self.expect(Phase::Copy)?;
        let Some(item) = self.chain.pop() else {
            let unseen = self
                .children
                .bind(py)
                .call_method1("difference", (self.copied.bind(py),))?
                .call_method1("difference", (self.pending.bind(py).call_method0("keys")?,))?;
            self.child_queue = unseen
                .try_iter()?
                .map(|v| v?.extract::<String>())
                .collect::<PyResult<VecDeque<_>>>()?;
            self.phase = Phase::Children;
            return Ok(none(py));
        };
        self.inflight_id = Some(item_identity(item.bind(py), &self.source, self.ns()?)?);
        let tuple = PyTuple::new(
            py,
            [
                self.dest_parent.as_ref().ok_or_else(bad)?.bind(py),
                item.bind(py),
            ],
        )?;
        self.inflight = Some(item);
        self.phase = Phase::AwaitPut;
        Ok(tuple.into_any())
    }
    fn ack_put(&mut self, receipt: &O<'_>) -> PyResult<()> {
        self.expect(Phase::AwaitPut)?;
        let (thread, ns, id) = identity(receipt)?;
        if thread != self.destination || ns != self.ns()? || id != self.inflight_id {
            return Err(bad());
        }
        let p = receipt.py();
        let item = self.inflight.as_ref().ok_or_else(bad)?.bind(p);
        let pending = item.getattr("pending_writes")?;
        let grouped = PyDict::new(p);
        if pending.is_truthy()? {
            for write in pending.try_iter()? {
                let write = write?;
                if write.len()? != 3 {
                    return Err(bad());
                }
                let task = write.get_item(0)?;
                let batch = if let Some(v) = grouped.get_item(&task)? {
                    v
                } else {
                    let batch = PyList::empty(p).into_any();
                    grouped.set_item(&task, &batch)?;
                    batch
                };
                batch.call_method1("append", ((write.get_item(1)?, write.get_item(2)?),))?;
            }
        }
        self.writes = grouped
            .iter()
            .map(|(task, batch)| (task.unbind(), batch.unbind()))
            .collect();
        self.dest_parent = Some(receipt.clone().unbind());
        self.phase = Phase::Writes;
        Ok(())
    }
    fn next_write<'p>(&mut self, py: Python<'p>) -> PyResult<O<'p>> {
        self.expect(Phase::Writes)?;
        if let Some((task, batch)) = self.writes.pop_front() {
            self.phase = Phase::AwaitWrite;
            Ok(PyTuple::new(
                py,
                [
                    self.dest_parent.as_ref().ok_or_else(bad)?.bind(py),
                    batch.bind(py),
                    task.bind(py),
                ],
            )?
            .into_any())
        } else {
            self.inflight = None;
            self.inflight_id = None;
            self.phase = Phase::Copy;
            Ok(none(py))
        }
    }
    fn ack_write(&mut self) -> PyResult<()> {
        self.expect(Phase::AwaitWrite)?;
        self.phase = Phase::Writes;
        Ok(())
    }
    fn next_child(&mut self) -> PyResult<Option<String>> {
        self.expect(Phase::Children)?;
        if let Some(child) = self.child_queue.pop_front() {
            if child.is_empty() {
                return Err(bad());
            }
            self.await_child = Some(child.clone());
            self.phase = Phase::AwaitChild;
            Ok(Some(child))
        } else {
            self.namespace = None;
            self.dest_parent = None;
            self.phase = Phase::Idle;
            Ok(None)
        }
    }
    fn ack_child(&mut self, item: &O<'_>) -> PyResult<()> {
        self.expect(Phase::AwaitChild)?;
        let child = self.await_child.as_ref().ok_or_else(bad)?;
        item_identity(item, &self.source, child)?;
        let p = item.py();
        if self.copied.bind(p).contains(child)? || self.pending.bind(p).contains(child)? {
            return Err(bad());
        }
        self.pending.bind(p).set_item(child, item)?;
        self.await_child = None;
        self.phase = Phase::Children;
        Ok(())
    }
    fn done(&self) -> bool {
        self.phase == Phase::Done
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        visit.call(&self.tool_type)?;
        visit.call(&self.pending)?;
        visit.call(&self.copied)?;
        visit.call(&self.children)?;
        for item in &self.chain {
            visit.call(item)?;
        }
        if let Some(v) = &self.dest_parent {
            visit.call(v)?;
        }
        if let Some(v) = &self.inflight {
            visit.call(v)?;
        }
        for (task, batch) in &self.writes {
            visit.call(task)?;
            visit.call(batch)?;
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.chain.clear();
        self.dest_parent = None;
        self.inflight = None;
        self.writes.clear();
        self.phase = Phase::Done;
    }
}
