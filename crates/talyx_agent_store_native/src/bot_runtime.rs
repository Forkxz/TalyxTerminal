//! Ownership of the original BotWorker's existing async resource handles.
//! No Host subscription, provider/tool call, timer creation or wake dispatch
//! happens in Rust. Original Python creates/cancels those resources.
use super::O;
use pyo3::{
    exceptions::{PyKeyError, PyRuntimeError, PyTypeError},
    gc::{PyTraverseError, PyVisit},
    prelude::*,
    types::{PyList, PyTuple},
};
#[derive(Clone, Debug, Eq, PartialEq)]
enum Key {
    Workspace(String),
    Routine(String, String),
}
impl Key {
    fn parse(key: &O<'_>, routine: bool) -> PyResult<Self> {
        if routine {
            let (ws, id): (String, String) = key.extract()?;
            if !ws.is_empty() && !id.is_empty() {
                return Ok(Self::Routine(ws, id));
            }
        } else {
            let ws: String = key.extract()?;
            if !ws.is_empty() {
                return Ok(Self::Workspace(ws));
            }
        }
        Err(PyTypeError::new_err("Empty Bot resource scope"))
    }
    fn py<'p>(&self, p: Python<'p>) -> PyResult<O<'p>> {
        match self {
            Self::Workspace(ws) => Ok(ws.as_str().into_pyobject(p)?.into_any()),
            Self::Routine(ws, id) => Ok(PyTuple::new(p, [ws.as_str(), id.as_str()])?.into_any()),
        }
    }
}
#[pyclass]
pub(crate) struct ScopedBotMap {
    routine: bool,
    rows: Vec<(Key, Py<PyAny>)>,
}
impl ScopedBotMap {
    fn new(routine: bool) -> Self {
        Self {
            routine,
            rows: vec![],
        }
    }
    fn position(&self, key: &Key) -> Option<usize> {
        self.rows.iter().position(|(k, _)| k == key)
    }
    fn get_inner(&self, key: &Key) -> Option<&Py<PyAny>> {
        self.position(key).map(|i| &self.rows[i].1)
    }
    fn put_inner(&mut self, key: Key, value: Py<PyAny>) {
        if let Some(index) = self.position(&key) {
            self.rows[index].1 = value;
        } else {
            self.rows.push((key, value));
        }
    }
    fn remove_inner(&mut self, key: &Key) -> Option<Py<PyAny>> {
        self.position(key).map(|i| self.rows.remove(i).1)
    }
}
#[pymethods]
impl ScopedBotMap {
    fn __len__(&self) -> usize {
        self.rows.len()
    }
    fn __contains__(&self, key: &O<'_>) -> PyResult<bool> {
        Ok(self.position(&Key::parse(key, self.routine)?).is_some())
    }
    fn __getitem__(&self, py: Python<'_>, key: &O<'_>) -> PyResult<Py<PyAny>> {
        self.get_inner(&Key::parse(key, self.routine)?)
            .map(|v| v.clone_ref(py))
            .ok_or_else(|| PyKeyError::new_err(key.clone().unbind()))
    }
    fn __setitem__(&mut self, key: &O<'_>, value: Py<PyAny>) -> PyResult<()> {
        self.put_inner(Key::parse(key, self.routine)?, value);
        Ok(())
    }
    fn __delitem__(&mut self, key: &O<'_>) -> PyResult<()> {
        self.remove_inner(&Key::parse(key, self.routine)?)
            .ok_or_else(|| PyKeyError::new_err(key.clone().unbind()))?;
        Ok(())
    }
    #[pyo3(signature=(key,default=None))]
    fn get(&self, py: Python<'_>, key: &O<'_>, default: Option<Py<PyAny>>) -> PyResult<Py<PyAny>> {
        Ok(self
            .get_inner(&Key::parse(key, self.routine)?)
            .map(|v| v.clone_ref(py))
            .or(default)
            .unwrap_or_else(|| py.None()))
    }
    #[pyo3(signature=(key,*default))]
    fn pop(&mut self, key: &O<'_>, default: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
        if default.len() > 1 {
            return Err(PyTypeError::new_err("pop takes at most one default"));
        }
        if let Some(value) = self.remove_inner(&Key::parse(key, self.routine)?) {
            return Ok(value);
        }
        if default.len() == 1 {
            return Ok(default.get_item(0)?.unbind());
        }
        Err(PyKeyError::new_err(key.clone().unbind()))
    }
    fn keys<'p>(&self, py: Python<'p>) -> PyResult<Bound<'p, PyList>> {
        let out = PyList::empty(py);
        for (key, _) in &self.rows {
            out.append(key.py(py)?)?;
        }
        Ok(out)
    }
    fn items<'p>(&self, py: Python<'p>) -> PyResult<Bound<'p, PyList>> {
        let out = PyList::empty(py);
        for (key, value) in &self.rows {
            out.append((key.py(py)?, value.bind(py)))?;
        }
        Ok(out)
    }
    fn values<'p>(&self, py: Python<'p>) -> PyResult<Bound<'p, PyList>> {
        let out = PyList::empty(py);
        for (_, value) in &self.rows {
            out.append(value.bind(py))?;
        }
        Ok(out)
    }
    fn __iter__(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        Ok(self.keys(py)?.call_method0("__iter__")?.unbind())
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        for (_, value) in &self.rows {
            visit.call(value)?;
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.rows.clear();
    }
}
#[pyclass]
pub(crate) struct BotRuntime {
    tasks: Py<ScopedBotMap>,
    signals: Py<ScopedBotMap>,
    subs: Py<ScopedBotMap>,
    consolidators: Py<ScopedBotMap>,
    sub_retry: Py<ScopedBotMap>,
    coalesce_timers: Py<ScopedBotMap>,
    event_coalesce_until: Py<ScopedBotMap>,
    listeners: Vec<Py<PyAny>>,
}
fn stale() -> PyErr {
    PyRuntimeError::new_err("Stale or foreign Bot resource owner")
}
#[pymethods]
impl BotRuntime {
    #[new]
    fn new(py: Python<'_>) -> PyResult<Self> {
        Ok(Self {
            tasks: Py::new(py, ScopedBotMap::new(false))?,
            signals: Py::new(py, ScopedBotMap::new(false))?,
            subs: Py::new(py, ScopedBotMap::new(true))?,
            consolidators: Py::new(py, ScopedBotMap::new(false))?,
            sub_retry: Py::new(py, ScopedBotMap::new(true))?,
            coalesce_timers: Py::new(py, ScopedBotMap::new(true))?,
            event_coalesce_until: Py::new(py, ScopedBotMap::new(true))?,
            listeners: vec![],
        })
    }
    #[getter]
    fn tasks(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.tasks.clone_ref(py)
    }
    #[getter]
    fn signals(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.signals.clone_ref(py)
    }
    #[getter]
    fn subs(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.subs.clone_ref(py)
    }
    #[getter]
    fn consolidators(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.consolidators.clone_ref(py)
    }
    #[getter]
    fn sub_retry(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.sub_retry.clone_ref(py)
    }
    #[getter]
    fn coalesce_timers(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.coalesce_timers.clone_ref(py)
    }
    #[getter]
    fn event_coalesce_until(&self, py: Python<'_>) -> Py<ScopedBotMap> {
        self.event_coalesce_until.clone_ref(py)
    }
    fn admit_workspace(
        &self,
        py: Python<'_>,
        ws: &str,
        task: Py<PyAny>,
        signal: Py<PyAny>,
    ) -> PyResult<()> {
        if ws.is_empty() || task.bind(py).call_method0("done")?.is_truthy()? {
            return Err(stale());
        }
        for name in ["set", "clear", "wait"] {
            if !signal.bind(py).getattr(name)?.is_callable() {
                return Err(stale());
            }
        }
        let key = Key::Workspace(ws.into());
        let mut tasks = self.tasks.bind(py).try_borrow_mut()?;
        let mut signals = self.signals.bind(py).try_borrow_mut()?;
        if let Some(old) = tasks.get_inner(&key) {
            if !old.bind(py).call_method0("done")?.is_truthy()? {
                return Err(stale());
            }
        }
        tasks.put_inner(key.clone(), task);
        signals.put_inner(key, signal);
        Ok(())
    }
    fn current_workspace(&self, ws: &str, task: &O<'_>) -> PyResult<bool> {
        let tasks = self.tasks.bind(task.py()).try_borrow()?;
        Ok(tasks
            .get_inner(&Key::Workspace(ws.into()))
            .is_some_and(|v| v.bind(task.py()).is(task)))
    }
    fn retire_workspace(&self, ws: &str, task: &O<'_>) -> PyResult<bool> {
        let p = task.py();
        let key = Key::Workspace(ws.into());
        let mut tasks = self.tasks.bind(p).try_borrow_mut()?;
        let mut signals = self.signals.bind(p).try_borrow_mut()?;
        if !tasks.get_inner(&key).is_some_and(|v| v.bind(p).is(task)) {
            return Ok(false);
        }
        tasks.remove_inner(&key);
        signals.remove_inner(&key);
        Ok(true)
    }
    fn retire_subscription(&self, key: &O<'_>, task: &O<'_>) -> PyResult<bool> {
        let p = task.py();
        let key = Key::parse(key, true)?;
        let mut subs = self.subs.bind(p).try_borrow_mut()?;
        let Some(value) = subs.get_inner(&key) else {
            return Ok(false);
        };
        if !value.bind(p).get_item(1)?.is(task) {
            return Ok(false);
        }
        subs.remove_inner(&key);
        Ok(true)
    }
    fn retire_timer(&self, key: &O<'_>, timer: &O<'_>) -> PyResult<bool> {
        let p = timer.py();
        let key = Key::parse(key, true)?;
        let mut timers = self.coalesce_timers.bind(p).try_borrow_mut()?;
        if !timers.get_inner(&key).is_some_and(|v| v.bind(p).is(timer)) {
            return Ok(false);
        }
        timers.remove_inner(&key);
        Ok(true)
    }
    fn attach_listeners(&mut self, py: Python<'_>, tasks: Vec<Py<PyAny>>) -> PyResult<()> {
        if tasks.len() != 3 {
            return Err(stale());
        }
        for t in &self.listeners {
            if !t.bind(py).call_method0("done")?.is_truthy()? {
                return Err(stale());
            }
        }
        for (i, t) in tasks.iter().enumerate() {
            if t.bind(py).call_method0("done")?.is_truthy()?
                || tasks[..i].iter().any(|old| old.bind(py).is(t.bind(py)))
            {
                return Err(stale());
            }
        }
        self.listeners = tasks;
        Ok(())
    }
    fn listeners<'p>(&self, py: Python<'p>) -> PyResult<Bound<'p, PyList>> {
        let out = PyList::empty(py);
        for task in &self.listeners {
            out.append(task.bind(py))?;
        }
        Ok(out)
    }
    fn __traverse__(&self, visit: PyVisit<'_>) -> Result<(), PyTraverseError> {
        for map in [
            &self.tasks,
            &self.signals,
            &self.subs,
            &self.consolidators,
            &self.sub_retry,
            &self.coalesce_timers,
            &self.event_coalesce_until,
        ] {
            visit.call(map)?;
        }
        for task in &self.listeners {
            visit.call(task)?;
        }
        Ok(())
    }
    fn __clear__(&mut self) {
        self.listeners.clear();
    }
}
