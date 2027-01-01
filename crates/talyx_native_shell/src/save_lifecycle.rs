//! Native read-only save lifecycle diagnostic. No persistence or mutation API.
//! Only a complete single-Chart saved workspace is supported: the current
//! Host grants one module owner per workspace, not a multi-panel flush lease.
use crate::{
    bridge::{HostStamp, NativeChartIntent, NativeChartModule},
    model::SavedInfo,
};
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq)]
pub(crate) struct Binding {
    pub scope: SavedInfo,
    pub stamp: HostStamp,
    pub presentation: String,
    pub module: String,
    pub pid: u32,
    pub digest: String,
    pub chart_id: String,
    pub chart_revision: u64,
}

fn single_chart_manifest(snapshot: &Value) -> Result<(&str, u64), String> {
    let workspace = &snapshot["workspace"];
    let panels = workspace["panels"]
        .as_array()
        .ok_or("Missing saved panels")?;
    if workspace["version"].as_u64() != Some(6) || panels.len() != 1 {
        return Err("Read-only lifecycle requires exactly one saved Chart panel".into());
    }
    let panel = &panels[0];
    let panel_id = panel["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Missing panel identity")?;
    let dock = workspace["layout"]["panels"]
        .as_object()
        .ok_or("Missing dock manifest")?;
    if panel["kind"] != "module:chart" || dock.len() != 1 || !dock.contains_key(panel_id) {
        return Err("Unsupported or mismatched panel inventory".into());
    }
    let envelope = panel["state"].as_object().ok_or("Missing module state")?;
    if envelope.get("panelType").and_then(Value::as_str) != Some("chart.main")
        || ["linkageVersion", "stateVersion"]
            .iter()
            .any(|key| envelope.get(*key).is_some_and(|v| v.as_u64() != Some(1)))
    {
        return Err("Unrecognized Chart state envelope".into());
    }
    let state = envelope
        .get("state")
        .ok_or("Missing Chart captured state")?;
    let ids = state["layout"]["charts"]
        .as_array()
        .ok_or("Missing Chart layout")?;
    let captured = state["revisions"]
        .as_object()
        .ok_or("Missing captured revisions")?;
    if state["version"].as_u64() != Some(1) || ids.len() != 1 || captured.len() != 1 {
        return Err("Incomplete single-Chart revision manifest".into());
    }
    let id = ids[0]
        .as_str()
        .filter(|s| {
            (1..=128).contains(&s.len())
                && s.as_bytes()[0].is_ascii_alphanumeric()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
        })
        .ok_or("Invalid chart identity")?;
    let revision = captured
        .get(id)
        .and_then(Value::as_u64)
        .filter(|r| *r < (1 << 53))
        .ok_or("Missing or invalid captured revision")?;
    if state["layout"]["active"] != id {
        return Err("Active Chart does not match captured inventory".into());
    }
    Ok((id, revision))
}

fn verify_snapshot(snapshot: &Value, binding: &Binding) -> Result<(), String> {
    let (id, revision) = single_chart_manifest(snapshot)?;
    if snapshot["workspaceId"] != binding.scope.workspace_id
        || snapshot["snapshotId"] != binding.scope.snapshot_id
        || snapshot["revision"] != binding.scope.revision
        || id != binding.chart_id
        || revision != binding.chart_revision
    {
        return Err("Captured manifest does not match live module scope".into());
    }
    Ok(())
}

/// Unforgeable-by-API local attempt identity, bound to the actual Host session,
/// presentation/module generations and exact read PREPARE operation/sequence.
/// Clone permits a caller to retain it for cancellation; replay never succeeds.
#[derive(Clone, PartialEq)]
pub struct SavePreparation {
    binding: Binding,
    operation: String,
    sequence: u64,
    deadline: Instant,
}
impl SavePreparation {
    pub fn write_authorized(&self) -> bool {
        false
    }
    pub fn chart_revision(&self) -> u64 {
        self.binding.chart_revision
    }
}

/// Exact semantic JSON from Host, including opaque/unknown panel and layout
/// fields, plus actual confirmed module document read. No disk bytes or
/// serialization into a save request is offered.
#[derive(Clone, PartialEq)]
pub struct CapturedSaveState {
    prepared: SavePreparation,
    sequence: u64,
    snapshot: Value,
    document: Value,
}
impl CapturedSaveState {
    pub fn snapshot(&self) -> &Value {
        &self.snapshot
    }
    pub fn document(&self) -> &Value {
        &self.document
    }
    pub fn chart_revision(&self) -> u64 {
        self.prepared.chart_revision()
    }
    pub fn write_authorized(&self) -> bool {
        false
    }
}

/// Result of a second actual scoped confirmed read plus exact Host load. This
/// is NOT onSaved, a save result, a user confirmation or a mutation grant.
#[derive(Clone)]
pub struct ReadOnlySaveReceipt {
    capture: CapturedSaveState,
    verification_operation: String,
    verification_sequence: u64,
}
impl ReadOnlySaveReceipt {
    pub fn capture(&self) -> &CapturedSaveState {
        &self.capture
    }
    pub fn write_authorized(&self) -> bool {
        false
    }
    pub fn read_sequence(&self) -> u64 {
        self.capture.sequence
    }
    pub fn verification_sequence(&self) -> u64 {
        self.verification_sequence
    }
    pub fn different_verification_operation(&self) -> bool {
        self.capture.prepared.operation != self.verification_operation
    }
}

enum State {
    Idle,
    Prepared(SavePreparation, Value),
    Captured(CapturedSaveState),
    Retired,
}

/// Actual native Rust client lifecycle, borrowing a single authenticated
/// native module-owner connection. The caller explicitly settles an already
/// saved document (no pending local edit or frontend callback), captures the
/// exact Host JSON, and acknowledges via a second read. All errors in an
/// in-flight remote operation retire the connection; no automatic reconnect.
pub struct NativeSaveLifecycle<'m, 'owner> {
    module: &'m mut NativeChartModule<'owner>,
    state: State,
}
impl<'m, 'owner> NativeSaveLifecycle<'m, 'owner> {
    pub fn new(module: &'m mut NativeChartModule<'owner>) -> Result<Self, String> {
        if module.save_position().1.is_some() {
            return Err("Another intent is prepared".into());
        }
        Ok(Self {
            module,
            state: State::Idle,
        })
    }
    fn failed<T>(&mut self, error: String) -> Result<T, String> {
        self.state = State::Retired;
        self.module.retire();
        Err(error)
    }
    fn raw_snapshot(&mut self, binding: &Binding) -> Result<Value, String> {
        if &self.module.save_binding() != binding {
            return Err("Native module generation changed".into());
        }
        let raw = self.module.capture_saved_snapshot()?;
        verify_snapshot(&raw, binding)?;
        Ok(raw)
    }
    /// Read-only analogue of prepareSave: ask actual Host for complete
    /// captured saved manifest, then prepare a confirmed-read operation.
    pub fn prepare_save(&mut self) -> Result<SavePreparation, String> {
        if !matches!(self.state, State::Idle) {
            return Err("Read-only lifecycle is busy or retired".into());
        }
        let binding = self.module.save_binding();
        let raw = match self.raw_snapshot(&binding) {
            Ok(v) => v,
            Err(e) => return self.failed(e),
        };
        if let Err(e) = self.module.prepare(NativeChartIntent::ReadDocument) {
            return self.failed(e);
        }
        let (sequence, Some(operation)) = self.module.save_position() else {
            return self.failed("Missing actual prepare receipt".into());
        };
        let ticket = SavePreparation {
            binding,
            operation: operation.to_owned(),
            sequence,
            deadline: Instant::now() + Duration::from_secs(5),
        };
        self.state = State::Prepared(ticket.clone(), raw);
        Ok(ticket)
    }
    /// Cancel the exact pending read on its original wire connection.
    pub fn cancel(&mut self, ticket: &SavePreparation) -> Result<(), String> {
        let State::Prepared(expected, _) = &self.state else {
            return Err("No pending preparation".into());
        };
        if expected != ticket {
            return Err("Preparation identity mismatch".into());
        }
        if let Err(e) = self.module.cancel() {
            return self.failed(e);
        }
        self.state = State::Idle;
        Ok(())
    }
    /// Explicitly confirmed *read*, then exact snapshot capture. A local
    /// mismatch does not send an operation; expiration retires the attempt.
    pub fn capture_state(
        &mut self,
        ticket: &SavePreparation,
        confirmed: bool,
    ) -> Result<CapturedSaveState, String> {
        let State::Prepared(expected, raw) = &self.state else {
            return Err("No pending preparation".into());
        };
        if expected != ticket || !confirmed {
            return Err("Exact confirmed read preparation required".into());
        }
        if Instant::now() >= ticket.deadline {
            return self.failed("Read-only preparation expired".into());
        }
        let raw = raw.clone();
        let data = match self.module.commit_read(true) {
            Ok(v) => v,
            Err(e) => return self.failed(e),
        };
        let sequence = self.module.save_position().0;
        let observed = match self.raw_snapshot(&ticket.binding) {
            Ok(v) => v,
            Err(e) => return self.failed(e),
        };
        if sequence != ticket.sequence + 1 || Instant::now() >= ticket.deadline || raw != observed {
            return self.failed("Saved capture changed or expired".into());
        }
        let state = CapturedSaveState {
            prepared: ticket.clone(),
            sequence,
            snapshot: raw,
            document: data,
        };
        self.state = State::Captured(state.clone());
        Ok(state)
    }
    /// Acknowledge only the still-current capture via a fresh scoped read.
    /// No write, save event or frontend onSaved callback is executed.
    pub fn acknowledge_read_only(
        &mut self,
        capture: &CapturedSaveState,
    ) -> Result<ReadOnlySaveReceipt, String> {
        let State::Captured(expected) = &self.state else {
            return Err("No captured state".into());
        };
        if expected != capture {
            return Err("Captured acknowledgment mismatch".into());
        }
        if Instant::now() >= capture.prepared.deadline {
            return self.failed("Captured read expired".into());
        }
        let before = match self.raw_snapshot(&capture.prepared.binding) {
            Ok(v) => v,
            Err(e) => return self.failed(e),
        };
        if before != capture.snapshot {
            return self.failed("Saved snapshot changed before acknowledgment".into());
        }
        if let Err(e) = self.module.prepare(NativeChartIntent::ReadDocument) {
            return self.failed(e);
        }
        let (sequence, Some(operation)) = self.module.save_position() else {
            return self.failed("Missing verification prepare".into());
        };
        let operation = operation.to_owned();
        if sequence != capture.sequence + 1 || operation == capture.prepared.operation {
            return self.failed("Verification operation scope mismatch".into());
        }
        let data = match self.module.commit_read(true) {
            Ok(v) => v,
            Err(e) => return self.failed(e),
        };
        let sequence = self.module.save_position().0;
        let after = match self.raw_snapshot(&capture.prepared.binding) {
            Ok(v) => v,
            Err(e) => return self.failed(e),
        };
        if sequence != capture.sequence + 2
            || after != capture.snapshot
            || data != capture.document
            || Instant::now() >= capture.prepared.deadline
        {
            return self.failed("Read-only acknowledgment changed or expired".into());
        }
        self.state = State::Idle; // consumes the capture; no replay
        Ok(ReadOnlySaveReceipt {
            capture: capture.clone(),
            verification_operation: operation,
            verification_sequence: sequence,
        })
    }
}
impl Drop for NativeSaveLifecycle<'_, '_> {
    fn drop(&mut self) {
        // Never leave an outstanding intent to be reused by another caller.
        if !matches!(self.state, State::Idle) {
            self.module.retire();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn strict_single_chart_manifest_retains_opaque_and_refuses_unsupported_state() {
        let raw = json!({"workspace":{"version":6,"panels":[{"id":"p","kind":"module:chart","state":{
            "panelType":"chart.main","state":{"version":1,"layout":{"charts":["chart-a"],"active":"chart-a"},
            "revisions":{"chart-a":9},"unknown":[null,{"keep":true}]}}}],"layout":{"panels":{"p":{}},"unknown":"kept"}}});
        assert_eq!(single_chart_manifest(&raw).unwrap(), ("chart-a", 9));
        for (ptr, value) in [
            ("/workspace/version", json!(5)),
            ("/workspace/panels/0/kind", json!("module:market")),
            ("/workspace/panels/0/state/panelType", json!("chart.other")),
            (
                "/workspace/panels/0/state/state/revisions",
                json!({"chart-a":9,"extra":1}),
            ),
            (
                "/workspace/panels/0/state/state/revisions/chart-a",
                json!(9.0),
            ),
            (
                "/workspace/panels/0/state/state/layout/charts",
                json!(["chart-a", "chart-b"]),
            ),
            (
                "/workspace/panels/0/state/state/layout/active",
                json!("other"),
            ),
            ("/workspace/layout/panels", json!({"other":{}})),
        ] {
            let mut bad = raw.clone();
            *bad.pointer_mut(ptr).unwrap() = value;
            assert!(single_chart_manifest(&bad).is_err(), "{ptr}");
        }
        assert_eq!(
            raw["workspace"]["panels"][0]["state"]["state"]["unknown"],
            json!([null,{"keep":true}])
        );
    }
}
