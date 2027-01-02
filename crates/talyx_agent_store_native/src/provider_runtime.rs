//! Provider model admission and per-use lease/pass receipts. Original
//! catalogue, credential authority, SDK/transport, route callback,
//! usage accounting and asyncio lifetime remain authoritative.
use super::{err, key, D, O};
use pyo3::{
    exceptions::PyRuntimeError,
    prelude::*,
    types::{PyDict, PyList},
};
use std::collections::{BTreeMap, BTreeSet};
fn supported(provider: &str) -> bool {
    matches!(provider, "openai" | "anthropic" | "google" | "xai")
}
#[pyfunction]
pub(crate) fn provider_admit<'p>(
    catalog: &O<'p>,
    model: &O<'p>,
    resolved: &D<'p>,
    connection: &O<'p>,
    reserve: &O<'p>,
    require_tools: bool,
    provider_search: bool,
) -> PyResult<O<'p>> {
    let p = catalog.py();
    if key(resolved, "contextWindow")?.is_none() {
        return Err(err(
            p,
            "invalid_input",
            "Configure this model's context window before using Agent",
        ));
    }
    let maximum = key(resolved, "maxOutputTokens")?;
    let output = if reserve.is_none() {
        maximum
    } else {
        p.import("builtins")?
            .getattr("min")?
            .call1((reserve, maximum))?
    };
    let tools = key(resolved, "tools")?;
    if require_tools && tools.extract::<Option<bool>>()? == Some(false) {
        return Err(err(
            p,
            "unsupported",
            "This model does not support tool calls; choose a tool-capable model",
        ));
    }
    if require_tools {
        let tested = catalog.call_method1("read_test", (model,))?;
        let checks = tested.get_item("checks")?;
        let has = checks.contains("tools")?;
        if has && checks.get_item("tools")?.get_item("state")?.eq("failed")? {
            return Err(err(p,"unsupported","This connection failed its tool-call test; choose another model or correct its configuration"));
        }
        if tools.is_none()
            && (!has || !checks.get_item("tools")?.get_item("state")?.eq("passed")?)
        {
            return Err(err(p,"unsupported","Tool support is unknown; test this connection or explicitly configure the model's capabilities"));
        }
    }
    if provider_search
        && connection.getattr("kind")?.eq("official")?
        && !supported(&connection.getattr("providerId")?.extract::<String>()?)
    {
        return Err(err(
            p,
            "unsupported",
            "This provider's native search is not integrated",
        ));
    }
    Ok(output)
}
#[pyfunction]
pub(crate) fn provider_thinking_budget(native: &D<'_>, budget: i64, output: i64) -> PyResult<()> {
    let p = native.py();
    if budget != 0 {
        if output <= 1024 {
            let kwargs = PyDict::new(p);
            kwargs.set_item("output_reserve", output)?;
            let message=p.import("talyx_sdk.i18n")?.getattr("t")?.call(("Output limit {output_reserve} tokens cannot fit the minimum 1024-token thinking budget and a reply. Increase the limit or turn thinking off.",),Some(&kwargs))?;
            return Err(PyErr::from_value(
                p.import("talyx_sdk")?
                    .getattr("ContractError")?
                    .call1(("invalid_input", message))?,
            ));
        }
        key(native, "thinking")?.set_item("budget_tokens", budget.min(output - 1))?;
    }
    if native
        .call_method1("get", ("thinking_budget", -1))?
        .extract::<i64>()?
        > output
    {
        native.set_item("thinking_budget", output - 1)?;
    }
    Ok(())
}
#[pyfunction]
pub(crate) fn provider_search_tools<'p>(
    catalog: &O<'p>,
    model: &O<'p>,
) -> PyResult<Bound<'p, PyList>> {
    let p = catalog.py();
    let out = PyList::empty(p);
    let resolved = catalog.call_method1("resolve", (model,))?;
    if !resolved.get_item("searchMode")?.eq("provider")? {
        return Ok(out);
    }
    let connection = catalog.call_method1("connection", (resolved.get_item("connectionId")?,))?;
    let kind = connection.getattr("kind")?.extract::<String>()?;
    if kind == "official" && !supported(&connection.getattr("providerId")?.extract::<String>()?) {
        return Err(err(
            p,
            "unsupported",
            "This provider uses TALYX search; its native search is not integrated",
        ));
    }
    if kind == "relay" {
        let checks = catalog
            .call_method1("read_test", (model,))?
            .get_item("checks")?;
        if !checks.contains("search")?
            || !checks.get_item("search")?.get_item("state")?.eq("passed")?
        {
            return Err(err(
                p,
                "unsupported",
                "Test provider search on this relay before using it",
            ));
        }
    }
    let tool = PyDict::new(p);
    match connection
        .getattr("protocol")?
        .extract::<String>()?
        .as_str()
    {
        "openai" => tool.set_item("type", "web_search")?,
        "anthropic" => {
            tool.set_item("type", "web_search_20250305")?;
            tool.set_item("name", "web_search")?;
            tool.set_item("max_uses", 5)?;
        }
        "google" => return Ok(out),
        _ => {
            return Err(err(
                p,
                "unsupported",
                "This connection has no supported provider search",
            ))
        }
    }
    out.append(tool)?;
    Ok(out)
}
fn stale() -> PyErr {
    PyRuntimeError::new_err("Stale or foreign original provider lease")
}
struct Lease {
    model: String,
    connection: String,
    closed: bool,
    active: BTreeSet<u64>,
}
#[pyclass]
pub(crate) struct ProviderLeases {
    next_lease: u64,
    next_pass: u64,
    leases: BTreeMap<u64, Lease>,
}
impl ProviderLeases {
    fn entry(&mut self, lease: u64, model: &str, connection: &str) -> PyResult<&mut Lease> {
        self.leases
            .get_mut(&lease)
            .filter(|v| v.model == model && v.connection == connection)
            .ok_or_else(stale)
    }
}
#[pymethods]
impl ProviderLeases {
    #[new]
    fn new() -> Self {
        Self {
            next_lease: 1,
            next_pass: 1,
            leases: BTreeMap::new(),
        }
    }
    fn open(&mut self, model: &str, connection: &str) -> PyResult<u64> {
        if model.is_empty() || connection.is_empty() {
            return Err(stale());
        }
        let lease = self.next_lease;
        self.next_lease = lease.checked_add(1).ok_or_else(stale)?;
        self.leases.insert(
            lease,
            Lease {
                model: model.into(),
                connection: connection.into(),
                closed: false,
                active: BTreeSet::new(),
            },
        );
        Ok(lease)
    }
    fn begin(&mut self, lease: u64, model: &str, connection: &str) -> PyResult<u64> {
        if self.entry(lease, model, connection)?.closed {
            return Err(stale());
        }
        let pass = self.next_pass;
        self.next_pass = pass.checked_add(1).ok_or_else(stale)?;
        self.entry(lease, model, connection)?.active.insert(pass);
        Ok(pass)
    }
    fn finish(
        &mut self,
        lease: u64,
        model: &str,
        connection: &str,
        pass: u64,
        outcome: &str,
    ) -> PyResult<bool> {
        if !matches!(outcome, "completed" | "unknown" | "failed" | "cancelled") {
            return Err(stale());
        }
        let entry = self.entry(lease, model, connection)?;
        if !entry.active.remove(&pass) {
            return Err(stale());
        }
        let acknowledged = !entry.closed;
        if entry.closed && entry.active.is_empty() {
            self.leases.remove(&lease);
        }
        Ok(acknowledged)
    }
    fn close(&mut self, lease: u64, model: &str, connection: &str) -> PyResult<()> {
        let entry = self.entry(lease, model, connection)?;
        if entry.closed {
            return Err(stale());
        }
        entry.closed = true;
        if entry.active.is_empty() {
            self.leases.remove(&lease);
        }
        Ok(())
    }
    fn inventory(&self) -> (usize, usize) {
        (
            self.leases.len(),
            self.leases.values().map(|v| v.active.len()).sum(),
        )
    }
}
